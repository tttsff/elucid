//! Windows stub for the Unix-socket session daemon.
//!
//! On Windows, Elucid runs all terminal, plugin and remote-host operations
//! in-process through `Engine`; the daemon client is unavailable and returns
//! clear errors if anything tries to use it.

use crate::error::EngineError;
use crate::pty::TerminalEventEnvelope;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonRequest {
    pub token: String,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonResponse {
    pub ok: bool,
    #[serde(default)]
    pub result: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub struct DaemonSubscription {
    pub buffered: Vec<TerminalEventEnvelope>,
    pub receiver: mpsc::Receiver<TerminalEventEnvelope>,
}

#[derive(Clone)]
pub struct DaemonClient {
    data_dir: PathBuf,
}

impl DaemonClient {
    pub fn connect(data_dir: &Path) -> Result<Self, EngineError> {
        Err(EngineError::Daemon(format!(
            "session daemon is not available on Windows ({})",
            data_dir.display()
        )))
    }

    pub fn request(
        &self,
        command: &str,
        _payload: Option<serde_json::Value>,
    ) -> Result<DaemonResponse, EngineError> {
        Err(EngineError::Daemon(format!(
            "session daemon command '{command}' is not available on Windows"
        )))
    }

    pub fn subscribe_terminal(&self, terminal_id: &str) -> Result<DaemonSubscription, EngineError> {
        Err(EngineError::Daemon(format!(
            "session daemon terminal subscription '{terminal_id}' is not available on Windows"
        )))
    }
}

pub struct SessionDaemon;

impl SessionDaemon {
    pub fn start(data_dir: &Path) -> Result<Self, EngineError> {
        Err(EngineError::Daemon(format!(
            "session daemon is not available on Windows ({})",
            data_dir.display()
        )))
    }

    pub fn socket_path(&self) -> &Path {
        Path::new("")
    }

    pub fn token_path(&self) -> &Path {
        Path::new("")
    }

    pub fn stop(self) -> Result<(), EngineError> {
        Ok(())
    }
}
