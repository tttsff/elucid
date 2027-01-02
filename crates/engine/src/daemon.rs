//! Local single-instance session daemon and authenticated Unix-socket IPC.

use crate::error::EngineError;
use crate::pty::{
    TerminalEvent, TerminalEventEnvelope, TerminalInfo, TerminalManager, TerminalOpenRequest,
};
use engine_domain::SessionId;
use engine_elucid::computer_use::{
    ElucidComputerRuntime, ElucidOperation, ElucidOperationRequest, ElucidRuntime,
};
use engine_elucid::{ElucidControlPlane, ElucidMcpServer, ElucidTargetProvider};
use engine_launch::{NodeSnapshot, RunPlan, SupervisedSession};
use engine_plugin::{
    PluginCapability, PluginManifest, PluginRegistration, PluginRegistry, PluginState,
};
use engine_remote::{HostKeyPin, RemotePairing, RemotePairingSnapshot, SshClientTransport};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

const MAX_REQUEST_BYTES: usize = 16 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
/// Longest terminal output line forwarded in one event.
const MAX_EVENT_BYTES: usize = 16 * 1024 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BUFFERED_EVENTS: usize = 512;
const MAX_BUFFERED_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonRequest {
    pub token: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct TerminalOpenPayload {
    root: PathBuf,
    request: TerminalOpenRequest,
}

#[derive(Debug, Deserialize)]
struct TerminalDataPayload {
    #[serde(rename = "terminalId")]
    terminal_id: String,
    data: String,
}

#[derive(Debug, Deserialize)]
struct TerminalResizePayload {
    #[serde(rename = "terminalId")]
    terminal_id: String,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Deserialize)]
struct TerminalIdPayload {
    #[serde(rename = "terminalId")]
    terminal_id: String,
}

#[derive(Debug, Deserialize)]
struct PluginRegisterPayload {
    manifest: PluginManifest,
    #[serde(default)]
    root: PathBuf,
}

#[derive(Debug, Deserialize)]
struct PluginIdPayload {
    id: String,
}

#[derive(Debug, Deserialize)]
struct PluginTrustPayload {
    id: String,
    #[serde(default)]
    capabilities: BTreeSet<PluginCapability>,
}

#[derive(Debug, Deserialize)]
struct PluginCanPayload {
    id: String,
    capability: PluginCapability,
}

#[derive(Debug, Deserialize)]
struct PluginCommandExecutionPayload {
    id: String,
    command: String,
}

#[derive(Debug, Deserialize)]
struct RunSessionStartPayload {
    plan: RunPlan,
    root: PathBuf,
    #[serde(rename = "sessionId")]
    session_id: SessionId,
    #[serde(rename = "extraEnv", alias = "extra_env", default)]
    extra_env: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct RunSessionIdPayload {
    #[serde(rename = "sessionId")]
    session_id: SessionId,
}

#[derive(Debug, Deserialize)]
struct RunNodePayload {
    #[serde(rename = "sessionId")]
    session_id: SessionId,
    #[serde(rename = "nodeId")]
    node_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl DaemonResponse {
    fn success(result: serde_json::Value) -> Self {
        Self {
            ok: true,
            result,
            error: None,
        }
    }

    fn failure(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            result: serde_json::Value::Null,
            error: Some(error.into()),
        }
    }
}

pub struct DaemonSubscription {
    pub buffered: Vec<TerminalEventEnvelope>,
    pub receiver: mpsc::Receiver<TerminalEventEnvelope>,
}

#[derive(Default)]
struct EventBuffer {
    events: VecDeque<TerminalEventEnvelope>,
    bytes: usize,
}

#[derive(Default)]
struct EventHub {
    buffers: Mutex<HashMap<String, EventBuffer>>,
    subscribers: Mutex<HashMap<String, Vec<mpsc::Sender<TerminalEventEnvelope>>>>,
}

impl EventHub {
    fn publish(&self, envelope: TerminalEventEnvelope) {
        let event_bytes = match &envelope.event {
            TerminalEvent::Output { data } => data.len(),
            TerminalEvent::Exit { .. } => 0,
        };
        // Both locks stay held until subscribers are served, so a subscriber
        // that arrives meanwhile sees the event either buffered or live, never both.
        let buffers = self.buffers.lock();
        let subscribers = self.subscribers.lock();
        if let (Ok(mut buffers), Ok(mut subscribers)) = (buffers, subscribers) {
            let buffer = buffers.entry(envelope.terminal_id.clone()).or_default();
            while !buffer.events.is_empty()
                && (buffer.events.len() >= MAX_BUFFERED_EVENTS
                    || buffer.bytes + event_bytes > MAX_BUFFERED_BYTES)
            {
                if let Some(removed) = buffer.events.pop_front() {
                    buffer.bytes = buffer.bytes.saturating_sub(match &removed.event {
                        TerminalEvent::Output { data } => data.len(),
                        TerminalEvent::Exit { .. } => 0,
                    });
                }
            }
            buffer.bytes += event_bytes;
            buffer.events.push_back(envelope.clone());
            if let Some(senders) = subscribers.get_mut(&envelope.terminal_id) {
                senders.retain(|sender| sender.send(envelope.clone()).is_ok());
            }
        }
    }

    fn forget(&self, terminal_id: &str) {
        if let Ok(mut buffers) = self.buffers.lock() {
            buffers.remove(terminal_id);
        }
        if let Ok(mut subscribers) = self.subscribers.lock() {
            subscribers.remove(terminal_id);
        }
    }

    fn subscribe(
        &self,
        terminal_id: &str,
    ) -> (
        Vec<TerminalEventEnvelope>,
        mpsc::Receiver<TerminalEventEnvelope>,
    ) {
        let (sender, receiver) = mpsc::channel();
        let buffers = self
            .buffers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut subscribers = self
            .subscribers
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let buffered = buffers
            .get(terminal_id)
            .map(|buffer| buffer.events.iter().cloned().collect())
            .unwrap_or_default();
        subscribers
            .entry(terminal_id.to_owned())
            .or_default()
            .push(sender);
        (buffered, receiver)
    }
}

#[derive(Clone)]
pub struct DaemonClient {
    socket_path: PathBuf,
    token: String,
}

impl DaemonClient {
    pub fn connect(data_dir: &Path) -> Result<Self, EngineError> {
        let socket_path = data_dir.join("session-daemon.sock");
        if !socket_path.exists() {
            return Err(EngineError::Daemon("session daemon is not running".into()));
        }
        let token = fs::read_to_string(data_dir.join("session-daemon.token"))?
            .trim()
            .to_owned();
        if token.is_empty() {
            return Err(EngineError::Daemon("session daemon token is empty".into()));
        }
        Ok(Self { socket_path, token })
    }

    pub fn request(
        &self,
        command: &str,
        payload: Option<serde_json::Value>,
    ) -> Result<DaemonResponse, EngineError> {
        request_on_socket(&self.socket_path, &self.token, command, payload)
    }

    pub fn subscribe_terminal(&self, terminal_id: &str) -> Result<DaemonSubscription, EngineError> {
        subscribe_terminal_on_socket(&self.socket_path, &self.token, terminal_id)
    }
}

#[derive(Debug, Deserialize)]
struct ElucidTargetPayload {
    id: String,
    provider: ElucidTargetProvider,
    isolated: bool,
}

#[derive(Debug, Deserialize)]
struct ElucidTaskPayload {
    #[serde(rename = "targetId")]
    target_id: String,
    prompt: String,
}

#[derive(Debug, Deserialize)]
struct ElucidTaskIdPayload {
    #[serde(rename = "taskId")]
    task_id: String,
}

#[derive(Debug, Deserialize)]
struct ElucidApprovalRequestPayload {
    #[serde(rename = "taskId")]
    task_id: String,
    action: String,
}

#[derive(Debug, Deserialize)]
struct ElucidApprovalDecisionPayload {
    #[serde(rename = "taskId")]
    task_id: String,
    action: String,
    approved: bool,
}

#[derive(Debug, Deserialize)]
struct RemotePinPayload {
    host: String,
    algorithm: String,
    key: String,
}

#[derive(Debug, Deserialize)]
struct RemoteHostPayload {
    host: String,
}

#[derive(Debug, Deserialize)]
struct ElucidOperationPayload {
    #[serde(rename = "taskId")]
    task_id: String,
    payload: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct ElucidMcpPayload {
    request: serde_json::Value,
}

#[derive(Clone)]
struct DaemonContext {
    terminals: Arc<TerminalManager>,
    events: Arc<EventHub>,
    sessions: Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    starting: Arc<Mutex<HashSet<SessionId>>>,
    plugins: Arc<Mutex<PluginRegistry>>,
    elucid: Arc<Mutex<ElucidControlPlane>>,
    elucid_runtime: Arc<dyn ElucidRuntime>,
    remote: Arc<Mutex<RemotePairing>>,
    shutdown: Arc<AtomicBool>,
    data_dir: PathBuf,
}

/// A running local daemon. The lock file keeps one daemon per data directory;
/// the socket and token files are owner-only.
pub struct SessionDaemon {
    socket_path: PathBuf,
    token_path: PathBuf,
    token: String,
    data_dir: PathBuf,
    terminals: Arc<TerminalManager>,
    events: Arc<EventHub>,
    sessions: Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    starting: Arc<Mutex<HashSet<SessionId>>>,
    _lock_file: File,
    shutdown: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl SessionDaemon {
    pub fn start(data_dir: &Path) -> Result<Self, EngineError> {
        fs::create_dir_all(data_dir)?;
        let lock_path = data_dir.join("session-daemon.lock");
        let lock_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock_file.set_permissions(fs::Permissions::from_mode(0o600))?;
        // A child process forked by another thread briefly shares open file descriptions
        // until exec closes its (close-on-exec) descriptors, so retry the lock for up to
        // one second before reporting that another daemon is running.
        let mut lock_attempts = 0;
        loop {
            match rustix::fs::flock(
                &lock_file,
                rustix::fs::FlockOperation::NonBlockingLockExclusive,
            ) {
                Ok(()) => break,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    lock_attempts += 1;
                    if lock_attempts >= 100 {
                        return Err(EngineError::AlreadyRunning);
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(EngineError::Io(error.into())),
            }
        }

        let token = Uuid::new_v4().simple().to_string();
        let token_path = data_dir.join("session-daemon.token");
        write_private_file(&token_path, token.as_bytes())?;

        // Publish the token before the socket becomes visible to connecting clients.
        let socket_path = data_dir.join("session-daemon.sock");
        if socket_path.exists() {
            fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
        // Blocking accept: shutdown() connects once to wake it.

        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_token = token.clone();
        let terminals = Arc::new(TerminalManager::default());
        let events = Arc::new(EventHub::default());
        let sessions = Arc::new(Mutex::new(HashMap::new()));
        let starting = Arc::new(Mutex::new(HashSet::new()));
        let plugins = Arc::new(Mutex::new(load_plugins(&data_dir.join("plugins.json"))));
        let elucid = Arc::new(Mutex::new(ElucidControlPlane::new()));
        let elucid_runtime: Arc<dyn ElucidRuntime> = Arc::new(ElucidComputerRuntime::from_env());
        let remote = Arc::new(Mutex::new(load_remote_pairing(
            &data_dir.join("remote-hosts.json"),
        )));
        let context = DaemonContext {
            terminals: Arc::clone(&terminals),
            events: Arc::clone(&events),
            sessions: Arc::clone(&sessions),
            starting: Arc::clone(&starting),
            plugins: Arc::clone(&plugins),
            elucid: Arc::clone(&elucid),
            elucid_runtime: Arc::clone(&elucid_runtime),
            remote: Arc::clone(&remote),
            shutdown: Arc::clone(&shutdown),
            data_dir: data_dir.to_path_buf(),
        };
        let thread = thread::Builder::new()
            .name("elucid-session-daemon".into())
            .spawn(move || {
                while !context.shutdown.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            if context.shutdown.load(Ordering::SeqCst) {
                                break;
                            }
                            dispatch(stream, &thread_token, &context);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(_) => break,
                    }
                }
            })
            .map_err(|error| EngineError::Daemon(error.to_string()))?;

        Ok(Self {
            socket_path,
            token_path,
            token,
            data_dir: data_dir.to_path_buf(),
            terminals,
            events,
            sessions,
            starting,
            _lock_file: lock_file,
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Whether a client asked the daemon to stop (the process main loop exits).
    pub fn shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::SeqCst)
    }

    pub fn token_path(&self) -> &Path {
        &self.token_path
    }

    pub fn request(&self, command: &str) -> Result<DaemonResponse, EngineError> {
        self.request_with_token(&self.token, command)
    }

    pub fn request_with_token(
        &self,
        token: &str,
        command: &str,
    ) -> Result<DaemonResponse, EngineError> {
        request_on_socket(&self.socket_path, token, command, None)
    }

    pub fn request_payload(
        &self,
        command: &str,
        payload: serde_json::Value,
    ) -> Result<DaemonResponse, EngineError> {
        request_on_socket(&self.socket_path, &self.token, command, Some(payload))
    }

    pub fn subscribe_terminal(&self, terminal_id: &str) -> Result<DaemonSubscription, EngineError> {
        subscribe_terminal_on_socket(&self.socket_path, &self.token, terminal_id)
    }

    pub fn open_terminal<F>(
        &self,
        root: &Path,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEvent) + Send + 'static,
    {
        let events = Arc::clone(&self.events);
        self.terminals
            .open_with_events(root, &self.data_dir, request, move |envelope| {
                events.publish(envelope.clone());
                on_event(envelope.event);
            })
    }

    pub fn write_terminal(&self, terminal_id: &str, data: &str) -> Result<(), EngineError> {
        self.terminals.write(terminal_id, data)
    }

    pub fn resize_terminal(
        &self,
        terminal_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), EngineError> {
        self.terminals.resize(terminal_id, cols, rows)
    }

    pub fn close_terminal(&self, terminal_id: &str) -> Result<(), EngineError> {
        self.terminals.close(terminal_id)
    }

    pub fn start_run_session(
        &self,
        plan: &RunPlan,
        root: &Path,
        session_id: &SessionId,
        extra_env: BTreeMap<String, String>,
    ) -> Result<(), EngineError> {
        start_run_session(
            &self.sessions,
            &self.starting,
            &self.data_dir,
            plan,
            root,
            session_id,
            extra_env,
        )
        .map(|_| ())
    }

    pub fn run_session_snapshots(
        &self,
        session_id: &SessionId,
    ) -> Result<Vec<NodeSnapshot>, EngineError> {
        run_session_snapshots(&self.sessions, session_id)
    }

    pub fn stop_run_session(&self, session_id: &SessionId) -> Result<(), EngineError> {
        stop_run_session(&self.sessions, &self.starting, session_id)
    }

    pub fn restart_run_node(
        &self,
        session_id: &SessionId,
        node_id: &str,
    ) -> Result<Vec<NodeSnapshot>, EngineError> {
        restart_run_node(&self.sessions, session_id, node_id)
    }

    pub fn run_session_logs(
        &self,
        session_id: &SessionId,
        node_id: &str,
    ) -> Result<Vec<String>, EngineError> {
        run_session_logs(&self.sessions, session_id, node_id)
    }

    pub fn stop(mut self) -> Result<(), EngineError> {
        self.shutdown();
        Ok(())
    }

    fn shutdown(&mut self) {
        if let Ok(mut sessions) = self.sessions.lock() {
            for (_, mut session) in sessions.drain() {
                let _ = session.stop(Duration::from_secs(15));
            }
        }
        self.terminals.close_all();
        self.shutdown.store(true, Ordering::SeqCst);
        let _ = UnixStream::connect(&self.socket_path);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.socket_path);
        let _ = fs::remove_file(&self.token_path);
    }
}

impl Drop for SessionDaemon {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn load_plugins(path: &Path) -> PluginRegistry {
    let mut registry = PluginRegistry::new();
    let Ok(text) = fs::read_to_string(path) else {
        return registry;
    };
    let Ok(entries) = serde_json::from_str::<Vec<PluginRegistration>>(&text) else {
        return registry;
    };
    for entry in entries {
        if registry
            .register_at(entry.manifest.clone(), entry.root.clone())
            .is_err()
        {
            continue;
        }
        if entry.state != PluginState::Disabled
            && registry
                .trust(&entry.manifest.id, entry.granted.clone())
                .is_ok()
            && entry.state == PluginState::Enabled
        {
            let _ = registry.enable(&entry.manifest.id);
        }
    }
    registry
}

fn save_plugins(context: &DaemonContext) {
    let entries: Vec<PluginRegistration> = match context.plugins.lock() {
        Ok(registry) => registry.list().cloned().collect(),
        Err(_) => return,
    };
    if let Ok(json) = serde_json::to_vec_pretty(&entries) {
        let _ = write_private_file(&context.data_dir.join("plugins.json"), &json);
    }
}

fn load_remote_pairing(path: &Path) -> RemotePairing {
    let Ok(text) = fs::read_to_string(path) else {
        return RemotePairing::new();
    };
    match serde_json::from_str::<RemotePairingSnapshot>(&text) {
        Ok(snapshot) => RemotePairing::restore(snapshot),
        Err(_) => RemotePairing::new(),
    }
}

fn save_remote_pairing(context: &DaemonContext) {
    let snapshot = match context.remote.lock() {
        Ok(pairing) => pairing.snapshot(),
        Err(_) => return,
    };
    if let Ok(json) = serde_json::to_vec_pretty(&snapshot) {
        let _ = write_private_file(&context.data_dir.join("remote-hosts.json"), &json);
    }
}

/// Writes a sibling temporary file and renames it over `path`, so a crash
/// never leaves a half-written registry or token behind.
fn write_private_file(path: &Path, contents: &[u8]) -> Result<(), EngineError> {
    let temporary = path.with_extension(format!("tmp-{}", Uuid::new_v4().simple()));
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(EngineError::from)
}

/// Reads one line of at most `limit` bytes. `Ok(0)` means the peer closed.
fn read_bounded_line(
    reader: &mut impl BufRead,
    line: &mut String,
    limit: usize,
) -> std::io::Result<usize> {
    line.clear();
    let mut bytes = Vec::new();
    let read = reader
        .take(limit as u64 + 1)
        .read_until(b'\n', &mut bytes)?;
    if bytes.len() > limit {
        return Err(std::io::Error::other("daemon message is too large"));
    }
    line.push_str(&String::from_utf8_lossy(&bytes));
    Ok(read)
}

fn request_on_socket(
    socket_path: &Path,
    token: &str,
    command: &str,
    payload: Option<serde_json::Value>,
) -> Result<DaemonResponse, EngineError> {
    let stream = UnixStream::connect(socket_path)?;
    // No read timeout: starting a session or running a plugin command can take
    // minutes, and a daemon that dies closes the socket, which ends the read.
    stream.set_write_timeout(Some(REQUEST_READ_TIMEOUT))?;
    let request = DaemonRequest {
        token: token.into(),
        command: command.into(),
        payload,
    };
    let mut writer = stream.try_clone()?;
    serde_json::to_writer(&mut writer, &request)
        .map_err(|error| EngineError::Daemon(error.to_string()))?;
    writer.write_all(b"\n")?;
    writer.flush()?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    read_bounded_line(&mut reader, &mut line, MAX_RESPONSE_BYTES)
        .map_err(|error| EngineError::Daemon(error.to_string()))?;
    if line.len() > MAX_RESPONSE_BYTES {
        return Err(EngineError::Daemon("daemon response is too large".into()));
    }
    serde_json::from_str(&line).map_err(|error| EngineError::Daemon(error.to_string()))
}

fn subscribe_terminal_on_socket(
    socket_path: &Path,
    token: &str,
    terminal_id: &str,
) -> Result<DaemonSubscription, EngineError> {
    let stream = UnixStream::connect(socket_path)?;
    stream.set_read_timeout(Some(REQUEST_READ_TIMEOUT))?;
    stream.set_write_timeout(Some(REQUEST_READ_TIMEOUT))?;
    let request = DaemonRequest {
        token: token.to_owned(),
        command: "subscribeTerminal".into(),
        payload: Some(serde_json::json!({ "terminalId": terminal_id })),
    };
    let mut writer = stream.try_clone()?;
    serde_json::to_writer(&mut writer, &request)
        .map_err(|error| EngineError::Daemon(error.to_string()))?;
    writer.write_all(b"\n")?;
    writer.flush()?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    read_bounded_line(&mut reader, &mut line, MAX_RESPONSE_BYTES)
        .map_err(|error| EngineError::Daemon(error.to_string()))?;
    let response: DaemonResponse =
        serde_json::from_str(&line).map_err(|error| EngineError::Daemon(error.to_string()))?;
    if !response.ok {
        return Err(EngineError::Daemon(
            response
                .error
                .unwrap_or_else(|| "subscription failed".into()),
        ));
    }
    let buffered = serde_json::from_value(
        response
            .result
            .get("buffered")
            .cloned()
            .unwrap_or_else(|| serde_json::Value::Array(Vec::new())),
    )
    .map_err(|error| EngineError::Daemon(error.to_string()))?;
    // A terminal may stay quiet for any length of time; the stream ends when
    // the daemon closes it.
    reader.get_ref().set_read_timeout(None)?;
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("elucid-daemon-subscription".into())
        .spawn(move || {
            let mut reader = reader;
            loop {
                let mut line = String::new();
                match read_bounded_line(&mut reader, &mut line, MAX_EVENT_BYTES) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Ok(envelope) = serde_json::from_str::<TerminalEventEnvelope>(&line)
                            && sender.send(envelope).is_err()
                        {
                            break;
                        }
                    }
                }
            }
        })
        .map_err(|error| EngineError::Daemon(error.to_string()))?;
    Ok(DaemonSubscription { buffered, receiver })
}

fn start_run_session(
    sessions: &Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    starting: &Arc<Mutex<HashSet<SessionId>>>,
    data_dir: &Path,
    plan: &RunPlan,
    root: &Path,
    session_id: &SessionId,
    extra_env: BTreeMap<String, String>,
) -> Result<Option<(u16, String)>, EngineError> {
    let unavailable = || EngineError::Daemon("session state is unavailable".into());
    {
        let sessions = sessions.lock().map_err(|_| unavailable())?;
        let mut starting = starting.lock().map_err(|_| unavailable())?;
        if sessions.contains_key(session_id) || !starting.insert(session_id.clone()) {
            return Err(EngineError::SessionActive);
        }
    }
    // Startup runs prep steps and waits for readiness, which can take minutes.
    // Other sessions and terminal input keep working meanwhile.
    let started = SupervisedSession::start(plan, root, session_id, data_dir, extra_env)
        .map_err(EngineError::Launch);
    if let Ok(mut starting) = starting.lock() {
        starting.remove(session_id);
    }
    let session = started?;
    let preview_target = session.preview_target();
    sessions
        .lock()
        .map_err(|_| unavailable())?
        .insert(session_id.clone(), session);
    Ok(preview_target)
}

fn run_session_snapshots(
    sessions: &Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    session_id: &SessionId,
) -> Result<Vec<NodeSnapshot>, EngineError> {
    let mut sessions = sessions
        .lock()
        .map_err(|_| EngineError::Daemon("session state is unavailable".into()))?;
    let session = sessions
        .get_mut(session_id)
        .ok_or(EngineError::SessionNotActive)?;
    Ok(session.refresh())
}

fn stop_run_session(
    sessions: &Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    starting: &Arc<Mutex<HashSet<SessionId>>>,
    session_id: &SessionId,
) -> Result<(), EngineError> {
    let unavailable = || EngineError::Daemon("session state is unavailable".into());
    // A stop that arrives while the session is still starting waits for it.
    loop {
        let in_flight = starting
            .lock()
            .map_err(|_| unavailable())?
            .contains(session_id);
        if !in_flight {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let mut session = sessions
        .lock()
        .map_err(|_| unavailable())?
        .remove(session_id)
        .ok_or(EngineError::SessionNotActive)?;
    session
        .stop(Duration::from_secs(5))
        .map_err(EngineError::Launch)
}

fn restart_run_node(
    sessions: &Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    session_id: &SessionId,
    node_id: &str,
) -> Result<Vec<NodeSnapshot>, EngineError> {
    let mut sessions = sessions
        .lock()
        .map_err(|_| EngineError::Daemon("session state is unavailable".into()))?;
    let session = sessions
        .get_mut(session_id)
        .ok_or(EngineError::SessionNotActive)?;
    session.restart_node(node_id).map_err(EngineError::Launch)?;
    Ok(session.refresh())
}

fn run_session_logs(
    sessions: &Arc<Mutex<HashMap<SessionId, SupervisedSession>>>,
    session_id: &SessionId,
    node_id: &str,
) -> Result<Vec<String>, EngineError> {
    let sessions = sessions
        .lock()
        .map_err(|_| EngineError::Daemon("session state is unavailable".into()))?;
    let session = sessions
        .get(session_id)
        .ok_or(EngineError::SessionNotActive)?;
    Ok(session.logs(node_id))
}

fn bounded_plugin_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .take(64 * 1024)
        .collect()
}

/// Terminal input and pings run inline so keystrokes keep their order.
/// Everything else may wait on a process, the network or a readiness check,
/// so it runs on its own thread and cannot stall typing.
fn dispatch(mut stream: UnixStream, token: &str, context: &DaemonContext) {
    let Some(request) = read_request(&mut stream, token) else {
        return;
    };
    if matches!(
        request.command.as_str(),
        "ping" | "writeTerminal" | "resizeTerminal"
    ) {
        handle_request(stream, request, context);
        return;
    }
    let owned_context = context.clone();
    let fallback = stream.try_clone().ok();
    let spawned = thread::Builder::new()
        .name("elucid-daemon-request".into())
        .spawn(move || handle_request(stream, request, &owned_context));
    if spawned.is_err()
        && let Some(mut stream) = fallback
    {
        write_response(&mut stream, DaemonResponse::failure("daemon is busy"));
    }
}

/// Checks the peer and the token, then reads one request line. Writes the
/// failure response itself and returns `None` when the request is refused.
fn read_request(stream: &mut UnixStream, expected_token: &str) -> Option<DaemonRequest> {
    let _ = stream.set_read_timeout(Some(REQUEST_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(REQUEST_READ_TIMEOUT));
    if !peer_is_owner(stream) {
        write_response(stream, DaemonResponse::failure("unauthorized"));
        return None;
    }
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut line = String::new();
    if !matches!(read_bounded_line(&mut reader, &mut line, MAX_REQUEST_BYTES), Ok(read) if read > 0)
    {
        write_response(stream, DaemonResponse::failure("invalid_request"));
        return None;
    }
    let request = match serde_json::from_str::<DaemonRequest>(&line) {
        Ok(request) => request,
        Err(_) => {
            write_response(stream, DaemonResponse::failure("invalid_request"));
            return None;
        }
    };
    if request.token != expected_token {
        write_response(stream, DaemonResponse::failure("unauthorized"));
        return None;
    }
    Some(request)
}

fn handle_request(mut stream: UnixStream, request: DaemonRequest, context: &DaemonContext) {
    if request.command == "subscribeTerminal" {
        handle_subscription(
            stream,
            request,
            Arc::clone(&context.events),
            Arc::clone(&context.shutdown),
        );
        return;
    }
    let shutting_down = request.command == "shutdown";
    let response = handle_daemon_command(request, context);
    write_response(&mut stream, response);
    if shutting_down {
        // The accept loop is blocked on the next connection; wake it so it can
        // notice the shutdown flag and let the process exit cleanly.
        let socket = context.data_dir.join("session-daemon.sock");
        let _ = thread::Builder::new()
            .name("elucid-daemon-shutdown-wake".into())
            .spawn(move || {
                thread::sleep(Duration::from_millis(20));
                let _ = UnixStream::connect(socket);
            });
    }
}

fn handle_subscription(
    mut stream: UnixStream,
    request: DaemonRequest,
    events: Arc<EventHub>,
    shutdown: Arc<AtomicBool>,
) {
    let Some(payload) = request
        .payload
        .and_then(|value| serde_json::from_value::<TerminalIdPayload>(value).ok())
    else {
        write_response(&mut stream, DaemonResponse::failure("invalid_payload"));
        return;
    };
    let (buffered, receiver) = events.subscribe(&payload.terminal_id);
    write_response(
        &mut stream,
        DaemonResponse::success(serde_json::json!({
            "terminalId": payload.terminal_id,
            "buffered": buffered,
        })),
    );
    let _ = thread::Builder::new()
        .name("elucid-daemon-event-stream".into())
        .spawn(move || {
            while !shutdown.load(Ordering::SeqCst) {
                match receiver.recv_timeout(Duration::from_millis(100)) {
                    Ok(envelope) => {
                        let Ok(mut line) = serde_json::to_vec(&envelope) else {
                            break;
                        };
                        line.push(b'\n');
                        if stream.write_all(&line).is_err() || stream.flush().is_err() {
                            break;
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
}

fn execute_elucid_operation(
    context: &DaemonContext,
    operation: ElucidOperation,
    payload: ElucidOperationPayload,
) -> DaemonResponse {
    let result = context
        .elucid
        .lock()
        .map_err(|_| "Elucid control plane unavailable".to_owned())
        .and_then(|mut control| {
            control
                .execute_computer_use(
                    &payload.task_id,
                    ElucidOperationRequest {
                        operation,
                        payload: payload.payload,
                    },
                    context.elucid_runtime.as_ref(),
                )
                .map_err(|error| error.to_string())
        });
    match result {
        Ok(result) => {
            DaemonResponse::success(serde_json::to_value(result).unwrap_or(serde_json::Value::Null))
        }
        Err(error) => DaemonResponse::failure(error),
    }
}

fn elucid_mcp(context: &DaemonContext, payload: ElucidMcpPayload) -> DaemonResponse {
    let result = context
        .elucid
        .lock()
        .map_err(|_| "Elucid control plane unavailable".to_owned())
        .map(|mut control| {
            ElucidMcpServer::handle_json_rpc(
                &payload.request,
                &mut control,
                context.elucid_runtime.as_ref(),
            )
        });
    match result {
        Ok(response) => DaemonResponse::success(response),
        Err(error) => DaemonResponse::failure(error),
    }
}

fn handle_daemon_command(request: DaemonRequest, context: &DaemonContext) -> DaemonResponse {
    match request.command.as_str() {
        "ping" => {
            let executable = std::env::current_exe()
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_default();
            DaemonResponse::success(serde_json::json!({
                "status": "ready",
                "pid": std::process::id(),
                "executable": executable,
                "version": std::env::var("ELUCID_APP_VERSION").unwrap_or_default(),
            }))
        }
        "shutdown" => {
            context.shutdown.store(true, Ordering::SeqCst);
            DaemonResponse::success(serde_json::json!({ "status": "stopping" }))
        }
        "openTerminal" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<TerminalOpenPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let events = Arc::clone(&context.events);
            match context.terminals.open_with_events(
                &payload.root,
                &context.data_dir,
                payload.request,
                move |envelope| {
                    events.publish(envelope);
                },
            ) {
                Ok(info) => DaemonResponse::success(
                    serde_json::to_value(info).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "writeTerminal" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<TerminalDataPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match context.terminals.write(&payload.terminal_id, &payload.data) {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "resizeTerminal" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<TerminalResizePayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match context
                .terminals
                .resize(&payload.terminal_id, payload.cols, payload.rows)
            {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "closeTerminal" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<TerminalIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match context.terminals.close(&payload.terminal_id) {
                Ok(()) => {
                    context.events.forget(&payload.terminal_id);
                    DaemonResponse::success(serde_json::Value::Null)
                }
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "startRunSession" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RunSessionStartPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match start_run_session(
                &context.sessions,
                &context.starting,
                &context.data_dir,
                &payload.plan,
                &payload.root,
                &payload.session_id,
                payload.extra_env,
            ) {
                Ok(preview_target) => DaemonResponse::success(serde_json::json!({
                    "sessionId": payload.session_id.to_string(),
                    "previewTarget": preview_target,
                })),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "runSessionSnapshots" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RunSessionIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match run_session_snapshots(&context.sessions, &payload.session_id) {
                Ok(snapshots) => DaemonResponse::success(
                    serde_json::to_value(snapshots).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "runSessionLogs" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RunNodePayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match run_session_logs(&context.sessions, &payload.session_id, &payload.node_id) {
                Ok(logs) => DaemonResponse::success(serde_json::json!({ "logs": logs })),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "restartRunNode" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RunNodePayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match restart_run_node(&context.sessions, &payload.session_id, &payload.node_id) {
                Ok(snapshots) => DaemonResponse::success(
                    serde_json::to_value(snapshots).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "stopRunSession" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RunSessionIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            match stop_run_session(&context.sessions, &context.starting, &payload.session_id) {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
        }
        "registerPlugin" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<PluginRegisterPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .plugins
                .lock()
                .map_err(|_| "plugin registry unavailable".to_owned())
                .and_then(|mut registry| {
                    registry
                        .register_at(payload.manifest, payload.root)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    save_plugins(context);
                    DaemonResponse::success(serde_json::json!({ "registered": true }))
                }
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "trustPlugin" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<PluginTrustPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .plugins
                .lock()
                .map_err(|_| "plugin registry unavailable".to_owned())
                .and_then(|mut registry| {
                    registry
                        .trust(&payload.id, payload.capabilities)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    save_plugins(context);
                    DaemonResponse::success(serde_json::json!({ "trusted": true }))
                }
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "enablePlugin" | "disablePlugin" | "revokePlugin" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<PluginIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .plugins
                .lock()
                .map_err(|_| "plugin registry unavailable".to_owned())
                .and_then(|mut registry| {
                    let result = match request.command.as_str() {
                        "enablePlugin" => registry.enable(&payload.id),
                        "disablePlugin" => registry.disable(&payload.id),
                        _ => registry.revoke(&payload.id),
                    };
                    result.map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    save_plugins(context);
                    DaemonResponse::success(serde_json::json!({ "updated": true }))
                }
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "executePluginCommand" => {
            let Some(payload) = request.payload.and_then(|value| {
                serde_json::from_value::<PluginCommandExecutionPayload>(value).ok()
            }) else {
                return DaemonResponse::failure("invalid_payload");
            };
            let command = context
                .plugins
                .lock()
                .map_err(|_| "plugin registry unavailable".to_owned())
                .and_then(|registry| {
                    let registration = registry
                        .get(&payload.id)
                        .ok_or_else(|| format!("unknown plugin {}", payload.id))?;
                    if !registry.can(&payload.id, PluginCapability::Commands) {
                        return Err("plugin commands capability is not granted".to_owned());
                    }
                    let command = registration
                        .manifest
                        .commands
                        .iter()
                        .find(|command| command.id == payload.command)
                        .cloned()
                        .ok_or_else(|| format!("unknown plugin command {}", payload.command))?;
                    Ok((command, registration.root.clone()))
                });
            // The command may run for a long time; listing or disabling
            // plugins must not wait for it.
            let result = command.and_then(|(command, root)| {
                let program = command
                    .program
                    .ok_or_else(|| "plugin command has no executable".to_owned())?;
                let output = engine_env::command(program)
                    .args(&command.args)
                    .current_dir(&root)
                    .output()
                    .map_err(|error| error.to_string())?;
                Ok(serde_json::json!({
                    "exitCode": output.status.code(),
                    "stdout": bounded_plugin_output(&output.stdout),
                    "stderr": bounded_plugin_output(&output.stderr),
                }))
            });
            match result {
                Ok(result) => DaemonResponse::success(result),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "listPlugins" => {
            let result = context
                .plugins
                .lock()
                .map_err(|_| "plugin registry unavailable".to_owned())
                .and_then(|registry| {
                    let registrations: Vec<PluginRegistration> = registry.list().cloned().collect();
                    serde_json::to_value(registrations).map_err(|error| error.to_string())
                });
            match result {
                Ok(plugins) => DaemonResponse::success(plugins),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "pluginCan" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<PluginCanPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let allowed = context
                .plugins
                .lock()
                .map(|registry| registry.can(&payload.id, payload.capability))
                .unwrap_or(false);
            DaemonResponse::success(serde_json::json!({ "allowed": allowed }))
        }
        "registerElucidTarget" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidTargetPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .register_target(payload.id, payload.provider, payload.isolated)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(target) => DaemonResponse::success(
                    serde_json::to_value(target).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "createElucidTask" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidTaskPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .create_task(&payload.target_id, payload.prompt)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(task) => DaemonResponse::success(
                    serde_json::to_value(task).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "requestElucidApproval" => {
            let Some(payload) = request.payload.and_then(|value| {
                serde_json::from_value::<ElucidApprovalRequestPayload>(value).ok()
            }) else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .request_approval(&payload.task_id, payload.action)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(approval) => DaemonResponse::success(
                    serde_json::to_value(approval).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "decideElucidApproval" => {
            let Some(payload) = request.payload.and_then(|value| {
                serde_json::from_value::<ElucidApprovalDecisionPayload>(value).ok()
            }) else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .decide_approval(&payload.task_id, &payload.action, payload.approved)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "cancelElucidTask" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidTaskIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .cancel_task(&payload.task_id)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "listElucidTargets" | "listElucidTasks" | "listElucidApprovals" | "elucidAudit" => {
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|control| {
                    let result = match request.command.as_str() {
                        "listElucidTargets" => serde_json::to_value(control.targets()),
                        "listElucidTasks" => serde_json::to_value(control.tasks()),
                        "listElucidApprovals" => serde_json::to_value(control.approvals()),
                        _ => serde_json::to_value(control.audit()),
                    };
                    result.map_err(|error| error.to_string())
                });
            match result {
                Ok(value) => DaemonResponse::success(value),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "pinRemoteHost" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RemotePinPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = HostKeyPin::new(payload.algorithm, payload.key)
                .map_err(|error| error.to_string())
                .and_then(|pin| {
                    context
                        .remote
                        .lock()
                        .map_err(|_| "remote pairing unavailable".to_owned())
                        .and_then(|mut pairing| {
                            pairing
                                .pin_host(&payload.host, pin)
                                .map_err(|error| error.to_string())
                        })
                });
            match result {
                Ok(()) => {
                    save_remote_pairing(context);
                    DaemonResponse::success(serde_json::json!({ "pinned": true }))
                }
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "revokeRemoteHost" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RemoteHostPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .remote
                .lock()
                .map_err(|_| "remote pairing unavailable".to_owned())
                .and_then(|mut pairing| {
                    pairing
                        .revoke(&payload.host)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    save_remote_pairing(context);
                    DaemonResponse::success(serde_json::json!({ "revoked": true }))
                }
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "connectRemoteHost" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RemoteHostPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let pinned = context
                .remote
                .lock()
                .map_err(|_| "remote pairing unavailable".to_owned())
                .map(|pairing| pairing.clone());
            let result = pinned.and_then(|pairing| {
                if pairing.pin(&payload.host).is_none() {
                    return Err(format!("no host key is pinned for {}", payload.host));
                }
                let ssh_binary = std::env::var_os("REMOTE_SSH_BIN")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("ssh"));
                let transport = SshClientTransport::new(
                    ssh_binary,
                    context.data_dir.join("remote_known_hosts"),
                );
                pairing
                    .connect(&payload.host, &transport)
                    .map_err(|error| error.to_string())
            });
            match result {
                Ok(()) => DaemonResponse::success(serde_json::json!({ "connected": true })),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "remoteStatus" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<RemoteHostPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let paired = context
                .remote
                .lock()
                .map(|pairing| pairing.is_paired(&payload.host))
                .unwrap_or(false);
            DaemonResponse::success(serde_json::json!({ "paired": paired }))
        }
        "listRemoteHosts" => {
            let result = context
                .remote
                .lock()
                .map_err(|_| "remote pairing unavailable".to_owned())
                .map(|pairing| {
                    pairing
                        .snapshot()
                        .pins
                        .keys()
                        .map(|host| {
                            serde_json::json!({
                                "host": host,
                                "paired": pairing.is_paired(host),
                            })
                        })
                        .collect::<Vec<_>>()
                });
            match result {
                Ok(hosts) => DaemonResponse::success(serde_json::Value::Array(hosts)),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "elucidLook" | "elucidAct" | "elucidCheck" | "elucidTask" | "elucidStop" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidOperationPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let operation = match request.command.as_str() {
                "elucidLook" => ElucidOperation::Look,
                "elucidAct" => ElucidOperation::Act,
                "elucidCheck" => ElucidOperation::Check,
                "elucidTask" => ElucidOperation::Task,
                _ => ElucidOperation::Stop,
            };
            execute_elucid_operation(context, operation, payload)
        }
        "elucidUndo" => {
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .map(|mut control| control.undo_last());
            match result {
                Ok(snapshot) => DaemonResponse::success(
                    serde_json::to_value(snapshot).unwrap_or(serde_json::Value::Null),
                ),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "elucidComplete" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidTaskIdPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            let result = context
                .elucid
                .lock()
                .map_err(|_| "Elucid control plane unavailable".to_owned())
                .and_then(|mut control| {
                    control
                        .complete_task(&payload.task_id)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(summary) => DaemonResponse::success(serde_json::json!({ "summary": summary })),
                Err(error) => DaemonResponse::failure(error),
            }
        }
        "elucidMcp" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<ElucidMcpPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            elucid_mcp(context, payload)
        }
        _ => DaemonResponse::failure("unknown_command"),
    }
}

fn write_response(stream: &mut UnixStream, response: DaemonResponse) {
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let _ = serde_json::to_writer(&mut writer, &response);
    let _ = writer.write_all(b"\n");
    let _ = writer.flush();
}

#[cfg(target_os = "linux")]
fn peer_is_owner(stream: &UnixStream) -> bool {
    rustix::net::sockopt::socket_peercred(stream)
        .map(|credentials| credentials.uid == rustix::process::getuid())
        .unwrap_or(false)
}

#[cfg(not(target_os = "linux"))]
fn peer_is_owner(_stream: &UnixStream) -> bool {
    // The token and mode-0600 socket remain the fallback on non-Linux Unix.
    true
}
