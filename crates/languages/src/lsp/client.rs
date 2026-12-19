use super::protocol::{read_message, write_message};
use lsp_types::{
    CallHierarchyClientCapabilities, ClientCapabilities, ClientInfo,
    DocumentSymbolClientCapabilities, GeneralClientCapabilities, GotoCapability,
    HoverClientCapabilities, InitializeParams, InitializeResult, MarkupKind, PositionEncodingKind,
    ReferenceClientCapabilities, TextDocumentClientCapabilities,
    TextDocumentSyncClientCapabilities, WorkspaceClientCapabilities, WorkspaceFolder,
    WorkspaceSymbolClientCapabilities,
    notification::{Exit, Initialized, Notification},
    request::{Initialize, Request, Shutdown},
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::str::FromStr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use thiserror::Error;
use url::Url;

const MAX_STDERR_BYTES: usize = 16 * 1024;
const ALLOWED_REQUESTS: &[&str] = &[
    "initialize",
    "shutdown",
    "textDocument/documentSymbol",
    "workspace/symbol",
    "textDocument/definition",
    "textDocument/references",
    "textDocument/typeDefinition",
    "textDocument/hover",
    "textDocument/prepareCallHierarchy",
    "callHierarchy/incomingCalls",
    "callHierarchy/outgoingCalls",
];
const ALLOWED_NOTIFICATIONS: &[&str] = &[
    "initialized",
    "exit",
    "textDocument/didOpen",
    "textDocument/didChange",
    "textDocument/didClose",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspTimeouts {
    pub initialize: Duration,
    pub request: Duration,
    pub shutdown: Duration,
}

impl Default for LspTimeouts {
    fn default() -> Self {
        Self {
            initialize: Duration::from_secs(10),
            request: Duration::from_secs(5),
            shutdown: Duration::from_secs(2),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LspLimits {
    pub max_message_bytes: usize,
    pub max_symbols: usize,
    pub max_queries: usize,
}

impl Default for LspLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: 16 * 1024 * 1024,
            max_symbols: 2_000,
            max_queries: 2_000,
        }
    }
}

#[derive(Debug, Error)]
pub enum LspError {
    #[error("could not start language server: {0}")]
    Spawn(String),
    #[error("language server I/O failed: {0}")]
    Io(String),
    #[error("language server protocol error: {0}")]
    Protocol(String),
    #[error("language server returned an error for {method}: {code} {message}")]
    Server {
        method: String,
        code: i64,
        message: String,
    },
    #[error("language server request {method} timed out after {after:?}")]
    Timeout { method: String, after: Duration },
    #[error("language server connection closed: {0}")]
    Closed(String),
    #[error("LSP method is not allowed: {0}")]
    MethodNotAllowed(String),
    #[error("LSP notification is not allowed: {0}")]
    NotificationNotAllowed(String),
    #[error("unsupported LSP position encoding: {0}")]
    UnsupportedEncoding(String),
}

enum ReaderEvent {
    Response(Value),
    Closed(String),
    Protocol(String),
}

pub(crate) struct LspClient {
    child: Child,
    writer: Arc<Mutex<ChildStdin>>,
    incoming: Receiver<ReaderEvent>,
    root: PathBuf,
    stderr: Arc<Mutex<String>>,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
    timeouts: LspTimeouts,
    next_id: i64,
    failed: Option<String>,
    shutdown_done: bool,
}

impl LspClient {
    pub(crate) fn start(
        command: &[String],
        root: &Path,
        timeouts: LspTimeouts,
        max_message_bytes: usize,
    ) -> Result<Self, LspError> {
        let Some(program) = command.first() else {
            return Err(LspError::Spawn("empty command".into()));
        };
        let root = root.canonicalize().map_err(|error| {
            LspError::Spawn(format!(
                "could not resolve project root {}: {error}",
                root.display()
            ))
        })?;
        let workspace_folders = workspace_folders_json(&root)?;
        let mut child = Command::new(program)
            .args(&command[1..])
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| LspError::Spawn(format!("{program}: {error}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| LspError::Spawn(format!("{program}: stdin pipe unavailable")))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| LspError::Spawn(format!("{program}: stdout pipe unavailable")))?;
        let stderr_pipe = child
            .stderr
            .take()
            .ok_or_else(|| LspError::Spawn(format!("{program}: stderr pipe unavailable")))?;
        let writer = Arc::new(Mutex::new(stdin));
        let (sender, incoming) = mpsc::channel();
        let reader_writer = Arc::clone(&writer);
        let reader_folders = workspace_folders.clone();
        let stdout_thread = std::thread::spawn(move || {
            read_loop(
                stdout,
                reader_writer,
                reader_folders,
                sender,
                max_message_bytes,
            );
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let stderr_buffer = Arc::clone(&stderr);
        let stderr_thread = std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr_pipe);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let mut buffer = stderr_buffer
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if buffer.len() + line.len() <= MAX_STDERR_BYTES {
                            buffer.push_str(&line);
                        }
                    }
                }
            }
        });
        Ok(Self {
            child,
            writer,
            incoming,
            root,
            stderr,
            stdout_thread: Some(stdout_thread),
            stderr_thread: Some(stderr_thread),
            timeouts,
            next_id: 1,
            failed: None,
            shutdown_done: false,
        })
    }

    pub(crate) fn initialize(&mut self) -> Result<InitializeResult, LspError> {
        let uri = root_uri(&self.root)?;
        let folder = WorkspaceFolder {
            uri: uri.clone(),
            name: workspace_name(&self.root),
        };
        let params = initialize_params(uri, folder);
        let result = self.request_with_timeout::<Initialize>(params, self.timeouts.initialize)?;
        if let Some(encoding) = result.capabilities.position_encoding.as_ref()
            && encoding != &PositionEncodingKind::UTF16
        {
            let reason = format!("unsupported position encoding {}", encoding.as_str());
            self.fail(reason.clone());
            return Err(LspError::UnsupportedEncoding(encoding.as_str().to_owned()));
        }
        self.notify::<Initialized>(lsp_types::InitializedParams {})?;
        Ok(result)
    }

    pub(crate) fn request<R: Request>(&mut self, params: R::Params) -> Result<R::Result, LspError> {
        self.request_with_timeout::<R>(params, self.timeouts.request)
    }

    pub(crate) fn notify<N: Notification>(&mut self, params: N::Params) -> Result<(), LspError> {
        if !ALLOWED_NOTIFICATIONS.contains(&N::METHOD) {
            return Err(LspError::NotificationNotAllowed(N::METHOD.to_owned()));
        }
        if let Some(failure) = &self.failed {
            return Err(LspError::Closed(failure.clone()));
        }
        let message = json!({
            "jsonrpc": "2.0",
            "method": N::METHOD,
            "params": params,
        });
        if let Err(error) = self.send(&message) {
            self.fail(error.to_string());
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn shutdown(&mut self) -> Result<(), LspError> {
        if self.shutdown_done {
            return Ok(());
        }
        if let Some(reason) = self.failed.clone() {
            self.terminate_process();
            return Err(LspError::Closed(reason));
        }
        let result = self.request_with_timeout::<Shutdown>((), self.timeouts.shutdown);
        if let Err(error) = result {
            self.terminate_process();
            return Err(error);
        }
        if let Err(error) = self.notify::<Exit>(()) {
            self.terminate_process();
            return Err(error);
        }
        let deadline = Instant::now() + self.timeouts.shutdown;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        let _ = self.child.kill();
                        let _ = self.child.wait();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
            }
        }
        self.join_threads();
        self.shutdown_done = true;
        Ok(())
    }

    fn request_with_timeout<R: Request>(
        &mut self,
        params: R::Params,
        timeout: Duration,
    ) -> Result<R::Result, LspError> {
        let method = R::METHOD.to_owned();
        if !ALLOWED_REQUESTS.contains(&R::METHOD) {
            return Err(LspError::MethodNotAllowed(method));
        }
        if let Some(failure) = &self.failed {
            return Err(LspError::Closed(failure.clone()));
        }
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": R::METHOD,
            "params": params,
        });
        if let Err(error) = self.send(&message) {
            self.fail(error.to_string());
            return Err(error);
        }
        let started = Instant::now();
        loop {
            let remaining = timeout.saturating_sub(started.elapsed());
            match self.incoming.recv_timeout(remaining) {
                Ok(ReaderEvent::Response(value)) => {
                    if value.get("id").and_then(Value::as_i64) != Some(id) {
                        continue;
                    }
                    if let Some(error) = value.get("error") {
                        let code = error.get("code").and_then(Value::as_i64).unwrap_or(-32603);
                        let message = error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown LSP error")
                            .to_owned();
                        return Err(LspError::Server {
                            method,
                            code,
                            message,
                        });
                    }
                    let result = value.get("result").cloned().unwrap_or(Value::Null);
                    return serde_json::from_value::<R::Result>(result).map_err(|error| {
                        let reason = format!("invalid {method} result: {error}");
                        self.fail(reason.clone());
                        LspError::Protocol(reason)
                    });
                }
                Ok(ReaderEvent::Closed(reason)) => {
                    let detail = self.fail(reason);
                    return Err(LspError::Closed(detail));
                }
                Ok(ReaderEvent::Protocol(reason)) => {
                    let detail = self.fail(reason);
                    return Err(LspError::Protocol(detail));
                }
                Err(RecvTimeoutError::Timeout) => {
                    let reason = format!("request {method} timed out after {timeout:?}");
                    self.fail(reason);
                    return Err(LspError::Timeout {
                        method,
                        after: timeout,
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let detail = self.fail("language server connection ended unexpectedly".into());
                    return Err(LspError::Closed(detail));
                }
            }
        }
    }

    fn send(&self, message: &Value) -> Result<(), LspError> {
        let mut writer = self
            .writer
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        write_message(&mut *writer, message).map_err(|error| LspError::Io(error.to_string()))
    }

    fn fail(&mut self, reason: String) -> String {
        let detail = {
            let stderr = self
                .stderr
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if stderr.trim().is_empty() {
                reason
            } else {
                format!("{reason}: {}", stderr.trim())
            }
        };
        self.failed = Some(detail.clone());
        self.terminate_process();
        detail
    }

    fn terminate_process(&mut self) {
        if self.shutdown_done {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.join_threads();
        self.shutdown_done = true;
    }

    fn join_threads(&mut self) {
        if let Some(handle) = self.stdout_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        if !self.shutdown_done {
            self.terminate_process();
        }
    }
}

fn read_loop(
    stdout: std::process::ChildStdout,
    writer: Arc<Mutex<ChildStdin>>,
    workspace_folders: Value,
    sender: Sender<ReaderEvent>,
    max_message_bytes: usize,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_message(&mut reader, max_message_bytes) {
            Ok(Some(message)) => {
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    if let Some(id) = message.get("id").cloned() {
                        let reply = match server_request_result(method, &workspace_folders) {
                            Ok(result) => json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": result,
                            }),
                            Err((code, message)) => json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": {
                                    "code": code,
                                    "message": message,
                                },
                            }),
                        };
                        let mut writer = writer
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if let Err(error) = write_message(&mut *writer, &reply) {
                            let _ = sender.send(ReaderEvent::Protocol(error.to_string()));
                            return;
                        }
                    }
                } else if message.get("id").is_some()
                    && sender.send(ReaderEvent::Response(message)).is_err()
                {
                    return;
                }
            }
            Ok(None) => {
                let _ = sender.send(ReaderEvent::Closed(
                    "language server closed stdout".to_owned(),
                ));
                return;
            }
            Err(error) => {
                let _ = sender.send(ReaderEvent::Protocol(error.to_string()));
                return;
            }
        }
    }
}

fn server_request_result(method: &str, workspace_folders: &Value) -> Result<Value, (i64, String)> {
    match method {
        "window/workDoneProgress/create"
        | "client/registerCapability"
        | "client/unregisterCapability" => Ok(Value::Null),
        "workspace/workspaceFolders" => Ok(workspace_folders.clone()),
        _ => Err((-32601, format!("Engine refuses LSP request {method}"))),
    }
}

fn root_uri(root: &Path) -> Result<lsp_types::Uri, LspError> {
    let url = Url::from_directory_path(root).map_err(|_| {
        LspError::Protocol(format!("could not build file URI for {}", root.display()))
    })?;
    lsp_types::Uri::from_str(url.as_str())
        .map_err(|error| LspError::Protocol(format!("invalid workspace URI: {error:?}")))
}

fn workspace_name(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("workspace")
        .to_owned()
}

fn workspace_folders_json(root: &Path) -> Result<Value, LspError> {
    Ok(json!([{
        "uri": root_uri(root)?,
        "name": workspace_name(root),
    }]))
}

#[allow(deprecated)]
fn initialize_params(uri: lsp_types::Uri, folder: WorkspaceFolder) -> InitializeParams {
    InitializeParams {
        process_id: Some(std::process::id()),
        root_path: None,
        root_uri: Some(uri),
        initialization_options: None,
        capabilities: client_capabilities(),
        trace: None,
        workspace_folders: Some(vec![folder]),
        client_info: Some(ClientInfo {
            name: "Engine".to_owned(),
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        }),
        locale: None,
        work_done_progress_params: Default::default(),
    }
}

fn client_capabilities() -> ClientCapabilities {
    ClientCapabilities {
        workspace: Some(WorkspaceClientCapabilities {
            apply_edit: Some(false),
            workspace_folders: Some(true),
            configuration: Some(false),
            symbol: Some(WorkspaceSymbolClientCapabilities::default()),
            ..Default::default()
        }),
        text_document: Some(TextDocumentClientCapabilities {
            synchronization: Some(TextDocumentSyncClientCapabilities {
                dynamic_registration: Some(false),
                will_save: Some(false),
                did_save: Some(false),
                ..Default::default()
            }),
            hover: Some(HoverClientCapabilities {
                dynamic_registration: Some(false),
                content_format: Some(vec![MarkupKind::Markdown, MarkupKind::PlainText]),
            }),
            references: Some(ReferenceClientCapabilities {
                dynamic_registration: Some(false),
            }),
            document_symbol: Some(DocumentSymbolClientCapabilities {
                dynamic_registration: Some(false),
                hierarchical_document_symbol_support: Some(true),
                ..Default::default()
            }),
            definition: Some(GotoCapability {
                dynamic_registration: Some(false),
                link_support: Some(false),
            }),
            type_definition: Some(GotoCapability {
                dynamic_registration: Some(false),
                link_support: Some(false),
            }),
            call_hierarchy: Some(CallHierarchyClientCapabilities {
                dynamic_registration: Some(false),
            }),
            ..Default::default()
        }),
        general: Some(GeneralClientCapabilities {
            position_encodings: Some(vec![PositionEncodingKind::UTF16]),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{
        DocumentSymbolParams, PartialResultParams, TextDocumentIdentifier, WorkDoneProgressParams,
    };
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    static NEXT_LOG: AtomicUsize = AtomicUsize::new(0);

    fn test_server() -> PathBuf {
        let executable = std::env::current_exe().unwrap();
        let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
        executable
            .ancestors()
            .skip(1)
            .map(|directory| directory.join(&name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| {
                panic!("build the test server first: cargo build -p engine-lsp-test-server")
            })
    }

    fn server_command(args: &[&str]) -> Vec<String> {
        let mut command = vec![test_server().to_string_lossy().into_owned()];
        command.extend(args.iter().map(|arg| (*arg).to_owned()));
        command
    }

    fn unique_path(dir: &Path, name: &str) -> PathBuf {
        let index = NEXT_LOG.fetch_add(1, Ordering::SeqCst);
        dir.join(format!("{name}-{index}"))
    }

    fn document_symbol_params(root: &Path) -> DocumentSymbolParams {
        let url = url::Url::from_file_path(root.join("web/src/orders.ts")).unwrap();
        let uri = lsp_types::Uri::from_str(url.as_str()).unwrap();
        DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri },
            work_done_progress_params: WorkDoneProgressParams::default(),
            partial_result_params: PartialResultParams::default(),
        }
    }

    fn start(root: &Path, args: &[&str], timeouts: LspTimeouts) -> LspClient {
        LspClient::start(
            &server_command(args),
            root,
            timeouts,
            LspLimits::default().max_message_bytes,
        )
        .unwrap()
    }

    fn read_lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn wait_for_file_content(path: &Path, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(content) = fs::read_to_string(path)
                && content.contains(needle)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {needle:?} in {}",
                path.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn initialize_reports_capabilities_and_workspace_scope() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(root.join("web/src/orders.ts"), "export const order = 1;\n").unwrap();
        let methods = unique_path(dir.path(), "methods.log");
        let root_log = unique_path(dir.path(), "root.json");
        let mut client = start(
            &root,
            &[
                "--mode",
                "full",
                "--log-methods",
                methods.to_str().unwrap(),
                "--root-log",
                root_log.to_str().unwrap(),
            ],
            LspTimeouts::default(),
        );
        let result = client.initialize().unwrap();

        let server_info = result.server_info.as_ref().unwrap();
        assert_eq!(server_info.name, "engine-lsp-test-server");
        assert_eq!(server_info.version.as_deref(), Some("0.1.0"));
        assert!(result.capabilities.document_symbol_provider.is_some());
        assert!(result.capabilities.workspace_symbol_provider.is_some());
        assert!(result.capabilities.definition_provider.is_some());
        assert!(result.capabilities.references_provider.is_some());
        assert!(result.capabilities.type_definition_provider.is_some());
        assert!(result.capabilities.hover_provider.is_some());
        assert!(result.capabilities.call_hierarchy_provider.is_some());

        let logged: serde_json::Value =
            serde_json::from_slice(&fs::read(&root_log).unwrap()).unwrap();
        let root_url = url::Url::from_directory_path(root.canonicalize().unwrap())
            .unwrap()
            .to_string();
        assert_eq!(logged["rootUri"], root_url);
        assert_eq!(logged["workspaceFolders"][0]["uri"], root_url);
        assert_eq!(
            logged["cwd"],
            root.canonicalize().unwrap().to_string_lossy().as_ref()
        );

        client.shutdown().unwrap();
        let methods = read_lines(&methods);
        assert!(methods.contains(&"initialize".to_owned()), "{methods:?}");
        assert!(methods.contains(&"initialized".to_owned()), "{methods:?}");
        assert!(methods.contains(&"shutdown".to_owned()), "{methods:?}");
        assert!(methods.contains(&"exit".to_owned()), "{methods:?}");
    }

    #[test]
    fn crash_mode_fails_the_next_request() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let mut client = start(&root, &["--mode", "crash"], LspTimeouts::default());
        client.initialize().unwrap();
        let error = client
            .request::<lsp_types::request::DocumentSymbolRequest>(document_symbol_params(&root))
            .unwrap_err();
        assert!(
            matches!(&error, LspError::Closed(_)),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn hang_mode_times_out_and_reaps_the_peer() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let mut client = start(
            &root,
            &["--mode", "hang"],
            LspTimeouts {
                request: Duration::from_millis(150),
                ..LspTimeouts::default()
            },
        );
        client.initialize().unwrap();
        let error = client
            .request::<lsp_types::request::DocumentSymbolRequest>(document_symbol_params(&root))
            .unwrap_err();
        assert!(
            matches!(&error, LspError::Timeout { method, .. } if method == "textDocument/documentSymbol"),
            "unexpected error: {error:?}"
        );
    }

    #[test]
    fn rename_is_rejected_before_it_reaches_the_server() {
        struct Rename;
        impl lsp_types::request::Request for Rename {
            type Params = serde_json::Value;
            type Result = serde_json::Value;
            const METHOD: &'static str = "textDocument/rename";
        }

        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let methods = unique_path(dir.path(), "methods.log");
        let mut client = start(
            &root,
            &["--mode", "full", "--log-methods", methods.to_str().unwrap()],
            LspTimeouts::default(),
        );
        client.initialize().unwrap();
        let error = client.request::<Rename>(json!({})).unwrap_err();
        assert!(
            matches!(&error, LspError::MethodNotAllowed(method) if method == "textDocument/rename"),
            "unexpected error: {error:?}"
        );
        client.shutdown().unwrap();
        let methods = read_lines(&methods);
        assert!(
            !methods.iter().any(|method| method == "textDocument/rename"),
            "{methods:?}"
        );
    }

    #[test]
    fn a_server_edit_request_is_refused_by_the_client() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(root.join("web/src")).unwrap();
        let edit_log = unique_path(dir.path(), "edit-response.log");
        let mut client = start(
            &root,
            &[
                "--mode",
                "request-edit",
                "--request-edit-log",
                edit_log.to_str().unwrap(),
            ],
            LspTimeouts::default(),
        );
        client.initialize().unwrap();
        wait_for_file_content(&edit_log, "error");
        let content = fs::read_to_string(&edit_log).unwrap();
        assert!(content.contains("workspace/applyEdit"), "{content}");
        assert!(content.contains("-32601"), "{content}");
        client.shutdown().unwrap();
    }

    #[test]
    fn missing_executable_is_a_spawn_error() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        fs::create_dir_all(&root).unwrap();
        let result = LspClient::start(
            &["/definitely/missing/engine-lsp-test-server".to_owned()],
            &root,
            LspTimeouts::default(),
            LspLimits::default().max_message_bytes,
        );
        let error = match result {
            Err(error) => error,
            Ok(_) => panic!("a missing executable should not start a client"),
        };
        assert!(
            matches!(&error, LspError::Spawn(_)),
            "unexpected error: {error:?}"
        );
    }
}
