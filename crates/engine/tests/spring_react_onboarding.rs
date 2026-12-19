use engine::{AdapterRegistry, Engine, IndexRunState};
use engine_adapters::{JvmAdapter, JvmAgentPaths, ReactAdapter, SpringBootAdapter};
use engine_domain::{SourceResolution, Stage, StepKind};
use engine_launch::PlanSource;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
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

fn node_available() -> bool {
    Command::new("node")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            assert_eq!(status.state, IndexRunState::Ready, "{status:?}");
            return;
        }
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn spring_react_onboarding_shows_the_observed_flow_with_react_and_spring_mapping() {
    let _guard = SERIAL.lock().await;
    let repo = repo_root();
    let fixture = repo.join("fixtures/web-spring");
    let paths = JvmAgentPaths::from_environment(&repo);
    let missing = paths.missing();
    let playwright = fixture.join("web/node_modules/playwright/package.json");
    if !missing.is_empty()
        || !command_available(&paths.maven)
        || !node_available()
        || !playwright.is_file()
    {
        if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
            panic!(
                "Spring/React onboarding e2e prerequisites missing: {} or Maven/Node/Playwright",
                missing.join(", ")
            );
        }
        eprintln!(
            "skipping Spring/React onboarding e2e: missing {} or Maven/Node/Playwright",
            missing.join(", ")
        );
        return;
    }
    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(JvmAdapter::new(paths)));
    registry.register_runtime(Arc::new(SpringBootAdapter::new()));
    registry.register_browser(Arc::new(ReactAdapter::new()));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    engine.open_project(&fixture).await.unwrap();
    wait_for_index(&engine).await;
    let capabilities = engine.capabilities().await;
    assert!(
        capabilities
            .browser_adapters
            .iter()
            .any(|adapter| adapter.adapter_id == "react" && adapter.state == "available"),
        "React adapter capability: {:?}",
        capabilities.browser_adapters
    );
    let view = engine.run_plan_view().await.unwrap();
    let candidate = view
        .detected
        .expect("detection")
        .candidates
        .into_iter()
        .find(|plan| plan.source == PlanSource::Adapter)
        .expect("JVM adapter plan for the Spring fixture");
    engine.save_run_plan(candidate).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine
        .start_plan()
        .await
        .expect("Spring Boot app should start");
    let output = tokio::task::spawn_blocking({
        let fixture = fixture.clone();
        let preview = info.preview_url.clone();
        move || {
            Command::new("node")
                .arg("web/e2e/onboarding.mjs")
                .arg(&preview)
                .current_dir(&fixture)
                .output()
        }
    })
    .await
    .expect("playwright task")
    .expect("playwright command");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "onboarding browser failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("ok"),
        "playwright did not report ok: {stdout}"
    );

    let deadline = Instant::now() + Duration::from_secs(60);
    let (action_id, story) = loop {
        let actions = engine.actions().unwrap();
        let mut found = None;
        for action in &actions {
            let Some(story) = engine.story(&action.id).unwrap() else {
                continue;
            };
            let has_click = story.steps.iter().any(|story_step| {
                story_step.step.kind == StepKind::UiEvent
                    && story_step.step.attributes["react.handler"] == "loadOrders"
                    && story_step.step.name.contains("Load orders")
            });
            let has_controller = story.steps.iter().any(|story_step| {
                story_step.step.kind == StepKind::Method
                    && story_step.step.name == "OrderController.list"
                    && story_step.step.attributes["spring.component"] == "controller"
            });
            let has_external = story.steps.iter().any(|story_step| {
                story_step.step.kind == StepKind::HttpClient
                    && story_step.step.stage == Stage::External
            });
            if has_click && has_controller && has_external {
                found = Some((action.id.clone(), story));
                break;
            }
        }
        if let Some(found) = found {
            break found;
        }
        assert!(
            Instant::now() < deadline,
            "onboarding story did not complete; actions {:?}",
            engine.actions().unwrap()
        );
        sleep(Duration::from_millis(250)).await;
    };
    let _ = action_id;
    let kinds = story
        .steps
        .iter()
        .map(|step| (step.step.kind, step.step.name.clone()))
        .collect::<Vec<_>>();
    let click = story
        .steps
        .iter()
        .find(|step| {
            step.step.kind == StepKind::UiEvent
                && step.step.attributes["react.handler"] == "loadOrders"
        })
        .expect("React click step")
        .step
        .clone();
    assert_eq!(click.attributes["react.component"], "App");
    assert_eq!(click.attributes["react.stack"], "App");
    assert_eq!(
        click.adapter.as_ref().map(|a| a.adapter_id.as_str()),
        Some("react")
    );
    let source = click.source.as_ref().expect("React handler source");
    assert_eq!(source.resolution, SourceResolution::Inferred);
    assert_eq!(source.path, "web/src/App.tsx");
    assert!(source.ucm_node_id.is_some());

    let browser_fetch = story
        .steps
        .iter()
        .find(|step| {
            step.step.kind == StepKind::HttpClient
                && step.step.attributes["url.full"]
                    .as_str()
                    .is_some_and(|url| url.ends_with("/api/orders"))
        })
        .unwrap_or_else(|| panic!("browser fetch step missing: {kinds:?}"));
    assert_eq!(browser_fetch.step.stage, Stage::Network);
    let controller = story
        .steps
        .iter()
        .find(|step| step.step.kind == StepKind::Method && step.step.name == "OrderController.list")
        .expect("controller method");
    assert_eq!(controller.step.attributes["spring.component"], "controller");
    assert_eq!(controller.step.attributes["spring.route"], "/api/orders");
    assert_eq!(
        controller
            .step
            .source
            .as_ref()
            .map(|source| source.resolution),
        Some(SourceResolution::Direct)
    );
    let service = story
        .steps
        .iter()
        .find(|step| step.step.kind == StepKind::Method && step.step.name == "OrderService.list")
        .expect("service method");
    assert_eq!(service.step.attributes["spring.component"], "service");
    let repository = story
        .steps
        .iter()
        .find(|step| {
            step.step.kind == StepKind::Method && step.step.name == "OrderRepository.findAll"
        })
        .expect("repository method");
    assert_eq!(repository.step.attributes["spring.component"], "repository");
    let sql = story
        .steps
        .iter()
        .find(|step| step.step.kind == StepKind::DbQuery)
        .expect("SQL step");
    assert_eq!(sql.step.attributes["spring.data_access"], "true");
    assert_eq!(sql.step.attributes["db.system"], "h2");
    let external = story
        .steps
        .iter()
        .find(|step| {
            step.step.kind == StepKind::HttpClient
                && step.step.stage == Stage::External
                && step.step.attributes["url.full"]
                    .as_str()
                    .is_some_and(|url| url.contains("192.0.2.1"))
        })
        .expect("external client step");
    assert_eq!(external.step.stage, Stage::External);
    assert!(
        story
            .steps
            .iter()
            .any(|step| step.step.kind == StepKind::HttpServer)
    );
    let position = |step: &engine_domain::Step| {
        story
            .steps
            .iter()
            .position(|candidate| candidate.step.id == step.id)
            .unwrap_or_else(|| panic!("missing step {}: {kinds:?}", step.name))
    };
    let controller_step = controller.step.clone();
    let service_step = service.step.clone();
    let repository_step = repository.step.clone();
    let sql_step = sql.step.clone();
    let external_step = external.step.clone();
    assert!(position(&click) < position(&controller_step));
    assert!(position(&controller_step) < position(&service_step));
    assert!(position(&service_step) < position(&repository_step));
    assert!(position(&repository_step) < position(&sql_step));
    assert!(position(&sql_step) < position(&external_step));
    assert!(position(&browser_fetch.step) < position(&controller_step));
    engine.stop_session().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn jvm_only_path_still_records_generic_evidence_and_keeps_search_and_read() {
    let _guard = SERIAL.lock().await;
    let repo = repo_root();
    let fixture = repo.join("fixtures/web-spring");
    let paths = JvmAgentPaths::from_environment(&repo);
    let missing = paths.missing();
    let playwright = fixture.join("web/node_modules/playwright/package.json");
    if !missing.is_empty()
        || !command_available(&paths.maven)
        || !node_available()
        || !playwright.is_file()
    {
        if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
            panic!(
                "JVM-only removal e2e prerequisites missing: {} or Maven/Node/Playwright",
                missing.join(", ")
            );
        }
        eprintln!(
            "skipping JVM-only removal e2e: missing {} or Maven/Node/Playwright",
            missing.join(", ")
        );
        return;
    }
    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    registry.register_runtime(Arc::new(JvmAdapter::new(paths)));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    engine.open_project(&fixture).await.unwrap();
    wait_for_index(&engine).await;
    assert!(
        engine.capabilities().await.browser_adapters.is_empty(),
        "no React adapter is registered"
    );
    let candidate = engine
        .run_plan_view()
        .await
        .unwrap()
        .detected
        .expect("detection")
        .candidates
        .into_iter()
        .find(|plan| plan.source == PlanSource::Adapter)
        .expect("JVM plan");
    engine.save_run_plan(candidate).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine
        .start_plan()
        .await
        .expect("JVM-only Spring app should start");
    let output = tokio::task::spawn_blocking({
        let fixture = fixture.clone();
        let preview = info.preview_url.clone();
        move || {
            Command::new("node")
                .arg("web/e2e/onboarding.mjs")
                .arg(&preview)
                .current_dir(&fixture)
                .output()
        }
    })
    .await
    .expect("playwright task")
    .expect("playwright command");
    assert!(
        output.status.success(),
        "JVM-only onboarding browser failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let story = loop {
        let actions = engine.actions().unwrap();
        let mut found = None;
        for action in &actions {
            let Some(story) = engine.story(&action.id).unwrap() else {
                continue;
            };
            let has_click = story.steps.iter().any(|step| {
                step.step.kind == StepKind::UiEvent && step.step.name.contains("Load orders")
            });
            let has_controller = story.steps.iter().any(|step| {
                step.step.kind == StepKind::Method && step.step.name == "OrderController.list"
            });
            let has_sql = story
                .steps
                .iter()
                .any(|step| step.step.kind == StepKind::DbQuery);
            if has_click && has_controller && has_sql {
                found = Some(story);
                break;
            }
        }
        if let Some(story) = found {
            break story;
        }
        assert!(Instant::now() < deadline, "JVM-only story did not complete");
        sleep(Duration::from_millis(250)).await;
    };
    for step in &story.steps {
        assert!(
            !step.step.attributes.as_object().is_some_and(|attributes| {
                attributes
                    .keys()
                    .any(|key| key.starts_with("spring.") || key.starts_with("react."))
            }),
            "Spring/React enrichment must be absent without those adapters: {:?}",
            step.step.attributes
        );
    }
    let click = story
        .steps
        .iter()
        .find(|step| step.step.kind == StepKind::UiEvent && step.step.name.contains("Load orders"))
        .expect("generic click step");
    assert!(click.step.adapter.is_none());
    assert!(click.step.source.is_none());
    assert!(story.steps.iter().any(|step| {
        step.step.kind == StepKind::HttpClient && step.step.stage == Stage::External
    }));
    let source = engine.read_source("web/src/App.tsx").await.unwrap();
    assert!(source.content.contains("loadOrders"));
    let results = engine
        .search(engine::SearchRequest {
            query: "loadOrders".into(),
            mode: engine::SearchMode::Literal,
            limit: Some(5),
        })
        .await
        .unwrap();
    assert!(
        results
            .results
            .iter()
            .any(|result| result.path.ends_with("App.tsx")),
        "search results: {:?}",
        results.results
    );
    engine.stop_session().await.unwrap();
}
