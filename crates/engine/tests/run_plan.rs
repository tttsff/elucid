use engine::{
    Engine, EngineError, IndexRunState, IndexStatus, ManualStart, RunPlan, RunSessionState,
};
use engine_launch::{
    NodeKind, Ownership, PlanSource, PortSpec, PreviewSpec, RUN_PLAN_SCHEMA_VERSION,
    ReadinessCheck, RunCommand, RunNode, plan_fingerprint,
};
use engine_store::Store;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tempfile::tempdir;

const MANUAL_HTTP_SCRIPT: &str = r#"const http=require("node:http");http.createServer((request,response)=>{response.writeHead(200,{"content-type":"text/html"});response.end("<!doctype html><html><head></head><body>ok</body></html>");}).listen(Number(process.env.PORT),"127.0.0.1");"#;

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn project(root: &Path, readme: &str) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("README.md"), readme).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
}

async fn wait_for_index(engine: &Engine) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            return status;
        }
        assert!(
            Instant::now() < deadline,
            "index did not finish: {status:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

fn shell_node(id: &str, script: &str, readiness: Vec<ReadinessCheck>) -> RunNode {
    RunNode {
        id: id.to_owned(),
        label: id.to_owned(),
        kind: NodeKind::App,
        command: RunCommand {
            program: "sh".to_owned(),
            args: vec!["-c".to_owned(), script.to_owned()],
        },
        cwd: ".".to_owned(),
        env: BTreeMap::new(),
        ports: Vec::new(),
        readiness,
        depends_on: Vec::new(),
        ownership: Ownership::EngineOwned,
        evidence: Vec::new(),
    }
}

fn log_ready() -> ReadinessCheck {
    ReadinessCheck::Log {
        pattern: "ready".to_owned(),
        timeout_ms: 8_000,
    }
}

fn plan(nodes: Vec<RunNode>, detected_fingerprint: Option<String>) -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "fixture plan".to_owned(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: Vec::new(),
        nodes,
        detected_fingerprint,
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

fn sleep_plan(detected_fingerprint: Option<String>) -> RunPlan {
    plan(
        vec![shell_node("app", "echo ready; sleep 30", vec![log_ready()])],
        detected_fingerprint,
    )
}

async fn setup() -> (tempfile::TempDir, Engine, PathBuf) {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root, "Demo project\n");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
    (dir, engine, root)
}

#[tokio::test]
async fn first_run_confirmation_is_required_and_edits_invalidate_it() {
    let (_dir, engine, _root) = setup().await;
    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.unwrap();
    let mut plan = sleep_plan(Some(detected.fingerprint.clone()));
    let saved = engine.save_run_plan(plan.clone()).await.unwrap();
    assert!(saved.confirmation_required);
    assert_eq!(saved.saved.as_ref().unwrap().confirmed_fingerprint, None);
    assert!(matches!(
        engine.start_plan().await,
        Err(EngineError::RunPlanUnconfirmed)
    ));
    let confirmed = engine.confirm_run_plan().await.unwrap();
    assert!(!confirmed.confirmation_required);
    assert_eq!(
        confirmed
            .saved
            .as_ref()
            .unwrap()
            .confirmed_fingerprint
            .as_deref(),
        Some(plan_fingerprint(&plan).as_str())
    );
    let session = engine.start_plan().await.unwrap();
    assert_eq!(session.state, RunSessionState::Running);
    assert!(
        session
            .nodes
            .iter()
            .all(|node| node.state == engine_launch::NodeState::Ready)
    );
    assert_eq!(session.plan_fingerprint, plan_fingerprint(&plan));
    engine.stop_session().await.unwrap();

    plan.nodes[0].command.args[1] = "echo ready; sleep 31".to_owned();
    let edited = engine.save_run_plan(plan.clone()).await.unwrap();
    assert!(
        edited.confirmation_required,
        "editing an executable field must invalidate confirmation"
    );
    assert!(matches!(
        engine.start_plan().await,
        Err(EngineError::RunPlanUnconfirmed)
    ));
    engine.confirm_run_plan().await.unwrap();
    engine.start_plan().await.unwrap();
    engine.stop_session().await.unwrap();
}

#[tokio::test]
async fn changed_detection_requires_renewed_confirmation_and_saved_edits_win() {
    let (_dir, engine, root) = setup().await;
    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.unwrap();
    let mut plan = sleep_plan(Some(detected.fingerprint.clone()));
    plan.title = "my edited plan".to_owned();
    engine.save_run_plan(plan).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    fs::write(
        root.join("README.md"),
        "Demo project\n\n```sh\nnpm start\n```\n",
    )
    .unwrap();
    let changed = engine.run_plan_view().await.unwrap();
    assert!(changed.changed);
    assert!(
        changed.confirmation_required,
        "changed detection must renew confirmation"
    );
    assert!(
        changed
            .diff
            .iter()
            .any(|entry| entry.field.contains("command") || entry.field.contains("evidence")),
        "changed detection must expose a concrete executable/evidence diff: {:?}",
        changed.diff
    );
    assert!(
        matches!(engine.start_plan().await, Err(EngineError::RunPlanChanged)),
        "changed detection must refuse start until explicit reconfirmation"
    );
    let reconfirmed = engine.confirm_run_plan().await.unwrap();
    assert!(!reconfirmed.changed);
    assert!(!reconfirmed.confirmation_required);
    assert_eq!(reconfirmed.saved.as_ref().unwrap().title, "my edited plan");
    let session = engine.start_plan().await.unwrap();
    assert_eq!(session.nodes[0].state, engine_launch::NodeState::Ready);
    engine.stop_session().await.unwrap();
}

#[tokio::test]
async fn manual_start_saves_and_reuses_a_confirmed_manual_plan() {
    let (_dir, engine, _root) = setup().await;
    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    assert!(info.preview_url.starts_with("http://127.0.0.1:"));
    assert!(info.ingest_url.starts_with("http://127.0.0.1:"));
    let view = engine.run_plan_view().await.unwrap();
    let saved = view.saved.unwrap();
    assert_eq!(saved.source, PlanSource::Manual);
    assert!(!view.confirmation_required);
    engine.stop_session().await.unwrap();
    let reused = engine.start_plan().await.unwrap();
    assert_eq!(reused.nodes[0].state, engine_launch::NodeState::Ready);
    engine.stop_session().await.unwrap();
}

#[tokio::test]
async fn legacy_manual_plan_gets_preview_readiness_and_reconfirmation() {
    let (dir, engine, root) = setup().await;
    let data = dir.path().join("data");
    let port = free_port();
    let mut legacy = plan(
        vec![shell_node("app", "echo legacy manual command", Vec::new())],
        None,
    );
    legacy.source = PlanSource::Manual;
    legacy.preview = Some(PreviewSpec {
        node_id: "app".into(),
        port: "http".into(),
        path: "/".into(),
    });
    legacy.nodes[0].ports = vec![PortSpec {
        name: "http".into(),
        preferred: port,
        env: "PORT".into(),
    }];
    legacy.confirmed_fingerprint = Some(plan_fingerprint(&legacy));

    let store = Store::open(&data).unwrap();
    store
        .save_run_plan(
            &root.canonicalize().unwrap(),
            &serde_json::to_string(&legacy).unwrap(),
        )
        .unwrap();

    let view = engine.run_plan_view().await.unwrap();
    assert!(view.confirmation_required);
    let saved = view.saved.expect("legacy plan should still be readable");
    assert!(saved.confirmed_fingerprint.is_none());
    assert_eq!(saved.source, PlanSource::Manual);
    assert_eq!(
        saved.nodes[0].command.program, "sh",
        "the compatibility upgrade must preserve the saved command"
    );
    assert!(saved.nodes[0].readiness.iter().any(|check| matches!(
        check,
        ReadinessCheck::Http {
            port,
            path,
            timeout_ms,
            ..
        } if port == "http" && path == "/" && *timeout_ms == 20_000
    )));

    let persisted: RunPlan = serde_json::from_str(
        &store
            .load_run_plan(&root.canonicalize().unwrap())
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert!(persisted.confirmed_fingerprint.is_none());
    assert!(persisted.nodes[0].readiness.iter().any(|check| matches!(
        check,
        ReadinessCheck::Http { port, path, .. } if port == "http" && path == "/"
    )));
}

#[tokio::test]
async fn manual_start_waits_until_the_preview_target_is_ready() {
    let (_dir, engine, _root) = setup().await;
    let script = "const http=require('node:http');setTimeout(()=>{http.createServer((req,res)=>{res.writeHead(200,{'content-type':'text/html'});res.end('<!doctype html><html><head></head><body>ready</body></html>')}).listen(Number(process.env.PORT),'127.0.0.1')},1500);";
    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), script.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let response = client
        .get(info.preview_url.clone())
        .send()
        .await
        .expect("preview request after manual start");
    assert_eq!(
        response.status(),
        reqwest::StatusCode::OK,
        "the preview must be reachable as soon as the manual session is reported"
    );
    let body = response.text().await.unwrap();
    assert!(
        body.contains("__ENGINE_RECORDER__"),
        "the first preview response must already contain the recorder injection"
    );
    engine.stop_session().await.unwrap();
}

fn env_script(file: &str) -> String {
    format!(
        "printf '%s\\n%s\\n%s\\n' \"$ENGINE_SESSION_ID\" \"$ENGINE_OTLP_ENDPOINT\" \"$ENGINE_OTLP_TOKEN\" > {file}; echo ready; sleep 30"
    )
}

#[tokio::test]
async fn plan_session_starts_dependencies_injects_session_env_and_stops_dependents() {
    let (_dir, engine, _root) = setup().await;
    let root = engine.index_status().root.unwrap();
    let root = PathBuf::from(root);
    let api = shell_node("api", &env_script("api-env.txt"), vec![log_ready()]);
    let mut web = shell_node(
        "web",
        "printf '%s' \"$PORT\" > web-port.txt; echo ready; sleep 30",
        vec![log_ready()],
    );
    web.depends_on = vec!["api".to_owned()];
    web.ports = vec![PortSpec {
        name: "http".to_owned(),
        preferred: 0,
        env: "PORT".to_owned(),
    }];
    let mut plan = plan(vec![web, api], None);
    plan.preview = Some(PreviewSpec {
        node_id: "web".to_owned(),
        port: "http".to_owned(),
        path: "/".to_owned(),
    });
    engine.save_run_plan(plan.clone()).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    assert_eq!(info.nodes.len(), 2);
    assert!(
        info.nodes
            .iter()
            .all(|node| node.state == engine_launch::NodeState::Ready)
    );
    assert!(info.preview_url.starts_with("http://127.0.0.1:"));
    let web_node = info.nodes.iter().find(|node| node.id == "web").unwrap();
    let web_port = web_node.ports["http"];
    assert!(web_port > 0);
    let saved: Vec<String> = fs::read_to_string(root.join("api-env.txt"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0], info.session_id.to_string());
    assert!(!saved[0].is_empty());
    assert!(saved[1].contains("/v1/traces"));
    assert!(!saved[2].is_empty());
    assert_eq!(
        fs::read_to_string(root.join("web-port.txt")).unwrap(),
        web_port.to_string()
    );
    let pids: Vec<u32> = info.nodes.iter().filter_map(|node| node.pid).collect();
    assert_eq!(pids.len(), 2);
    engine.stop_session().await.unwrap();
    for pid in pids {
        assert!(
            !process_exists(pid),
            "node process {pid} still exists after stop"
        );
    }
    let second_start = engine.start_plan().await.unwrap();
    assert_eq!(second_start.nodes.len(), 2);
    engine.stop_session().await.unwrap();
}

fn process_exists(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn single_instance_lock_rejects_a_second_live_engine_and_releases_on_drop() {
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let second = Engine::new(&data);
    assert!(
        matches!(second, Err(EngineError::AlreadyRunning)),
        "a second live Engine must be rejected"
    );
    drop(engine);
    let _reopened = Engine::new(&data).unwrap();
}

#[tokio::test]
async fn session_history_tracks_start_and_stop() {
    let (_dir, engine, root) = setup().await;
    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.unwrap();
    engine
        .save_run_plan(sleep_plan(Some(detected.fingerprint)))
        .await
        .unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    let data = _dir.path().join("data");
    let store = Store::open(&data).unwrap();
    let sessions = store
        .list_run_sessions(&root.canonicalize().unwrap(), 10)
        .unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].session_id, info.session_id.to_string());
    assert_eq!(sessions[0].state, "running");
    assert!(sessions[0].plan_json.contains("fixture plan"));
    engine.stop_session().await.unwrap();
    let stopped = store
        .load_run_session(&info.session_id.to_string())
        .unwrap()
        .unwrap();
    assert_eq!(stopped.state, "stopped");
    assert!(stopped.finished_at_ms.is_some());
    assert!(stopped.error.is_none());
}
