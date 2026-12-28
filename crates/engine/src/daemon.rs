//! Local single-instance session daemon and authenticated Unix-socket IPC.

use crate::error::EngineError;
use crate::pty::{TerminalEvent, TerminalInfo, TerminalManager, TerminalOpenRequest};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use uuid::Uuid;

const MAX_REQUEST_BYTES: usize = 64 * 1024;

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

/// A running local daemon. The lock file keeps one daemon per data directory;
/// the socket and token files are owner-only.
pub struct SessionDaemon {
    socket_path: PathBuf,
    token_path: PathBuf,
    token: String,
    data_dir: PathBuf,
    terminals: Arc<TerminalManager>,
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
        match rustix::fs::flock(
            &lock_file,
            rustix::fs::FlockOperation::NonBlockingLockExclusive,
        ) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                return Err(EngineError::AlreadyRunning);
            }
            Err(error) => return Err(EngineError::Io(error.into())),
        }

        let socket_path = data_dir.join("session-daemon.sock");
        if socket_path.exists() {
            fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path)?;
        fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;

        let token = Uuid::new_v4().simple().to_string();
        let token_path = data_dir.join("session-daemon.token");
        write_private_file(&token_path, token.as_bytes())?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = Arc::clone(&shutdown);
        let thread_token = token.clone();
        let terminals = Arc::new(TerminalManager::default());
        let thread_terminals = Arc::clone(&terminals);
        let thread_data_dir = data_dir.to_path_buf();
        let thread = thread::Builder::new()
            .name("elucid-session-daemon".into())
            .spawn(move || {
                while !thread_shutdown.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, _)) => handle_connection(
                            stream,
                            &thread_token,
                            &thread_terminals,
                            &thread_data_dir,
                        ),
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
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
            _lock_file: lock_file,
            shutdown,
            thread: Some(thread),
        })
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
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

    pub fn open_terminal<F>(
        &self,
        root: &Path,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEvent) + Send + 'static,
    {
        self.terminals.open(root, &self.data_dir, request, on_event)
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

    pub fn stop(mut self) -> Result<(), EngineError> {
        self.shutdown();
        Ok(())
    }

    fn shutdown(&mut self) {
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

fn write_private_file(path: &Path, contents: &[u8]) -> Result<(), EngineError> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(contents)?;
    file.flush()?;
    Ok(())
}

fn request_on_socket(
    socket_path: &Path,
    token: &str,
    command: &str,
    payload: Option<serde_json::Value>,
) -> Result<DaemonResponse, EngineError> {
    let stream = UnixStream::connect(socket_path)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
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
    reader.read_line(&mut line)?;
    if line.len() > MAX_REQUEST_BYTES {
        return Err(EngineError::Daemon("daemon response is too large".into()));
    }
    serde_json::from_str(&line).map_err(|error| EngineError::Daemon(error.to_string()))
}

fn handle_connection(
    mut stream: UnixStream,
    expected_token: &str,
    terminals: &Arc<TerminalManager>,
    data_dir: &Path,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    if !peer_is_owner(&stream) {
        write_response(&mut stream, DaemonResponse::failure("unauthorized"));
        return;
    }
    let mut reader = match stream.try_clone() {
        Ok(cloned) => BufReader::new(cloned),
        Err(_) => return,
    };
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.len() > MAX_REQUEST_BYTES {
        write_response(&mut stream, DaemonResponse::failure("invalid_request"));
        return;
    }
    let response = match serde_json::from_str::<DaemonRequest>(&line) {
        Ok(request) if request.token != expected_token => DaemonResponse::failure("unauthorized"),
        Ok(request) => handle_daemon_command(request, terminals, data_dir),
        Err(_) => DaemonResponse::failure("invalid_request"),
    };
    write_response(&mut stream, response);
}

fn handle_daemon_command(
    request: DaemonRequest,
    terminals: &Arc<TerminalManager>,
    data_dir: &Path,
) -> DaemonResponse {
    match request.command.as_str() {
        "ping" => DaemonResponse::success(serde_json::json!({ "status": "ready" })),
        "openTerminal" => {
            let Some(payload) = request
                .payload
                .and_then(|value| serde_json::from_value::<TerminalOpenPayload>(value).ok())
            else {
                return DaemonResponse::failure("invalid_payload");
            };
            // Event streaming/reconnect is the next P6-2 increment; the
            // lifecycle itself is already daemon-owned.
            match terminals.open(&payload.root, data_dir, payload.request, |_| {}) {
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
            match terminals.write(&payload.terminal_id, &payload.data) {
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
            match terminals.resize(&payload.terminal_id, payload.cols, payload.rows) {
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
            match terminals.close(&payload.terminal_id) {
                Ok(()) => DaemonResponse::success(serde_json::Value::Null),
                Err(error) => DaemonResponse::failure(error.to_string()),
            }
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
