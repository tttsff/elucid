use engine::{AdapterRegistry, Engine, IndexRunState};
use engine_adapters::{JvmAdapter, JvmAgentPaths};
use engine_domain::{SourceResolution, StepKind, StepStatus};
use engine_launch::PlanSource;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn fixture_root() -> PathBuf {
    repo_root().join("fixtures/jvm-plain")
}

fn command_available(program: &Path) -> bool {
    if program.is_file() {
        return true;
    }
    Command::new(program)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            assert_eq!(status.state, IndexRunState::Ready, "{status:?}");
            return;
        }
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn jvm_plain_adapter_end_to_end_records_methods_source_error_and_handshake() {
    let root = repo_root();
    let paths = JvmAgentPaths::from_environment(&root);
    let missing = paths.missing();
    if !missing.is_empty() || !command_available(&paths.maven) {
        if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
            panic!(
                "JVM adapter e2e prerequisites missing: {} or Maven ({})",
                missing.join(", "),
                paths.maven.display()
            );
        }
        eprintln!(
            "skipping JVM adapter e2e: missing {} or Maven ({})",
            missing.join(", "),
            paths.maven.display()
        );
        return;
    }
    let fixture = fixture_root();
    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(JvmAdapter::new(paths)));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    engine.open_project(&fixture).await.unwrap();
    wait_for_index(&engine).await;
    let view = engine.run_plan_view().await.unwrap();
    let detected = view.detected.expect("detection should run");
    let candidate = detected
        .candidates
        .iter()
        .find(|plan| plan.source == PlanSource::Adapter)
        .cloned()
        .expect("JVM adapter plan should be detected");
    engine.save_run_plan(candidate).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine
        .start_plan()
        .await
        .expect("adapter plan should start");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let orders_url = format!("{}orders", info.preview_url);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(response) = client.get(&orders_url).send().await {
            let status = response.status();
            let body = response.text().await.unwrap_or_default();
            if status.is_success() && body.contains("order-42") {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "JVM fixture did not answer through preview: apps {:?}",
            engine.actions().unwrap()
        );
        sleep(Duration::from_millis(200)).await;
    }

    let deadline = Instant::now() + Duration::from_secs(45);
    let method_action = loop {
        let actions = engine.actions().unwrap();
        let mut found = None;
        for action in &actions {
            let Some(story) = engine.story(&action.id).unwrap() else {
                continue;
            };
            if story.steps.iter().any(|story_step| {
                story_step.step.kind == StepKind::Method
                    && story_step.step.name == "OrderService.findOrder"
            }) {
                found = Some((action.id.clone(), story));
                break;
            }
        }
        if found.is_some() {
            break found.unwrap();
        }
        assert!(
            Instant::now() < deadline,
            "method evidence did not arrive; actions {:?}",
            engine.actions().unwrap()
        );
        sleep(Duration::from_millis(200)).await;
    };
    let (method_action_id, method_story) = method_action;
    let method_step = method_story
        .steps
        .iter()
        .find(|story_step| {
            story_step.step.kind == StepKind::Method
                && story_step.step.name == "OrderService.findOrder"
        })
        .expect("method step")
        .step
        .clone();
    assert_eq!(method_step.status, StepStatus::Ok);
    assert_eq!(
        method_step
            .adapter
            .as_ref()
            .map(|adapter| adapter.adapter_id.as_str()),
        Some("jvm")
    );
    let source = method_step.source.expect("method source");
    assert_eq!(source.resolution, SourceResolution::Direct);
    assert!(
        source.path.ends_with("OrderService.java"),
        "{}",
        source.path
    );
    assert!(source.start_line > 0);
    assert!(
        method_step.frames.iter().any(|frame| frame
            .function
            .as_deref()
            .is_some_and(|function| function.ends_with("OrderController.handle"))),
        "frames: {:?}",
        method_step.frames
    );

    let error_url = format!("{}error", info.preview_url);
    let response = client.get(&error_url).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 500);
    let deadline = Instant::now() + Duration::from_secs(30);
    let failed = loop {
        let actions = engine.actions().unwrap();
        let mut failed = None;
        for action in &actions {
            if let Some(story) = engine.story(&action.id).unwrap() {
                for story_step in &story.steps {
                    if story_step.step.kind == StepKind::Method
                        && story_step.step.name == "OrderService.fail"
                        && story_step.step.status == StepStatus::Error
                    {
                        failed = Some(story_step.step.clone());
                        break;
                    }
                }
            }
            if failed.is_some() {
                break;
            }
        }
        if failed.is_some() {
            break failed.unwrap();
        }
        assert!(
            Instant::now() < deadline,
            "error method evidence did not arrive"
        );
        sleep(Duration::from_millis(200)).await;
    };
    assert!(
        failed
            .error
            .as_deref()
            .is_some_and(|error| error.contains("fixture failure")),
        "error: {:?}",
        failed.error
    );

    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let capabilities = engine.capabilities().await;
        let attached = capabilities
            .agents
            .iter()
            .any(|agent| agent.agent_id == "engine-jvm");
        let state = capabilities
            .runtime_adapters
            .iter()
            .find(|adapter| adapter.adapter_id == "jvm")
            .map(|adapter| adapter.state.as_str());
        if attached && state == Some("attached") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "JVM handshake/capability did not attach: agents {:?} adapters {:?}",
            capabilities.agents,
            capabilities.runtime_adapters
        );
        sleep(Duration::from_millis(200)).await;
    }
    assert!(
        !method_action_id.to_string().is_empty(),
        "method action should have an id"
    );
    engine.stop_session().await.unwrap();
}
