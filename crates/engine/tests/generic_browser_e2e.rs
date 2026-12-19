use engine::{Engine, IndexRunState};
use engine_domain::{ActionStatus, StepKind, StepStatus};
use engine_launch::PlanSource;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

fn fixture_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web-generic");
    assert!(
        root.join("dist/index.html").is_file(),
        "generic fixture is not built; run: cd fixtures/web-generic && npm ci && npm run build"
    );
    assert!(
        root.join("node_modules/playwright/package.json").is_file(),
        "generic fixture dependencies are missing; run: cd fixtures/web-generic && npm ci"
    );
    root.canonicalize()
        .expect("generic fixture root should resolve")
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(20);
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
        assert!(Instant::now() < deadline, "generic fixture index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

fn action_label(kind: StepKind) -> &'static str {
    match kind {
        StepKind::UiEvent => "UI",
        StepKind::HttpClient => "HTTP client",
        StepKind::HttpServer => "HTTP server",
        StepKind::Method => "method",
        StepKind::DbQuery => "DB",
        StepKind::Process => "process",
        StepKind::WebSocket => "WebSocket",
        StepKind::Navigation => "navigation",
        StepKind::Console => "console",
        StepKind::Cache => "cache",
        StepKind::QueuePublish => "queue publish",
        StepKind::QueueConsume => "queue consume",
        StepKind::CloudCall => "cloud call",
        StepKind::Log => "log",
        StepKind::Error => "error",
        StepKind::Other => "other",
    }
}

fn expected_actions() -> [&'static str; 10] {
    [
        "Type into \"Customer name\"",
        "Click \"Open details\"",
        "Click \"Echo WebSocket\"",
        "Click \"Console error\"",
        "Click \"Throw JS error\"",
        "Click \"Reject promise\"",
        "Click \"XHR customer\"",
        "Click \"Fetch cross-origin\"",
        "Click \"Leave page\"",
        "Load \"/left\"",
    ]
}

#[tokio::test]
async fn generic_browser_flow_records_actions_steps_sources_and_survives_malformed_events() {
    let root = fixture_root();
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;

    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.expect("detection should run");
    let candidate = detected
        .candidates
        .iter()
        .find(|plan| {
            plan.source == PlanSource::GenericLauncher
                && plan.nodes.iter().any(|node| {
                    node.command.program == "npm" && node.command.args == ["run", "start"]
                })
        })
        .cloned()
        .expect("generic fixture should produce an npm start plan candidate");
    engine.save_run_plan(candidate).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    let values = engine.set_values_mode(true).await.unwrap();
    assert!(values.values_mode);

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(2))
        .build()
        .expect("preview client");
    let preview = info.preview_url.clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let response = client.get(&preview).send().await;
        if response
            .as_ref()
            .is_ok_and(|response| response.status().is_success())
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "generic preview did not answer: {response:?}"
        );
        sleep(Duration::from_millis(100)).await;
    }
    let html = client
        .get(&preview)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let marker = "window.__ENGINE_RECORDER__=";
    let start = html
        .find(marker)
        .expect("recorder configuration is injected");
    let rest = &html[start + marker.len()..];
    let end = rest.find("</script>").expect("recorder configuration ends");
    let recorder_config: serde_json::Value =
        serde_json::from_str(rest[..end].trim_end_matches(';').trim()).unwrap();
    let token = recorder_config["token"].as_str().unwrap().to_owned();

    let browser_root = root.clone();
    let browser_url = preview.clone();
    let output = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .arg("e2e/recorder.mjs")
            .arg(&browser_url)
            .current_dir(&browser_root)
            .output()
    })
    .await
    .expect("browser task should run")
    .expect("browser command should launch");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "recorder browser test failed with {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        output.status
    );
    assert!(
        stdout.contains("ok"),
        "recorder browser test did not report ok"
    );

    let wait_deadline = Instant::now() + Duration::from_secs(15);
    let actions = loop {
        let actions = engine.actions().expect("read actions");
        let complete = expected_actions().iter().all(|label| {
            actions
                .iter()
                .any(|action| action.label == *label && action.status == ActionStatus::Completed)
        });
        if complete {
            break actions;
        }
        if Instant::now() >= wait_deadline {
            panic!("expected browser actions did not complete: {actions:#?}");
        }
        sleep(Duration::from_millis(100)).await;
    };

    let input = actions
        .iter()
        .find(|action| action.label == "Type into \"Customer name\"")
        .expect("grouped input action");
    let input_story = engine.story(&input.id).unwrap().expect("input story");
    assert!(
        input_story
            .steps
            .iter()
            .filter(|story_step| {
                story_step.step.kind == StepKind::UiEvent
                    && story_step.step.attributes["engine.event"].is_string()
            })
            .count()
            >= 4,
        "input session should record focus/input/change/submit UI steps"
    );
    assert!(input_story.steps.iter().any(|story_step| {
        story_step.step.kind == StepKind::HttpClient
            && story_step.step.attributes["http.request.method"] == "POST"
    }));
    let values_deadline = Instant::now() + Duration::from_secs(30);
    let http_step = loop {
        let story = engine.story(&input.id).unwrap().expect("input story");
        if let Some(step) = story.steps.iter().find(|story_step| {
            story_step.step.kind == StepKind::HttpClient
                && story_step.step.attributes["http.request.method"] == "POST"
                && !story_step.step.values.is_empty()
        }) {
            break step.step.clone();
        }
        assert!(
            Instant::now() < values_deadline,
            "browser values were not captured for the input fetch"
        );
        sleep(Duration::from_millis(100)).await;
    };
    assert!(http_step.values.len() >= 2);
    let request_value = http_step
        .values
        .iter()
        .find(|value| value.label.as_deref() == Some("request body"))
        .expect("request body value");
    let request_payload = engine
        .read_payload(&request_value.hash)
        .await
        .unwrap()
        .expect("request payload");
    let request_content = String::from_utf8(request_payload.content).unwrap();
    assert!(request_content.contains("Ada"), "{request_content}");
    let response_value = http_step
        .values
        .iter()
        .find(|value| value.label.as_deref() == Some("response body"))
        .expect("response body value");
    let response_payload = engine
        .read_payload(&response_value.hash)
        .await
        .unwrap()
        .expect("response payload");
    let response_content = String::from_utf8(response_payload.content).unwrap();
    assert!(response_content.contains("Ada"), "{response_content}");
    assert!(
        response_content.contains("\"ok\":true"),
        "{response_content}"
    );

    let navigation = actions
        .iter()
        .find(|action| action.label == "Click \"Open details\"")
        .expect("navigation action");
    let navigation_story = engine
        .story(&navigation.id)
        .unwrap()
        .expect("navigation story");
    assert!(navigation_story.steps.iter().any(|story_step| {
        story_step.step.kind == StepKind::Navigation
            && story_step.step.attributes["navigation.type"] == "push"
    }));

    let websocket = actions
        .iter()
        .find(|action| action.label == "Click \"Echo WebSocket\"")
        .expect("websocket action");
    let websocket_story = engine
        .story(&websocket.id)
        .unwrap()
        .expect("websocket story");
    let websocket_steps: Vec<_> = websocket_story
        .steps
        .iter()
        .filter(|story_step| story_step.step.kind == StepKind::WebSocket)
        .collect();
    assert!(
        websocket_steps.len() >= 3,
        "websocket should record open/message/close, got {:?}",
        websocket_steps
            .iter()
            .map(|step| step.step.name.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        websocket_steps.iter().any(|story_step| {
            story_step
                .step
                .frames
                .iter()
                .any(|frame| frame.file == "web/src/main.ts")
                || story_step
                    .step
                    .call_site
                    .as_ref()
                    .is_some_and(|source| source.path == "web/src/main.ts")
        }),
        "websocket construction should resolve to web/src/main.ts"
    );

    let console = actions
        .iter()
        .find(|action| action.label == "Click \"Console error\"")
        .expect("console action");
    let console_story = engine.story(&console.id).unwrap().expect("console story");
    let console_step = console_story
        .steps
        .iter()
        .find(|story_step| story_step.step.kind == StepKind::Console)
        .expect("console step");
    assert_eq!(console_step.step.status, StepStatus::Error);
    assert!(
        console_step
            .step
            .frames
            .iter()
            .any(|frame| frame.file == "web/src/main.ts")
            || console_step
                .step
                .call_site
                .as_ref()
                .is_some_and(|source| source.path == "web/src/main.ts"),
        "console.error should resolve to web/src/main.ts"
    );

    for label in [
        "Click \"Throw JS error\"",
        "Click \"Reject promise\"",
        "Click \"XHR customer\"",
        "Click \"Fetch cross-origin\"",
    ] {
        let action = actions
            .iter()
            .find(|action| action.label == label)
            .unwrap_or_else(|| panic!("missing action {label}"));
        let story = engine.story(&action.id).unwrap().expect("action story");
        let kinds = story
            .steps
            .iter()
            .map(|story_step| action_label(story_step.step.kind))
            .collect::<Vec<_>>();
        assert!(!kinds.is_empty(), "missing steps for {label}");
    }

    // A malformed but valid JSON browser event must be rejected by the
    // pipeline without tearing down the Engine, session or stored evidence.
    let response = client
        .post(format!("{}_engine/events", preview))
        .header("x-engine-token", token)
        .json(&serde_json::json!({
            "type": "action_started",
            "trace_id": "not-a-trace",
            "root_span_id": "not-a-span",
            "label": "malformed",
            "timestamp_ms": 1,
            "frames": []
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::NO_CONTENT);
    assert!(engine.actions().unwrap().len() >= 9);
    assert!(engine.session_status().await.unwrap().is_some());
    engine.stop_session().await.unwrap();
    assert!(
        fs::read_dir(&root)
            .unwrap()
            .any(|entry| entry.unwrap().file_name() == "package.json")
    );
}
