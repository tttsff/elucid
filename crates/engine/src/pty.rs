//! Interactive pseudo-terminal sessions for the in-app shell.

use crate::error::EngineError;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;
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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalInfo {
    pub id: String,
    pub shell: String,
    pub cwd: String,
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

pub(crate) struct TerminalManager {
    sessions: Mutex<HashMap<String, TerminalSession>>,
}

struct TerminalSession {
    master: Box<dyn MasterPty + Send>,
    writer: Mutex<Box<dyn Write + Send>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
}

impl Default for TerminalManager {
    fn default() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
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
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEvent) + Send + 'static,
    {
        let shell = request
            .shell
            .as_deref()
            .map(str::trim)
            .filter(|shell| !shell.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(default_shell);
        let size = terminal_size(request.cols, request.rows);
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(size)
            .map_err(|error| EngineError::Terminal(format!("could not open a pty: {error}")))?;
        let slave = pair.slave;
        let master = pair.master;
        let mut command = CommandBuilder::new(&shell);
        command.cwd(root);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("SHELL", &shell);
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
        let thread_id = id.clone();
        let spawned = thread::Builder::new()
            .name(format!("engine-pty-{thread_id}"))
            .spawn(move || {
                let mut decoder = Utf8Decoder::default();
                let mut buffer = [0u8; 8192];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(read) => {
                            let data = decoder.push(&buffer[..read]);
                            if !data.is_empty() {
                                on_event(TerminalEvent::Output { data });
                            }
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
                let remaining = decoder.finish();
                if !remaining.is_empty() {
                    on_event(TerminalEvent::Output { data: remaining });
                }
                let (code, signal) = match child.wait() {
                    Ok(status) => (Some(status.exit_code()), status.signal().map(str::to_owned)),
                    Err(_) => (None, None),
                };
                on_event(TerminalEvent::Exit { code, signal });
            });
        if let Err(error) = spawned {
            let _ = killer.kill();
            return Err(EngineError::Terminal(format!(
                "could not start the terminal reader: {error}"
            )));
        }

        self.sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?
            .insert(
                id.clone(),
                TerminalSession {
                    master,
                    writer: Mutex::new(writer),
                    killer,
                },
            );
        Ok(TerminalInfo {
            id,
            shell,
            cwd: root.to_string_lossy().into_owned(),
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

    pub(crate) fn close(&self, id: &str) -> Result<(), EngineError> {
        let mut session = self
            .sessions
            .lock()
            .map_err(|_| EngineError::Terminal("terminal state is unavailable".into()))?
            .remove(id)
            .ok_or_else(|| EngineError::TerminalNotFound(id.to_owned()))?;
        let _ = session.killer.kill();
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
                let _ = session.killer.kill();
            }
        }
    }
}

fn terminal_size(cols: Option<u16>, rows: Option<u16>) -> PtySize {
    PtySize {
        cols: cols.filter(|cols| *cols > 0).unwrap_or(80).clamp(20, 500),
        rows: rows.filter(|rows| *rows > 0).unwrap_or(24).clamp(5, 200),
        pixel_width: 0,
        pixel_height: 0,
    }
}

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
