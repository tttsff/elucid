use crate::session_record::SessionRecord;
use engine_domain::SessionId;
#[cfg(unix)]
use nix::errno::Errno;
#[cfg(unix)]
use nix::sys::signal::{Signal, kill as nix_kill, killpg};
#[cfg(unix)]
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
#[cfg(unix)]
use nix::unistd::{Pid, getpgid};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use sysinfo::{Pid as SysPid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use thiserror::Error;

const LOG_LINE_LIMIT: usize = 200;
const LOG_READ_CHUNK_BYTES: usize = 64 * 1024;
const START_OBSERVATION_TIMEOUT: Duration = Duration::from_millis(500);
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(10);
const READER_JOIN_TIMEOUT: Duration = Duration::from_millis(250);
const CLEANUP_GRACE: Duration = Duration::from_secs(5);
const CLEANUP_KILL_GRACE: Duration = Duration::from_secs(1);
const STOP_KILL_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Error)]
pub enum LaunchError {
    #[error("process i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not observe process identity: {0}")]
    Identity(String),
    #[error("session record failed: {0}")]
    Record(String),
    #[error("could not signal process group: {0}")]
    Signal(String),
    #[error("run plan is invalid: {0}")]
    Plan(String),
    #[error("prep step {step} failed: {message}{}", tail_suffix(.tail))]
    PrepFailed {
        step: String,
        message: String,
        tail: Vec<String>,
    },
    #[error("node {node} did not become ready: {message}{}", tail_suffix(.tail))]
    Readiness {
        node: String,
        message: String,
        tail: Vec<String>,
    },
    #[error("node {node}: {message}")]
    Node { node: String, message: String },
    #[error("unknown node: {0}")]
    UnknownNode(String),
    #[error("port allocation failed: {0}")]
    Port(String),
    #[error("compose error: {0}")]
    Compose(String),
}

#[derive(Debug, Clone)]
pub struct ProcessSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CleanupReport {
    pub removed: Vec<SessionId>,
    pub skipped: Vec<SessionId>,
}

pub struct RunningProcess {
    child: Child,
    pid: u32,
    pgid: u32,
    logs: Arc<Mutex<VecDeque<String>>>,
    readers: Vec<JoinHandle<()>>,
    record_path: PathBuf,
    stopped: bool,
    leader_reaped: bool,
    exit_code: Option<i32>,
}

impl RunningProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn pgid(&self) -> u32 {
        self.pgid
    }

    pub fn logs(&self) -> Vec<String> {
        match self.logs.lock() {
            Ok(logs) => logs.iter().cloned().collect(),
            Err(poisoned) => poisoned.into_inner().iter().cloned().collect(),
        }
    }

    pub fn exit_code(&mut self) -> Result<Option<i32>, LaunchError> {
        self.reap_leader()?;
        Ok(self.exit_code)
    }

    pub fn is_running(&mut self) -> Result<bool, LaunchError> {
        if self.stopped {
            return Ok(false);
        }
        self.reap_leader()?;
        if !self.leader_reaped {
            return Ok(true);
        }
        Ok(process_group_exists(self.pgid))
    }

    pub fn stop(&mut self, grace: Duration) -> Result<(), LaunchError> {
        if self.stopped {
            return Ok(());
        }

        if process_group_exists(self.pgid) {
            terminate_group(self.pgid, false)?;
        }

        let deadline = Instant::now() + grace;
        loop {
            self.reap_leader()?;
            if self.leader_reaped && !process_group_exists(self.pgid) {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(STOP_POLL_INTERVAL);
        }

        if !self.leader_reaped || process_group_exists(self.pgid) {
            if process_group_exists(self.pgid) {
                let _ = terminate_group(self.pgid, true);
            }
            if !self.leader_reaped {
                let _ = self.child.kill();
            }
            let kill_deadline = Instant::now() + STOP_KILL_GRACE;
            loop {
                self.reap_leader()?;
                if self.leader_reaped && !process_group_exists(self.pgid) {
                    break;
                }
                if Instant::now() >= kill_deadline {
                    break;
                }
                thread::sleep(STOP_POLL_INTERVAL);
            }
        }

        if !self.leader_reaped {
            return Err(LaunchError::Signal(format!(
                "process {} did not exit",
                self.pid
            )));
        }
        if process_group_exists(self.pgid) {
            return Err(LaunchError::Signal(format!(
                "process group {} still has running processes",
                self.pgid
            )));
        }

        self.join_readers();
        match fs::remove_file(&self.record_path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(LaunchError::Io(error)),
        }
        self.stopped = true;
        Ok(())
    }

    fn reap_leader(&mut self) -> Result<(), LaunchError> {
        if !self.leader_reaped
            && let Some(status) = self.child.try_wait()?
        {
            self.leader_reaped = true;
            self.exit_code = status.code();
        }
        Ok(())
    }

    fn join_readers(&mut self) {
        let deadline = Instant::now() + READER_JOIN_TIMEOUT;
        while Instant::now() < deadline && self.readers.iter().any(|reader| !reader.is_finished()) {
            thread::sleep(Duration::from_millis(5));
        }
        for reader in std::mem::take(&mut self.readers) {
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
    }
}

pub fn start_process(
    spec: &ProcessSpec,
    session_id: &SessionId,
    data_dir: &Path,
) -> Result<RunningProcess, LaunchError> {
    start_node_process(spec, session_id, None, data_dir)
}

pub fn start_node_process(
    spec: &ProcessSpec,
    session_id: &SessionId,
    node_id: Option<&str>,
    data_dir: &Path,
) -> Result<RunningProcess, LaunchError> {
    let cwd = spec.cwd.canonicalize()?;
    let mut command = engine_env::command(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&cwd)
        .envs(&spec.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("ENGINE_SESSION_ID", session_id.to_string());
    #[cfg(unix)]
    command.process_group(0);
    let mut child = command.spawn()?;
    let pid = child.id();
    let pgid = pid;

    let identity = match observe_spawned_process(pid) {
        Ok(Some(identity)) => identity,
        Ok(None) => {
            stop_unrecorded_child(&mut child, pgid);
            return Err(LaunchError::Identity(format!(
                "process {pid} exited before its identity was recorded"
            )));
        }
        Err(error) => {
            stop_unrecorded_child(&mut child, pgid);
            return Err(error);
        }
    };

    let record = SessionRecord {
        session_id: session_id.clone(),
        node_id: node_id.map(str::to_owned),
        pid,
        pgid,
        process_start_time: identity.start_time,
        program: spec.program.clone(),
        cwd: identity.cwd.unwrap_or(cwd).to_string_lossy().into_owned(),
    };
    if let Err(error) = record.write(data_dir) {
        stop_unrecorded_child(&mut child, pgid);
        return Err(LaunchError::Record(error.to_string()));
    }

    let record_file = crate::session_record::record_path_for(data_dir, session_id, node_id);
    let logs = Arc::new(Mutex::new(VecDeque::new()));
    let mut readers = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        let logs = Arc::clone(&logs);
        readers.push(thread::spawn(move || drain_reader(stdout, logs)));
    }
    if let Some(stderr) = child.stderr.take() {
        let logs = Arc::clone(&logs);
        readers.push(thread::spawn(move || drain_reader(stderr, logs)));
    }

    Ok(RunningProcess {
        child,
        pid,
        pgid,
        logs,
        readers,
        record_path: record_file,
        stopped: false,
        leader_reaped: false,
        exit_code: None,
    })
}

pub fn cleanup_stale_sessions(data_dir: &Path) -> CleanupReport {
    cleanup_stale_sessions_filtered(data_dir, None)
}

/// Clean only the verified records belonging to one stopped session. This is
/// used after a run session stops so unrelated Engine-owned processes (for
/// example an approved agent command) are not terminated.
pub fn cleanup_stale_session(data_dir: &Path, session_id: &SessionId) -> CleanupReport {
    cleanup_stale_sessions_filtered(data_dir, Some(session_id))
}

fn cleanup_stale_sessions_filtered(
    data_dir: &Path,
    only_session: Option<&SessionId>,
) -> CleanupReport {
    let mut report = CleanupReport::default();
    let sessions_dir = data_dir.join("sessions");
    let Ok(entries) = fs::read_dir(&sessions_dir) else {
        return report;
    };
    let Ok(mut system) = System::new() else {
        return report;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file()
            || path.extension().and_then(|extension| extension.to_str()) != Some("json")
        {
            continue;
        }

        let record = match SessionRecord::read(&path) {
            Ok(record) => record,
            Err(_) => {
                if only_session.is_some() {
                    // A targeted cleanup cannot prove which session a corrupt
                    // record belongs to; leave it for startup recovery.
                    continue;
                }
                let _ = fs::remove_file(&path);
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
                    && let Ok(session_id) = SessionId::parse(stem)
                {
                    report.skipped.push(session_id);
                }
                continue;
            }
        };
        if only_session.is_some_and(|target| &record.session_id != target) {
            continue;
        }

        let identity = inspect_process(&mut system, record.pid);
        let group_exists = process_group_exists(record.pgid);
        let marker = group_session_marker(&mut system, &record);
        match identity {
            Some(identity) if record_matches(&record, &identity) => {
                // argv[0] is unreliable after a shell legitimately execs its
                // last command. The inherited session environment is stable
                // across exec and proves which Engine session owns the group.
                match (marker, group_exists) {
                    (SessionMarkerState::Present, _) => {
                        if terminate_stale_group(Some(record.pid), record.pgid) {
                            let _ = fs::remove_file(&path);
                            report.removed.push(record.session_id);
                        } else {
                            report.skipped.push(record.session_id);
                        }
                    }
                    (SessionMarkerState::Unknown, true) => {
                        // Environments may be unreadable; a live group we cannot prove
                        // is ours keeps its record as evidence.
                        report.skipped.push(record.session_id);
                    }
                    _ => {
                        let _ = fs::remove_file(&path);
                        report.skipped.push(record.session_id);
                    }
                }
            }
            Some(_) => {
                // The leader pid exists but its start time (or pgid shape) no
                // longer proves this record. Never delete the record for a
                // still-live group: keep it so a later recovery or an operator
                // can make an honest decision.
                if group_exists {
                    report.skipped.push(record.session_id);
                } else {
                    let _ = fs::remove_file(&path);
                    report.skipped.push(record.session_id);
                }
            }
            None if group_exists && matches!(marker, SessionMarkerState::Present) => {
                if terminate_stale_group(None, record.pgid) {
                    let _ = fs::remove_file(&path);
                    report.removed.push(record.session_id);
                } else {
                    report.skipped.push(record.session_id);
                }
            }
            None if group_exists && matches!(marker, SessionMarkerState::Unknown) => {
                report.skipped.push(record.session_id);
            }
            None => {
                let _ = fs::remove_file(&path);
                if group_exists {
                    report.skipped.push(record.session_id);
                } else {
                    report.removed.push(record.session_id);
                }
            }
        }
    }

    report
}

#[derive(Debug, Clone)]
struct ProcessIdentity {
    start_time: u64,
    cwd: Option<PathBuf>,
}

fn record_matches(record: &SessionRecord, identity: &ProcessIdentity) -> bool {
    // cwd is mutable: a shell can legitimately chdir before exec or while
    // supervising its group. Ownership is proven by the stable pid/pgid shape,
    // the observed process start time and the inherited ENGINE_SESSION_ID
    // marker checked by the caller, never by the current working directory.
    record.process_start_time > 0
        && record.pid == record.pgid
        && record.pid > 1
        && record.process_start_time == identity.start_time
}

#[cfg(unix)]
fn process_group_exists(pgid: u32) -> bool {
    let Ok(pgid_raw) = i32::try_from(pgid) else {
        return false;
    };
    if pgid_raw <= 1 {
        return false;
    }
    match killpg(Pid::from_raw(pgid_raw), None::<Signal>) {
        Ok(()) => true,
        Err(Errno::ESRCH) => false,
        Err(_) => true,
    }
}

fn terminate_stale_group(leader_pid: Option<u32>, pgid: u32) -> bool {
    let group_live = process_group_exists(pgid);
    let leader_live = leader_pid.is_some_and(|pid| {
        i32::try_from(pid)
            .ok()
            .is_some_and(|pid_raw| !reap_or_gone(pid_raw))
    });
    if !group_live && !leader_live {
        return true;
    }

    if group_live {
        let _ = terminate_group(pgid, false);
    }
    if wait_for_group_cleanup(leader_pid, pgid, CLEANUP_GRACE) {
        return true;
    }
    if process_group_exists(pgid) {
        let _ = terminate_group(pgid, true);
    }
    wait_for_group_cleanup(leader_pid, pgid, CLEANUP_KILL_GRACE)
}

fn wait_for_group_cleanup(leader_pid: Option<u32>, pgid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let group_gone = !process_group_exists(pgid);
        let leader_gone =
            leader_pid.is_none_or(|pid| i32::try_from(pid).ok().is_none_or(reap_or_gone));
        if group_gone && leader_gone {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn tail_suffix(lines: &[String]) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("\nlog tail:\n{}", lines.join("\n"))
    }
}

#[derive(Clone, Copy)]
enum SessionMarkerState {
    Present,
    Absent,
    Unknown,
}

fn group_session_marker(system: &mut System, record: &SessionRecord) -> SessionMarkerState {
    let Ok(pgid_raw) = i32::try_from(record.pgid) else {
        return SessionMarkerState::Absent;
    };
    if pgid_raw <= 1 {
        return SessionMarkerState::Absent;
    }
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_environ(UpdateKind::OnlyIfNotSet),
    );
    let expected = format!("ENGINE_SESSION_ID={}", record.session_id);
    let mut observed_environ = false;
    let mut group_found = false;
    for (pid, process) in system.processes() {
        let Ok(pid_raw) = i32::try_from(pid.as_u32()) else {
            continue;
        };
        #[cfg(unix)]
        {
            let Ok(group) = getpgid(Some(Pid::from_raw(pid_raw))) else {
                continue;
            };
            if group.as_raw() != pgid_raw {
                continue;
            }
        }
        #[cfg(not(unix))]
        if pid_raw != pgid_raw {
            continue;
        }
        group_found = true;
        if !process.environ().is_empty() {
            observed_environ = true;
        }
        if process
            .environ()
            .iter()
            .any(|value| value.to_str() == Some(expected.as_str()))
        {
            return SessionMarkerState::Present;
        }
    }
    if !group_found {
        return SessionMarkerState::Unknown;
    }
    if observed_environ {
        SessionMarkerState::Absent
    } else {
        SessionMarkerState::Unknown
    }
}

#[cfg(unix)]
fn reap_or_gone(pid_raw: i32) -> bool {
    let pid = Pid::from_raw(pid_raw);
    match waitpid(pid, Some(WaitPidFlag::WNOHANG)) {
        Ok(WaitStatus::Exited(..)) | Ok(WaitStatus::Signaled(..)) => true,
        Ok(WaitStatus::StillAlive) => false,
        Ok(_) => false,
        Err(Errno::ECHILD) => nix_kill(pid, None::<Signal>)
            .err()
            .is_some_and(|error| error == Errno::ESRCH),
        Err(_) => false,
    }
}

fn observe_spawned_process(pid: u32) -> Result<Option<ProcessIdentity>, LaunchError> {
    let mut system = System::new().map_err(|error| LaunchError::Identity(error.to_string()))?;
    let deadline = Instant::now() + START_OBSERVATION_TIMEOUT;
    let mut last = None;

    loop {
        if let Some(identity) = inspect_process(&mut system, pid) {
            if identity.start_time > 0 && identity.cwd.is_some() {
                return Ok(Some(identity));
            }
            if identity.start_time > 0 {
                last = Some(identity);
            }
        }
        if Instant::now() >= deadline {
            return Ok(last);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn inspect_process(system: &mut System, pid: u32) -> Option<ProcessIdentity> {
    let sys_pid = SysPid::from_u32(pid);
    let pids = [sys_pid];
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing()
            .with_cwd(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet),
    );
    let process = system.process(sys_pid)?;
    Some(ProcessIdentity {
        start_time: process.start_time(),
        cwd: process.cwd().map(Path::to_path_buf),
    })
}

#[cfg(unix)]
fn signal_group(pgid: u32, signal: Signal) -> Result<(), LaunchError> {
    let raw = i32::try_from(pgid)
        .map_err(|_| LaunchError::Signal(format!("process group {pgid} is out of range")))?;
    if raw <= 1 {
        return Err(LaunchError::Signal(format!(
            "refusing to signal process group {pgid}"
        )));
    }
    match killpg(Pid::from_raw(raw), signal) {
        Ok(()) => Ok(()),
        Err(Errno::ESRCH) => Ok(()),
        Err(error) => Err(LaunchError::Signal(error.to_string())),
    }
}

fn stop_unrecorded_child(child: &mut Child, pgid: u32) {
    let _ = terminate_group(pgid, true);
    let _ = child.kill();
    let _ = child.wait();
}

fn drain_reader<R: Read + Send + 'static>(reader: R, logs: Arc<Mutex<VecDeque<String>>>) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let mut limited = (&mut reader).take(LOG_READ_CHUNK_BYTES as u64);
        match limited.read_until(b'\n', &mut buffer) {
            Ok(0) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buffer);
                let line = line.trim_end_matches(['\r', '\n']).to_owned();
                let mut logs = match logs.lock() {
                    Ok(logs) => logs,
                    Err(poisoned) => poisoned.into_inner(),
                };
                if logs.len() == LOG_LINE_LIMIT {
                    logs.pop_front();
                }
                logs.push_back(line);
            }
            Err(_) => break,
        }
    }
}

#[cfg(unix)]
fn terminate_group(pgid: u32, force: bool) -> Result<(), LaunchError> {
    signal_group(
        pgid,
        if force {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        },
    )
}

#[cfg(not(unix))]
fn process_group_exists(pgid: u32) -> bool {
    if pgid == 0 {
        return false;
    }
    let Ok(mut system) = System::new() else {
        return false;
    };
    inspect_process(&mut system, pgid).is_some()
}

#[cfg(not(unix))]
fn reap_or_gone(pid_raw: i32) -> bool {
    u32::try_from(pid_raw).map_or(true, |pid| !process_group_exists(pid))
}

#[cfg(not(unix))]
fn terminate_group(pgid: u32, _force: bool) -> Result<(), LaunchError> {
    let _ = engine_env::command("taskkill")
        .args(["/PID", &pgid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}
