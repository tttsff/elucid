use super::child_env::ChildEnvironment;
use super::command::resolve_program;
use super::ledger::ProcessOwnerLedger;
use super::process::{ProcessLifetime, spawn_process};
use super::protocol::{read_message, write_message};
use super::stderr::error_detail;
use lsp_types::{
    CallHierarchyClientCapabilities, CallHierarchyIncomingCall, CallHierarchyIncomingCallsParams,
    CallHierarchyItem, CallHierarchyOutgoingCall, CallHierarchyOutgoingCallsParams,
    CallHierarchyPrepareParams, CallHierarchyServerCapability, ClientCapabilities, ClientInfo,
    DocumentSymbol, DocumentSymbolClientCapabilities, DocumentSymbolParams, DocumentSymbolResponse,
    GeneralClientCapabilities, GotoCapability, GotoDefinitionParams, GotoDefinitionResponse, Hover,
    HoverClientCapabilities, HoverParams, HoverProviderCapability, InitializeParams,
    InitializeResult, Location, MarkupKind, OneOf, Position, PositionEncodingKind, Range,
    ReferenceClientCapabilities, ReferenceContext, ReferenceParams, ServerCapabilities,
    SymbolInformation, SymbolKind, TextDocumentClientCapabilities, TextDocumentIdentifier,
    TextDocumentPositionParams, TextDocumentSyncClientCapabilities,
    TypeDefinitionProviderCapability, Uri, WorkspaceClientCapabilities, WorkspaceFolder,
    WorkspaceSymbolClientCapabilities, WorkspaceSymbolParams, WorkspaceSymbolResponse,
    notification::{Exit, Initialized, Notification},
    request::{
        CallHierarchyIncomingCalls, CallHierarchyOutgoingCalls, CallHierarchyPrepare,
        DocumentSymbolRequest, GotoDefinition, GotoTypeDefinition, HoverRequest, Initialize,
        References, Request, Shutdown, WorkspaceSymbolRequest,
    },
};
use process_wrap::std::ChildWrapper;
use serde_json::{Value, json};
use std::ffi::OsStr;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::str::FromStr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use thiserror::Error;
use url::Url;

#[cfg(unix)]
use nix::errno::Errno;
#[cfg(unix)]
use nix::sys::signal::{Signal, killpg};
#[cfg(unix)]
use nix::unistd::Pid;

const MAX_STDERR_BYTES: usize = 16 * 1024;
const OUTGOING_QUEUE: usize = 8;
const INCOMING_QUEUE: usize = 1;
const STREAM_JOIN_GRACE: Duration = Duration::from_millis(250);
const PROCESS_GROUP_GRACE: Duration = Duration::from_millis(500);
const CHILD_KILL_GRACE: Duration = Duration::from_millis(500);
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LspCapabilities {
    pub document_symbols: bool,
    pub workspace_symbols: bool,
    pub references: bool,
    pub definition: bool,
    pub call_hierarchy: bool,
    pub type_definition: bool,
    pub hover: bool,
}

impl LspCapabilities {
    pub fn from_server(capabilities: &ServerCapabilities) -> Self {
        Self {
            document_symbols: supports_one_of(capabilities.document_symbol_provider.as_ref()),
            workspace_symbols: supports_one_of(capabilities.workspace_symbol_provider.as_ref()),
            references: supports_one_of(capabilities.references_provider.as_ref()),
            definition: supports_one_of(capabilities.definition_provider.as_ref()),
            call_hierarchy: supports_call_hierarchy(capabilities.call_hierarchy_provider.as_ref()),
            type_definition: supports_type_definition(
                capabilities.type_definition_provider.as_ref(),
            ),
            hover: supports_hover(capabilities.hover_provider.as_ref()),
        }
    }
}

fn supports_one_of<T>(value: Option<&OneOf<bool, T>>) -> bool {
    matches!(value, Some(OneOf::Left(true)) | Some(OneOf::Right(_)))
}

fn supports_call_hierarchy(value: Option<&CallHierarchyServerCapability>) -> bool {
    matches!(
        value,
        Some(CallHierarchyServerCapability::Simple(true))
            | Some(CallHierarchyServerCapability::Options(_))
    )
}

fn supports_type_definition(value: Option<&TypeDefinitionProviderCapability>) -> bool {
    matches!(
        value,
        Some(TypeDefinitionProviderCapability::Simple(true))
            | Some(TypeDefinitionProviderCapability::Options(_))
    )
}

fn supports_hover(value: Option<&HoverProviderCapability>) -> bool {
    matches!(
        value,
        Some(HoverProviderCapability::Simple(true)) | Some(HoverProviderCapability::Options(_))
    )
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
    #[error("language server client is not initialized")]
    NotInitialized,
}

enum ReaderEvent {
    Response(Value),
    Closed(String),
    Protocol(String),
}

struct Outgoing {
    message: Value,
    ack: Option<SyncSender<Result<(), String>>>,
}

pub(crate) struct LspClient {
    child: Box<dyn ChildWrapper>,
    process_group: u32,
    outgoing: Option<SyncSender<Outgoing>>,
    incoming: Receiver<ReaderEvent>,
    pending: Arc<Mutex<Option<i64>>>,
    root: PathBuf,
    stderr: Arc<Mutex<Vec<u8>>>,
    stdout_thread: Option<JoinHandle<()>>,
    stderr_thread: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    timeouts: LspTimeouts,
    next_id: i64,
    capabilities: Option<LspCapabilities>,
    failed: Option<String>,
    shutdown_done: bool,
    lifetime: ProcessLifetime,
}

impl LspClient {
    pub(crate) fn start(
        command: &[String],
        root: &Path,
        timeouts: LspTimeouts,
        max_message_bytes: usize,
    ) -> Result<Self, LspError> {
        Self::start_with_path(command, root, timeouts, max_message_bytes, None)
    }

    fn start_with_path(
        command: &[String],
        root: &Path,
        timeouts: LspTimeouts,
        max_message_bytes: usize,
        path_env: Option<&OsStr>,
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
        let resolved_program = resolve_program(program, Some(&root), path_env)
            .map_err(|error| LspError::Spawn(error.to_string()))?;
        let environment = ChildEnvironment::build(&root, path_env);
        let mut process = Command::new(&resolved_program);
        environment.apply(&mut process);
        process
            .args(&command[1..])
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (mut child, process_group, mut lifetime) =
            spawn_process(process, &root, "index", command)
                .map_err(|error| LspError::Spawn(format!("{program}: {error}")))?;
        let Some(stdin) = child.stdin().take() else {
            lifetime.stop();
            stop_child_process(&mut *child, process_group);
            return Err(LspError::Spawn(format!(
                "{program}: stdin pipe unavailable"
            )));
        };
        let Some(stdout) = child.stdout().take() else {
            lifetime.stop();
            stop_child_process(&mut *child, process_group);
            return Err(LspError::Spawn(format!(
                "{program}: stdout pipe unavailable"
            )));
        };
        let Some(stderr_pipe) = child.stderr().take() else {
            lifetime.stop();
            stop_child_process(&mut *child, process_group);
            return Err(LspError::Spawn(format!(
                "{program}: stderr pipe unavailable"
            )));
        };
        let (outgoing_sender, outgoing_receiver) = mpsc::sync_channel::<Outgoing>(OUTGOING_QUEUE);
        let (event_sender, incoming) = mpsc::sync_channel::<ReaderEvent>(INCOMING_QUEUE);
        let pending = Arc::new(Mutex::new(None));
        let writer_events = event_sender.clone();
        let writer_thread =
            std::thread::spawn(move || write_loop(stdin, outgoing_receiver, writer_events));
        let reader_outgoing = outgoing_sender.clone();
        let reader_pending = Arc::clone(&pending);
        let reader_events = event_sender.clone();
        let stdout_thread = std::thread::spawn(move || {
            read_loop(
                stdout,
                reader_outgoing,
                reader_pending,
                workspace_folders,
                reader_events,
                max_message_bytes,
            );
        });
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let stderr_buffer = Arc::clone(&stderr);
        let stderr_thread = std::thread::spawn(move || drain_stderr(stderr_pipe, stderr_buffer));
        Ok(Self {
            child,
            process_group,
            outgoing: Some(outgoing_sender),
            incoming,
            pending,
            root,
            stderr,
            stdout_thread: Some(stdout_thread),
            stderr_thread: Some(stderr_thread),
            writer_thread: Some(writer_thread),
            timeouts,
            next_id: 1,
            capabilities: None,
            failed: None,
            shutdown_done: false,
            lifetime,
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
        self.capabilities = Some(LspCapabilities::from_server(&result.capabilities));
        self.notify::<Initialized>(lsp_types::InitializedParams {})?;
        Ok(result)
    }

    pub(crate) fn capabilities(&self) -> Option<LspCapabilities> {
        self.capabilities
    }

    pub(crate) fn document_symbols(
        &mut self,
        uri: &Uri,
    ) -> Result<Option<DocumentSymbolResponse>, LspError> {
        if !self.require_initialized()?.document_symbols {
            return Ok(None);
        }
        let params = DocumentSymbolParams {
            text_document: TextDocumentIdentifier { uri: uri.clone() },
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.request::<DocumentSymbolRequest>(params)
    }

    pub(crate) fn workspace_symbols(
        &mut self,
        query: &str,
    ) -> Result<Option<WorkspaceSymbolResponse>, LspError> {
        if !self.require_initialized()?.workspace_symbols {
            return Ok(None);
        }
        let params = WorkspaceSymbolParams {
            query: query.to_owned(),
            partial_result_params: Default::default(),
            work_done_progress_params: Default::default(),
        };
        self.request::<WorkspaceSymbolRequest>(params)
    }

    pub(crate) fn definition(
        &mut self,
        uri: &Uri,
        position: Position,
    ) -> Result<Option<GotoDefinitionResponse>, LspError> {
        if !self.require_initialized()?.definition {
            return Ok(None);
        }
        let params = GotoDefinitionParams {
            text_document_position_params: text_document_position(uri, position),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.request::<GotoDefinition>(params)
    }

    pub(crate) fn references(
        &mut self,
        uri: &Uri,
        position: Position,
    ) -> Result<Option<Vec<Location>>, LspError> {
        if !self.require_initialized()?.references {
            return Ok(None);
        }
        let params = ReferenceParams {
            text_document_position: text_document_position(uri, position),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
            context: ReferenceContext {
                include_declaration: false,
            },
        };
        self.request::<References>(params)
    }

    pub(crate) fn type_definition(
        &mut self,
        uri: &Uri,
        position: Position,
    ) -> Result<Option<GotoDefinitionResponse>, LspError> {
        if !self.require_initialized()?.type_definition {
            return Ok(None);
        }
        let params = GotoDefinitionParams {
            text_document_position_params: text_document_position(uri, position),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.request::<GotoTypeDefinition>(params)
    }

    pub(crate) fn hover(
        &mut self,
        uri: &Uri,
        position: Position,
    ) -> Result<Option<Hover>, LspError> {
        if !self.require_initialized()?.hover {
            return Ok(None);
        }
        let params = HoverParams {
            text_document_position_params: text_document_position(uri, position),
            work_done_progress_params: Default::default(),
        };
        self.request::<HoverRequest>(params)
    }

    pub(crate) fn prepare_call_hierarchy(
        &mut self,
        uri: &Uri,
        position: Position,
    ) -> Result<Option<Vec<CallHierarchyItem>>, LspError> {
        if !self.require_initialized()?.call_hierarchy {
            return Ok(None);
        }
        let params = CallHierarchyPrepareParams {
            text_document_position_params: text_document_position(uri, position),
            work_done_progress_params: Default::default(),
        };
        self.request::<CallHierarchyPrepare>(params)
    }

    pub(crate) fn incoming_calls(
        &mut self,
        item: &CallHierarchyItem,
    ) -> Result<Option<Vec<CallHierarchyIncomingCall>>, LspError> {
        if !self.require_initialized()?.call_hierarchy {
            return Ok(None);
        }
        let params = CallHierarchyIncomingCallsParams {
            item: item.clone(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.request::<CallHierarchyIncomingCalls>(params)
    }

    pub(crate) fn outgoing_calls(
        &mut self,
        item: &CallHierarchyItem,
    ) -> Result<Option<Vec<CallHierarchyOutgoingCall>>, LspError> {
        if !self.require_initialized()?.call_hierarchy {
            return Ok(None);
        }
        let params = CallHierarchyOutgoingCallsParams {
            item: item.clone(),
            work_done_progress_params: Default::default(),
            partial_result_params: Default::default(),
        };
        self.request::<CallHierarchyOutgoingCalls>(params)
    }

    fn require_initialized(&self) -> Result<LspCapabilities, LspError> {
        self.capabilities.ok_or(LspError::NotInitialized)
    }

    pub(crate) fn request<R: Request>(&mut self, params: R::Params) -> Result<R::Result, LspError> {
        self.request_with_timeout::<R>(params, self.timeouts.request)
    }

    pub(crate) fn notify<N: Notification>(&mut self, params: N::Params) -> Result<(), LspError> {
        self.notify_with_timeout::<N>(params, self.timeouts.request)
    }

    fn notify_with_timeout<N: Notification>(
        &mut self,
        params: N::Params,
        timeout: Duration,
    ) -> Result<(), LspError> {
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
        let deadline = Instant::now() + timeout;
        self.send_with_deadline(message, deadline, timeout, N::METHOD)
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
        if let Err(error) = self.notify_with_timeout::<Exit>((), self.timeouts.shutdown) {
            self.terminate_process();
            return Err(error);
        }
        let deadline = Instant::now() + self.timeouts.shutdown;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        self.terminate_process();
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => {
                    self.terminate_process();
                    return Ok(());
                }
            }
        }
        // The leader may have exited while a helper it spawned still owns the
        // pipes. Terminate the whole group so cleanup is bounded and no helper
        // is left behind.
        kill_process_group(self.process_group);
        self.wait_for_group(Instant::now() + PROCESS_GROUP_GRACE);
        self.shutdown_done = true;
        self.finish_threads();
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
        let started = Instant::now();
        let deadline = started + timeout;
        self.set_pending(Some(id));
        if let Err(error) = self.send_with_deadline(message, deadline, timeout, R::METHOD) {
            self.clear_pending(id);
            return Err(error);
        }
        let outcome = loop {
            if Instant::now() >= deadline {
                let reason = format!("request {method} timed out after {timeout:?}");
                let _ = self.fail(reason);
                break Err(LspError::Timeout {
                    method: method.clone(),
                    after: timeout,
                });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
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
                        break Err(LspError::Server {
                            method: method.clone(),
                            code,
                            message,
                        });
                    }
                    let result = value.get("result").cloned().unwrap_or(Value::Null);
                    match serde_json::from_value::<R::Result>(result) {
                        Ok(value) => break Ok(value),
                        Err(error) => {
                            let reason = format!("invalid {method} result: {error}");
                            let detail = self.fail(reason);
                            break Err(LspError::Protocol(detail));
                        }
                    }
                }
                Ok(ReaderEvent::Closed(reason)) => {
                    let detail = self.fail(reason);
                    break Err(LspError::Closed(detail));
                }
                Ok(ReaderEvent::Protocol(reason)) => {
                    let detail = self.fail(reason);
                    break Err(LspError::Protocol(detail));
                }
                Err(RecvTimeoutError::Timeout) => {
                    let reason = format!("request {method} timed out after {timeout:?}");
                    let _ = self.fail(reason);
                    break Err(LspError::Timeout {
                        method: method.clone(),
                        after: timeout,
                    });
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let detail = self.fail("language server connection ended unexpectedly".into());
                    break Err(LspError::Closed(detail));
                }
            }
        };
        self.clear_pending(id);
        outcome
    }

    fn send_with_deadline(
        &mut self,
        message: Value,
        deadline: Instant,
        timeout: Duration,
        label: &str,
    ) -> Result<(), LspError> {
        let Some(outgoing) = self.outgoing.clone() else {
            let detail = self.fail(format!(
                "language server writer is not available for {label}"
            ));
            return Err(LspError::Closed(detail));
        };
        let (ack_sender, ack_receiver) = mpsc::sync_channel(1);
        let mut pending = Outgoing {
            message,
            ack: Some(ack_sender),
        };
        loop {
            match outgoing.try_send(pending) {
                Ok(()) => break,
                Err(TrySendError::Full(returned)) => {
                    if Instant::now() >= deadline {
                        let _ = self.fail(format!(
                            "writing {label} timed out after {timeout:?} while the language server write queue was full"
                        ));
                        return Err(LspError::Timeout {
                            method: label.to_owned(),
                            after: timeout,
                        });
                    }
                    // A full queue is back-pressure, not a failed connection; wait for the
                    // writer to drain within the request deadline.
                    pending = returned;
                    std::thread::sleep(Duration::from_millis(2));
                }
                Err(TrySendError::Disconnected(_)) => {
                    let detail = self.fail(format!(
                        "language server writer stopped while sending {label}"
                    ));
                    return Err(LspError::Closed(detail));
                }
            }
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let _ = self.fail(format!("writing {label} timed out after {timeout:?}"));
            return Err(LspError::Timeout {
                method: label.to_owned(),
                after: timeout,
            });
        }
        match ack_receiver.recv_timeout(remaining) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(reason)) => {
                let detail = self.fail(format!("could not write {label}: {reason}"));
                Err(LspError::Io(detail))
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = self.fail(format!("writing {label} timed out after {timeout:?}"));
                Err(LspError::Timeout {
                    method: label.to_owned(),
                    after: timeout,
                })
            }
            Err(RecvTimeoutError::Disconnected) => {
                let detail = self.fail(format!(
                    "language server writer stopped while writing {label}"
                ));
                Err(LspError::Closed(detail))
            }
        }
    }

    fn set_pending(&self, id: Option<i64>) {
        *self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = id;
    }

    fn clear_pending(&self, id: i64) {
        let mut pending = self
            .pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *pending == Some(id) {
            *pending = None;
        }
    }

    fn fail(&mut self, reason: String) -> String {
        let detail = {
            let buffer = self
                .stderr
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            error_detail(&buffer, &reason)
        };
        self.failed = Some(detail.clone());
        self.terminate_process();
        detail
    }

    fn terminate_process(&mut self) {
        if self.shutdown_done {
            return;
        }
        self.shutdown_done = true;
        self.lifetime.stop();
        kill_process_group(self.process_group);
        let _ = self.child.kill();
        let deadline = Instant::now() + self.timeouts.shutdown.max(CHILD_KILL_GRACE);
        self.wait_for_child(deadline);
        self.wait_for_group(Instant::now() + PROCESS_GROUP_GRACE);
        self.finish_threads();
        let _ = ProcessOwnerLedger::from_env().remove(self.child.id(), self.process_group);
    }

    fn wait_for_child(&mut self, deadline: Instant) -> bool {
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return true,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => return false,
            }
        }
    }

    fn wait_for_group(&self, deadline: Instant) {
        while Instant::now() < deadline {
            if !process_group_exists(self.process_group) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn finish_threads(&mut self) {
        self.outgoing.take();
        let deadline = Instant::now() + STREAM_JOIN_GRACE;
        while Instant::now() < deadline {
            let finished = self
                .stdout_thread
                .as_ref()
                .is_none_or(|handle| handle.is_finished())
                && self
                    .stderr_thread
                    .as_ref()
                    .is_none_or(|handle| handle.is_finished())
                && self
                    .writer_thread
                    .as_ref()
                    .is_none_or(|handle| handle.is_finished());
            if finished {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        join_if_finished(&mut self.stdout_thread);
        join_if_finished(&mut self.stderr_thread);
        join_if_finished(&mut self.writer_thread);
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
    outgoing: SyncSender<Outgoing>,
    pending: Arc<Mutex<Option<i64>>>,
    workspace_folders: Value,
    sender: SyncSender<ReaderEvent>,
    max_message_bytes: usize,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        match read_message(&mut reader, max_message_bytes) {
            Ok(Some(message)) => {
                if let Some(method) = message.get("method").and_then(Value::as_str) {
                    if let Some(id) = message.get("id").cloned() {
                        let reply = match server_request_result(
                            method,
                            message.get("params").unwrap_or(&Value::Null),
                            &workspace_folders,
                        ) {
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
                        // Wait for the writer to drain instead of tearing down a healthy
                        // server on transient queue pressure.
                        if outgoing
                            .send(Outgoing {
                                message: reply,
                                ack: None,
                            })
                            .is_err()
                        {
                            let _ = sender.try_send(ReaderEvent::Protocol(
                                "language server writer stopped while sending a reply".into(),
                            ));
                            return;
                        }
                    }
                } else if let Some(id) = message.get("id").and_then(Value::as_i64) {
                    let expected = *pending
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    if expected == Some(id)
                        && sender.try_send(ReaderEvent::Response(message)).is_err()
                    {
                        return;
                    }
                }
            }
            Ok(None) => {
                let _ = sender.try_send(ReaderEvent::Closed(
                    "language server closed stdout".to_owned(),
                ));
                return;
            }
            Err(error) => {
                let _ = sender.try_send(ReaderEvent::Protocol(error.to_string()));
                return;
            }
        }
    }
}

fn write_loop(
    mut stdin: ChildStdin,
    outgoing: Receiver<Outgoing>,
    events: SyncSender<ReaderEvent>,
) {
    while let Ok(outgoing) = outgoing.recv() {
        let result =
            write_message(&mut stdin, &outgoing.message).map_err(|error| error.to_string());
        let failed = result.is_err();
        if let Some(ack) = outgoing.ack {
            let acknowledged = ack.send(result).is_ok();
            if failed || !acknowledged {
                return;
            }
        } else if let Err(error) = result {
            let _ = events.try_send(ReaderEvent::Protocol(format!(
                "writing to language server failed: {error}"
            )));
            return;
        }
    }
}

fn drain_stderr<R: Read>(mut reader: R, buffer: Arc<Mutex<Vec<u8>>>) {
    let mut chunk = [0_u8; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => {
                let mut buffer = buffer
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let remaining = MAX_STDERR_BYTES.saturating_sub(buffer.len());
                if remaining > 0 {
                    let take = read.min(remaining);
                    buffer.extend_from_slice(&chunk[..take]);
                }
            }
        }
    }
}

fn join_if_finished(handle: &mut Option<JoinHandle<()>>) {
    if let Some(handle) = handle.take()
        && handle.is_finished()
    {
        let _ = handle.join();
    }
}

fn stop_child_process(child: &mut dyn ChildWrapper, process_group: u32) {
    let pid = child.id();
    kill_process_group(process_group);
    let _ = child.kill();
    let deadline = Instant::now() + CHILD_KILL_GRACE;
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    let _ = ProcessOwnerLedger::from_env().remove(pid, process_group);
}

#[cfg(unix)]
fn kill_process_group(process_group: u32) {
    if let Ok(raw) = i32::try_from(process_group)
        && raw > 1
    {
        let _ = killpg(Pid::from_raw(raw), Signal::SIGKILL);
    }
}

#[cfg(not(unix))]
fn kill_process_group(_: u32) {}

#[cfg(unix)]
fn process_group_exists(process_group: u32) -> bool {
    let Ok(raw) = i32::try_from(process_group) else {
        return false;
    };
    if raw <= 1 {
        return false;
    }
    match killpg(Pid::from_raw(raw), None::<Signal>) {
        Ok(()) => true,
        Err(Errno::ESRCH) => false,
        Err(_) => true,
    }
}

#[cfg(not(unix))]
fn process_group_exists(_: u32) -> bool {
    false
}

fn server_request_result(
    method: &str,
    params: &Value,
    workspace_folders: &Value,
) -> Result<Value, (i64, String)> {
    super::rpc::server_request_result_with_params(
        method,
        params,
        workspace_folders,
        super::rpc::ServerRequestPolicy::ReadOnly,
    )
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
            name: "Elucid".to_owned(),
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LspSymbol {
    pub uri: Uri,
    pub name: String,
    pub kind: SymbolKind,
    pub range: Range,
    pub selection_range: Range,
    pub container_name: Option<String>,
    pub detail: Option<String>,
}

pub(crate) fn normalize_document_symbols(
    uri: &Uri,
    response: Option<DocumentSymbolResponse>,
) -> Vec<LspSymbol> {
    let mut symbols = Vec::new();
    match response {
        Some(DocumentSymbolResponse::Nested(nested)) => {
            flatten_document_symbols(uri, nested, None, &mut symbols);
        }
        Some(DocumentSymbolResponse::Flat(info)) => {
            symbols.extend(info.into_iter().map(symbol_from_information));
        }
        None => {}
    }
    sort_symbols(&mut symbols);
    symbols
}

fn flatten_document_symbols(
    uri: &Uri,
    children: Vec<DocumentSymbol>,
    parent: Option<&str>,
    out: &mut Vec<LspSymbol>,
) {
    for symbol in children {
        let name = symbol.name;
        let qualified = parent
            .map(|parent| format!("{parent}.{name}"))
            .unwrap_or_else(|| name.clone());
        out.push(LspSymbol {
            uri: uri.clone(),
            name: name.clone(),
            kind: symbol.kind,
            range: symbol.range,
            selection_range: symbol.selection_range,
            container_name: parent.map(str::to_owned),
            detail: symbol.detail,
        });
        if let Some(children) = symbol.children {
            flatten_document_symbols(uri, children, Some(&qualified), out);
        }
    }
}

fn symbol_from_information(info: SymbolInformation) -> LspSymbol {
    LspSymbol {
        uri: info.location.uri,
        name: info.name,
        kind: info.kind,
        range: info.location.range,
        selection_range: info.location.range,
        container_name: info.container_name,
        detail: None,
    }
}

pub(crate) fn normalize_workspace_symbols(
    response: Option<WorkspaceSymbolResponse>,
) -> Vec<LspSymbol> {
    let mut symbols = Vec::new();
    match response {
        Some(WorkspaceSymbolResponse::Flat(info)) => {
            symbols.extend(info.into_iter().map(symbol_from_information));
        }
        Some(WorkspaceSymbolResponse::Nested(items)) => {
            for item in items {
                if let OneOf::Left(location) = item.location {
                    symbols.push(LspSymbol {
                        uri: location.uri,
                        name: item.name,
                        kind: item.kind,
                        range: location.range,
                        selection_range: location.range,
                        container_name: item.container_name,
                        detail: None,
                    });
                }
            }
        }
        None => {}
    }
    sort_symbols(&mut symbols);
    symbols
}

pub(crate) fn normalize_definition_response(
    response: Option<GotoDefinitionResponse>,
) -> Vec<Location> {
    let mut locations = match response {
        None => Vec::new(),
        Some(GotoDefinitionResponse::Scalar(location)) => vec![location],
        Some(GotoDefinitionResponse::Array(locations)) => locations,
        Some(GotoDefinitionResponse::Link(links)) => links
            .into_iter()
            .map(|link| Location {
                uri: link.target_uri,
                range: link.target_selection_range,
            })
            .collect(),
    };
    locations.sort_by(|left, right| {
        left.uri
            .as_str()
            .cmp(right.uri.as_str())
            .then_with(|| location_order(&left.range, &right.range))
    });
    locations
}

fn location_order(left: &Range, right: &Range) -> std::cmp::Ordering {
    (
        left.start.line,
        left.start.character,
        left.end.line,
        left.end.character,
    )
        .cmp(&(
            right.start.line,
            right.start.character,
            right.end.line,
            right.end.character,
        ))
}

fn sort_symbols(symbols: &mut [LspSymbol]) {
    symbols.sort_by(|left, right| {
        left.uri
            .as_str()
            .cmp(right.uri.as_str())
            .then_with(|| location_order(&left.range, &right.range))
            .then_with(|| left.name.cmp(&right.name))
            .then_with(|| left.container_name.cmp(&right.container_name))
    });
}

fn text_document_position(uri: &Uri, position: Position) -> TextDocumentPositionParams {
    TextDocumentPositionParams {
        text_document: TextDocumentIdentifier { uri: uri.clone() },
        position,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lsp_types::{
        DocumentSymbolParams, DocumentSymbolResponse, GotoDefinitionResponse, HoverContents,
        Location, OneOf, PartialResultParams, Position, Range, ServerCapabilities, SymbolKind,
        TextDocumentIdentifier, Uri, WorkDoneProgressParams, WorkspaceSymbol,
        WorkspaceSymbolResponse,
    };
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::str::FromStr;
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

    fn write_fixture(root: &Path) {
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(
            root.join("web/src/orders.ts"),
            include_str!("../../../../fixtures/lsp-provider/web/src/orders.ts"),
        )
        .unwrap();
        fs::write(
            root.join("web/src/shipping.ts"),
            include_str!("../../../../fixtures/lsp-provider/web/src/shipping.ts"),
        )
        .unwrap();
    }

    fn file_uri_for(root: &Path, relative: &str) -> Uri {
        let root = root.canonicalize().unwrap();
        let url = url::Url::from_file_path(root.join(relative)).unwrap();
        Uri::from_str(url.as_str()).unwrap()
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
    #[test]
    fn capabilities_reflect_boolean_and_object_server_shapes() {
        let capabilities: ServerCapabilities = serde_json::from_value(json!({
            "documentSymbolProvider": false,
            "workspaceSymbolProvider": {"workDoneProgress": true},
            "referencesProvider": true,
            "definitionProvider": {"workDoneProgress": true},
            "typeDefinitionProvider": false,
            "hoverProvider": {"workDoneProgress": true},
            "callHierarchyProvider": false
        }))
        .unwrap();
        let parsed = LspCapabilities::from_server(&capabilities);
        assert!(!parsed.document_symbols);
        assert!(parsed.workspace_symbols);
        assert!(parsed.references);
        assert!(parsed.definition);
        assert!(!parsed.type_definition);
        assert!(parsed.hover);
        assert!(!parsed.call_hierarchy);

        assert!(
            serde_json::from_value::<ServerCapabilities>(
                json!({"documentSymbolProvider": "not-a-capability"})
            )
            .is_err()
        );
    }

    #[test]
    fn normalizes_nested_flat_and_location_link_shapes() {
        let uri = Uri::from_str("file:///repo/web/src/App.tsx").unwrap();
        let nested: DocumentSymbolResponse = serde_json::from_value(json!([{
            "name": "Client",
            "kind": 5,
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 3, "character": 1}},
            "selectionRange": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 12}},
            "children": [{
                "name": "load",
                "kind": 6,
                "range": {"start": {"line": 1, "character": 2}, "end": {"line": 2, "character": 3}},
                "selectionRange": {"start": {"line": 1, "character": 2}, "end": {"line": 1, "character": 6}}
            }]
        }]))
        .unwrap();
        let symbols = normalize_document_symbols(&uri, Some(nested));
        assert_eq!(symbols.len(), 2);
        assert_eq!(symbols[0].name, "Client");
        assert_eq!(symbols[1].name, "load");
        assert_eq!(symbols[1].container_name.as_deref(), Some("Client"));

        let flat: DocumentSymbolResponse = serde_json::from_value(json!([{
            "name": "App",
            "kind": 12,
            "location": {
                "uri": "file:///repo/web/src/App.tsx",
                "range": {"start": {"line": 4, "character": 0}, "end": {"line": 6, "character": 1}}
            }
        }]))
        .unwrap();
        let symbols = normalize_document_symbols(&uri, Some(flat));
        assert_eq!(symbols[0].name, "App");
        assert_eq!(symbols[0].range.start.line, 4);

        let workspace = WorkspaceSymbolResponse::Nested(vec![
            WorkspaceSymbol {
                name: "App".into(),
                kind: SymbolKind::FUNCTION,
                tags: None,
                container_name: None,
                location: OneOf::Left(Location {
                    uri: uri.clone(),
                    range: Range::new(Position::new(4, 0), Position::new(4, 3)),
                }),
                data: None,
            },
            WorkspaceSymbol {
                name: "FileOnly".into(),
                kind: SymbolKind::FILE,
                tags: None,
                container_name: None,
                location: OneOf::Right(lsp_types::WorkspaceLocation { uri: uri.clone() }),
                data: None,
            },
        ]);
        let symbols = normalize_workspace_symbols(Some(workspace));
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].name, "App");

        let linked: GotoDefinitionResponse = serde_json::from_value(json!([{
            "originSelectionRange": {"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 4}},
            "targetUri": "file:///repo/web/src/App.tsx",
            "targetRange": {"start": {"line": 4, "character": 0}, "end": {"line": 6, "character": 1}},
            "targetSelectionRange": {"start": {"line": 4, "character": 9}, "end": {"line": 4, "character": 12}}
        }]))
        .unwrap();
        let locations = normalize_definition_response(Some(linked));
        assert_eq!(locations.len(), 1);
        assert_eq!(locations[0].uri.as_str(), uri.as_str());
        assert_eq!(locations[0].range.start.line, 4);
        assert_eq!(locations[0].range.start.character, 9);
    }

    #[test]
    fn typed_queries_read_the_fixture_and_send_only_read_only_methods() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        write_fixture(&root);
        let methods = unique_path(dir.path(), "methods.log");
        let mut client = start(
            &root,
            &["--mode", "full", "--log-methods", methods.to_str().unwrap()],
            LspTimeouts::default(),
        );
        let initialized = client.initialize().unwrap();
        assert!(initialized.capabilities.document_symbol_provider.is_some());
        let capabilities = client.capabilities().expect("client capabilities");
        assert!(
            capabilities.document_symbols
                && capabilities.workspace_symbols
                && capabilities.definition
                && capabilities.references
                && capabilities.type_definition
                && capabilities.hover
                && capabilities.call_hierarchy
        );
        let orders = file_uri_for(&root, "web/src/orders.ts");
        let shipping = file_uri_for(&root, "web/src/shipping.ts");

        let response = client.document_symbols(&orders).unwrap();
        let symbols = normalize_document_symbols(&orders, response);
        let names = symbols
            .iter()
            .map(|symbol| symbol.name.as_str())
            .collect::<Vec<_>>();
        assert!(names.contains(&"Order"), "{names:?}");
        assert!(names.contains(&"sendOrder"), "{names:?}");
        assert_eq!(
            symbols
                .iter()
                .find(|symbol| symbol.name == "sendOrder")
                .unwrap()
                .range
                .start
                .line,
            4
        );

        let response = client.workspace_symbols("send").unwrap();
        let symbols = normalize_workspace_symbols(response);
        assert!(symbols.iter().any(|symbol| symbol.name == "sendOrder"));

        let definition = client.definition(&shipping, Position::new(3, 9)).unwrap();
        let locations = normalize_definition_response(definition);
        assert_eq!(locations.len(), 1, "{locations:?}");
        assert_eq!(locations[0].uri.as_str(), orders.as_str());
        assert_eq!(locations[0].range.start.line, 4);

        let references = client
            .references(&orders, Position::new(4, 16))
            .unwrap()
            .expect("references response");
        assert!(
            references
                .iter()
                .any(|location| location.uri.as_str() == shipping.as_str()
                    && location.range.start.line == 3),
            "{references:?}"
        );
        assert!(
            !references
                .iter()
                .any(|location| location.uri.as_str() == orders.as_str()
                    && location.range.start.line == 4),
            "declaration should be excluded: {references:?}"
        );

        let type_definition = client
            .type_definition(&orders, Position::new(4, 16))
            .unwrap();
        let locations = normalize_definition_response(type_definition);
        assert_eq!(locations[0].uri.as_str(), orders.as_str());
        assert_eq!(locations[0].range.start.line, 0);

        let hover = client
            .hover(&orders, Position::new(4, 16))
            .unwrap()
            .expect("hover response");
        match hover.contents {
            HoverContents::Markup(markup) => {
                assert!(markup.value.contains("Hover for sendOrder"), "{markup:?}");
            }
            other => panic!("unexpected hover contents: {other:?}"),
        }

        let ship_items = client
            .prepare_call_hierarchy(&shipping, Position::new(2, 16))
            .unwrap()
            .expect("shipOrder hierarchy");
        let ship_order = ship_items
            .iter()
            .find(|item| item.name == "shipOrder")
            .cloned()
            .expect("shipOrder item");
        let outgoing = client
            .outgoing_calls(&ship_order)
            .unwrap()
            .expect("outgoing");
        assert!(outgoing.iter().any(|call| call.to.name == "sendOrder"));

        let send_items = client
            .prepare_call_hierarchy(&orders, Position::new(4, 16))
            .unwrap()
            .expect("sendOrder hierarchy");
        let send_order = send_items
            .iter()
            .find(|item| item.name == "sendOrder")
            .cloned()
            .expect("sendOrder item");
        let incoming = client
            .incoming_calls(&send_order)
            .unwrap()
            .expect("incoming");
        assert!(incoming.iter().any(|call| call.from.name == "shipOrder"));

        client.shutdown().unwrap();
        let logged = read_lines(&methods);
        for method in [
            "initialize",
            "initialized",
            "textDocument/documentSymbol",
            "workspace/symbol",
            "textDocument/definition",
            "textDocument/references",
            "textDocument/typeDefinition",
            "textDocument/hover",
            "textDocument/prepareCallHierarchy",
            "callHierarchy/outgoingCalls",
            "callHierarchy/incomingCalls",
            "shutdown",
            "exit",
        ] {
            assert!(
                logged.contains(&method.to_owned()),
                "{method} missing: {logged:?}"
            );
        }
        for forbidden in [
            "textDocument/rename",
            "textDocument/formatting",
            "workspace/executeCommand",
            "workspace/applyEdit",
        ] {
            assert!(
                !logged.contains(&forbidden.to_owned()),
                "unexpected method {forbidden}: {logged:?}"
            );
        }
    }

    #[test]
    fn no_references_capability_suppresses_the_request() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        write_fixture(&root);
        let methods = unique_path(dir.path(), "methods.log");
        let mut client = start(
            &root,
            &[
                "--mode",
                "no-references",
                "--log-methods",
                methods.to_str().unwrap(),
            ],
            LspTimeouts::default(),
        );
        client.initialize().unwrap();
        let capabilities = client.capabilities().unwrap();
        assert!(!capabilities.references);
        let orders = file_uri_for(&root, "web/src/orders.ts");
        let references = client.references(&orders, Position::new(4, 16)).unwrap();
        assert!(references.is_none());
        client.shutdown().unwrap();
        let logged = read_lines(&methods);
        assert!(
            !logged.contains(&"textDocument/references".to_owned()),
            "{logged:?}"
        );
    }
    #[test]
    fn stderr_capture_is_bounded_and_drains() {
        let data = vec![b'e'; MAX_STDERR_BYTES + 4096];
        let buffer = Arc::new(Mutex::new(Vec::new()));
        drain_stderr(std::io::Cursor::new(data), Arc::clone(&buffer));
        assert_eq!(buffer.lock().unwrap().len(), MAX_STDERR_BYTES);
    }

    #[test]
    fn overlong_header_line_fails_the_request_within_its_deadline() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        write_fixture(&root);
        let mut client = start(
            &root,
            &["--mode", "overlong-header"],
            LspTimeouts {
                request: Duration::from_millis(500),
                ..LspTimeouts::default()
            },
        );
        client.initialize().unwrap();
        let started = Instant::now();
        let error = client
            .request::<lsp_types::request::DocumentSymbolRequest>(document_symbol_params(&root))
            .unwrap_err();
        assert!(
            matches!(error, LspError::Protocol(_)),
            "unexpected error: {error:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "overlong header took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn idle_response_flood_does_not_block_or_corrupt_the_next_request() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        write_fixture(&root);
        let mut client = start(
            &root,
            &["--mode", "flood-idle"],
            LspTimeouts {
                request: Duration::from_secs(2),
                ..LspTimeouts::default()
            },
        );
        client.initialize().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let uri = file_uri_for(&root, "web/src/orders.ts");
        let response = client.document_symbols(&uri).unwrap();
        let symbols = normalize_document_symbols(&uri, response);
        assert!(
            symbols.iter().any(|symbol| symbol.name == "sendOrder"),
            "{symbols:?}"
        );
        client.shutdown().unwrap();
    }

    #[test]
    fn mismatched_response_flood_cannot_extend_the_request_deadline() {
        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        write_fixture(&root);
        let mut client = start(
            &root,
            &["--mode", "flood-request"],
            LspTimeouts {
                request: Duration::from_millis(200),
                ..LspTimeouts::default()
            },
        );
        client.initialize().unwrap();
        let started = Instant::now();
        let error = client
            .request::<lsp_types::request::DocumentSymbolRequest>(document_symbol_params(&root))
            .unwrap_err();
        assert!(
            matches!(&error, LspError::Timeout { method, .. } if method == "textDocument/documentSymbol"),
            "unexpected error: {error:?}"
        );
        assert!(
            started.elapsed() < Duration::from_millis(900),
            "request deadline was extended to {:?}",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn launcher_shebang_cannot_resolve_an_interpreter_from_the_project_path() {
        use std::os::unix::fs::PermissionsExt;

        fn executable(path: &Path, content: &str) {
            fs::write(path, content).unwrap();
            let mut permissions = fs::metadata(path).unwrap().permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(path, permissions).unwrap();
        }

        let dir = tempdir().unwrap();
        let root = dir.path().join("project");
        let project_bin = root.join("bin");
        let safe_bin = dir.path().join("safe-bin");
        fs::create_dir_all(&project_bin).unwrap();
        fs::create_dir_all(&safe_bin).unwrap();
        let safe_marker = dir.path().join("safe.marker");
        let unsafe_marker = dir.path().join("unsafe.marker");
        let safe_interpreter = safe_bin.join("engine-lsp-probe-interpreter");
        executable(
            &safe_interpreter,
            &format!(
                "#!/bin/sh\nprintf safe > '{}'\nexec '{}' --mode full\n",
                safe_marker.display(),
                test_server().display()
            ),
        );
        let project_interpreter = project_bin.join("engine-lsp-probe-interpreter");
        executable(
            &project_interpreter,
            &format!(
                "#!/bin/sh\nprintf unsafe > '{}'\nexit 1\n",
                unsafe_marker.display()
            ),
        );
        let launcher = dir.path().join("server-launcher");
        executable(&launcher, "#!/usr/bin/env engine-lsp-probe-interpreter\n");
        let raw_path =
            std::env::join_paths([project_bin.as_os_str(), safe_bin.as_os_str()]).unwrap();
        let command = [launcher.to_string_lossy().into_owned()];
        let mut client = LspClient::start_with_path(
            &command,
            &root,
            LspTimeouts::default(),
            LspLimits::default().max_message_bytes,
            Some(&raw_path),
        )
        .unwrap();
        client.initialize().unwrap();
        wait_for_file_content(&safe_marker, "safe");
        assert!(
            !unsafe_marker.exists(),
            "the project-supplied interpreter was executed through PATH"
        );
        client.shutdown().unwrap();
    }
}
