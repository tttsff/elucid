#![cfg(unix)]

use engine::{DaemonClient, Engine, SessionDaemon};
use engine_launch::{
    NodeKind, Ownership, PlanSource, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand, RunNode,
    RunPlan,
};
use std::collections::BTreeMap;
use std::fs;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn plan() -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "engine daemon session".into(),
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

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if engine.index_status().state != engine::IndexRunState::Running {
            return;
        }
        assert!(Instant::now() < deadline, "index did not finish");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn engine_starts_and_stops_sessions_through_the_daemon() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Daemon fixture\n").unwrap();
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    engine.set_daemon_client(Some(client.clone()));
    engine.save_run_plan(plan()).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    assert!(!info.nodes.is_empty());
    let status = engine.session_status().await.unwrap().unwrap();
    assert!(!status.nodes.is_empty());
    let daemon_status = client
        .request(
            "runSessionSnapshots",
            Some(serde_json::json!({ "sessionId": info.session_id.to_string() })),
        )
        .unwrap();
    assert!(daemon_status.ok);
    engine.stop_session().await.unwrap();
    let stopped = client
        .request(
            "runSessionSnapshots",
            Some(serde_json::json!({ "sessionId": info.session_id.to_string() })),
        )
        .unwrap();
    assert!(!stopped.ok);
    drop(engine);
    daemon.stop().unwrap();
}

fn project(dir: &tempfile::TempDir) -> (std::path::PathBuf, std::path::PathBuf) {
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    fs::create_dir_all(&root).unwrap();
    (root, data)
}

fn plan_running(script: &str) -> RunPlan {
    let mut plan = plan();
    plan.nodes[0].command.args = vec!["-c".into(), script.into()];
    plan
}

fn start_payload(plan: &RunPlan, root: &Path, session: &str) -> serde_json::Value {
    serde_json::json!({
        "plan": plan,
        "root": root,
        "sessionId": session,
        "extraEnv": { "ELUCID_TEST_EXTRA": "from-extra-env" },
    })
}

use std::path::Path;

#[test]
fn daemon_passes_extra_env_to_the_session_processes() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let plan = plan_running("echo \"[$ELUCID_TEST_EXTRA] ready\"; sleep 60");
    let started = client
        .request(
            "startRunSession",
            Some(start_payload(&plan, &root, "01ARZ3NDEKTSV4RRFFQ69G5FA1")),
        )
        .unwrap();
    assert!(started.ok, "{started:?}");
    let logs = client
        .request(
            "runSessionLogs",
            Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA1", "nodeId": "app" })),
        )
        .unwrap();
    let text = logs.result["logs"].to_string();
    let _ = client.request(
        "stopRunSession",
        Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA1" })),
    );
    daemon.stop().unwrap();
    assert!(text.contains("[from-extra-env] ready"), "{text}");
}

#[test]
fn daemon_terminal_keeps_streaming_after_a_quiet_period() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let opened = client
        .request(
            "openTerminal",
            Some(serde_json::json!({
                "root": root,
                "request": { "shell": "/bin/sh", "shellIntegration": false },
            })),
        )
        .unwrap();
    assert!(opened.ok, "{opened:?}");
    let terminal_id = opened.result["id"].as_str().unwrap().to_owned();
    let subscription = client.subscribe_terminal(&terminal_id).unwrap();
    std::thread::sleep(Duration::from_secs(17));
    let write = client
        .request(
            "writeTerminal",
            Some(
                serde_json::json!({ "terminalId": terminal_id, "data": "echo quiet-$((40+2))\n" }),
            ),
        )
        .unwrap();
    assert!(write.ok, "{write:?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut output = String::new();
    while Instant::now() < deadline && !output.contains("quiet-42") {
        if let Ok(envelope) = subscription
            .receiver
            .recv_timeout(Duration::from_millis(200))
            && let engine::TerminalEvent::Output { data } = envelope.event
        {
            output.push_str(&data);
        }
    }
    daemon.stop().unwrap();
    assert!(output.contains("quiet-42"), "{output}");
}

#[test]
fn daemon_start_waits_longer_than_the_request_read_timeout() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let mut plan = plan_running("echo ready; sleep 60");
    plan.nodes[0].readiness = vec![ReadinessCheck::Log {
        pattern: "ready".into(),
        timeout_ms: 40_000,
    }];
    plan.prep = vec![engine_launch::PrepStep {
        label: "slow prep".into(),
        command: RunCommand {
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 17".into()],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
    }];
    let started = client.request(
        "startRunSession",
        Some(start_payload(&plan, &root, "01ARZ3NDEKTSV4RRFFQ69G5FA2")),
    );
    let _ = client.request(
        "stopRunSession",
        Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA2" })),
    );
    daemon.stop().unwrap();
    let started = started.expect("start result reaches the client");
    assert!(started.ok, "{started:?}");
}

#[test]
fn daemon_returns_session_logs_larger_than_64_kib() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let plan = plan_running(
        "i=0; while [ $i -lt 150 ]; do printf '%0800d\\n' $i; i=$((i+1)); done; echo ready; sleep 60",
    );
    let started = client
        .request(
            "startRunSession",
            Some(start_payload(&plan, &root, "01ARZ3NDEKTSV4RRFFQ69G5FA3")),
        )
        .unwrap();
    assert!(started.ok, "{started:?}");
    let logs = client.request(
        "runSessionLogs",
        Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA3", "nodeId": "app" })),
    );
    let _ = client.request(
        "stopRunSession",
        Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA3" })),
    );
    daemon.stop().unwrap();
    let logs = logs.expect("long logs reach the client");
    assert!(logs.ok, "{logs:?}");
    assert!(logs.result["logs"].to_string().len() > 60_000);
}

#[test]
fn daemon_answers_terminal_input_while_a_session_is_starting() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let opened = client
        .request(
            "openTerminal",
            Some(serde_json::json!({
                "root": root,
                "request": { "shell": "/bin/sh", "shellIntegration": false },
            })),
        )
        .unwrap();
    let terminal_id = opened.result["id"].as_str().unwrap().to_owned();
    let mut plan = plan_running("echo ready; sleep 60");
    plan.prep = vec![engine_launch::PrepStep {
        label: "slow prep".into(),
        command: RunCommand {
            program: "sh".into(),
            args: vec!["-c".into(), "sleep 4".into()],
        },
        cwd: ".".into(),
        env: BTreeMap::new(),
    }];
    let starter = client.clone();
    let payload = start_payload(&plan, &root, "01ARZ3NDEKTSV4RRFFQ69G5FA4");
    let start = std::thread::spawn(move || starter.request("startRunSession", Some(payload)));
    std::thread::sleep(Duration::from_millis(800));
    let began = Instant::now();
    let write = client
        .request(
            "writeTerminal",
            Some(serde_json::json!({ "terminalId": terminal_id, "data": "echo hi\n" })),
        )
        .unwrap();
    let waited = began.elapsed();
    let started = start.join().unwrap().unwrap();
    let _ = client.request(
        "stopRunSession",
        Some(serde_json::json!({ "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FA4" })),
    );
    daemon.stop().unwrap();
    assert!(write.ok && started.ok, "{write:?} {started:?}");
    assert!(
        waited < Duration::from_secs(2),
        "terminal input waited {waited:?}"
    );
}

#[test]
fn daemon_accepts_a_paste_larger_than_64_kib() {
    let dir = tempdir().unwrap();
    let (root, data) = project(&dir);
    let daemon = SessionDaemon::start(&data).unwrap();
    let client = DaemonClient::connect(&data).unwrap();
    let opened = client
        .request(
            "openTerminal",
            Some(serde_json::json!({
                "root": root,
                "request": { "shell": "/bin/sh", "shellIntegration": false },
            })),
        )
        .unwrap();
    let terminal_id = opened.result["id"].as_str().unwrap().to_owned();
    let paste = format!("echo pasted-$((1+1)) # {}\n", "x".repeat(100_000));
    let write = client.request(
        "writeTerminal",
        Some(serde_json::json!({ "terminalId": terminal_id, "data": paste })),
    );
    daemon.stop().unwrap();
    let write = write.expect("large paste reaches the daemon");
    assert!(write.ok, "{write:?}");
}
