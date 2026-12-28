#![cfg(unix)]

use engine::SessionDaemon;
use std::fs;
use tempfile::tempdir;

#[test]
fn daemon_authenticates_the_owner_and_rejects_a_wrong_token() {
    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();

    let rejected = daemon.request_with_token("wrong", "ping").unwrap();
    assert!(!rejected.ok);
    assert_eq!(rejected.error.as_deref(), Some("unauthorized"));

    let accepted = daemon.request("ping").unwrap();
    assert!(accepted.ok);
    assert_eq!(accepted.result["status"], "ready");

    let mode = fs::metadata(daemon.socket_path()).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.mode() & 0o077, 0);
    daemon.stop().unwrap();
}

#[test]
fn daemon_is_single_instance_and_restarts_after_stop() {
    use engine::EngineError;

    let dir = tempdir().unwrap();
    let first = SessionDaemon::start(dir.path()).unwrap();
    assert!(matches!(
        SessionDaemon::start(dir.path()),
        Err(EngineError::AlreadyRunning)
    ));
    let socket = first.socket_path().to_path_buf();
    let token = first.token_path().to_path_buf();
    first.stop().unwrap();
    assert!(!socket.exists());
    assert!(!token.exists());

    let second = SessionDaemon::start(dir.path()).unwrap();
    assert!(second.request("ping").unwrap().ok);
    second.stop().unwrap();
}

#[test]
fn daemon_terminal_operations_use_the_daemon_owned_manager() {
    use engine::{EngineError, TerminalEvent, TerminalOpenRequest};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let (sender, receiver) = mpsc::channel();
    let info = daemon
        .open_terminal(
            dir.path(),
            TerminalOpenRequest {
                cols: Some(80),
                rows: Some(24),
                shell: Some("/bin/sh".into()),
                cwd: None,
                shell_integration: false,
            },
            move |event| {
                let _ = sender.send(event);
            },
        )
        .unwrap();
    daemon
        .write_terminal(&info.id, "printf 'DAEMON_TERMINAL_OK\\n'\n")
        .unwrap();
    daemon.resize_terminal(&info.id, 100, 30).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut output = String::new();
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(
            remaining > Duration::ZERO,
            "daemon terminal output timed out"
        );
        match receiver.recv_timeout(remaining).unwrap() {
            TerminalEvent::Output { data } => {
                output.push_str(&data);
                if output.contains("DAEMON_TERMINAL_OK") {
                    break;
                }
            }
            TerminalEvent::Exit { .. } => panic!("terminal exited before the marker"),
        }
    }
    daemon.close_terminal(&info.id).unwrap();
    assert!(matches!(
        daemon.write_terminal(&info.id, "echo after-close\n"),
        Err(EngineError::TerminalNotFound(_))
    ));
    daemon.stop().unwrap();
}

#[test]
fn daemon_ipc_supports_terminal_lifecycle() {
    use engine::TerminalInfo;
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let opened = daemon
        .request_payload(
            "openTerminal",
            json!({
                "root": dir.path(),
                "request": {
                    "cols": 80,
                    "rows": 24,
                    "shell": "/bin/sh",
                    "shellIntegration": false
                }
            }),
        )
        .unwrap();
    assert!(opened.ok, "open failed: {:?}", opened.error);
    let info: TerminalInfo = serde_json::from_value(opened.result).unwrap();

    let written = daemon
        .request_payload(
            "writeTerminal",
            json!({ "terminalId": info.id, "data": "printf 'IPC_OK\\n'\n" }),
        )
        .unwrap();
    assert!(written.ok, "write failed: {:?}", written.error);
    let resized = daemon
        .request_payload(
            "resizeTerminal",
            json!({ "terminalId": info.id, "cols": 100, "rows": 30 }),
        )
        .unwrap();
    assert!(resized.ok, "resize failed: {:?}", resized.error);
    let closed = daemon
        .request_payload("closeTerminal", json!({ "terminalId": info.id }))
        .unwrap();
    assert!(closed.ok, "close failed: {:?}", closed.error);
    daemon.stop().unwrap();
}
