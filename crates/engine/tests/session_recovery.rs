use engine::{Engine, IndexRunState, RunPlan};
use engine_launch::{
    NodeKind, Ownership, PlanSource, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand, RunNode,
};
use engine_store::Store;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;

fn project(root: &Path) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("README.md"), "Recovery fixture\n").unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if engine.index_status().state != IndexRunState::Running {
            return;
        }
        assert!(Instant::now() < deadline, "index did not finish");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn plan() -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "recovery plan".to_owned(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "api".to_owned(),
            label: "api".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "sh".to_owned(),
                args: vec!["-c".to_owned(), "echo ready; sleep 60".to_owned()],
            },
            cwd: ".".to_owned(),
            env: Default::default(),
            ports: Vec::new(),
            readiness: vec![ReadinessCheck::Log {
                pattern: "ready".to_owned(),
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

fn process_exists(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn interrupted_multi_node_session_cleanup_only_removes_verified_owned_processes() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    engine.save_run_plan(plan()).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    let pid = info.nodes[0].pid.unwrap();
    assert!(process_exists(pid));
    let session_id = info.session_id.to_string();
    drop(engine);
    assert!(
        process_exists(pid),
        "dropping the Engine must not silently kill the owned process"
    );

    let restarted = Engine::new(&data).unwrap();
    assert!(
        !process_exists(pid),
        "startup must clean the verified stale session group"
    );
    let store = Store::open(&data).unwrap();
    let session = store.load_run_session(&session_id).unwrap().unwrap();
    assert_eq!(session.state, "interrupted");
    assert!(session.finished_at_ms.is_some());
    assert!(
        session
            .error
            .as_deref()
            .unwrap_or("")
            .contains("Engine stopped")
    );
    drop(restarted);
    drop(dir);
}
