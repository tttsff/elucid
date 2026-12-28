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
