use engine::{Engine, IndexRunState, ManualStart, RunPlan, RunSessionState};
use engine_launch::{
    NodeKind, Ownership, PlanSource, PrepStep, RUN_PLAN_SCHEMA_VERSION, ReadinessCheck, RunCommand,
    RunNode, validate_plan,
};
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

const MANUAL_HTTP_SCRIPT: &str = r#"const http=require("node:http");http.createServer((request,response)=>{response.writeHead(200,{"content-type":"text/html"});response.end("<!doctype html><html><head></head><body>ok</body></html>");}).listen(Number(process.env.PORT),"127.0.0.1");"#;

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn project(root: &Path) {
    fs::create_dir_all(root).expect("project dir");
    fs::write(root.join("README.md"), "Demo\n\nhttp://127.0.0.1:8787\n").unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"name":"capability-fixture","scripts":{"start":"node server.mjs"}}"#,
    )
    .unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            assert_eq!(
                status.state,
                IndexRunState::Ready,
                "index failed: {status:?}"
            );
            return;
        }
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_for_preview(url: &str) {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(response) = client.get(url).send().await
            && response.status().is_success()
            && response
                .text()
                .await
                .is_ok_and(|body| body.contains("__ENGINE_RECORDER__"))
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "preview did not inject the recorder: {url}"
        );
        sleep(Duration::from_millis(100)).await;
    }
}

fn no_preview_plan() -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "api only".to_owned(),
        source: PlanSource::GenericLauncher,
        preview: None,
        prep: Vec::new(),
        nodes: vec![RunNode {
            id: "api".to_owned(),
            label: "API".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "sh".to_owned(),
                args: vec!["-c".to_owned(), "echo ready; sleep 30".to_owned()],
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
        detected_fingerprint: Some("detected".to_owned()),
        confirmed_fingerprint: None,
        created_at_ms: 1,
        updated_at_ms: 2,
    }
}

fn port() -> u16 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.local_addr().unwrap().port()
}

#[tokio::test]
async fn capabilities_do_not_claim_unavailable_preview_otlp_adapters_or_ai() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();

    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.reading.state, "unavailable");
    assert!(capabilities.reading.reason.is_some());
    assert_eq!(capabilities.search.state, "unavailable");
    assert_eq!(capabilities.language_servers.state, "unavailable");
    assert_eq!(capabilities.launch.state, "unavailable");
    assert_eq!(capabilities.preview.state, "unavailable");
    assert_eq!(capabilities.recorder.state, "unavailable");
    assert!(!capabilities.external_fallback);
    assert_eq!(capabilities.otlp.state, "unavailable");
    assert_eq!(capabilities.correlation.state, "unavailable");
    assert_eq!(capabilities.runtime_adapters.len(), 1);
    assert_eq!(capabilities.runtime_adapters[0].state, "unavailable");
    assert!(capabilities.runtime_adapters[0].reason.is_some());
    assert_eq!(capabilities.ai.state, "not_configured");
    assert!(!capabilities.ai.state.contains("available"));

    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.reading.state, "ready");
    assert!(capabilities.reading.files > 0);
    assert_eq!(capabilities.search.state, "lexical_only");
    assert!(
        capabilities
            .search
            .reason
            .as_deref()
            .is_some_and(|reason| reason.contains("model"))
    );
    assert_eq!(capabilities.language_servers.state, "syntax_only");
    assert_eq!(capabilities.language_servers.enabled, 0);
    assert_eq!(capabilities.launch.state, "detected");
    assert_eq!(capabilities.preview.state, "unavailable");
    assert_eq!(capabilities.recorder.state, "unavailable");
    assert_eq!(capabilities.otlp.state, "unavailable");
    assert!(!capabilities.external_fallback);

    // A plan without a preview target must not claim preview or recorder
    // capability, even though a session and OTLP endpoint are live.
    let mut plan = no_preview_plan();
    validate_plan(&plan).unwrap();
    plan.detected_fingerprint = Some("detected".to_owned());
    engine.save_run_plan(plan).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    assert_eq!(info.capabilities.preview.state, "unavailable");
    assert_eq!(info.capabilities.recorder.state, "unavailable");
    assert_eq!(info.capabilities.otlp.state, "available");
    assert_eq!(info.capabilities.launch.state, "detected");
    assert!(info.capabilities.external_fallback);
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.preview.state, "unavailable");
    assert_eq!(capabilities.recorder.state, "unavailable");
    assert_eq!(capabilities.otlp.state, "available");
    engine.stop_session().await.unwrap();
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.otlp.state, "unavailable");
    assert_eq!(capabilities.preview.state, "unavailable");
    assert_eq!(capabilities.launch.state, "detected");

    // Manual start saves a manual plan and has a preview target. Before the
    // first page response the recorder is pending, and after the injected HTML
    // page it is available.
    let port = port();
    let script = "const http=require('node:http');const p=Number(process.env.PORT);http.createServer((q,r)=>{r.writeHead(200,{'content-type':'text/html'});r.end('<!doctype html><html><head><title>cap</title></head><body>ok</body></html>')}).listen(p,'127.0.0.1');";
    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), script.into()],
            port,
        })
        .await
        .unwrap();
    assert_eq!(info.state, RunSessionState::Running);
    assert_eq!(info.capabilities.launch.state, "manual");
    assert_eq!(info.capabilities.preview.state, "available");
    assert_eq!(info.capabilities.recorder.state, "pending");
    assert_eq!(info.capabilities.otlp.state, "available");
    assert!(info.capabilities.external_fallback);
    wait_for_preview(&info.preview_url).await;
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.recorder.state, "available");
    assert_eq!(capabilities.preview.state, "available");
    assert_eq!(capabilities.launch.state, "manual");
    let status = engine.session_status().await.unwrap().unwrap();
    assert_eq!(
        status.recorder_injection,
        Some(engine::RecorderInjection::Injected)
    );
    engine.stop_session().await.unwrap();
    let capabilities = engine.capabilities().await;
    assert_eq!(capabilities.preview.state, "unavailable");
    assert_eq!(capabilities.otlp.state, "unavailable");
    assert_eq!(capabilities.launch.state, "manual");
}

#[tokio::test]
async fn terminal_commands_use_session_env_and_record_command_process_actions() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;

    let no_session = engine
        .run_terminal_command(engine::TerminalCommand {
            program: "sh".into(),
            args: vec!["-c".into(), "echo terminal-ok".into()],
        })
        .await;
    assert!(matches!(
        no_session,
        Err(engine::EngineError::SessionNotActive)
    ));

    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    let session_id = info.session_id.to_string();
    let result = engine
        .run_terminal_command(engine::TerminalCommand {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "printf '%s' \"$ENGINE_SESSION_ID\"; printf '%s' terminal-ok".into(),
            ],
        })
        .await
        .unwrap();
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.status, engine_domain::ActionStatus::Completed);
    let output = result.output.join("\n");
    assert!(
        output.contains(&session_id),
        "session env was not injected: {output}"
    );
    assert!(output.contains("terminal-ok"));
    assert!(!output.contains("ENGINE_OTLP_TOKEN="));

    let action = engine
        .actions()
        .unwrap()
        .into_iter()
        .find(|action| action.id == result.action_id)
        .expect("terminal action should be stored");
    assert_eq!(action.kind, engine_domain::ActionKind::Command);
    assert!(action.label.starts_with("Terminal: sh -c"));
    let story = engine.story(&result.action_id).unwrap().unwrap();
    assert!(story.steps.iter().any(|story_step| {
        story_step.step.kind == engine_domain::StepKind::Process
            && story_step.step.attributes["engine.terminal"] == true
    }));

    let failed = engine
        .run_terminal_command(engine::TerminalCommand {
            program: "sh".into(),
            args: vec!["-c".into(), "echo nope >&2; exit 7".into()],
        })
        .await
        .unwrap();
    assert_eq!(failed.exit_code, Some(7));
    assert_eq!(failed.status, engine_domain::ActionStatus::Failed);
    assert!(
        failed.error.is_some(),
        "terminal failure reason must be returned"
    );
    assert!(failed.output.iter().any(|line| line.contains("nope")));
    let failed_story = engine.story(&failed.action_id).unwrap().unwrap();
    assert!(failed_story.steps.iter().any(|story_step| {
        story_step.step.kind == engine_domain::StepKind::Process
            && story_step.step.status == engine_domain::StepStatus::Error
    }));
    engine.stop_session().await.unwrap();
    assert!(matches!(
        engine
            .run_terminal_command(engine::TerminalCommand {
                program: "sh".into(),
                args: vec!["-c".into(), "echo x".into()],
            })
            .await,
        Err(engine::EngineError::SessionNotActive)
    ));
}

#[tokio::test]
async fn stopping_a_session_terminates_an_in_flight_terminal_command() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    let terminal_engine = engine.clone();
    let handle = tokio::spawn(async move {
        terminal_engine
            .run_terminal_command(engine::TerminalCommand {
                program: "sleep".into(),
                args: vec!["30".into()],
            })
            .await
    });
    let sessions = data.join("sessions");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let terminal_record = std::fs::read_dir(&sessions).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|entry| entry.file_name().to_string_lossy().contains("-terminal-"))
        });
        if terminal_record {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal process was not recorded"
        );
        sleep(Duration::from_millis(20)).await;
    }

    engine.stop_session().await.unwrap();
    let _ = tokio::time::timeout(Duration::from_secs(10), handle)
        .await
        .expect("stop must terminate the terminal process group")
        .expect("terminal task should not panic");
    let remaining = std::fs::read_dir(&sessions)
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0);
    assert_eq!(remaining, 0, "terminal and node records must be removed");
}

fn prep_plan(node_script: &str, readiness: ReadinessCheck) -> RunPlan {
    RunPlan {
        schema_version: RUN_PLAN_SCHEMA_VERSION,
        title: "prep and readiness".to_owned(),
        source: PlanSource::Manual,
        preview: None,
        prep: vec![PrepStep {
            label: "prepare".to_owned(),
            command: RunCommand {
                program: "sh".to_owned(),
                args: vec!["-c".to_owned(), "echo prep-ok".to_owned()],
            },
            cwd: ".".to_owned(),
            env: Default::default(),
        }],
        nodes: vec![RunNode {
            id: "app".to_owned(),
            label: "App".to_owned(),
            kind: NodeKind::App,
            command: RunCommand {
                program: "sh".to_owned(),
                args: vec!["-c".to_owned(), node_script.to_owned()],
            },
            cwd: ".".to_owned(),
            env: Default::default(),
            ports: Vec::new(),
            readiness: vec![readiness],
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

#[tokio::test]
async fn start_plan_surfaces_log_tails_and_session_status_exposes_prep_logs() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;

    let failing = prep_plan(
        "echo app-tail-marker; sleep 30",
        ReadinessCheck::Log {
            pattern: "never-ready".to_owned(),
            timeout_ms: 150,
        },
    );
    validate_plan(&failing).unwrap();
    engine.save_run_plan(failing).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let error = engine
        .start_plan()
        .await
        .expect_err("readiness must fail")
        .to_string();
    assert!(error.contains("app"), "node must be named: {error}");
    assert!(error.contains("log tail"), "tail heading missing: {error}");
    assert!(
        error.contains("app-tail-marker"),
        "captured node output must reach the start error: {error}"
    );

    let successful = prep_plan(
        "echo ready; sleep 30",
        ReadinessCheck::Log {
            pattern: "ready".to_owned(),
            timeout_ms: 8_000,
        },
    );
    validate_plan(&successful).unwrap();
    engine.save_run_plan(successful).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    assert!(
        info.prep_logs.iter().any(|line| line.contains("prep-ok")),
        "successful prep logs must reach SessionInfo: {:?}",
        info.prep_logs
    );
    let status = engine.session_status().await.unwrap().unwrap();
    assert!(
        status.prep_logs.iter().any(|line| line.contains("prep-ok")),
        "session_status must keep prep logs: {:?}",
        status.prep_logs
    );
    engine.stop_session().await.unwrap();
}

#[tokio::test]
async fn terminal_outputs_and_records_are_redacted_before_storage() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    let data = dir.path().join("data");
    project(&root);
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    let result = engine
        .run_terminal_command(engine::TerminalCommand {
            program: "sh".into(),
            args: vec![
                "-c".into(),
                "printf 'Authorization: Bearer abcdefghijklmnop\npassword=hunter2\n'".into(),
            ],
        })
        .await
        .unwrap();
    let story = engine
        .story(&result.action_id)
        .unwrap()
        .expect("terminal story");
    assert!(!story.action.label.contains("hunter2"));
    assert!(!story.action.label.contains("abcdefghijklmnop"));
    let step = &story.steps[0].step;
    assert!(!step.name.contains("hunter2"));
    let attributes = serde_json::to_string(&step.attributes).unwrap();
    assert!(!attributes.contains("hunter2"), "{attributes}");
    assert!(!attributes.contains("abcdefghijklmnop"), "{attributes}");
    let raw = step.raw_evidence.as_ref().expect("terminal raw evidence");
    let raw = serde_json::to_string(&raw.payload).unwrap();
    assert!(!raw.contains("hunter2"), "{raw}");
    assert!(!raw.contains("abcdefghijklmnop"), "{raw}");
    engine.stop_session().await.unwrap();
}
