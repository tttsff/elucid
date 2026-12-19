use crate::session_record::{SessionRecord, record_path};
use engine_domain::SessionId;
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill as nix_kill, killpg};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use sysinfo::{Pid as SysPid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use thiserror::Error;

const LOG_LINE_LIMIT: usize = 200;
const START_OBSERVATION_TIMEOUT: Duration = Duration::from_millis(500);
const STOP_POLL_INTERVAL: Duration = Duration::from_millis(10);
const READER_JOIN_TIMEOUT: Duration = Duration::from_millis(250);
const CLEANUP_GRACE: Duration = Duration::from_secs(5);
const CLEANUP_KILL_GRACE: Duration = Duration::from_secs(1);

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
}

impl RunningProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn logs(&self) -> Vec<String> {
        match self.logs.lock() {
            Ok(logs) => logs.iter().cloned().collect(),
            Err(poisoned) => poisoned.into_inner().iter().cloned().collect(),
        }
    }

    pub fn is_running(&mut self) -> Result<bool, LaunchError> {
        if self.stopped {
            return Ok(false);
        }
        Ok(self.child.try_wait()?.is_none())
    }

    pub fn stop(&mut self, grace: Duration) -> Result<(), LaunchError> {
        if self.stopped {
            return Ok(());
        }

        if self.child.try_wait()?.is_none() {
            signal_group(self.pgid, Signal::SIGTERM)?;
            let deadline = Instant::now() + grace;
            let mut exited = false;
            loop {
                if self.child.try_wait()?.is_some() {
                    exited = true;
                    break;
                }
                if Instant::now() >= deadline {
                    break;
                }
                thread::sleep(STOP_POLL_INTERVAL);
            }

            if !exited {
                let _ = signal_group(self.pgid, Signal::SIGKILL);
                let _ = self.child.kill();
                let _ = self.child.wait()?;
            }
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
    let cwd = spec.cwd.canonicalize()?;
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&cwd)
        .envs(&spec.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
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

    let record_file = record_path(data_dir, session_id);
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
    })
}

pub fn cleanup_stale_sessions(data_dir: &Path) -> CleanupReport {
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
                let _ = fs::remove_file(&path);
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
                    && let Ok(session_id) = SessionId::parse(stem)
                {
                    report.skipped.push(session_id);
                }
                continue;
            }
        };

        let identity = inspect_process(&mut system, record.pid);
        match identity {
            Some(identity) if record_matches(&record, &identity) => {
                if terminate_stale_process(record.pid, record.pgid) {
                    let _ = fs::remove_file(&path);
                    report.removed.push(record.session_id);
                } else {
                    report.skipped.push(record.session_id);
                }
            }
            Some(_) => {
                let _ = fs::remove_file(&path);
                report.skipped.push(record.session_id);
            }
            None => {
                let _ = fs::remove_file(&path);
                report.removed.push(record.session_id);
            }
        }
    }

    report
}

#[derive(Debug, Clone)]
struct ProcessIdentity {
    start_time: u64,
    name: String,
    cmd: Vec<String>,
    cwd: Option<PathBuf>,
}

fn record_matches(record: &SessionRecord, identity: &ProcessIdentity) -> bool {
    record.process_start_time > 0
        && record.pid == record.pgid
        && record.pid > 1
        && record.process_start_time == identity.start_time
        && identity.cwd.as_deref() == Some(Path::new(&record.cwd))
        && program_matches(&record.program, identity)
}

fn program_matches(recorded_program: &str, identity: &ProcessIdentity) -> bool {
    let recorded_path = Path::new(recorded_program);
    let recorded_file = recorded_path.file_name().and_then(|name| name.to_str());
    if identity.name == recorded_program {
        return true;
    }
    if let Some(file) = recorded_file
        && identity.name == file
    {
        return true;
    }
    if let Some(arg0) = identity.cmd.first() {
        if arg0 == recorded_program {
            return true;
        }
        if let Some(file) = recorded_file
            && Path::new(arg0).file_name().and_then(|name| name.to_str()) == Some(file)
        {
            return true;
        }
    }
    false
}

fn terminate_stale_process(pid: u32, pgid: u32) -> bool {
    let Ok(pid_raw) = i32::try_from(pid) else {
        return false;
    };
    let Ok(pgid_raw) = i32::try_from(pgid) else {
        return false;
    };
    if pgid_raw <= 1 {
        return false;
    }

    let _ = killpg(Pid::from_raw(pgid_raw), Signal::SIGTERM);
    if wait_for_exit(pid_raw, CLEANUP_GRACE) {
        return true;
    }
    let _ = killpg(Pid::from_raw(pgid_raw), Signal::SIGKILL);
    wait_for_exit(pid_raw, CLEANUP_KILL_GRACE)
}

fn wait_for_exit(pid_raw: i32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if reap_or_gone(pid_raw) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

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
        name: process.name().to_string_lossy().into_owned(),
        cmd: process
            .cmd()
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect(),
        cwd: process.cwd().map(Path::to_path_buf),
    })
}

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
    let _ = signal_group(pgid, Signal::SIGKILL);
    let _ = child.kill();
    let _ = child.wait();
}

fn drain_reader<R: Read + Send + 'static>(reader: R, logs: Arc<Mutex<VecDeque<String>>>) {
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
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
