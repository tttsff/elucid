//! Unix process-group runner for test commands.
//!
//! Each command spawns in its own process group (`process_group(0)`) with the
//! command cwd and an inherited environment plus explicit `env` entries — the
//! active run session's `ENGINE_SESSION_ID`/preview/OTLP environment is never
//! injected, and no shell interpolation is used. Cancellation sends SIGTERM to
//! the group, waits a bounded grace window, then escalates to SIGKILL. Output
//! streams as bounded chunks; capture keeps at most `output_limit` bytes per
//! stream and appends an explicit truncation marker instead of growing
//! unboundedly. These are the repository's process-group safety patterns,
//! without the run-session readiness/node supervisor.

use crate::model::TestCommand;
use crate::provider::{CommandRunner, TestError};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Default SIGTERM grace before the explicit SIGKILL path.
pub const DEFAULT_GRACE: Duration = Duration::from_secs(2);
/// Default per-stream capture bound (matches the spec's 8 MiB example).
pub const DEFAULT_OUTPUT_LIMIT: usize = 8 * 1024 * 1024;
/// Marker appended when output exceeds the configured limit.
pub const TRUNCATION_MARKER: &str = "[output truncated at the configured limit]";

const KILL_GRACE: Duration = Duration::from_secs(1);
const CHUNK_BYTES: usize = 64 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// A shareable, thread-safe cancellation flag. `cancel` is idempotent.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
}

impl CancelToken {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation; repeated calls are no-ops.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst)
    }
}

/// Process exit observation. `exit_code` is `None` when the process was
/// terminated by a signal (including the cancel path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandExit {
    pub exit_code: Option<i32>,
}

/// Bounded captured output for one completed run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<i32>,
    pub truncated: bool,
}

/// Streaming callbacks for `ProcessRunner::stream`. Each callback receives
/// chunks of at most `CHUNK_BYTES`, and total delivered bytes per stream are
/// bounded by the runner's `output_limit`. `on_exit` fires once on `wait`.
pub struct StreamCallbacks {
    pub on_stdout: Box<dyn FnMut(&str) + Send + 'static>,
    pub on_stderr: Box<dyn FnMut(&str) + Send + 'static>,
    pub on_exit: Box<dyn FnMut(CommandExit) + Send + 'static>,
}

/// Handle for a live streamed process group. Dropping it cancels and reaps.
pub struct ProcessHandle {
    pid: u32,
    pgid: u32,
    cancel: CancelToken,
    monitor: Option<JoinHandle<()>>,
    readers: Vec<JoinHandle<()>>,
    exit: Arc<Mutex<Option<CommandExit>>>,
    on_exit: Option<Box<dyn FnMut(CommandExit) + Send + 'static>>,
    exit_delivered: bool,
}

impl std::fmt::Debug for ProcessHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProcessHandle")
            .field("pid", &self.pid)
            .field("pgid", &self.pgid)
            .field("cancel", &self.cancel)
            .field("exit", &self.exit)
            .finish_non_exhaustive()
    }
}

impl ProcessHandle {
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.pid
    }

    #[must_use]
    pub fn pgid(&self) -> u32 {
        self.pgid
    }

    /// Request cancellation of the whole process group (idempotent).
    pub fn cancel(&mut self) -> Result<(), TestError> {
        self.cancel.cancel();
        Ok(())
    }

    /// Join the monitor and reader threads, deliver `on_exit` once and return
    /// the leader's exit. Subsequent calls return the cached exit.
    pub fn wait(&mut self) -> Result<CommandExit, TestError> {
        if let Some(monitor) = self.monitor.take() {
            monitor
                .join()
                .map_err(|_| TestError::Io(std::io::Error::other("process monitor panicked")))?;
        }
        for reader in self.readers.drain(..) {
            // A reader only panics when a callback panics; the monitor's
            // recorded exit remains authoritative.
            let _ = reader.join();
        }
        let exit = self
            .exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or(CommandExit { exit_code: None });
        if !self.exit_delivered {
            self.exit_delivered = true;
            if let Some(mut on_exit) = self.on_exit.take() {
                on_exit(exit);
            }
        }
        Ok(exit)
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // Never leave a test process group behind: cancel, then reap.
        self.cancel.cancel();
        let _ = self.wait();
    }
}

/// Process-group runner with configurable grace and output bounds.
#[derive(Debug, Clone)]
pub struct ProcessRunner {
    pub grace: Duration,
    pub output_limit: usize,
}

impl Default for ProcessRunner {
    fn default() -> Self {
        Self {
            grace: DEFAULT_GRACE,
            output_limit: DEFAULT_OUTPUT_LIMIT,
        }
    }
}

impl CommandRunner for ProcessRunner {
    fn capture(
        &self,
        command: &TestCommand,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError> {
        self.run_capture(command, cancel)
    }
}

impl ProcessRunner {
    /// Spawn `command` in its own process group and capture bounded stdout and
    /// stderr until the leader exits or `cancel` terminates the group.
    pub fn run_capture(
        &self,
        command: &TestCommand,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError> {
        if cancel.cancelled() {
            return Err(TestError::Cancelled);
        }
        let stdout = Arc::new(Mutex::new(OutputCollector::new(self.output_limit)));
        let stderr = Arc::new(Mutex::new(OutputCollector::new(self.output_limit)));
        let stdout_collector = Arc::clone(&stdout);
        let stderr_collector = Arc::clone(&stderr);
        let stdout_more = Arc::new(AtomicBool::new(false));
        let stderr_more = Arc::new(AtomicBool::new(false));
        let mut handle = self.stream_with_truncation_flag(
            command,
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    let mut collector = stdout_collector
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    collector.push(chunk);
                }),
                on_stderr: Box::new(move |chunk| {
                    let mut collector = stderr_collector
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    collector.push(chunk);
                }),
                on_exit: Box::new(|_| {}),
            },
            cancel,
            Some((Arc::clone(&stdout_more), Arc::clone(&stderr_more))),
        )?;
        let exit = handle.wait()?;
        let stdout = stdout
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .finish(stdout_more.load(Ordering::SeqCst));
        let stderr = stderr
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .finish(stderr_more.load(Ordering::SeqCst));
        Ok(CommandOutput {
            stdout: stdout.text,
            stderr: stderr.text,
            exit_code: exit.exit_code,
            truncated: stdout.truncated || stderr.truncated,
        })
    }

    /// Spawn `command` in its own process group and stream bounded output
    /// events through `callbacks` until the leader exits or `cancel`
    /// terminates the group.
    pub fn stream(
        &self,
        command: &TestCommand,
        callbacks: StreamCallbacks,
        cancel: &CancelToken,
    ) -> Result<ProcessHandle, TestError> {
        self.stream_with_truncation_flag(command, callbacks, cancel, None)
    }

    fn stream_with_truncation_flag(
        &self,
        command: &TestCommand,
        callbacks: StreamCallbacks,
        cancel: &CancelToken,
        more_flags: Option<(Arc<AtomicBool>, Arc<AtomicBool>)>,
    ) -> Result<ProcessHandle, TestError> {
        if cancel.cancelled() {
            return Err(TestError::Cancelled);
        }
        let cwd = command.cwd.canonicalize()?;
        let mut spawn = Command::new(&command.program);
        spawn
            .args(&command.args)
            .current_dir(&cwd)
            .envs(command.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = spawn.spawn()?;
        let pid = child.id();
        let pgid = pid;

        let exit = Arc::new(Mutex::new(None));
        let monitor_cancel = cancel.clone();
        let monitor_exit = Arc::clone(&exit);
        let grace = self.grace;
        let limit = self.output_limit;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let monitor = thread::spawn(move || {
            monitor_loop(&mut child, pgid, monitor_cancel, grace, monitor_exit);
        });

        let mut readers = Vec::new();
        let mut on_stdout = callbacks.on_stdout;
        let mut on_stderr = callbacks.on_stderr;
        let stdout_more = more_flags.as_ref().map(|(flag, _)| Arc::clone(flag));
        let stderr_more = more_flags.as_ref().map(|(_, flag)| Arc::clone(flag));
        if let Some(pipe) = stdout {
            readers.push(thread::spawn(move || {
                pipe_reader(pipe, &mut on_stdout, limit, stdout_more.as_deref())
            }));
        }
        if let Some(pipe) = stderr {
            readers.push(thread::spawn(move || {
                pipe_reader(pipe, &mut on_stderr, limit, stderr_more.as_deref())
            }));
        }

        Ok(ProcessHandle {
            pid,
            pgid,
            cancel: cancel.clone(),
            monitor: Some(monitor),
            readers,
            exit,
            on_exit: Some(callbacks.on_exit),
            exit_delivered: false,
        })
    }
}

fn monitor_loop(
    child: &mut Child,
    pgid: u32,
    cancel: CancelToken,
    grace: Duration,
    exit: Arc<Mutex<Option<CommandExit>>>,
) {
    let mut kill_deadline: Option<Instant> = None;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut guard = exit.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some(CommandExit {
                    exit_code: status.code(),
                });
                return;
            }
            Ok(None) => {}
            Err(_) => {
                let mut guard = exit.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard = Some(CommandExit { exit_code: None });
                return;
            }
        }
        if cancel.cancelled() && kill_deadline.is_none() {
            let _ = signal_group(pgid, Signal::SIGTERM);
            kill_deadline = Some(Instant::now() + grace);
        } else if let Some(deadline) = kill_deadline
            && Instant::now() >= deadline
        {
            // Explicit kill path: the group is already SIGTERM'd, so
            // escalate once per poll until the leader is reaped.
            let _ = signal_group(pgid, Signal::SIGKILL);
            let _ = child.kill();
            kill_deadline = Some(Instant::now() + KILL_GRACE);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

fn signal_group(pgid: u32, signal: Signal) -> Result<(), TestError> {
    let Ok(raw) = i32::try_from(pgid) else {
        return Err(TestError::Signal(format!(
            "process group {pgid} is out of range"
        )));
    };
    if raw <= 1 {
        return Err(TestError::Signal(format!(
            "refusing to signal process group {pgid}"
        )));
    }
    match killpg(Pid::from_raw(raw), signal) {
        Ok(()) => Ok(()),
        Err(Errno::ESRCH) => Ok(()),
        Err(error) => Err(TestError::Signal(error.to_string())),
    }
}

struct OutputCollector {
    limit: usize,
    bytes: Vec<u8>,
    truncated: bool,
}

struct CollectedOutput {
    text: String,
    truncated: bool,
}

impl OutputCollector {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            bytes: Vec::new(),
            truncated: false,
        }
    }

    fn push(&mut self, chunk: &str) {
        if self.truncated {
            return;
        }
        let remaining = self.limit.saturating_sub(self.bytes.len());
        let bytes = chunk.as_bytes();
        if bytes.len() <= remaining {
            self.bytes.extend_from_slice(bytes);
        } else {
            self.bytes.extend_from_slice(&bytes[..remaining]);
            self.truncated = true;
        }
    }

    fn finish(&self, reader_saw_more: bool) -> CollectedOutput {
        let truncated = self.truncated || reader_saw_more;
        let mut text = String::from_utf8_lossy(&self.bytes).into_owned();
        if truncated {
            text.push('\n');
            text.push_str(TRUNCATION_MARKER);
        }
        CollectedOutput { text, truncated }
    }
}

fn pipe_reader<R: Read, F: FnMut(&str)>(
    mut reader: R,
    on_chunk: &mut F,
    limit: usize,
    more: Option<&AtomicBool>,
) {
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let mut delivered = 0usize;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                if delivered >= limit {
                    // Keep draining so the child never blocks on a full pipe,
                    // but record that data was dropped past the cap.
                    if let Some(more) = more {
                        more.store(true, Ordering::SeqCst);
                    }
                    continue;
                }
                let remaining = limit - delivered;
                let take = n.min(remaining);
                delivered += take;
                if take < n {
                    // The read carried more than the cap allowed and the
                    // tail was dropped: mark truncation even if EOF follows.
                    if let Some(more) = more {
                        more.store(true, Ordering::SeqCst);
                    }
                }
                let text = String::from_utf8_lossy(&buffer[..take]);
                on_chunk(&text);
            }
            Err(_) => break,
        }
    }
}
