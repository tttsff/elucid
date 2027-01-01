//! SSH remote pairing with pinned host keys and explicit revocation.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("invalid remote configuration: {0}")]
    InvalidConfiguration(String),
    #[error("SSH host key does not match the pinned key")]
    HostKeyMismatch,
    #[error("remote pairing has been revoked")]
    PairingRevoked,
    #[error("no host key is pinned for {0}")]
    NotPinned(String),
    #[error("SSH transport failed: {0}")]
    Transport(String),
    #[error("remote i/o failed: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostKeyPin {
    pub algorithm: String,
    pub key: String,
}

impl HostKeyPin {
    pub fn new(algorithm: impl Into<String>, key: impl Into<String>) -> Result<Self, RemoteError> {
        let algorithm = algorithm.into();
        let key = key.into();
        if algorithm.trim().is_empty()
            || key.trim().is_empty()
            || algorithm.chars().any(char::is_whitespace)
            || key.chars().any(char::is_control)
        {
            return Err(RemoteError::InvalidConfiguration(
                "host key algorithm/key is empty or invalid".into(),
            ));
        }
        Ok(Self { algorithm, key })
    }
}

pub trait SshTransport {
    fn verify_host_key(&self, host: &str, pin: &HostKeyPin) -> Result<(), RemoteError>;
}

pub struct SshClientTransport {
    ssh_binary: PathBuf,
    known_hosts: PathBuf,
}

impl SshClientTransport {
    pub fn new(ssh_binary: impl Into<PathBuf>, known_hosts: impl Into<PathBuf>) -> Self {
        Self {
            ssh_binary: ssh_binary.into(),
            known_hosts: known_hosts.into(),
        }
    }
}

impl SshTransport for SshClientTransport {
    fn verify_host_key(&self, host: &str, pin: &HostKeyPin) -> Result<(), RemoteError> {
        if let Some(parent) = self.known_hosts.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let entry = format!("{} {} {}\n", host, pin.algorithm, pin.key);
        std::fs::write(&self.known_hosts, entry)?;
        let output = Command::new(&self.ssh_binary)
            .args([
                "-o",
                "BatchMode=yes",
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                &format!("UserKnownHostsFile={}", self.known_hosts.display()),
                "-o",
                "ConnectTimeout=5",
                host,
                "true",
            ])
            .output()
            .map_err(|error| RemoteError::Transport(error.to_string()))?;
        if output.status.success() {
            Ok(())
        } else {
            Err(RemoteError::Transport(format!(
                "ssh exited with status {}",
                output.status
            )))
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct RemotePairing {
    pins: BTreeMap<String, HostKeyPin>,
    revoked: BTreeSet<String>,
}

impl RemotePairing {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn pin_host(&mut self, host: &str, pin: HostKeyPin) -> Result<(), RemoteError> {
        if host.trim().is_empty() || host.chars().any(char::is_whitespace) {
            return Err(RemoteError::InvalidConfiguration(
                "host must be a non-empty hostname without whitespace".into(),
            ));
        }
        if host.starts_with('-') {
            return Err(RemoteError::InvalidConfiguration(
                "host must not start with '-'".into(),
            ));
        }
        if let Some(existing) = self.pins.get(host)
            && existing != &pin
        {
            return Err(RemoteError::HostKeyMismatch);
        }
        self.pins.insert(host.to_owned(), pin);
        self.revoked.remove(host);
        Ok(())
    }

    pub fn connect(&self, host: &str, transport: &dyn SshTransport) -> Result<(), RemoteError> {
        if self.revoked.contains(host) {
            return Err(RemoteError::PairingRevoked);
        }
        let pin = self
            .pins
            .get(host)
            .ok_or_else(|| RemoteError::NotPinned(host.to_owned()))?;
        transport.verify_host_key(host, pin)
    }

    pub fn revoke(&mut self, host: &str) -> Result<(), RemoteError> {
        if host.trim().is_empty() {
            return Err(RemoteError::InvalidConfiguration("host is empty".into()));
        }
        self.revoked.insert(host.to_owned());
        Ok(())
    }

    pub fn pin(&self, host: &str) -> Option<&HostKeyPin> {
        self.pins.get(host)
    }

    pub fn is_paired(&self, host: &str) -> bool {
        self.pins.contains_key(host) && !self.revoked.contains(host)
    }

    pub fn snapshot(&self) -> RemotePairingSnapshot {
        RemotePairingSnapshot {
            pins: self.pins.clone(),
            revoked: self.revoked.clone(),
        }
    }

    /// Restore persisted pairing state through the validating pin/revoke paths.
    pub fn restore(snapshot: RemotePairingSnapshot) -> Self {
        let mut pairing = Self::default();
        for (host, pin) in snapshot.pins {
            if HostKeyPin::new(pin.algorithm.clone(), pin.key.clone()).is_ok() {
                let _ = pairing.pin_host(&host, pin);
            }
        }
        for host in snapshot.revoked {
            let _ = pairing.revoke(&host);
        }
        pairing
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePairingSnapshot {
    pub pins: BTreeMap<String, HostKeyPin>,
    pub revoked: BTreeSet<String>,
}
