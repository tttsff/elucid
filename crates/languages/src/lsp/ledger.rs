use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static LEDGER_LOCK: Mutex<()> = Mutex::new(());
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessOwnerRecord {
    pub pid: u32,
    pub pgid: u32,
    pub start_time: String,
    pub boot_id: String,
    pub server_id: String,
    pub project: String,
    pub executable: String,
    pub argv_digest: String,
}

impl ProcessOwnerRecord {
    pub fn capture(
        pid: u32,
        pgid: u32,
        root: &Path,
        server_id: &str,
        argv: &[String],
    ) -> Result<Self, String> {
        let (start_time, boot_id) = process_identity(pid)?;
        let executable = argv.first().cloned().unwrap_or_default();
        let mut hasher = Sha256::new();
        for argument in argv {
            hasher.update((argument.len() as u64).to_le_bytes());
            hasher.update(argument.as_bytes());
        }
        Ok(Self {
            pid,
            pgid,
            start_time,
            boot_id,
            server_id: server_id.to_owned(),
            project: root.to_string_lossy().into_owned(),
            executable,
            argv_digest: Sha256::finalize(hasher)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
    }
}

#[derive(Debug, Clone)]
pub struct ProcessOwnerLedger {
    path: PathBuf,
}

impl ProcessOwnerLedger {
    pub fn from_env() -> Self {
        if let Some(path) = std::env::var_os("ENGINE_LSP_OWNER_LEDGER") {
            return Self::at(PathBuf::from(path));
        }
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        Self::at(home.join(".local/share/engine/lsp-owners.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn register(&self, record: ProcessOwnerRecord) -> Result<(), String> {
        let _guard = LEDGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut records = self.read()?;
        records.retain(|existing| existing.pid != record.pid || existing.pgid != record.pgid);
        records.push(record);
        self.write(&records)
    }

    pub fn remove(&self, pid: u32, pgid: u32) -> Result<(), String> {
        let _guard = LEDGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if !self.path.exists() {
            return Ok(());
        }
        let mut records = self.read()?;
        records.retain(|record| record.pid != pid || record.pgid != pgid);
        if records.is_empty() {
            match std::fs::remove_file(&self.path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(error.to_string()),
            }
        } else {
            self.write(&records)
        }
    }

    /// Reap only records whose PID/PGID/start identity still match. A reused
    /// PID or a malformed ledger never authorizes a kill.
    pub fn reap_orphans(&self) -> Result<usize, String> {
        let _guard = LEDGER_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        if !self.path.exists() {
            return Ok(0);
        }
        let records = self.read()?;
        let mut reaped = 0;
        for record in &records {
            match process_identity(record.pid) {
                Ok((start_time, boot_id)) => {
                    if start_time == record.start_time
                        && boot_id == record.boot_id
                        && process_group_id(record.pid) == Some(record.pgid)
                    {
                        terminate_group(record.pgid);
                        reaped += 1;
                    }
                }
                Err(_) => {
                    // The process is gone; stale records are safe to discard.
                }
            }
        }
        self.remove_all()?;
        Ok(reaped)
    }

    fn read(&self) -> Result<Vec<ProcessOwnerRecord>, String> {
        if !self.path.exists() {
            return Ok(Vec::new());
        }
        let bytes = std::fs::read(&self.path).map_err(|error| error.to_string())?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("malformed LSP owner ledger: {error}"))
    }

    fn remove_all(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn write(&self, records: &[ProcessOwnerRecord]) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let temporary = self.path.with_file_name(format!(
            ".{}.{}.{}.tmp",
            self.path.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id(),
            counter + nonce as u64
        ));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary)
            .map_err(|error| error.to_string())?;
        let result = (|| -> Result<(), String> {
            let bytes = serde_json::to_vec(records).map_err(|error| error.to_string())?;
            file.write_all(&bytes).map_err(|error| error.to_string())?;
            file.sync_all().map_err(|error| error.to_string())?;
            std::fs::rename(&temporary, &self.path).map_err(|error| error.to_string())?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }
}

#[cfg(target_os = "linux")]
fn process_identity(pid: u32) -> Result<(String, String), String> {
    let stat =
        std::fs::read_to_string(format!("/proc/{pid}/stat")).map_err(|error| error.to_string())?;
    let closing = stat
        .rfind(')')
        .ok_or_else(|| "invalid proc stat".to_owned())?;
    let fields = stat[closing + 1..].split_whitespace().collect::<Vec<_>>();
    let start_time = fields
        .get(19)
        .ok_or_else(|| "missing process start identity".to_owned())?
        .to_string();
    let boot_id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map_err(|error| error.to_string())?
        .trim()
        .to_owned();
    Ok((start_time, boot_id))
}

#[cfg(not(target_os = "linux"))]
fn process_identity(_pid: u32) -> Result<(String, String), String> {
    // The ledger is a conservative fallback on other Unix platforms. Without
    // a kernel start identity it never authorizes killing a reused PID.
    Ok((String::new(), String::new()))
}

#[cfg(target_os = "linux")]
fn process_group_id(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let closing = stat.rfind(')')?;
    stat[closing + 1..].split_whitespace().nth(2)?.parse().ok()
}

#[cfg(not(target_os = "linux"))]
fn process_group_id(_pid: u32) -> Option<u32> {
    None
}

#[cfg(unix)]
fn terminate_group(pgid: u32) {
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;
    let _ = killpg(Pid::from_raw(pgid as i32), Signal::SIGKILL);
}

#[cfg(not(unix))]
fn terminate_group(_pgid: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn ledger_is_atomic_and_removes_records() {
        let dir = tempdir().unwrap();
        let ledger = ProcessOwnerLedger::at(dir.path().join("owners.json"));
        let record = ProcessOwnerRecord {
            pid: 999_999,
            pgid: 999_999,
            start_time: "start".into(),
            boot_id: "boot".into(),
            server_id: "typescript".into(),
            project: "/tmp/project".into(),
            executable: "/usr/bin/server".into(),
            argv_digest: "digest".into(),
        };
        ledger.register(record.clone()).unwrap();
        assert_eq!(ledger.read().unwrap(), vec![record.clone()]);
        ledger.remove(record.pid, record.pgid).unwrap();
        assert!(!ledger.path.exists());
    }

    #[test]
    fn malformed_ledger_fails_closed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("owners.json");
        std::fs::write(&path, b"not json").unwrap();
        let ledger = ProcessOwnerLedger::at(path);
        assert!(ledger.reap_orphans().is_err());
    }
}
