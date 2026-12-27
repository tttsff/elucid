use super::capabilities::{initialize_capabilities, validate_server_capabilities};
use super::documents::{DocumentRegistry, DocumentSyncOptions};
use super::limits::{EditorLimits, EditorTimeouts};
use super::sync::TextChange;
use crate::lsp::child_env::ChildEnvironment;
use crate::lsp::command::resolve_program;
use crate::lsp::ledger::ProcessOwnerLedger;
use crate::lsp::process::{ProcessLifetime, spawn_process};
use crate::lsp::protocol::{read_message, write_message};
use crate::lsp::rpc::{
    MessageClass, ServerRequestPolicy, classify_message, server_request_result_with_params,
};
use crate::lsp::stderr::{capture_stderr, error_detail};
use process_wrap::std::ChildWrapper;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Debug, Clone)]
pub struct EditorSessionStart {
    pub command: Vec<String>,
    pub root: PathBuf,
    pub limits: EditorLimits,
    pub timeouts: EditorTimeouts,
}

impl EditorSessionStart {
    pub fn new(command: Vec<String>, root: impl Into<PathBuf>) -> Self {
        Self {
            command,
            root: root.into(),
            limits: EditorLimits::default(),
            timeouts: EditorTimeouts::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditorSessionCommand {
    Initialize {
        params: Value,
    },
    Notify {
        method: String,
        params: Value,
    },
    Request {
        request_id: u64,
        method: String,
        params: Value,
    },
    Open {
        path: String,
        language_id: String,
        version: i64,
        text: String,
    },
    Change {
        path: String,
        version: i64,
        changes: Vec<TextChange>,
    },
    Close {
        path: String,
    },
    Save {
        path: String,
    },
    Cancel {
        request_id: u64,
    },
    Shutdown,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EditorSessionEvent {
    Ready {
        server_info: Value,
        capabilities: Value,
    },
    Response {
        request_id: u64,
        result: Option<Value>,
        error: Option<Value>,
    },
    Notification(Value),
    Error(String),
    Closed,
}

enum ReaderEvent {
    Message(Value),
    Protocol(String),
    Closed,
    NotificationSent,
}

struct Outgoing {
    message: Value,
    notification: bool,
}

struct Pending {
    request_id: u64,
    method: String,
    deadline: Instant,
}

pub struct EditorSession {
    child: Box<dyn ChildWrapper>,
    process_group: u32,
    command_tx: SyncSender<EditorSessionCommand>,
    actor_done: Receiver<()>,
    shutdown_timeout: Duration,
    terminated: bool,
    lifetime: ProcessLifetime,
    reader_thread: Option<JoinHandle<()>>,
    writer_thread: Option<JoinHandle<()>>,
    actor_thread: Option<JoinHandle<()>>,
}

impl EditorSession {
    pub fn start(
        start: EditorSessionStart,
    ) -> Result<(Self, Receiver<EditorSessionEvent>), String> {
        if start.command.is_empty() {
            return Err("editor session command must not be empty".to_owned());
        }
        if start.limits.command_queue == 0
            || start.limits.event_queue == 0
            || start.limits.io_queue == 0
            || start.limits.max_pending_requests == 0
        {
            return Err("editor session queue limits must be non-zero".to_owned());
        }
        let root = start.root.canonicalize().map_err(|error| {
            format!(
                "could not resolve editor root {}: {error}",
                start.root.display()
            )
        })?;
        let workspace_folders = workspace_folders(&root);
        let program = resolve_program(
            &start.command[0],
            Some(&root),
            std::env::var_os("PATH").as_deref(),
        )
        .map_err(|error| error.to_string())?;
        let environment = ChildEnvironment::build(&root, std::env::var_os("PATH").as_deref());
        let mut process = Command::new(&program);
        environment.apply(&mut process);
        process
            .args(&start.command[1..])
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let (mut child, process_group, lifetime) =
            spawn_process(process, &root, "editor", &start.command).map_err(|error| {
                format!(
                    "could not start editor language server {}: {error}",
                    program.display()
                )
            })?;
        let stdin = child.stdin().take().ok_or_else(|| {
            terminate_child(&mut *child, process_group);
            "editor language server stdin is unavailable".to_owned()
        })?;
        let stdout = child.stdout().take().ok_or_else(|| {
            terminate_child(&mut *child, process_group);
            "editor language server stdout is unavailable".to_owned()
        })?;
        let stderr_buffer = Arc::new(Mutex::new(Vec::new()));
        if let Some(stderr) = child.stderr().take() {
            let buffer = Arc::clone(&stderr_buffer);
            thread::spawn(move || capture_stderr(stderr, buffer));
        }

        let (command_tx, command_rx) = sync_channel(start.limits.command_queue);
        let (event_tx, event_rx) = sync_channel(start.limits.event_queue);
        let (outgoing_tx, outgoing_rx) = sync_channel(start.limits.io_queue);
        let (reader_tx, reader_rx) = sync_channel(start.limits.io_queue);
        let (actor_done_tx, actor_done_rx) = sync_channel(1);
        let reader_thread = spawn_reader(stdout, reader_tx.clone(), start.limits.max_message_bytes);
        let writer_thread = spawn_writer(stdin, outgoing_rx, reader_tx.clone());
        let actor_thread = spawn_actor(
            command_rx,
            reader_rx,
            outgoing_tx,
            event_tx,
            actor_done_tx,
            ActorConfig {
                workspace_folders,
                root: root.clone(),
                stderr: Arc::clone(&stderr_buffer),
                limits: start.limits,
                timeouts: start.timeouts,
            },
        );
        Ok((
            Self {
                child,
                process_group,
                command_tx,
                actor_done: actor_done_rx,
                shutdown_timeout: start.timeouts.shutdown,
                terminated: false,
                lifetime,
                reader_thread: Some(reader_thread),
                writer_thread: Some(writer_thread),
                actor_thread: Some(actor_thread),
            },
            event_rx,
        ))
    }

    pub fn send(&self, command: EditorSessionCommand) -> Result<(), String> {
        self.command_tx
            .try_send(command)
            .map_err(|error| match error {
                TrySendError::Full(_) => "editor session command queue is full".to_owned(),
                TrySendError::Disconnected(_) => "editor session is closed".to_owned(),
            })
    }

    pub fn shutdown(mut self) {
        let _ = self.send(EditorSessionCommand::Shutdown);
        let _ = self
            .actor_done
            .recv_timeout(self.shutdown_timeout + Duration::from_millis(250));
        // The actor closes as soon as it queues `exit`. Give the writer and
        // the server a chance to deliver it and exit before we reap/kill the
        // process; otherwise a normal LSP shutdown can become a SIGKILL.
        self.wait_for_child_exit(self.shutdown_timeout);
        self.terminate();
    }

    fn wait_for_child_exit(&mut self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => return,
                Ok(None) => {}
            }
            if Instant::now() >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn terminate(&mut self) {
        if self.terminated {
            return;
        }
        self.terminated = true;
        self.lifetime.stop();
        terminate_child(&mut *self.child, self.process_group);
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.writer_thread.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.actor_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for EditorSession {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn workspace_folders(root: &PathBuf) -> Value {
    let Ok(uri) = Url::from_directory_path(root) else {
        return json!([]);
    };
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("workspace");
    json!([{"uri":uri.as_str(),"name":name}])
}

fn spawn_reader(
    stdout: ChildStdout,
    sender: SyncSender<ReaderEvent>,
    max_message_bytes: usize,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = std::io::BufReader::new(stdout);
        loop {
            match read_message(&mut reader, max_message_bytes) {
                Ok(Some(message)) => {
                    if sender.send(ReaderEvent::Message(message)).is_err() {
                        return;
                    }
                }
                Ok(None) => {
                    let _ = sender.send(ReaderEvent::Closed);
                    return;
                }
                Err(error) => {
                    let _ = sender.send(ReaderEvent::Protocol(error.to_string()));
                    return;
                }
            }
        }
    })
}

fn spawn_writer(
    stdin: ChildStdin,
    receiver: Receiver<Outgoing>,
    events: SyncSender<ReaderEvent>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut writer = stdin;
        while let Ok(outgoing) = receiver.recv() {
            if let Err(error) = write_message(&mut writer, &outgoing.message) {
                let _ = events.send(ReaderEvent::Protocol(error.to_string()));
                return;
            }
            if outgoing.notification && events.send(ReaderEvent::NotificationSent).is_err() {
                return;
            }
        }
    })
}

struct ActorConfig {
    workspace_folders: Value,
    root: PathBuf,
    stderr: Arc<Mutex<Vec<u8>>>,
    limits: EditorLimits,
    timeouts: EditorTimeouts,
}

fn spawn_actor(
    commands: Receiver<EditorSessionCommand>,
    reader: Receiver<ReaderEvent>,
    outgoing: SyncSender<Outgoing>,
    events: SyncSender<EditorSessionEvent>,
    done: SyncSender<()>,
    config: ActorConfig,
) -> JoinHandle<()> {
    let ActorConfig {
        workspace_folders,
        root,
        stderr,
        limits,
        timeouts,
    } = config;
    let start_root = root.clone();
    thread::spawn(move || {
        let mut actor = Actor {
            commands,
            reader,
            outgoing,
            events,
            workspace_folders,
            root: start_root.clone(),
            stderr,
            documents: DocumentRegistry::default(),
            sync_options: DocumentSyncOptions::from_capabilities(&json!({"textDocumentSync": 1}))
                .expect("default sync"),
            ready: false,
            initialized: false,
            idle_deadline: None,
            shutdown_started: false,
            limits,
            timeouts,
            next_id: 1_i64,
            pending: BTreeMap::new(),
            notifications: 0,
            closed: false,
        };
        actor.run();
        let _ = done.send(());
    })
}

struct Actor {
    commands: Receiver<EditorSessionCommand>,
    reader: Receiver<ReaderEvent>,
    outgoing: SyncSender<Outgoing>,
    events: SyncSender<EditorSessionEvent>,
    workspace_folders: Value,
    root: PathBuf,
    stderr: Arc<Mutex<Vec<u8>>>,
    documents: DocumentRegistry,
    sync_options: DocumentSyncOptions,
    ready: bool,
    initialized: bool,
    idle_deadline: Option<Instant>,
    shutdown_started: bool,
    limits: EditorLimits,
    timeouts: EditorTimeouts,
    next_id: i64,
    pending: BTreeMap<String, Pending>,
    notifications: usize,
    closed: bool,
}

impl Actor {
    fn run(&mut self) {
        while !self.closed {
            while let Ok(event) = self.reader.try_recv() {
                self.handle_reader(event);
                if self.closed {
                    return;
                }
            }
            self.expire_requests();
            match self.commands.recv_timeout(Duration::from_millis(20)) {
                Ok(command) => self.handle_command(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle_command(&mut self, command: EditorSessionCommand) {
        if !matches!(command, EditorSessionCommand::Shutdown) {
            self.idle_deadline = None;
        }
        match command {
            EditorSessionCommand::Initialize { params } => {
                self.send_request(0, "initialize", params, self.timeouts.initialize);
            }
            EditorSessionCommand::Notify { method, params } => {
                let initialized = method == "initialized";
                self.send_outgoing(
                    json!({"jsonrpc":"2.0","method":method,"params":params}),
                    true,
                );
                if initialized && !self.closed {
                    self.initialized = true;
                    self.flush_documents();
                }
            }
            EditorSessionCommand::Open {
                path,
                language_id,
                version,
                text,
            } => {
                let uri = self.document_uri(&path);
                match uri.and_then(|uri| {
                    self.documents.open(
                        uri,
                        language_id,
                        version,
                        text,
                        self.ready && self.initialized,
                        self.sync_options,
                    )
                }) {
                    Ok(Some(message)) => {
                        self.send_outgoing(message, true);
                    }
                    Ok(None) => {}
                    Err(error) => self.error(format!("document open rejected: {error}")),
                }
            }
            EditorSessionCommand::Change {
                path,
                version,
                changes,
            } => {
                let result = self.document_uri(&path).and_then(|uri| {
                    self.documents.change(
                        &uri,
                        version,
                        &changes,
                        self.ready && self.initialized,
                        self.sync_options,
                    )
                });
                match result {
                    Ok(Some(message)) => {
                        self.send_outgoing(message, true);
                    }
                    Ok(None) => {}
                    Err(error) => self.error(format!("document change rejected: {error}")),
                }
            }
            EditorSessionCommand::Close { path } => match self.document_uri(&path) {
                Ok(uri) => {
                    if let Some(message) = self.documents.close(&uri) {
                        self.send_outgoing(message, true);
                    }
                    self.update_idle_deadline();
                }
                Err(error) => self.error(format!("document close rejected: {error}")),
            },
            EditorSessionCommand::Save { path } => match self.document_uri(&path) {
                Ok(uri) => {
                    if let Some(message) = self.documents.save(&uri, self.sync_options) {
                        self.send_outgoing(message, true);
                    }
                }
                Err(error) => self.error(format!("document save rejected: {error}")),
            },
            EditorSessionCommand::Request {
                request_id,
                method,
                params,
            } => {
                if self
                    .pending
                    .values()
                    .any(|pending| pending.request_id == request_id)
                {
                    self.error(format!("editor request id {request_id} is already pending"));
                    return;
                }
                self.send_request(request_id, &method, params, self.timeouts.request);
            }
            EditorSessionCommand::Cancel { request_id } => {
                let Some(key) = self
                    .pending
                    .iter()
                    .find(|(_, pending)| pending.request_id == request_id)
                    .map(|(key, _)| key.clone())
                else {
                    return;
                };
                let Some(id) = serde_json::from_str::<Value>(&key).ok() else {
                    return;
                };
                self.pending.remove(&key);
                self.send_outgoing(
                    json!({"jsonrpc":"2.0","method":"$/cancelRequest","params":{"id":id}}),
                    true,
                );
                self.send_event(EditorSessionEvent::Response {
                    request_id,
                    result: None,
                    error: Some(json!({"code":-32800,"message":"cancelled"})),
                });
            }
            EditorSessionCommand::Shutdown => self.begin_shutdown(),
        }
    }

    fn send_request(&mut self, request_id: u64, method: &str, params: Value, timeout: Duration) {
        if self.pending.len() >= self.limits.max_pending_requests {
            self.error("editor session pending request limit reached");
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        let key = id_key(&json!(id));
        self.pending.insert(
            key.clone(),
            Pending {
                request_id,
                method: method.to_owned(),
                deadline: Instant::now() + timeout,
            },
        );
        if !self.send_outgoing(
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
            false,
        ) {
            self.pending.remove(&key);
        }
    }

    fn send_outgoing(&mut self, message: Value, notification: bool) -> bool {
        if notification && self.notifications >= self.limits.max_queued_notifications {
            self.error("editor session notification queue is full");
            // A dropped notification can leave the protocol in a different
            // state from the editor (notably `initialized`/`didOpen`). Fail
            // the session instead of continuing with a partial mirror.
            self.closed = true;
            return false;
        }
        match self.outgoing.try_send(Outgoing {
            message,
            notification,
        }) {
            Ok(()) => {
                if notification {
                    self.notifications += 1;
                }
                true
            }
            Err(TrySendError::Full(_)) => {
                self.error("editor session I/O queue is full");
                self.closed = true;
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.error("editor session I/O is closed");
                self.closed = true;
                false
            }
        }
    }

    fn handle_reader(&mut self, event: ReaderEvent) {
        match event {
            ReaderEvent::Protocol(error) => {
                self.error(error);
                self.closed = true;
            }
            ReaderEvent::Closed => {
                self.send_event(EditorSessionEvent::Closed);
                self.closed = true;
            }
            ReaderEvent::NotificationSent => {
                self.notifications = self.notifications.saturating_sub(1);
            }
            ReaderEvent::Message(message) => self.handle_message(message),
        }
    }

    fn handle_message(&mut self, message: Value) {
        match classify_message(&message) {
            Ok(MessageClass::Request) => {
                let method = message["method"].as_str().unwrap_or_default();
                let id = message["id"].clone();
                let response = match server_request_result_with_params(
                    method,
                    message.get("params").unwrap_or(&Value::Null),
                    &self.workspace_folders,
                    ServerRequestPolicy::Editor,
                ) {
                    Ok(result) => json!({"jsonrpc":"2.0","id":id,"result":result}),
                    Err((code, error)) => json!({
                        "jsonrpc":"2.0", "id":id,
                        "error":{"code":code,"message":error}
                    }),
                };
                self.send_outgoing(response, false);
            }
            Ok(MessageClass::Notification) => {
                self.send_event(EditorSessionEvent::Notification(message));
            }
            Ok(MessageClass::Response) => {
                let key = id_key(&message["id"]);
                let Some(pending) = self.pending.remove(&key) else {
                    return;
                };
                let result = message.get("result").cloned();
                let error = message.get("error").cloned();
                match pending.method.as_str() {
                    "initialize" => {
                        if let Some(error) = error {
                            self.error(format!("editor initialize failed: {error}"));
                            self.closed = true;
                            return;
                        }
                        let result = result.as_ref().unwrap_or(&Value::Null);
                        let advertised = result
                            .get("capabilities")
                            .cloned()
                            .unwrap_or_else(|| Value::Object(Default::default()));
                        if let Err(error) = validate_server_capabilities(&advertised) {
                            self.error(format!("editor initialize failed: {error}"));
                            self.closed = true;
                            return;
                        }
                        let (server_info, capabilities) = initialize_capabilities(result);
                        match DocumentSyncOptions::from_capabilities(&capabilities) {
                            Ok(options) => self.sync_options = options,
                            Err(error) => {
                                self.error(format!("editor initialize failed: {error}"));
                                self.closed = true;
                                return;
                            }
                        }
                        self.ready = true;
                        self.update_idle_deadline();
                        self.send_event(EditorSessionEvent::Ready {
                            server_info,
                            capabilities,
                        });
                    }
                    "shutdown" => {
                        self.send_outgoing(
                            json!({"jsonrpc":"2.0","method":"exit","params":Value::Null}),
                            true,
                        );
                        self.closed = true;
                    }
                    _ => {
                        self.send_event(EditorSessionEvent::Response {
                            request_id: pending.request_id,
                            result,
                            error,
                        });
                        self.update_idle_deadline();
                    }
                }
            }
            Ok(MessageClass::Batch(items)) => {
                for item in items {
                    self.handle_message(item);
                }
            }
            Err(error) => {
                self.error(error);
                self.closed = true;
            }
        }
    }

    fn expire_requests(&mut self) {
        let now = Instant::now();
        if self.idle_deadline.is_some_and(|deadline| deadline <= now)
            && self.pending.is_empty()
            && self.documents.is_empty()
        {
            self.idle_deadline = None;
            self.begin_shutdown();
        }
        let expired = self
            .pending
            .iter()
            .filter(|(_, pending)| pending.deadline <= now)
            .map(|(key, pending)| (key.clone(), pending.request_id, pending.method.clone()))
            .collect::<Vec<_>>();
        for (key, request_id, method) in expired {
            self.pending.remove(&key);
            match method.as_str() {
                "initialize" => {
                    self.error("editor initialize timed out");
                    self.closed = true;
                }
                "shutdown" => {
                    self.send_outgoing(
                        json!({"jsonrpc":"2.0","method":"exit","params":Value::Null}),
                        true,
                    );
                    self.closed = true;
                }
                _ => {
                    self.send_event(EditorSessionEvent::Response {
                        request_id,
                        result: None,
                        error: Some(json!({"code":-32801,"message":"request timed out"})),
                    });
                }
            }
        }
    }

    fn begin_shutdown(&mut self) {
        if self.shutdown_started || self.closed {
            return;
        }
        self.shutdown_started = true;
        self.idle_deadline = None;
        self.send_request(u64::MAX, "shutdown", Value::Null, self.timeouts.shutdown);
    }

    fn update_idle_deadline(&mut self) {
        if self.closed
            || self.shutdown_started
            || !self.pending.is_empty()
            || !self.documents.is_empty()
        {
            self.idle_deadline = None;
            return;
        }
        self.idle_deadline = Some(Instant::now() + self.timeouts.idle);
    }

    fn document_uri(&self, path: &str) -> Result<String, String> {
        if path.starts_with("file:") {
            let url = Url::parse(path).map_err(|error| format!("invalid document URI: {error}"))?;
            let document_path = url
                .to_file_path()
                .map_err(|_| "document URI is not a local file".to_owned())?;
            if !document_path.starts_with(&self.root) {
                return Err("document is outside the project root".to_owned());
            }
            return Ok(url.to_string());
        }
        let candidate = Path::new(path);
        let candidate = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            self.root.join(candidate)
        };
        let candidate = candidate.canonicalize().unwrap_or(candidate);
        if !candidate.starts_with(&self.root) {
            return Err("document is outside the project root".to_owned());
        }
        Url::from_file_path(&candidate)
            .map(|url| url.to_string())
            .map_err(|_| "could not build document URI".to_owned())
    }

    fn flush_documents(&mut self) {
        if !self.ready || !self.initialized {
            return;
        }
        for message in self.documents.flush_open(self.sync_options) {
            self.send_outgoing(message, true);
            if self.closed {
                break;
            }
        }
    }

    fn send_event(&mut self, event: EditorSessionEvent) -> bool {
        // Never wait for a webview consumer here: a stopped consumer must not
        // prevent shutdown from joining this actor. Overflow is a terminal
        // session failure, while already queued events remain deliverable.
        match self.events.try_send(event) {
            Ok(()) => true,
            Err(TrySendError::Full(event)) => {
                self.closed = true;
                if !matches!(
                    event,
                    EditorSessionEvent::Error(_) | EditorSessionEvent::Closed
                ) {
                    let _ = self.events.try_send(EditorSessionEvent::Error(
                        "editor session event queue is full; session closed".to_owned(),
                    ));
                }
                false
            }
            Err(TrySendError::Disconnected(_)) => {
                self.closed = true;
                false
            }
        }
    }

    fn error(&mut self, message: impl Into<String>) {
        let reason = message.into();
        let buffer = self.stderr.lock().unwrap_or_else(|p| p.into_inner());
        let detail = error_detail(&buffer, &reason);
        drop(buffer);
        self.send_event(EditorSessionEvent::Error(detail));
    }
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

fn terminate_child(child: &mut dyn ChildWrapper, process_group: u32) {
    let pid = child.id();
    #[cfg(unix)]
    {
        use nix::sys::signal::{Signal, killpg};
        use nix::unistd::Pid;
        let _ = killpg(Pid::from_raw(process_group as i32), Signal::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = ProcessOwnerLedger::from_env().remove(pid, process_group);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_keys_preserve_json_id_type() {
        assert_eq!(id_key(&json!(1)), "1");
        assert_eq!(id_key(&json!("1")), "\"1\"");
        assert_ne!(id_key(&json!(1)), id_key(&json!("1")));
    }

    #[test]
    fn session_start_validates_empty_commands_and_queues() {
        let error = EditorSession::start(EditorSessionStart::new(Vec::new(), std::env::temp_dir()))
            .err()
            .unwrap();
        assert!(error.contains("must not be empty"));
    }

    #[test]
    fn notification_limit_fails_the_session() {
        let (_command_tx, command_rx) = sync_channel(1);
        let (_reader_tx, reader_rx) = sync_channel(1);
        let (outgoing_tx, _outgoing_rx) = sync_channel(1);
        let (event_tx, _event_rx) = sync_channel(1);
        let limits = EditorLimits {
            max_queued_notifications: 1,
            ..EditorLimits::default()
        };
        let mut actor = Actor {
            commands: command_rx,
            reader: reader_rx,
            outgoing: outgoing_tx,
            events: event_tx,
            workspace_folders: json!([]),
            root: std::env::temp_dir(),
            stderr: Arc::new(Mutex::new(Vec::new())),
            documents: DocumentRegistry::default(),
            sync_options: DocumentSyncOptions::from_capabilities(&json!({"textDocumentSync": 1}))
                .expect("default sync"),
            ready: false,
            initialized: false,
            idle_deadline: None,
            shutdown_started: false,
            limits,
            timeouts: EditorTimeouts::default(),
            next_id: 1,
            pending: BTreeMap::new(),
            notifications: 1,
            closed: false,
        };

        assert!(!actor.send_outgoing(
            json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
            true,
        ));
        assert!(actor.closed);
    }
}
