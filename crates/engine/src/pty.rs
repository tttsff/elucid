//! Interactive pseudo-terminal sessions for the in-app shell.

use crate::error::EngineError;
#[cfg(unix)]
use nix::sys::signal::{Signal, kill, killpg};
#[cfg(unix)]
use nix::unistd::Pid as NixPid;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use sysinfo::{Pid as SysPid, ProcessesToUpdate, System};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOpenRequest {
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
    #[serde(default)]
    pub shell: Option<String>,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    #[serde(default)]
    pub shell_integration: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub shell: String,
    pub cwd: String,
    pub shell_integration: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TerminalEvent {
    Output {
        data: String,
    },
    Exit {
        code: Option<u32>,
        signal: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEventEnvelope {
    pub terminal_id: String,
    pub event: TerminalEvent,
}

pub(crate) struct TerminalManager {
    sessions: Arc<Mutex<HashMap<String, TerminalSession>>>,
}

struct TerminalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    shell_pid: Option<u32>,
}

impl Default for TerminalManager {
    fn default() -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl Drop for TerminalManager {
    fn drop(&mut self) {
        self.close_all();
    }
}

impl TerminalManager {
    pub(crate) fn open<F>(
        &self,
        root: &Path,
        data_dir: &Path,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEvent) + Send + 'static,
    {
        self.open_impl(root, data_dir, request, move |envelope| {
            on_event(envelope.event);
        })
    }

    pub(crate) fn open_with_events<F>(
        &self,
        root: &Path,
        data_dir: &Path,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEventEnvelope) + Send + 'static,
    {
        self.open_impl(root, data_dir, request, on_event)
    }

    fn open_impl<F>(
        &self,
        root: &Path,
        data_dir: &Path,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEventEnvelope) + Send + 'static,
    {
        let shell = request
            .shell
            .as_deref()
            .map(str::trim)
            .filter(|shell| !shell.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(default_shell);
        // An explicitly requested cwd is honored when it is an existing
        // directory (including outside the project); a missing or invalid
        // path deterministically falls back to the project root.
        let cwd = request
            .cwd
            .as_deref()
            .filter(|cwd| cwd.is_dir())
            .unwrap_or(root)
            .to_path_buf();
        let integration =
            crate::shell_integration::prepare(&shell, data_dir, request.shell_integration);
        let size = terminal_size(request.cols, request.rows);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(size)
            .map_err(|error| EngineError::Terminal(format!("could not open a pty: {error}")))?;
        let slave = pair.slave;
        let master = pair.master;
        let mut command = CommandBuilder::new(&shell);
        command.cwd(&cwd);
        command.args(&integration.args);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("SHELL", &shell);
        for (key, value) in engine_env::appimage_cleanup() {
            match value {
                Some(value) => {
                    command.env(key, value);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
        for (key, value) in &integration.env {
            command.env(key, value);
        }
        let mut child = slave.spawn_command(command).map_err(|error| {
            EngineError::Terminal(format!("could not start shell {shell}: {error}"))
        })?;
        let mut killer = child.clone_killer();
        let mut reader = match master.try_clone_reader() {
            Ok(reader) => reader,
            Err(error) => {
                let _ = killer.kill();
                return Err(EngineError::Terminal(format!(
                    "could not read the pty: {error}"
                )));
            }
        };
        let writer = match master.take_writer() {
            Ok(writer) => writer,
            Err(error) => {
                let _ = killer.kill();
                return Err(EngineError::Terminal(format!(
                    "could not write the pty: {error}"
                )));
            }
        };
        drop(slave);

        let id = Uuid::new_v4().simple().to_string();
        let shell_pid = child.process_id();
        self.sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?
            .insert(
                id.clone(),
                TerminalSession {
                    master,
                    writer: Mutex::new(writer),
                    killer,
                    shell_pid,
                },
            );

        // Wait for the shell independently of pty EOF. Background jobs can keep
        // the slave side open after the shell exits; the waiter removes the map
        // entry and terminates the whole shell session in that case.
        let (status_sender, status_receiver) = std::sync::mpsc::channel();
        let wait_thread_id = id.clone();
        let wait_sessions = Arc::clone(&self.sessions);
        let spawned_waiter = thread::Builder::new()
            .name(format!("engine-pty-wait-{wait_thread_id}"))
            .spawn(move || {
                let status = child.wait();
                let finished = match wait_sessions.lock() {
                    Ok(mut sessions) => sessions.remove(&wait_thread_id),
                    Err(_) => None,
                };
                let (code, signal) = match status {
                    Ok(status) => (Some(status.exit_code()), status.signal().map(str::to_owned)),
                    Err(_) => (None, None),
                };
                if let Some(mut session) = finished {
                    let foreground = foreground_group(session.master.as_ref());
                    terminate_terminal_session(
                        session.shell_pid,
                        foreground,
                        session.killer.as_mut(),
                    );
                }
                let _ = status_sender.send((code, signal));
            });
        if let Err(error) = spawned_waiter {
            self.discard_session(&id);
            return Err(EngineError::Terminal(format!(
                "could not start the terminal waiter: {error}"
            )));
        }

        let read_thread_id = id.clone();
        let spawned_reader = thread::Builder::new()
            .name(format!("engine-pty-read-{read_thread_id}"))
            .spawn(move || {
                let mut decoder = Utf8Decoder::default();
                let mut buffer = [0u8; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            let data = decoder.push(&buffer[..read]);
                            if !data.is_empty() {
                                on_event(TerminalEventEnvelope {
                                    terminal_id: read_thread_id.clone(),
                                    event: TerminalEvent::Output { data },
                                });
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                let remaining = decoder.finish();
                if !remaining.is_empty() {
                    on_event(TerminalEventEnvelope {
                        terminal_id: read_thread_id.clone(),
                        event: TerminalEvent::Output { data: remaining },
                    });
                }
                let (code, signal) = status_receiver.recv().unwrap_or((None, None));
                on_event(TerminalEventEnvelope {
                    terminal_id: read_thread_id.clone(),
                    event: TerminalEvent::Exit { code, signal },
                });
            });
        if let Err(error) = spawned_reader {
            self.discard_session(&id);
            return Err(EngineError::Terminal(format!(
                "could not start the terminal reader: {error}"
            )));
        }

        Ok(TerminalInfo {
            id,
            shell,
            cwd: cwd.to_string_lossy().into_owned(),
            shell_integration: integration.active,
        })
    }

    pub(crate) fn write(&self, id: &str, data: &str) -> Result<(), EngineError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?;
        let session = sessions
            .get(id)
            .ok_or_else(|| EngineError::TerminalNotFound(id.to_owned()))?;
        let mut writer = session
            .writer
            .lock()
            .map_err(|_| EngineError::Terminal("terminal writer is unavailable".into()))?;
        writer
            .write_all(data.as_bytes())
            .and_then(|()| writer.flush())
            .map_err(|error| {
                EngineError::Terminal(format!("could not write the terminal: {error}"))
            })
    }

    pub(crate) fn resize(&self, id: &str, cols: u16, rows: u16) -> Result<(), EngineError> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?;
        let session = sessions
            .get(id)
            .ok_or_else(|| EngineError::TerminalNotFound(id.to_owned()))?;
        session
            .master
            .resize(terminal_size(Some(cols), Some(rows)))
            .map_err(|error| {
                EngineError::Terminal(format!("could not resize the terminal: {error}"))
            })
    }

    fn discard_session(&self, id: &str) {
        let session = self
            .sessions
            .lock()
            .ok()
            .and_then(|mut sessions| sessions.remove(id));
        if let Some(mut session) = session {
            let foreground = foreground_group(session.master.as_ref());
            terminate_terminal_session(session.shell_pid, foreground, session.killer.as_mut());
        }
    }

    pub(crate) fn close(&self, id: &str) -> Result<(), EngineError> {
        let mut session = self
            .sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?
            .remove(id)
            .ok_or_else(|| EngineError::TerminalNotFound(id.to_owned()))?;
        let foreground = foreground_group(session.master.as_ref());
        terminate_terminal_session(session.shell_pid, foreground, session.killer.as_mut());
        drop(session);
        Ok(())
    }

    pub(crate) fn close_all(&self) {
        let sessions = self.sessions.lock().map(|mut sessions| {
            sessions
                .drain()
                .map(|(_, session)| session)
                .collect::<Vec<_>>()
        });
        if let Ok(mut sessions) = sessions {
            for session in &mut sessions {
                let foreground = foreground_group(session.master.as_ref());
                terminate_terminal_session(session.shell_pid, foreground, session.killer.as_mut());
            }
        }
    }
}

#[cfg(unix)]
fn foreground_group(master: &(dyn MasterPty + Send)) -> Option<i32> {
    master.process_group_leader()
}

#[cfg(not(unix))]
fn foreground_group(_master: &(dyn MasterPty + Send)) -> Option<i32> {
    None
}

#[cfg(not(unix))]
fn terminate_terminal_session(
    shell_pid: Option<u32>,
    _foreground_pgid: Option<i32>,
    killer: &mut (dyn ChildKiller + Send + Sync),
) {
    let _ = killer.kill();
    if let Some(pid) = shell_pid {
        let _ = engine_env::command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .status();
    }
}

#[cfg(unix)]
fn terminate_terminal_session(
    shell_pid: Option<u32>,
    foreground_pgid: Option<i32>,
    killer: &mut (dyn ChildKiller + Send + Sync),
) {
    if let Some(pgid) = foreground_pgid.filter(|pgid| *pgid > 0) {
        let _ = killpg(NixPid::from_raw(pgid), Signal::SIGHUP);
    }
    if let Some(pid) = shell_pid {
        if let Ok(raw) = i32::try_from(pid) {
            let _ = killpg(NixPid::from_raw(raw), Signal::SIGHUP);
        }
        let mut system = match System::new() {
            Ok(system) => system,
            Err(_) => {
                let _ = killer.kill();
                return;
            }
        };
        let initial = terminal_session_processes(&mut system, pid);
        for member in &initial {
            if let Ok(raw) = i32::try_from(*member) {
                let _ = kill(NixPid::from_raw(raw), Signal::SIGHUP);
            }
        }
        let _ = killer.kill();
        let deadline = Instant::now() + Duration::from_millis(150);
        loop {
            let remaining = terminal_session_processes(&mut system, pid);
            if remaining.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                for member in remaining {
                    if let Ok(raw) = i32::try_from(member) {
                        let _ = kill(NixPid::from_raw(raw), Signal::SIGKILL);
                    }
                }
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
    } else {
        let _ = killer.kill();
    }
}

fn terminal_session_processes(system: &mut System, session_id: u32) -> Vec<u32> {
    system.refresh_processes(ProcessesToUpdate::All, true);
    let mut pids: Vec<u32> = system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            (process.session_id() == Some(SysPid::from_u32(session_id))).then_some(pid.as_u32())
        })
        .collect();
    pids.sort_unstable();
    pids
}

fn terminal_size(cols: Option<u16>, rows: Option<u16>) -> PtySize {
    PtySize {
        cols: cols.filter(|cols| *cols > 0).unwrap_or(80).clamp(20, 500),
        rows: rows.filter(|rows| *rows > 0).unwrap_or(24).clamp(5, 200),
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[cfg(windows)]
fn default_shell() -> String {
    // SHELL is rarely set on Windows, and no Unix shell exists there.
    for candidate in ["pwsh.exe", "powershell.exe"] {
        if let Ok(found) = which_on_path(candidate) {
            return found;
        }
    }
    std::env::var_os("COMSPEC")
        .map(|shell| shell.to_string_lossy().into_owned())
        .unwrap_or_else(|| "cmd.exe".to_owned())
}

#[cfg(windows)]
fn which_on_path(program: &str) -> Result<String, ()> {
    let path = std::env::var_os("PATH").ok_or(())?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(program))
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into_owned())
        .ok_or(())
}

#[cfg(not(windows))]
fn default_shell() -> String {
    if let Some(shell) = std::env::var_os("SHELL") {
        let shell = PathBuf::from(shell);
        if shell.is_file() {
            return shell.to_string_lossy().into_owned();
        }
    }
    for candidate in ["/bin/bash", "/bin/zsh", "/bin/sh"] {
        if Path::new(candidate).is_file() {
            return candidate.to_owned();
        }
    }
    "/bin/sh".to_owned()
}

#[derive(Default)]
struct Utf8Decoder {
    pending: Vec<u8>,
}

impl Utf8Decoder {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        decode_pending(&mut self.pending)
    }

    fn finish(&mut self) -> String {
        let mut text = decode_pending(&mut self.pending);
        if !self.pending.is_empty() {
            text.push_str(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
        text
    }
}

fn decode_pending(pending: &mut Vec<u8>) -> String {
    let mut text = String::new();
    loop {
        match std::str::from_utf8(pending) {
            Ok(decoded) => {
                text.push_str(decoded);
                pending.clear();
                return text;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    let prefix = std::str::from_utf8(&pending[..valid])
                        .expect("valid_up_to is a valid UTF-8 boundary");
                    text.push_str(prefix);
                }
                match error.error_len() {
                    Some(invalid) => {
                        text.push('\u{FFFD}');
                        pending.drain(..valid + invalid);
                    }
                    None => {
                        pending.drain(..valid);
                        return text;
                    }
                }
            }
        }
    }
}
