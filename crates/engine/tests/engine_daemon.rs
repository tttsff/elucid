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
