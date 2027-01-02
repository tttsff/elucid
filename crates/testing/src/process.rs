//! Unix process-group runner for test commands.
//!
//! Each command spawns in its own process group (`process_group(0)`) with the
//! command cwd and an inherited environment plus explicit `env` entries — the
//! active run session's `ENGINE_SESSION_ID`/preview/OTLP environment is never
//! injected, and no shell interpolation is used. Cancellation sends SIGTERM to
//! the group, waits a bounded grace window, then escalates to SIGKILL. Output
//! streams on UTF-8 scalar boundaries; capture keeps at most the last
//! `output_limit` bytes per stream (the spec's bounded tail, since failure
//! summaries and reporter output land at the END) with an explicit truncation
//! marker before the retained tail. Readers keep draining so the child never
//! blocks on a full pipe. These are the repository's process-group safety
//! patterns, without the run-session readiness/node supervisor.
//!
//! `ProcessReport` carries the non-fatal observations (bounded-stream
//! truncation, reader I/O errors, signal/kill errors, and a termination that
//! could not remove the process) so callers can report them instead of
//! treating a broken run as green.

use crate::model::TestCommand;
use crate::provider::{CommandRunner, TestError};
#[cfg(unix)]
use nix::errno::Errno;
#[cfg(unix)]
use nix::sys::signal::{Signal, killpg};
#[cfg(unix)]
use nix::unistd::Pid;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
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

/// Which pipe a read error came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStream {
    Stdout,
    Stderr,
}

/// One reader I/O failure observed while draining a command pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamReadError {
    pub stream: ProcessStream,
    pub message: String,
}

/// Process-level observations for one completed command. `termination_failed`
/// means the escalation could not remove the process group, so waiting
/// returned promptly without joining survivor-held reader threads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcessReport {
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub reader_errors: Vec<StreamReadError>,
    pub kill_errors: Vec<String>,
    pub termination_failed: bool,
}

/// Exit plus the process report for one completed command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOutcome {
    pub exit: CommandExit,
    pub report: ProcessReport,
}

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

/// Streaming callbacks for `ProcessRunner::stream` and
/// `ProcessRunner::stream_unbounded`. Each callback receives chunks of at
/// most `CHUNK_BYTES` complete UTF-8 scalars. `stream` additionally bounds
/// delivered bytes by the runner's `output_limit`; `stream_unbounded`
/// delivers everything and lets the caller retain its own tail.
pub struct StreamCallbacks {
    pub on_stdout: Box<dyn FnMut(&str) + Send + 'static>,
    pub on_stderr: Box<dyn FnMut(&str) + Send + 'static>,
    pub on_exit: Box<dyn FnMut(CommandExit) + Send + 'static>,
}

type SignalFn = Arc<dyn Fn(u32, Signal) -> Result<(), TestError> + Send + Sync>;
type KillFn = Arc<dyn Fn(&mut Child) -> Result<(), TestError> + Send + Sync>;

/// Injectable terminate/escalate implementation. Production uses process-group
/// signals; unit tests replace it with deterministic failures.
#[derive(Clone)]
struct Terminator {
    signal: SignalFn,
    kill: KillFn,
    kill_grace: Duration,
}

impl Terminator {
    fn production() -> Self {
        Self {
            signal: Arc::new(signal_group),
            kill: Arc::new(|child| child.kill().map_err(TestError::Io)),
            kill_grace: KILL_GRACE,
        }
    }
}

/// Handle for a live streamed process group. Dropping it cancels and reaps.
pub struct ProcessHandle {
    pid: u32,
    pgid: u32,
    cancel: CancelToken,
    monitor: Option<JoinHandle<()>>,
    readers: Vec<JoinHandle<()>>,
    exit: Arc<Mutex<Option<CommandExit>>>,
    report: Arc<Mutex<ProcessReport>>,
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
        Ok(self.wait_outcome()?.exit)
    }

    /// Like `wait`, but also returns truncation, reader and termination
    /// observations. When escalation could not remove the survivor group the
    /// reader threads are detached rather than joined and this returns
    /// promptly.
    pub fn wait_outcome(&mut self) -> Result<ProcessOutcome, TestError> {
        if let Some(monitor) = self.monitor.take() {
            monitor
                .join()
                .map_err(|_| TestError::Io(std::io::Error::other("process monitor panicked")))?;
        }
        let termination_failed = self
            .report
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .termination_failed;
        if termination_failed {
            // A survivor may hold the pipe open forever; do not block the
            // caller. Detach the reader handles.
            self.readers.clear();
        } else {
            for reader in self.readers.drain(..) {
                // A reader only panics when a callback panics; the monitor's
                // recorded exit remains authoritative.
                let _ = reader.join();
            }
        }
        let exit = self
            .exit
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .unwrap_or(CommandExit { exit_code: None });
        let report = self
            .report
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if !self.exit_delivered {
            self.exit_delivered = true;
            if let Some(mut on_exit) = self.on_exit.take() {
                on_exit(exit);
            }
        }
        Ok(ProcessOutcome { exit, report })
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
        self.run_capture_outcome(command, cancel)
            .map(|(output, _report)| output)
    }

    /// Capture plus the process report. Reader I/O errors, signal/kill errors
    /// and an unremovable process are returned as errors so discovery never
    /// treats incomplete tool output as a catalog.
    pub fn run_capture_outcome(
        &self,
        command: &TestCommand,
        cancel: &CancelToken,
    ) -> Result<(CommandOutput, ProcessReport), TestError> {
        if cancel.cancelled() {
            return Err(TestError::Cancelled);
        }
        let stdout = Arc::new(Mutex::new(OutputCollector::new(self.output_limit)));
        let stderr = Arc::new(Mutex::new(OutputCollector::new(self.output_limit)));
        let stdout_collector = Arc::clone(&stdout);
        let stderr_collector = Arc::clone(&stderr);
        let mut handle = self.spawn(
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
            None,
            Terminator::production(),
        )?;
        let outcome = handle.wait_outcome()?;
        let stdout = stdout
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .finish();
        let stderr = stderr
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .finish();
        let mut report = outcome.report;
        report.stdout_truncated |= stdout.truncated;
        report.stderr_truncated |= stderr.truncated;
        validate_capture_report(&report)?;
        Ok((
            CommandOutput {
                stdout: stdout.text,
                stderr: stderr.text,
                exit_code: outcome.exit.exit_code,
                truncated: stdout.truncated || stderr.truncated,
            },
            report,
        ))
    }

    /// Spawn `command` in its own process group and stream bounded output
    /// events through `callbacks` until the leader exits or `cancel`
    /// terminates the group. The returned handle's `wait_outcome` reports
    /// whether either stream was capped.
    pub fn stream(
        &self,
        command: &TestCommand,
        callbacks: StreamCallbacks,
        cancel: &CancelToken,
    ) -> Result<ProcessHandle, TestError> {
        self.spawn(
            command,
            callbacks,
            cancel,
            Some(self.output_limit),
            Terminator::production(),
        )
    }

    /// Spawn and deliver every chunk without a runner-side byte cap. The
    /// Test Service uses this to retain its own exact UTF-8-safe per-run tail.
    pub fn stream_unbounded(
        &self,
        command: &TestCommand,
        callbacks: StreamCallbacks,
        cancel: &CancelToken,
    ) -> Result<ProcessHandle, TestError> {
        self.spawn(command, callbacks, cancel, None, Terminator::production())
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn(
        &self,
        command: &TestCommand,
        callbacks: StreamCallbacks,
        cancel: &CancelToken,
        event_limit: Option<usize>,
        terminator: Terminator,
    ) -> Result<ProcessHandle, TestError> {
        if cancel.cancelled() {
            return Err(TestError::Cancelled);
        }
        let cwd = command.cwd.canonicalize()?;
        let mut spawn = engine_env::command(&command.program);
        spawn
            .args(&command.args)
            .current_dir(&cwd)
            .envs(command.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        spawn.process_group(0);
        let mut child = spawn.spawn()?;
        let pid = child.id();
        let pgid = pid;

        let exit = Arc::new(Mutex::new(None));
        let report = Arc::new(Mutex::new(ProcessReport::default()));
        let monitor_cancel = cancel.clone();
        let handle_token = CancelToken::new();
        let monitor_token = handle_token.clone();
        let monitor_exit = Arc::clone(&exit);
        let monitor_report = Arc::clone(&report);
        let grace = self.grace;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let monitor = thread::spawn(move || {
            monitor_loop(
                &mut child,
                pgid,
                monitor_cancel,
                monitor_token,
                grace,
                terminator,
                monitor_exit,
                monitor_report,
            );
        });

        let mut readers = Vec::new();
        let mut on_stdout = callbacks.on_stdout;
        let mut on_stderr = callbacks.on_stderr;
        if let Some(pipe) = stdout {
            let reader_report = Arc::clone(&report);
            readers.push(thread::spawn(move || {
                pipe_reader(
                    pipe,
                    &mut on_stdout,
                    ProcessStream::Stdout,
                    event_limit,
                    reader_report,
                )
            }));
        }
        if let Some(pipe) = stderr {
            let reader_report = Arc::clone(&report);
            readers.push(thread::spawn(move || {
                pipe_reader(
                    pipe,
                    &mut on_stderr,
                    ProcessStream::Stderr,
                    event_limit,
                    reader_report,
                )
            }));
        }

        Ok(ProcessHandle {
            pid,
            pgid,
            cancel: handle_token,
            monitor: Some(monitor),
            readers,
            exit,
            report,
            on_exit: Some(callbacks.on_exit),
            exit_delivered: false,
        })
    }
}

/// Capture must never treat incomplete or uncleaned command output as a
/// successful result. Bounded truncation flags are not errors; reader I/O,
/// signal/kill failures and an unremovable process are.
fn validate_capture_report(report: &ProcessReport) -> Result<(), TestError> {
    if !report.reader_errors.is_empty() {
        let streams = report
            .reader_errors
            .iter()
            .map(|error| {
                format!(
                    "{}: {}",
                    match error.stream {
                        ProcessStream::Stdout => "stdout",
                        ProcessStream::Stderr => "stderr",
                    },
                    error.message
                )
            })
            .collect::<Vec<_>>()
            .join("; ");
        return Err(TestError::Io(std::io::Error::other(format!(
            "test command output could not be read completely: {streams}"
        ))));
    }
    if report.termination_failed {
        return Err(TestError::Signal(
            "the process group could not be terminated".to_owned(),
        ));
    }
    if !report.kill_errors.is_empty() {
        return Err(TestError::Signal(report.kill_errors.join("; ")));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn monitor_loop(
    child: &mut Child,
    pgid: u32,
    external: CancelToken,
    handle_token: CancelToken,
    grace: Duration,
    terminator: Terminator,
    exit: Arc<Mutex<Option<CommandExit>>>,
    report: Arc<Mutex<ProcessReport>>,
) {
    let mut phase = KillPhase::None;
    let mut exit_recorded = false;
    loop {
        if !exit_recorded {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let mut guard = exit.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    *guard = Some(CommandExit {
                        exit_code: status.code(),
                    });
                    exit_recorded = true;
                }
                Ok(None) => {}
                Err(_) => {
                    let mut guard = exit.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    *guard = Some(CommandExit { exit_code: None });
                    exit_recorded = true;
                }
            }
        }
        let group_alive = group_exists(pgid);
        if exit_recorded {
            // The leader is gone. A descendant that survived it keeps the
            // process group (and possibly the stdout/stderr pipes) alive, so
            // the runner must reap the whole group rather than returning at
            // leader exit. Even a normally exited command must not leave
            // orphan descendants behind.
            if !group_alive {
                return;
            }
        } else if !group_alive {
            // Only possible if the leader was reaped by another path; wait
            // for try_wait to report it.
        }
        match phase {
            KillPhase::None => {
                let cancelled = external.cancelled() || handle_token.cancelled();
                if exit_recorded || cancelled {
                    if let Err(error) = (terminator.signal)(pgid, Signal::SIGTERM) {
                        report
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .kill_errors
                            .push(format!("SIGTERM failed: {error}"));
                    }
                    phase = KillPhase::Terminating {
                        deadline: Instant::now() + grace,
                    };
                }
            }
            KillPhase::Terminating { deadline } if Instant::now() >= deadline => {
                let mut errors = Vec::new();
                if let Err(error) = (terminator.signal)(pgid, Signal::SIGKILL) {
                    errors.push(format!("SIGKILL failed: {error}"));
                }
                if !exit_recorded
                    && let Err(error) = (terminator.kill)(child)
                    && child.try_wait().ok().flatten().is_none()
                {
                    errors.push(format!("child kill failed: {error}"));
                }
                if !errors.is_empty() {
                    let mut guard = report
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    guard.kill_errors.extend(errors);
                }
                phase = KillPhase::Escalated {
                    deadline: Instant::now() + terminator.kill_grace,
                };
            }
            KillPhase::Escalated { deadline } if Instant::now() >= deadline => {
                if !exit_recorded || group_exists(pgid) {
                    report
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .termination_failed = true;
                }
                return;
            }
            _ => {}
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(unix)]
fn group_exists(pgid: u32) -> bool {
    let Ok(raw) = i32::try_from(pgid) else {
        return false;
    };
    if raw <= 1 {
        return false;
    }
    match killpg(Pid::from_raw(raw), None::<Signal>) {
        Ok(()) => true,
        Err(Errno::ESRCH) => false,
        Err(_) => true,
    }
}

enum KillPhase {
    None,
    Terminating { deadline: Instant },
    Escalated { deadline: Instant },
}

#[cfg(unix)]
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
    bytes: std::collections::VecDeque<u8>,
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
            bytes: std::collections::VecDeque::new(),
            truncated: false,
        }
    }

    /// Retain the last `limit` bytes (the spec's bounded tail per run): older
    /// bytes are dropped from the front once the window is full, and the
    /// `truncated` flag records that the stream exceeded the cap. A partial
    /// leading UTF-8 sequence is never retained.
    fn push(&mut self, chunk: &str) {
        let bytes = chunk.as_bytes();
        if bytes.len() >= self.limit {
            self.bytes.clear();
            let mut start = bytes.len() - self.limit;
            while start < bytes.len() && !chunk.is_char_boundary(start) {
                start += 1;
            }
            self.bytes.extend(bytes[start..].iter().copied());
            self.truncated =
                self.truncated || bytes.len() > self.limit || start > bytes.len() - self.limit;
            return;
        }
        self.bytes.extend(bytes.iter().copied());
        let excess = self.bytes.len().saturating_sub(self.limit);
        if excess > 0 {
            self.bytes.drain(..excess);
            while self
                .bytes
                .front()
                .is_some_and(|byte| (byte & 0b1100_0000) == 0b1000_0000)
            {
                self.bytes.pop_front();
            }
            self.truncated = true;
        }
    }

    fn finish(&self) -> CollectedOutput {
        let tail_bytes: Vec<u8> = self.bytes.iter().copied().collect();
        let tail = String::from_utf8_lossy(&tail_bytes).into_owned();
        let text = if self.truncated {
            format!("{TRUNCATION_MARKER}\n{tail}")
        } else {
            tail
        };
        CollectedOutput {
            text,
            truncated: self.truncated,
        }
    }
}

fn pipe_reader<R: Read, F: FnMut(&str)>(
    mut reader: R,
    on_chunk: &mut F,
    stream: ProcessStream,
    delivery_limit: Option<usize>,
    report: Arc<Mutex<ProcessReport>>,
) {
    let mut buffer = vec![0u8; CHUNK_BYTES];
    let mut pending: Vec<u8> = Vec::new();
    let mut delivered = 0usize;
    let mut exceeded = false;
    let mut read_error: Option<String> = None;
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend_from_slice(&buffer[..n]);
                process_pending_text(
                    &mut pending,
                    on_chunk,
                    delivery_limit,
                    &mut delivered,
                    &mut exceeded,
                );
            }
            Err(error) => {
                read_error = Some(error.to_string());
                break;
            }
        }
    }
    flush_pending_text(
        &mut pending,
        on_chunk,
        delivery_limit,
        &mut delivered,
        &mut exceeded,
    );
    let mut guard = report
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match stream {
        ProcessStream::Stdout => guard.stdout_truncated |= exceeded,
        ProcessStream::Stderr => guard.stderr_truncated |= exceeded,
    }
    if let Some(message) = read_error {
        guard
            .reader_errors
            .push(StreamReadError { stream, message });
    }
}

/// Emit every complete UTF-8 scalar available in `pending`, keeping an
/// incomplete trailing sequence for the next read. Invalid byte sequences are
/// replaced with U+FFFD (the same lossy behavior as before) without ever
/// splitting a valid scalar across chunks.
fn process_pending_text<F: FnMut(&str)>(
    pending: &mut Vec<u8>,
    on_chunk: &mut F,
    delivery_limit: Option<usize>,
    delivered: &mut usize,
    exceeded: &mut bool,
) {
    loop {
        match std::str::from_utf8(pending) {
            Ok(text) => {
                deliver_text(text, on_chunk, delivery_limit, delivered, exceeded);
                pending.clear();
                break;
            }
            Err(error) => {
                let valid = error.valid_up_to();
                if valid > 0 {
                    let text = std::str::from_utf8(&pending[..valid])
                        .expect("valid prefix checked by from_utf8");
                    deliver_text(text, on_chunk, delivery_limit, delivered, exceeded);
                    pending.drain(..valid);
                    continue;
                }
                if let Some(length) = error.error_len() {
                    pending.drain(..length);
                    deliver_text("\u{FFFD}", on_chunk, delivery_limit, delivered, exceeded);
                    continue;
                }
                // Incomplete multi-byte sequence at the end: wait for more.
                break;
            }
        }
    }
}

/// At EOF an incomplete trailing sequence is flushed lossily, never dropped
/// silently.
fn flush_pending_text<F: FnMut(&str)>(
    pending: &mut Vec<u8>,
    on_chunk: &mut F,
    delivery_limit: Option<usize>,
    delivered: &mut usize,
    exceeded: &mut bool,
) {
    if pending.is_empty() {
        return;
    }
    let text = String::from_utf8_lossy(pending).into_owned();
    pending.clear();
    deliver_text(&text, on_chunk, delivery_limit, delivered, exceeded);
}

fn deliver_text<F: FnMut(&str)>(
    text: &str,
    on_chunk: &mut F,
    delivery_limit: Option<usize>,
    delivered: &mut usize,
    exceeded: &mut bool,
) {
    let mut offset = 0usize;
    while offset < text.len() {
        let mut end = (offset + CHUNK_BYTES).min(text.len());
        while end > offset && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end == offset {
            break;
        }
        let piece = &text[offset..end];
        offset = end;
        match delivery_limit {
            None => on_chunk(piece),
            Some(limit) => {
                if *exceeded {
                    continue;
                }
                if *delivered >= limit {
                    *exceeded = true;
                    continue;
                }
                let remaining = limit - *delivered;
                if piece.len() <= remaining {
                    *delivered += piece.len();
                    on_chunk(piece);
                } else {
                    let mut cut = remaining;
                    while cut > 0 && !piece.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    if cut > 0 {
                        on_chunk(&piece[..cut]);
                    }
                    *delivered += cut;
                    *exceeded = true;
                }
            }
        }
    }
}

#[cfg(not(unix))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::upper_case_acronyms)]
enum Signal {
    SIGTERM,
    SIGKILL,
}

#[cfg(not(unix))]
fn group_exists(_pgid: u32) -> bool {
    false
}

#[cfg(not(unix))]
fn signal_group(pgid: u32, _signal: Signal) -> Result<(), TestError> {
    let _ = engine_env::command("taskkill")
        .args(["/PID", &pgid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io;

    struct ScriptedReader {
        chunks: VecDeque<Result<Vec<u8>, io::Error>>,
    }

    impl Read for ScriptedReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            match self.chunks.pop_front() {
                Some(Ok(bytes)) => {
                    let take = bytes.len().min(buffer.len());
                    buffer[..take].copy_from_slice(&bytes[..take]);
                    if take < bytes.len() {
                        // Keep the remainder for the next read; tests keep
                        // chunks smaller than the read buffer.
                        let _ = bytes;
                    }
                    Ok(take)
                }
                Some(Err(error)) => Err(error),
                None => Ok(0),
            }
        }
    }

    fn report() -> Arc<Mutex<ProcessReport>> {
        Arc::new(Mutex::new(ProcessReport::default()))
    }

    #[test]
    fn reader_never_splits_a_utf8_scalar_between_chunks() {
        let mut reader = ScriptedReader {
            chunks: vec![
                Ok(vec![0xE2]),
                Ok(vec![0x82, 0xAC]),
                Ok(" ok".as_bytes().to_vec()),
            ]
            .into(),
        };
        let mut chunks = Vec::new();
        pipe_reader(
            &mut reader,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stdout,
            None,
            report(),
        );
        assert_eq!(chunks, vec!["€".to_owned(), " ok".to_owned()]);
    }

    #[test]
    fn reader_flushes_an_incomplete_final_sequence_lossily() {
        let mut reader = ScriptedReader {
            chunks: vec![Ok(vec![b'a', 0xE2, 0x82])].into(),
        };
        let mut chunks = Vec::new();
        pipe_reader(
            &mut reader,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stdout,
            None,
            report(),
        );
        let joined = chunks.concat();
        assert_eq!(joined, "a\u{FFFD}");
    }

    #[test]
    fn reader_records_io_errors_per_stream() {
        let mut reader = ScriptedReader {
            chunks: vec![Ok(b"before".to_vec()), Err(io::Error::other("pipe broke"))].into(),
        };
        let mut chunks = Vec::new();
        let report = report();
        pipe_reader(
            &mut reader,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stderr,
            None,
            Arc::clone(&report),
        );
        assert_eq!(chunks.concat(), "before");
        let report = report.lock().unwrap();
        assert_eq!(
            report.reader_errors,
            vec![StreamReadError {
                stream: ProcessStream::Stderr,
                message: "pipe broke".to_owned(),
            }]
        );
    }

    #[test]
    fn bounded_reader_marks_truncation_and_exact_limit_is_not_truncated() {
        let mut exact = ScriptedReader {
            chunks: vec![Ok(b"abcd".to_vec())].into(),
        };
        let report_exact = report();
        let mut delivered = Vec::new();
        pipe_reader(
            &mut exact,
            &mut |chunk| delivered.push(chunk.to_owned()),
            ProcessStream::Stdout,
            Some(4),
            Arc::clone(&report_exact),
        );
        assert_eq!(delivered, vec!["abcd".to_owned()]);
        assert!(!report_exact.lock().unwrap().stdout_truncated);

        let mut over = ScriptedReader {
            chunks: vec![Ok(b"abcdef".to_vec())].into(),
        };
        let report_over = report();
        let mut chunks = Vec::new();
        pipe_reader(
            &mut over,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stdout,
            Some(4),
            Arc::clone(&report_over),
        );
        assert_eq!(chunks.concat(), "abcd");
        assert!(report_over.lock().unwrap().stdout_truncated);
    }

    #[test]
    fn bounded_reader_cuts_on_a_utf8_boundary() {
        let mut reader = ScriptedReader {
            chunks: vec![Ok("a€z".as_bytes().to_vec())].into(),
        };
        let report = report();
        let mut chunks = Vec::new();
        pipe_reader(
            &mut reader,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stdout,
            Some(2),
            Arc::clone(&report),
        );
        // "€" is three bytes; a two-byte budget retains only "a".
        assert_eq!(chunks.concat(), "a");
        assert!(report.lock().unwrap().stdout_truncated);
    }

    #[test]
    fn bounded_reader_never_skips_a_non_fitting_scalar_and_resumes() {
        let mut reader = ScriptedReader {
            chunks: vec![
                Ok(b"abc".to_vec()),
                Ok("€".as_bytes().to_vec()),
                Ok(b"z".to_vec()),
            ]
            .into(),
        };
        let report = report();
        let mut chunks = Vec::new();
        pipe_reader(
            &mut reader,
            &mut |chunk| chunks.push(chunk.to_owned()),
            ProcessStream::Stdout,
            Some(4),
            Arc::clone(&report),
        );
        // The 3-byte scalar does not fit in the one remaining byte; the
        // stream stops contiguously and must not later emit the following
        // "z" into the leftover slot.
        assert_eq!(chunks.concat(), "abc");
        assert!(report.lock().unwrap().stdout_truncated);
    }

    #[test]
    fn injected_kill_failure_is_reported_and_unremovable_process_terminates_wait_promptly() {
        use crate::model::TestCommand;
        use std::ffi::OsString;

        let runner = ProcessRunner {
            grace: Duration::from_millis(10),
            output_limit: 1024,
        };
        let cancel = CancelToken::new();
        let command = TestCommand {
            program: OsString::from("/bin/sh"),
            args: vec![OsString::from("-c"), OsString::from("sleep 30")],
            cwd: std::env::current_dir().unwrap(),
            env: Vec::new(),
        };
        let signal: SignalFn = Arc::new(|_, _| Err(TestError::Signal("injected".to_owned())));
        let kill: KillFn = Arc::new(|_| Err(TestError::Signal("injected".to_owned())));
        let terminator = Terminator {
            signal,
            kill,
            kill_grace: Duration::from_millis(10),
        };
        let mut handle = runner
            .spawn(
                &command,
                StreamCallbacks {
                    on_stdout: Box::new(|_| {}),
                    on_stderr: Box::new(|_| {}),
                    on_exit: Box::new(|_| {}),
                },
                &cancel,
                None,
                terminator,
            )
            .expect("spawn");
        cancel.cancel();
        let started = Instant::now();
        let outcome = handle.wait_outcome().expect("wait returns");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(outcome.report.termination_failed);
        assert!(outcome.exit.exit_code.is_none());
        assert!(!outcome.report.kill_errors.is_empty());
        // Clean up the deliberately unkilled process group.
        let _ = signal_group(handle.pgid(), Signal::SIGKILL);
    }

    #[test]
    fn capture_report_validation_surfaces_reader_and_termination_errors() {
        assert!(validate_capture_report(&ProcessReport::default()).is_ok());
        let reader_error = ProcessReport {
            reader_errors: vec![StreamReadError {
                stream: ProcessStream::Stdout,
                message: "broken pipe".to_owned(),
            }],
            ..ProcessReport::default()
        };
        assert!(matches!(
            validate_capture_report(&reader_error),
            Err(TestError::Io(_))
        ));
        let termination_error = ProcessReport {
            termination_failed: true,
            ..ProcessReport::default()
        };
        assert!(matches!(
            validate_capture_report(&termination_error),
            Err(TestError::Signal(_))
        ));
        let kill_error = ProcessReport {
            kill_errors: vec!["SIGKILL failed".to_owned()],
            ..ProcessReport::default()
        };
        assert!(matches!(
            validate_capture_report(&kill_error),
            Err(TestError::Signal(_))
        ));
    }
}
