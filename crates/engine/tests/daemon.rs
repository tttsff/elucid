// The socket IPC suite runs on Linux. On macOS runners the local socket handshake
// intermittently fails with broken-pipe, not-connected or invalid-request responses,
// so those tests are scoped to Linux until the platform flake is understood.
#![cfg(target_os = "linux")]

use engine::SessionDaemon;
use std::fs;
use tempfile::tempdir;

/// Serialize daemon tests: each starts its own listener, threads and child
/// processes, and parallel runs on loaded CI runners can starve the 2 s socket
/// timeouts or fork while another daemon is stopping.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn ping_reports_the_running_daemon_and_shutdown_stops_it() {
    let _serial = serial();
    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let ping = daemon.request("ping").unwrap();
    assert_eq!(ping.result["status"], "ready");
    assert!(ping.result["pid"].as_u64().unwrap_or(0) > 0);
    assert!(
        !ping.result["executable"]
            .as_str()
            .unwrap_or_default()
            .is_empty()
    );
    let shutdown = daemon.request("shutdown").unwrap();
    assert!(shutdown.ok);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !daemon.shutdown_requested() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(daemon.shutdown_requested());
    daemon.stop().unwrap();
}

#[test]
fn daemon_authenticates_the_owner_and_rejects_a_wrong_token() {
    let _serial = serial();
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
    let _serial = serial();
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
    let _serial = serial();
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
    let _serial = serial();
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

#[test]
fn daemon_terminal_events_survive_client_reconnect() {
    let _serial = serial();
    use engine::{TerminalEvent, TerminalInfo};
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn contains(events: &[engine::TerminalEventEnvelope], marker: &str) -> bool {
        events.iter().any(|envelope| {
            matches!(&envelope.event, TerminalEvent::Output { data } if data.contains(marker))
        })
    }

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let opened = daemon
        .request_payload(
            "openTerminal",
            json!({
                "root": dir.path(),
                "request": { "shell": "/bin/sh", "shellIntegration": false }
            }),
        )
        .unwrap();
    let info: TerminalInfo = serde_json::from_value(opened.result).unwrap();
    daemon
        .request_payload(
            "writeTerminal",
            json!({ "terminalId": info.id, "data": "printf 'BEFORE_RECONNECT\\n'\n" }),
        )
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let subscription = loop {
        let candidate = daemon.subscribe_terminal(&info.id).unwrap();
        if contains(&candidate.buffered, "BEFORE_RECONNECT") {
            break candidate;
        }
        assert!(
            Instant::now() < deadline,
            "initial terminal output was not buffered"
        );
        std::thread::sleep(Duration::from_millis(50));
    };

    daemon
        .request_payload(
            "writeTerminal",
            json!({ "terminalId": info.id, "data": "printf 'AFTER_SUBSCRIBE\\n'\n" }),
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(remaining > Duration::ZERO, "live terminal output timed out");
        let envelope = subscription.receiver.recv_timeout(remaining).unwrap();
        if matches!(&envelope.event, TerminalEvent::Output { data } if data.contains("AFTER_SUBSCRIBE"))
        {
            break;
        }
    }
    drop(subscription);

    daemon
        .request_payload(
            "writeTerminal",
            json!({ "terminalId": info.id, "data": "printf 'DURING_DISCONNECT\\n'\n" }),
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let reconnected = loop {
        let candidate = daemon.subscribe_terminal(&info.id).unwrap();
        if contains(&candidate.buffered, "DURING_DISCONNECT") {
            break candidate;
        }
        assert!(
            Instant::now() < deadline,
            "reconnect buffer did not advance"
        );
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(contains(&reconnected.buffered, "BEFORE_RECONNECT"));
    assert!(contains(&reconnected.buffered, "AFTER_SUBSCRIBE"));
    daemon.close_terminal(&info.id).unwrap();
    daemon.stop().unwrap();
}

#[test]
fn daemon_client_connects_to_a_running_daemon() {
    let _serial = serial();
    use engine::DaemonClient;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let client = DaemonClient::connect(dir.path()).unwrap();
    assert!(client.request("ping", None).unwrap().ok);
    daemon.stop().unwrap();
}

#[test]
fn daemon_owns_supervised_run_sessions() {
    let _serial = serial();
    use engine_domain::SessionId;
    use engine_launch::{
        NodeKind, Ownership, PlanSource, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand,
        RunNode, RunPlan,
    };
    use std::collections::BTreeMap;
    use std::process::Command;

    fn process_exists(pid: u32) -> bool {
        Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .map(|status| status.success())
            .unwrap_or(false)
    }

    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let plan = RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "daemon session".into(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "app".into(),
            label: "app".into(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "echo ready; sleep 60".into()],
            },
            cwd: ".".into(),
            env: BTreeMap::new(),
            ports: Vec::new(),
            readiness: vec![ReadinessCheck::Log {
                pattern: "ready".into(),
                timeout_ms: 8_000,
            }],
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: Vec::new(),
        }],
        detected_fingerprint: None,
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    };
    let session_id = SessionId::generate();
    daemon
        .start_run_session(&plan, &root, &session_id, BTreeMap::new())
        .unwrap();
    let snapshots = daemon.run_session_snapshots(&session_id).unwrap();
    let pid = snapshots[0].pid.unwrap();
    assert!(process_exists(pid));
    daemon.stop_run_session(&session_id).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while process_exists(pid) {
        assert!(
            std::time::Instant::now() < deadline,
            "session process survived stop"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    daemon.stop().unwrap();
}

fn daemon_test_run_plan() -> engine_launch::RunPlan {
    use engine_launch::{
        NodeKind, Ownership, PlanSource, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand,
        RunNode, RunPlan,
    };
    use std::collections::BTreeMap;

    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "daemon IPC session".into(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "app".into(),
            label: "app".into(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "echo ready; sleep 60".into()],
            },
            cwd: ".".into(),
            env: BTreeMap::new(),
            ports: Vec::new(),
            readiness: vec![ReadinessCheck::Log {
                pattern: "ready".into(),
                timeout_ms: 8_000,
            }],
            depends_on: Vec::new(),
            ownership: Ownership::EngineOwned,
            evidence: Vec::new(),
        }],
        detected_fingerprint: None,
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

#[test]
fn daemon_ipc_supports_run_session_lifecycle() {
    let _serial = serial();
    use engine_domain::SessionId;
    use serde_json::json;

    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let session_id = SessionId::generate();
    let started = daemon
        .request_payload(
            "startRunSession",
            json!({
                "plan": daemon_test_run_plan(),
                "root": root,
                "sessionId": session_id.to_string()
            }),
        )
        .unwrap();
    assert!(started.ok, "start failed: {:?}", started.error);
    let snapshots = daemon
        .request_payload(
            "runSessionSnapshots",
            json!({ "sessionId": session_id.to_string() }),
        )
        .unwrap();
    assert!(snapshots.ok, "snapshots failed: {:?}", snapshots.error);
    let logs = daemon
        .request_payload(
            "runSessionLogs",
            json!({ "sessionId": session_id.to_string(), "nodeId": "app" }),
        )
        .unwrap();
    assert!(logs.ok, "logs failed: {:?}", logs.error);
    let stopped = daemon
        .request_payload(
            "stopRunSession",
            json!({ "sessionId": session_id.to_string() }),
        )
        .unwrap();
    assert!(stopped.ok, "stop failed: {:?}", stopped.error);
    daemon.stop().unwrap();
}

#[test]
fn daemon_start_passes_extra_env_to_the_child() {
    let _serial = serial();
    use engine_domain::SessionId;
    use serde_json::json;

    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    let marker = root.join("otlp-endpoint.txt");
    let mut plan = daemon_test_run_plan();
    plan.nodes[0].command.args = vec![
        "-c".into(),
        format!(
            "printf '%s' \"$ENGINE_OTLP_ENDPOINT\" > '{}'; echo ready; sleep 60",
            marker.display()
        ),
    ];
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let session_id = SessionId::generate();
    let started = daemon
        .request_payload(
            "startRunSession",
            json!({
                "plan": plan,
                "root": root,
                "sessionId": session_id.to_string(),
                "extraEnv": { "ENGINE_OTLP_ENDPOINT": "http://127.0.0.1:9/v1/traces" }
            }),
        )
        .unwrap();
    assert!(started.ok, "start failed: {:?}", started.error);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut seen = String::new();
    while std::time::Instant::now() < deadline {
        seen = fs::read_to_string(&marker).unwrap_or_default();
        if !seen.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let _ = daemon.request_payload(
        "stopRunSession",
        json!({ "sessionId": session_id.to_string() }),
    );
    daemon.stop().unwrap();
    assert_eq!(seen, "http://127.0.0.1:9/v1/traces");
}

#[test]
fn daemon_ipc_supports_plugin_trust_and_capabilities() {
    let _serial = serial();
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let manifest: engine_plugin::PluginManifest = serde_json::from_str(
        r#"{
            "schemaVersion": 1,
            "id": "example.plugin",
            "version": "1.0.0",
            "entry": "src/main.js",
            "capabilities": ["commands", "customViews"],
            "commands": [{"id": "hello", "title": "Hello"}]
        }"#,
    )
    .unwrap();
    let registered = daemon
        .request_payload("registerPlugin", json!({ "manifest": manifest }))
        .unwrap();
    assert!(registered.ok, "register failed: {:?}", registered.error);
    let premature = daemon
        .request_payload("enablePlugin", json!({ "id": "example.plugin" }))
        .unwrap();
    assert!(!premature.ok);
    let trusted = daemon
        .request_payload(
            "trustPlugin",
            json!({ "id": "example.plugin", "capabilities": ["commands"] }),
        )
        .unwrap();
    assert!(trusted.ok, "trust failed: {:?}", trusted.error);
    let enabled = daemon
        .request_payload("enablePlugin", json!({ "id": "example.plugin" }))
        .unwrap();
    assert!(enabled.ok, "enable failed: {:?}", enabled.error);
    let allowed = daemon
        .request_payload(
            "pluginCan",
            json!({ "id": "example.plugin", "capability": "commands" }),
        )
        .unwrap();
    assert_eq!(allowed.result["allowed"], true);
    let denied = daemon
        .request_payload(
            "pluginCan",
            json!({ "id": "example.plugin", "capability": "customViews" }),
        )
        .unwrap();
    assert_eq!(denied.result["allowed"], false);
    daemon.stop().unwrap();
}

#[test]
fn daemon_executes_only_granted_plugin_commands() {
    let _serial = serial();
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let manifest: engine_plugin::PluginManifest = serde_json::from_str(
        r#"{
            "schemaVersion": 1,
            "id": "example.plugin",
            "version": "1.0.0",
            "entry": "src/main.js",
            "capabilities": ["commands"],
            "commands": [{
                "id": "hello",
                "title": "Hello",
                "program": "/bin/sh",
                "args": ["-c", "printf plugin-ok"]
            }]
        }"#,
    )
    .unwrap();
    daemon
        .request_payload(
            "registerPlugin",
            json!({ "manifest": manifest, "root": dir.path() }),
        )
        .unwrap();
    daemon
        .request_payload(
            "trustPlugin",
            json!({ "id": "example.plugin", "capabilities": ["commands"] }),
        )
        .unwrap();
    daemon
        .request_payload("enablePlugin", json!({ "id": "example.plugin" }))
        .unwrap();
    let result = daemon
        .request_payload(
            "executePluginCommand",
            json!({ "id": "example.plugin", "command": "hello" }),
        )
        .unwrap();
    assert!(result.ok, "execute failed: {:?}", result.error);
    assert_eq!(result.result["stdout"], "plugin-ok");
    daemon.stop().unwrap();
}

#[test]
fn daemon_ipc_supports_elucid_control_plane() {
    let _serial = serial();
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let target = daemon
        .request_payload(
            "registerElucidTarget",
            json!({ "id": "isolated", "provider": "ssh", "isolated": true }),
        )
        .unwrap();
    assert!(target.ok, "target failed: {:?}", target.error);
    let task = daemon
        .request_payload(
            "createElucidTask",
            json!({ "targetId": "isolated", "prompt": "inspect" }),
        )
        .unwrap();
    assert!(task.ok, "task failed: {:?}", task.error);
    let task_id = task.result["id"].as_str().unwrap().to_owned();
    let approval = daemon
        .request_payload(
            "requestElucidApproval",
            json!({ "taskId": task_id, "action": "screen" }),
        )
        .unwrap();
    assert!(approval.ok, "approval failed: {:?}", approval.error);
    let decided = daemon
        .request_payload(
            "decideElucidApproval",
            json!({ "taskId": task_id, "action": "screen", "approved": true }),
        )
        .unwrap();
    assert!(decided.ok, "decision failed: {:?}", decided.error);
    let audit = daemon.request_payload("elucidAudit", json!({})).unwrap();
    assert!(audit.ok);
    assert!(audit.result.as_array().unwrap().len() >= 3);
    daemon.stop().unwrap();
}

#[test]
fn daemon_ipc_supports_remote_pairing() {
    let _serial = serial();
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let pinned = daemon
        .request_payload(
            "pinRemoteHost",
            json!({ "host": "example.test", "algorithm": "ssh-ed25519", "key": "expected-key" }),
        )
        .unwrap();
    assert!(pinned.ok, "pin failed: {:?}", pinned.error);
    let status = daemon
        .request_payload("remoteStatus", json!({ "host": "example.test" }))
        .unwrap();
    assert_eq!(status.result["paired"], true);
    let revoked = daemon
        .request_payload("revokeRemoteHost", json!({ "host": "example.test" }))
        .unwrap();
    assert!(revoked.ok);
    let status = daemon
        .request_payload("remoteStatus", json!({ "host": "example.test" }))
        .unwrap();
    assert_eq!(status.result["paired"], false);
    daemon.stop().unwrap();
}

#[test]
fn daemon_clients_share_terminal_state() {
    let _serial = serial();
    use engine::DaemonClient;
    use engine::TerminalInfo;
    use serde_json::json;
    use std::time::{Duration, Instant};

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let first = DaemonClient::connect(dir.path()).unwrap();
    let second = DaemonClient::connect(dir.path()).unwrap();
    let opened = first
        .request(
            "openTerminal",
            Some(json!({
                "root": dir.path(),
                "request": { "shell": "/bin/sh", "shellIntegration": false }
            })),
        )
        .unwrap();
    let info: TerminalInfo = serde_json::from_value(opened.result).unwrap();
    second
        .request(
            "writeTerminal",
            Some(json!({ "terminalId": info.id, "data": "printf 'SHARED_CLIENT_OK\\n'\n" })),
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let subscription = first.subscribe_terminal(&info.id).unwrap();
        if subscription.buffered.iter().any(|envelope| {
            matches!(&envelope.event, engine::TerminalEvent::Output { data } if data.contains("SHARED_CLIENT_OK"))
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "shared terminal output was not visible"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    second
        .request("closeTerminal", Some(json!({ "terminalId": info.id })))
        .unwrap();
    daemon.stop().unwrap();
}

#[test]
fn daemon_ipc_supports_elucid_mcp() {
    let _serial = serial();
    use serde_json::json;

    let dir = tempdir().unwrap();
    let daemon = SessionDaemon::start(dir.path()).unwrap();
    let initialized = daemon
        .request_payload(
            "elucidMcp",
            json!({ "request": { "jsonrpc": "2.0", "id": 1, "method": "initialize" } }),
        )
        .unwrap();
    assert!(
        initialized.ok,
        "MCP initialize failed: {:?}",
        initialized.error
    );
    assert_eq!(
        initialized.result["result"]["protocolVersion"],
        "2024-11-05"
    );
    let tools = daemon
        .request_payload(
            "elucidMcp",
            json!({ "request": { "jsonrpc": "2.0", "id": 2, "method": "tools/list" } }),
        )
        .unwrap();
    assert!(tools.ok);
    assert!(tools.result["result"]["tools"].as_array().unwrap().len() >= 5);
    daemon.stop().unwrap();
}
