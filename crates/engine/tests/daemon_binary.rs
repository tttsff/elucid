#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[test]
fn standalone_daemon_serves_an_authenticated_ping() {
    let dir = tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_engine-daemon"))
        .arg(dir.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let socket = dir.path().join("session-daemon.sock");
    let token_path = dir.path().join("session-daemon.token");
    let deadline = Instant::now() + Duration::from_secs(10);
    let token = loop {
        if socket.exists()
            && let Ok(token) = fs::read_to_string(&token_path)
            && token.trim().len() == 32
        {
            break token;
        }
        assert!(
            Instant::now() < deadline,
            "daemon socket or token file was not ready"
        );
        assert!(child.try_wait().unwrap().is_none(), "daemon exited early");
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut stream = UnixStream::connect(&socket).unwrap();
    writeln!(
        stream,
        "{}",
        serde_json::json!({ "token": token, "command": "ping" })
    )
    .unwrap();
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let response: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(response["ok"], true, "daemon rejected ping: {response}");
    assert_eq!(response["result"]["status"], "ready");
    child.kill().unwrap();
    child.wait().unwrap();
}
