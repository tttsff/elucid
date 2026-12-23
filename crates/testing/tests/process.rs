use engine_testing::model::TestCommand;
use engine_testing::process::{CancelToken, ProcessRunner, StreamCallbacks, TRUNCATION_MARKER};
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill as nix_kill, killpg};
use nix::unistd::Pid;
use std::env;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn command(program: &str, args: &[&str], env: Vec<(&str, &str)>) -> TestCommand {
    TestCommand {
        program: OsString::from(program),
        args: args.iter().map(|arg| OsString::from(*arg)).collect(),
        cwd: env::current_dir().expect("current dir"),
        env: env
            .into_iter()
            .map(|(key, value)| (OsString::from(key), OsString::from(value)))
            .collect(),
    }
}

fn pid_exists(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    match nix_kill(Pid::from_raw(raw), None::<Signal>) {
        Ok(()) => true,
        Err(Errno::ESRCH) => false,
        Err(_) => true,
    }
}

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

fn parse_pid_line(line: &str, prefix: &str) -> Option<u32> {
    line.strip_prefix(prefix)?.parse().ok()
}

#[test]
fn run_capture_delivers_stdout_stderr_and_exit_code() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let output = runner
        .run_capture(
            &command(
                "/bin/sh",
                &["-c", "echo out-1; echo out-2; echo err-1 >&2; exit 3"],
                Vec::new(),
            ),
            &cancel,
        )
        .expect("capture succeeds");
    assert_eq!(output.exit_code, Some(3));
    assert_eq!(output.stdout, "out-1\nout-2\n");
    assert_eq!(output.stderr, "err-1\n");
    assert!(!output.truncated);
}

#[test]
fn run_capture_inherits_environment_and_sets_no_session_env() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let output = runner
        .run_capture(
            &command(
                "/bin/sh",
                &[
                    "-c",
                    "echo custom=${ELUCID_TEST_ENV:-none}; echo session=${ENGINE_SESSION_ID:-none}",
                ],
                vec![("ELUCID_TEST_ENV", "set")],
            ),
            &cancel,
        )
        .expect("capture succeeds");
    assert_eq!(output.exit_code, Some(0));
    assert!(output.stdout.contains("custom=set"));
    assert!(output.stdout.contains("session=none"));
}

#[test]
fn stream_delivers_stdout_stderr_chunks_then_exit() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<(String, String)>();
    let stdout_tx = tx.clone();
    let stderr_tx = tx.clone();
    let exit_tx = tx.clone();
    let mut handle = runner
        .stream(
            &command(
                "/bin/sh",
                &["-c", "echo first; echo second; echo boom >&2; exit 7"],
                Vec::new(),
            ),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    stdout_tx.send(("out".into(), chunk.into())).unwrap()
                }),
                on_stderr: Box::new(move |chunk| {
                    stderr_tx.send(("err".into(), chunk.into())).unwrap()
                }),
                on_exit: Box::new(move |exit| {
                    exit_tx
                        .send(("exit".into(), format!("{:?}", exit.exit_code)))
                        .unwrap()
                }),
            },
            &cancel,
        )
        .expect("stream starts");
    let pid = handle.pid();
    let pgid = handle.pgid();
    assert_eq!(pid, pgid, "leader must be the process group leader");
    let waited = handle.wait().expect("leader is reaped");
    assert_eq!(waited.exit_code, Some(7));
    drop(tx);
    let events: Vec<(String, String)> = rx.iter().collect();
    let stdout: String = events
        .iter()
        .filter(|(kind, _)| kind == "out")
        .map(|(_, chunk)| chunk.as_str())
        .collect();
    let stderr: String = events
        .iter()
        .filter(|(kind, _)| kind == "err")
        .map(|(_, chunk)| chunk.as_str())
        .collect();
    let exit = events.iter().find(|(kind, _)| kind == "exit");
    assert_eq!(stdout, "first\nsecond\n");
    assert_eq!(stderr, "boom\n");
    assert_eq!(exit.map(|(_, value)| value.as_str()), Some("Some(7)"));
}

#[test]
fn cancel_terminates_child_and_grandchild_group_within_grace() {
    let grace = Duration::from_millis(500);
    let runner = ProcessRunner {
        grace,
        output_limit: engine_testing::process::DEFAULT_OUTPUT_LIMIT,
    };
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<String>();
    let line_tx = tx.clone();
    let mut handle = runner
        .stream(
            &command(
                "/bin/sh",
                &["-c", "sleep 300 & echo child=$!; echo leader=$$; wait"],
                Vec::new(),
            ),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    for line in chunk.lines() {
                        line_tx.send(line.to_owned()).unwrap();
                    }
                }),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("stream starts");
    let mut leader = None;
    let mut child = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while leader.is_none() || child.is_none() {
        let line = rx
            .recv_timeout(deadline - Instant::now())
            .expect("leader and child pids are reported");
        if let Some(pid) = parse_pid_line(&line, "leader=") {
            leader = Some(pid);
        } else if let Some(pid) = parse_pid_line(&line, "child=") {
            child = Some(pid);
        }
    }
    let leader = leader.expect("leader pid");
    let child = child.expect("grandchild pid");
    assert_eq!(handle.pgid(), leader);
    assert_ne!(child, leader);
    assert!(pid_exists(child), "grandchild is alive before cancel");

    let started = Instant::now();
    handle.cancel().expect("cancel succeeds");
    let exit = handle.wait().expect("leader is reaped");
    let elapsed = started.elapsed();
    assert_eq!(exit.exit_code, None, "a cancelled run has no exit code");
    assert!(
        !group_exists(leader),
        "process group {leader} must be gone after cancel"
    );
    assert!(
        !pid_exists(child),
        "grandchild {child} must be gone after cancel"
    );
    assert!(
        elapsed < grace + Duration::from_secs(1),
        "cancel completed in {elapsed:?}, within the grace window"
    );
}

#[test]
fn cancellation_is_idempotent() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let mut handle = runner
        .stream(
            &command("/bin/sh", &["-c", "sleep 300"], Vec::new()),
            StreamCallbacks {
                on_stdout: Box::new(|_| {}),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("stream starts");
    handle.cancel().expect("first cancel succeeds");
    handle.cancel().expect("second cancel succeeds");
    handle.cancel().expect("third cancel succeeds");
    let exit = handle.wait().expect("leader is reaped");
    assert_eq!(exit.exit_code, None);
    assert!(!group_exists(handle.pgid()));

    let cancel = CancelToken::new();
    cancel.cancel();
    cancel.cancel();
    let error = runner
        .run_capture(
            &command("/bin/sh", &["-c", "sleep 300"], Vec::new()),
            &cancel,
        )
        .expect_err("an already-cancelled token rejects capture");
    assert!(matches!(error, engine_testing::TestError::Cancelled));
}

#[test]
fn output_beyond_the_limit_is_truncated_with_a_marker() {
    let runner = ProcessRunner {
        grace: Duration::from_secs(2),
        output_limit: 64,
    };
    let cancel = CancelToken::new();
    let output = runner
        .run_capture(
            &command(
                "/bin/sh",
                &[
                    "-c",
                    "i=0; while [ $i -lt 100 ]; do echo 0123456789; i=$((i + 1)); done; echo huge >&2; exit 0",
                ],
                Vec::new(),
            ),
            &cancel,
        )
        .expect("capture succeeds");
    assert_eq!(output.exit_code, Some(0), "the child still runs to exit");
    assert!(output.truncated);
    assert!(
        output.stdout.len() <= 64 + TRUNCATION_MARKER.len() + 1,
        "captured stdout stays bounded: {} bytes",
        output.stdout.len()
    );
    assert!(
        output.stdout.starts_with(TRUNCATION_MARKER),
        "truncation marker must precede the retained tail: {:?}",
        output.stdout
    );
    // 1100 bytes of stdout retain the last 64: line 95's tail ("23456789\n")
    // plus the last five full lines — never the head prefix.
    assert_eq!(
        output.stdout,
        format!(
            "{TRUNCATION_MARKER}\n23456789\n{}",
            "0123456789\n".repeat(5)
        )
    );
    assert_eq!(output.stderr, "huge\n");
}

#[test]
fn output_exactly_at_the_limit_is_not_truncated() {
    let runner = ProcessRunner {
        grace: Duration::from_secs(2),
        output_limit: 64,
    };
    let cancel = CancelToken::new();
    let output = runner
        .run_capture(
            &command("/bin/sh", &["-c", "printf 'x%.0s' $(seq 1 64)"], Vec::new()),
            &cancel,
        )
        .expect("capture succeeds");
    assert_eq!(output.exit_code, Some(0));
    assert!(!output.truncated, "exactly the cap is not over the cap");
    assert_eq!(output.stdout, "x".repeat(64));

    let output = runner
        .run_capture(
            &command("/bin/sh", &["-c", "printf 'x%.0s' $(seq 1 65)"], Vec::new()),
            &cancel,
        )
        .expect("capture succeeds");
    assert!(output.truncated, "one byte over the cap truncates");
    assert_eq!(
        output.stdout,
        format!("{TRUNCATION_MARKER}\n{}", "x".repeat(64))
    );
}

#[test]
fn handle_cancellation_does_not_mutate_the_caller_token() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let mut handle = runner
        .stream(
            &command("/bin/sh", &["-c", "sleep 300"], Vec::new()),
            StreamCallbacks {
                on_stdout: Box::new(|_| {}),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("stream starts");
    handle.cancel().expect("handle cancel succeeds");
    let exit = handle.wait().expect("leader is reaped");
    assert_eq!(exit.exit_code, None);
    assert!(
        !cancel.cancelled(),
        "cancelling via the handle must not flip the caller's token"
    );
    assert!(!group_exists(handle.pgid()));
}

#[test]
fn run_capture_rejects_an_already_cancelled_token() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    cancel.cancel();
    let error = runner
        .run_capture(&command("/bin/true", &[], Vec::new()), &cancel)
        .expect_err("capture must not start");
    assert!(matches!(error, engine_testing::TestError::Cancelled));

    let cancel = CancelToken::new();
    cancel.cancel();
    let error = runner
        .stream(
            &command("/bin/true", &[], Vec::new()),
            StreamCallbacks {
                on_stdout: Box::new(|_| {}),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect_err("stream must not start");
    assert!(matches!(error, engine_testing::TestError::Cancelled));
}

#[test]
fn missing_program_and_cwd_report_io_errors() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let bad = TestCommand {
        program: OsString::from("/definitely/not/a/real/program"),
        args: Vec::new(),
        cwd: PathBuf::from("/definitely/not/a/real/directory"),
        env: Vec::new(),
    };
    let error = runner
        .run_capture(&bad, &cancel)
        .expect_err("capture must fail");
    assert!(matches!(error, engine_testing::TestError::Io(_)));
}

#[test]
fn bounded_stream_reports_truncation_while_unbounded_stream_delivers_the_tail() {
    let script = "i=0; while [ $i -lt 100 ]; do echo 0123456789; i=$((i + 1)); done";
    let runner = ProcessRunner {
        grace: Duration::from_secs(2),
        output_limit: 64,
    };
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<String>();
    let stdout_tx = tx.clone();
    let mut handle = runner
        .stream(
            &command("/bin/sh", &["-c", script], Vec::new()),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    let _ = stdout_tx.send(chunk.to_owned());
                }),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("bounded stream starts");
    let outcome = handle.wait_outcome().expect("bounded stream exits");
    drop(tx);
    let delivered: String = rx.iter().collect();
    assert_eq!(delivered.len(), 64);
    assert!(outcome.report.stdout_truncated);
    assert!(!outcome.report.stderr_truncated);
    assert!(!outcome.report.termination_failed);
    assert_eq!(outcome.exit.exit_code, Some(0));

    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<String>();
    let stdout_tx = tx.clone();
    let mut handle = runner
        .stream_unbounded(
            &command("/bin/sh", &["-c", script], Vec::new()),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    let _ = stdout_tx.send(chunk.to_owned());
                }),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("unbounded stream starts");
    let outcome = handle.wait_outcome().expect("unbounded stream exits");
    drop(tx);
    let delivered: String = rx.iter().collect();
    assert_eq!(delivered, "0123456789\n".repeat(100));
    assert!(!outcome.report.stdout_truncated);
    assert!(!outcome.report.stderr_truncated);
}

#[test]
fn capture_outcome_reports_exact_limit_and_truncation() {
    let runner = ProcessRunner {
        grace: Duration::from_secs(2),
        output_limit: 64,
    };
    let cancel = CancelToken::new();
    let (output, report) = runner
        .run_capture_outcome(
            &command("/bin/sh", &["-c", "printf 'x%.0s' $(seq 1 64)"], Vec::new()),
            &cancel,
        )
        .expect("capture succeeds");
    assert!(!output.truncated);
    assert!(!report.stdout_truncated);
    assert!(!report.stderr_truncated);
    assert_eq!(report.reader_errors.len(), 0);
    assert!(!report.termination_failed);

    let (output, report) = runner
        .run_capture_outcome(
            &command("/bin/sh", &["-c", "printf 'x%.0s' $(seq 1 65)"], Vec::new()),
            &cancel,
        )
        .expect("capture succeeds");
    assert!(output.truncated);
    assert!(report.stdout_truncated);
}

#[test]
fn stream_delivers_a_multibyte_character_split_across_writes_as_valid_utf8() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<String>();
    let stdout_tx = tx.clone();
    let mut handle = runner
        .stream_unbounded(
            &command(
                "/bin/sh",
                &["-c", "printf '\\342'; sleep 0.05; printf '\\202\\254'"],
                Vec::new(),
            ),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    let _ = stdout_tx.send(chunk.to_owned());
                }),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("stream starts");
    let outcome = handle.wait_outcome().expect("stream exits");
    drop(tx);
    let chunks: Vec<String> = rx.iter().collect();
    assert_eq!(chunks.concat(), "€");
    assert!(chunks.iter().all(|chunk| !chunk.contains('\u{FFFD}')));
    assert_eq!(outcome.exit.exit_code, Some(0));
}

#[test]
fn leader_exit_with_a_surviving_child_is_reaped_without_hanging() {
    let runner = ProcessRunner::default();
    let cancel = CancelToken::new();
    let (tx, rx) = mpsc::channel::<String>();
    let stdout_tx = tx.clone();
    let mut handle = runner
        .stream_unbounded(
            &command(
                "/bin/sh",
                &["-c", "sleep 300 & echo child=$!; exit 0"],
                Vec::new(),
            ),
            StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    for line in chunk.lines() {
                        let _ = stdout_tx.send(line.to_owned());
                    }
                }),
                on_stderr: Box::new(|_| {}),
                on_exit: Box::new(|_| {}),
            },
            &cancel,
        )
        .expect("stream starts");
    let pgid = handle.pgid();
    let (outcome_tx, outcome_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let _ = outcome_tx.send(handle.wait_outcome());
    });
    let started = Instant::now();
    let outcome = match outcome_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(outcome) => {
            waiter.join().unwrap();
            outcome.expect("leader-exit cleanup returns")
        }
        Err(_) => {
            let raw = i32::try_from(pgid).expect("test process group fits i32");
            let _ = killpg(Pid::from_raw(raw), Signal::SIGKILL);
            panic!("wait_outcome must not hang on a surviving child's pipe");
        }
    };
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "waiting must not hang on a surviving child's pipe"
    );
    assert_eq!(outcome.exit.exit_code, Some(0));
    assert!(!outcome.report.termination_failed);
    drop(tx);
    let lines: Vec<String> = rx.iter().collect();
    let child = lines
        .iter()
        .find_map(|line| parse_pid_line(line, "child="))
        .expect("child pid reported");
    assert!(!pid_exists(child), "detached child {child} must be reaped");
    assert!(!group_exists(pgid), "process group {pgid} must be gone");
}
