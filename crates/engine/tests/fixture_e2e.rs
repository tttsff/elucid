use engine::{Engine, EngineError, IndexRunState, IndexStatus, ManualStart};
use engine_domain::{
    Action, ActionKind, ActionStatus, SourceResolution, StepKind, StepStatus, Story,
};
use engine_launch::PlanSource;
use engine_ucm::UcmNodeKind;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

struct EngineGuard {
    engine: Option<Engine>,
}

impl EngineGuard {
    fn new(engine: Engine) -> Self {
        Self {
            engine: Some(engine),
        }
    }

    fn engine(&self) -> &Engine {
        self.engine.as_ref().expect("engine guard is still held")
    }
}

impl Drop for EngineGuard {
    fn drop(&mut self) {
        let Some(engine) = self.engine.take() else {
            return;
        };
        let cleanup = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                eprintln!("fixture e2e: could not build cleanup runtime");
                return;
            };
            if let Err(error) = runtime.block_on(engine.stop_session()) {
                eprintln!("fixture e2e: session cleanup failed: {error}");
            }
        });
        let _ = cleanup.join();
    }
}

fn fixture_root() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/web-sql");
    assert!(
        root.join("dist/index.html").is_file(),
        "fixture is not built; run: cd fixtures/web-sql && npm ci && npm run build (see fixtures/web-sql/README.md)"
    );
    assert!(
        root.join("node_modules/playwright/package.json").is_file(),
        "fixture dependencies or Playwright are missing; run: cd fixtures/web-sql && npm ci && npx playwright install chromium (see fixtures/web-sql/README.md)"
    );
    let has_source_map = fs::read_dir(root.join("dist/assets")).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                == Some("map")
        })
    });
    assert!(
        has_source_map,
        "fixture build is missing JS source maps; rebuild the fixture (see fixtures/web-sql/README.md)"
    );
    root.canonicalize().expect("fixture root should resolve")
}

fn story_has_all_kinds(story: &Story) -> bool {
    [
        StepKind::UiEvent,
        StepKind::HttpClient,
        StepKind::HttpServer,
        StepKind::DbQuery,
    ]
    .iter()
    .all(|kind| {
        story
            .steps
            .iter()
            .any(|story_step| story_step.step.kind == *kind)
    })
}

async fn wait_for_index(engine: &Engine) -> IndexStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            return status;
        }
        if Instant::now() >= deadline {
            panic!("fixture index did not finish before the deadline: {status:?}");
        }
        sleep(Duration::from_millis(10)).await;
    }
}

async fn wait_for_preview(client: &reqwest::Client, preview_url: &str) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let error = match client.get(preview_url).send().await {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) => format!("HTTP {}", response.status()),
            Err(error) => error.to_string(),
        };
        if Instant::now() >= deadline {
            return Err(error);
        }
        sleep(Duration::from_millis(100)).await;
    }
}

fn describe_story(story: &Story) -> String {
    if story.steps.is_empty() {
        return "  (no steps)".to_owned();
    }
    story
        .steps
        .iter()
        .map(|story_step| {
            let step = &story_step.step;
            let location = step
                .source
                .as_ref()
                .or(step.call_site.as_ref())
                .map(|source| format!("{}:{}", source.path, source.start_line))
                .unwrap_or_else(|| "unknown".to_owned());
            format!(
                "  depth={} kind={:?} id={} parent={:?} name={:?} resolution={:?} at {location}",
                story_step.depth,
                step.kind,
                step.id,
                step.parent_id,
                step.name,
                step.source_resolution
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn collect_story_failures(actions: &[Action], action: &Action, story: &Story) -> Vec<String> {
    let mut failures = Vec::new();
    if actions.len() != 1 {
        failures.push(format!(
            "expected exactly one action, found {}",
            actions.len()
        ));
    }
    let click_actions = actions
        .iter()
        .filter(|candidate| candidate.label.starts_with("Click "))
        .count();
    if click_actions != 1 {
        failures.push(format!(
            "expected exactly one Click action, found {click_actions}"
        ));
    }
    if action.label != "Click \"Load order\"" {
        failures.push(format!("unexpected action label: {:?}", action.label));
    }
    if action.status != ActionStatus::Completed {
        failures.push(format!("unexpected action status: {:?}", action.status));
    }
    if action.kind != ActionKind::Ui {
        failures.push(format!("unexpected action kind: {:?}", action.kind));
    }
    if story.action.id != action.id {
        failures.push("story action does not match the selected action".to_owned());
    }

    let expected_kinds = [
        StepKind::UiEvent,
        StepKind::HttpClient,
        StepKind::HttpServer,
        StepKind::DbQuery,
    ];
    let actual_kinds = story
        .steps
        .iter()
        .map(|story_step| story_step.step.kind)
        .collect::<Vec<_>>();
    if actual_kinds != expected_kinds {
        failures.push(format!(
            "expected story kinds {:?}, found {:?}",
            expected_kinds, actual_kinds
        ));
    }
    let depths = story
        .steps
        .iter()
        .map(|story_step| story_step.depth)
        .collect::<Vec<_>>();
    if depths != vec![0, 1, 2, 3] {
        failures.push(format!("expected depths [0, 1, 2, 3], found {depths:?}"));
    }
    for kind in expected_kinds {
        let count = story
            .steps
            .iter()
            .filter(|story_step| story_step.step.kind == kind)
            .count();
        if count != 1 {
            failures.push(format!("expected exactly one {kind:?} step, found {count}"));
        }
    }

    let ui = story
        .steps
        .iter()
        .find(|story_step| story_step.step.kind == StepKind::UiEvent);
    let fetch = story
        .steps
        .iter()
        .find(|story_step| story_step.step.kind == StepKind::HttpClient);
    let server = story
        .steps
        .iter()
        .find(|story_step| story_step.step.kind == StepKind::HttpServer);
    let db = story
        .steps
        .iter()
        .find(|story_step| story_step.step.kind == StepKind::DbQuery);

    if let Some(ui) = ui {
        if ui.step.parent_id.is_some() {
            failures.push("the UI root step must not have a parent".to_owned());
        }
        if ui.step.name != action.label {
            failures.push(format!(
                "the UI step name should match the action label, found {:?}",
                ui.step.name
            ));
        }
    }
    if let Some(fetch) = fetch {
        if fetch.step.name != "GET /api/orders/1" {
            failures.push(format!("unexpected fetch step name: {:?}", fetch.step.name));
        }
        if fetch.step.status != StepStatus::Ok {
            failures.push(format!("unexpected fetch status: {:?}", fetch.step.status));
        }
        if fetch.step.source_resolution != SourceResolution::Mapped {
            failures.push(format!(
                "fetch step should be Mapped, found {:?}",
                fetch.step.source_resolution
            ));
        }
        match &fetch.step.call_site {
            Some(source) if source.path.ends_with("web/src/App.tsx") => {}
            other => failures.push(format!(
                "fetch call_site should end with web/src/App.tsx, found {other:?}"
            )),
        }
        if fetch.step.attributes["http.request.method"].as_str() != Some("GET") {
            failures.push(format!(
                "fetch attributes should contain GET method, found {}",
                fetch.step.attributes
            ));
        }
        if !fetch
            .step
            .attributes
            .get("url.full")
            .and_then(|value| value.as_str())
            .is_some_and(|url| url.ends_with("/api/orders/1"))
        {
            failures.push(format!(
                "fetch attributes should contain the request URL, found {}",
                fetch.step.attributes
            ));
        }
        if fetch.step.attributes["http.response.status_code"].as_u64() != Some(200) {
            failures.push(format!(
                "fetch attributes should contain response status 200, found {}",
                fetch.step.attributes
            ));
        }
        if fetch.step.attributes.to_string().contains("traceparent") {
            failures.push("fetch attributes must not contain trace headers".to_owned());
        }
    }
    if let (Some(ui), Some(fetch)) = (ui, fetch)
        && fetch.step.parent_id != Some(ui.step.id.clone())
    {
        failures.push("fetch step is not a child of the UI root".to_owned());
    }
    if let Some(server) = server {
        if server.step.status != StepStatus::Ok {
            failures.push(format!(
                "unexpected server status: {:?}",
                server.step.status
            ));
        }
        if server.step.source_resolution != SourceResolution::Direct {
            failures.push(format!(
                "server step should be Direct, found {:?}",
                server.step.source_resolution
            ));
        }
        match &server.step.source {
            Some(source) if source.path.ends_with("server.mjs") => {}
            other => failures.push(format!(
                "server source should end with server.mjs, found {other:?}"
            )),
        }
    }
    if let Some(db) = db {
        if db.step.status != StepStatus::Ok {
            failures.push(format!("unexpected db status: {:?}", db.step.status));
        }
        if db.step.source_resolution != SourceResolution::Direct {
            failures.push(format!(
                "db step should be Direct, found {:?}",
                db.step.source_resolution
            ));
        }
        match &db.step.source {
            Some(source) if source.path.ends_with("server.mjs") => {}
            other => {
                failures.push(format!(
                    "db source should end with server.mjs, found {other:?}"
                ));
            }
        }
    }
    if let (Some(fetch), Some(server)) = (fetch, server)
        && server.step.parent_id != Some(fetch.step.id.clone())
    {
        failures.push("server step is not a child of the fetch step".to_owned());
    }
    if let (Some(server), Some(db)) = (server, db)
        && db.step.parent_id != Some(server.step.id.clone())
    {
        failures.push("db step is not a child of the server step".to_owned());
    }
    if let (Some(ui), Some(fetch), Some(server), Some(db)) = (ui, fetch, server, db) {
        let traces = [
            &ui.step.trace_id,
            &fetch.step.trace_id,
            &server.step.trace_id,
            &db.step.trace_id,
        ];
        if !traces.windows(2).all(|pair| pair[0] == pair[1]) {
            failures.push("UI, fetch, server, and db steps do not share one trace".to_owned());
        }
    }
    for story_step in &story.steps {
        let step = &story_step.step;
        if step.action_id != Some(action.id.clone()) {
            failures.push(format!(
                "step {:?} is not attached to the action",
                step.kind
            ));
        }
        if step.source.is_none()
            && step.call_site.is_none()
            && step.source_resolution != SourceResolution::Unknown
        {
            failures.push(format!(
                "step {:?} has neither a source nor an explicit Unknown resolution",
                step.kind
            ));
        }
    }

    failures
}

#[tokio::test(flavor = "multi_thread")]
async fn fixture_click_produces_complete_story() {
    let fixture_root = fixture_root();
    let dir = tempdir().expect("temp data directory");
    let data_dir = dir.path().join("data");
    let engine = Engine::new(&data_dir).expect("engine should initialize");
    let guard = EngineGuard::new(engine);
    let engine = guard.engine();

    let summary = engine
        .open_project(&fixture_root)
        .await
        .expect("fixture project should open");
    assert_eq!(
        summary.files, 0,
        "the first open returns before background indexing completes"
    );
    let status = wait_for_index(engine).await;
    assert_eq!(status.state, IndexRunState::Ready);
    assert!(status.files > 0, "fixture should expose files");
    assert!(status.ucm_nodes > 0, "fixture should expose UCM nodes");

    let projects = engine_code::load_project(&fixture_root).expect("fixture should reload");
    assert!(
        projects.ucm.nodes.iter().any(|node| {
            node.kind == UcmNodeKind::Function
                && node.file == "web/src/App.tsx"
                && node.name == "App"
        }),
        "expected an App function node for web/src/App.tsx in the UCM seed"
    );

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("ephemeral port");
    let port = listener.local_addr().expect("listener address").port();
    drop(listener);

    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["server.mjs".into()],
            port,
        })
        .await
        .expect("manual session should start");
    assert!(
        info.preview_url.starts_with("http://127.0.0.1:"),
        "unexpected preview URL: {}",
        info.preview_url
    );

    assert!(
        matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["server.mjs".into()],
                    port,
                })
                .await,
            Err(EngineError::SessionActive)
        ),
        "a second start_manual must fail with SessionActive"
    );
    assert!(
        matches!(
            engine.open_project(&fixture_root).await,
            Err(EngineError::SessionActive)
        ),
        "open_project must fail while the session is active"
    );

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .expect("preview polling client");
    wait_for_preview(&client, &info.preview_url)
        .await
        .unwrap_or_else(|error| {
            panic!(
                "preview {} did not answer 2xx within 10 s: {error}",
                info.preview_url
            )
        });

    let click_root = fixture_root.clone();
    let click_url = info.preview_url.clone();
    let click_output = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .arg("e2e/click.mjs")
            .arg(&click_url)
            .current_dir(&click_root)
            .output()
    })
    .await
    .expect("browser click task should run")
    .expect("browser click command should launch");
    let stdout = String::from_utf8_lossy(&click_output.stdout);
    let stderr = String::from_utf8_lossy(&click_output.stderr);
    assert!(
        click_output.status.success(),
        "browser click failed with {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        click_output.status
    );
    assert!(
        stdout.contains("ok"),
        "browser click did not report ok\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let wait_deadline = Instant::now() + Duration::from_secs(15);
    let action = loop {
        let actions = engine.actions().expect("read actions");
        if let Some(completed) = actions.iter().find(|candidate| {
            candidate.status == ActionStatus::Completed && candidate.label.starts_with("Click ")
        }) {
            let story = engine
                .story(&completed.id)
                .expect("read story")
                .expect("completed action should have a story");
            if story_has_all_kinds(&story) {
                break completed.clone();
            }
        }
        if Instant::now() >= wait_deadline {
            let actions = engine.actions().expect("read actions on timeout");
            let story = actions
                .iter()
                .find(|candidate| candidate.label.starts_with("Click "))
                .and_then(|candidate| engine.story(&candidate.id).expect("read story on timeout"));
            let story_text = story
                .as_ref()
                .map(describe_story)
                .unwrap_or_else(|| "  (no story)".to_owned());
            panic!(
                "timed out waiting for the fixture action and story\nactions: {actions:#?}\nstory:\n{story_text}"
            );
        }
        sleep(Duration::from_millis(100)).await;
    };
    sleep(Duration::from_millis(300)).await;

    let actions = engine.actions().expect("read actions after story");
    let story = engine
        .story(&action.id)
        .expect("read final story")
        .expect("final story should exist");
    let failures = collect_story_failures(&actions, &action, &story);
    if !failures.is_empty() {
        let story_text = describe_story(&story);
        panic!(
            "fixture flow checks failed:\n{}\nstory:\n{story_text}",
            failures.join("\n")
        );
    }

    let prefix = format!("{}-", info.session_id);
    let session_records_dir = data_dir.join("sessions");
    let has_active_record = fs::read_dir(&session_records_dir)
        .map(|entries| {
            entries.filter_map(Result::ok).any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(prefix.as_str())
            })
        })
        .unwrap_or(false);
    assert!(
        has_active_record,
        "a per-node session record should exist while active"
    );
    engine.stop_session().await.expect("session should stop");
    let sessions_dir = data_dir.join("sessions");
    let mut records = Vec::new();
    if sessions_dir.is_dir() {
        for entry in fs::read_dir(&sessions_dir).expect("read sessions directory") {
            records.push(entry.expect("session record entry").path());
        }
    }
    assert!(
        records.is_empty(),
        "session records should be removed after stop: {records:#?}"
    );
    engine
        .open_project(&fixture_root)
        .await
        .expect("an inactive engine should allow reopening the project");
    wait_for_index(engine).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn detected_plan_starts_web_sql_with_an_allocated_port_and_complete_story() {
    let fixture_root = fixture_root();
    let dir = tempdir().expect("temp data directory");
    let data_dir = dir.path().join("data");
    let engine = Engine::new(&data_dir).expect("engine should initialize");
    let guard = EngineGuard::new(engine);
    let engine = guard.engine();

    engine
        .open_project(&fixture_root)
        .await
        .expect("fixture project should open");
    assert_eq!(wait_for_index(engine).await.state, IndexRunState::Ready);

    let view = engine.run_plan_view().await.expect("run plan view");
    assert!(view.saved.is_none(), "a fresh fixture has no saved plan");
    let detected = view.detected.expect("detection should run");
    assert!(
        !detected.candidates.is_empty(),
        "the fixture should produce detected plans"
    );
    let candidate = detected
        .candidates
        .into_iter()
        .find(|plan| {
            plan.source == PlanSource::GenericLauncher
                && plan.nodes.iter().any(|node| {
                    node.command.program == "npm" && node.command.args == ["run", "start"]
                })
        })
        .expect("web-sql should produce an npm run start candidate");
    assert!(
        candidate.nodes.iter().any(|node| {
            node.evidence
                .iter()
                .any(|evidence| evidence.path == "package.json")
        }),
        "detected candidate must carry package.json evidence"
    );
    assert!(
        candidate.preview.is_some(),
        "the fixture plan has a preview"
    );

    let preferred = candidate
        .nodes
        .iter()
        .flat_map(|node| node.ports.iter())
        .map(|port| port.preferred)
        .next()
        .expect("the fixture plan has a port");
    // Hold the preferred port when possible so the assertion below proves the
    // session uses a supervisor-allocated alternative rather than the default.
    let held = TcpListener::bind(("127.0.0.1", preferred)).ok();

    let saved = engine
        .save_run_plan(candidate)
        .await
        .expect("plan save should succeed");
    assert!(saved.confirmation_required);
    let confirmed = engine
        .confirm_run_plan()
        .await
        .expect("plan confirmation should succeed");
    assert!(!confirmed.confirmation_required);
    let info = engine
        .start_plan()
        .await
        .expect("confirmed plan should start");
    assert!(
        info.preview_url.starts_with("http://127.0.0.1:"),
        "unexpected preview URL: {}",
        info.preview_url
    );
    let allocated = info
        .nodes
        .iter()
        .flat_map(|node| node.ports.values().copied())
        .next()
        .expect("the session node should report its allocated port");
    if held.is_some() {
        assert_ne!(
            allocated, preferred,
            "the session must not reuse the held preferred port"
        );
    }
    assert_eq!(
        info.capabilities.preview.state, "available",
        "the plan preview must be reported as available"
    );

    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(1))
        .build()
        .expect("preview polling client");
    wait_for_preview(&client, &info.preview_url)
        .await
        .unwrap_or_else(|error| {
            panic!(
                "preview {} did not answer 2xx within 10 s: {error}",
                info.preview_url
            )
        });

    let click_root = fixture_root.clone();
    let click_url = info.preview_url.clone();
    let click_output = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .arg("e2e/click.mjs")
            .arg(&click_url)
            .current_dir(&click_root)
            .output()
    })
    .await
    .expect("browser click task should run")
    .expect("browser click command should launch");
    let stdout = String::from_utf8_lossy(&click_output.stdout);
    let stderr = String::from_utf8_lossy(&click_output.stderr);
    assert!(
        click_output.status.success(),
        "browser click failed with {:?}\nstdout:\n{stdout}\nstderr:\n{stderr}",
        click_output.status
    );
    assert!(
        stdout.contains("ok"),
        "browser click did not report ok\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );

    let wait_deadline = Instant::now() + Duration::from_secs(15);
    let action = loop {
        let actions = engine.actions().expect("read actions");
        if let Some(completed) = actions.iter().find(|candidate| {
            candidate.status == ActionStatus::Completed && candidate.label.starts_with("Click ")
        }) {
            let story = engine
                .story(&completed.id)
                .expect("read story")
                .expect("completed action should have a story");
            if story_has_all_kinds(&story) {
                break completed.clone();
            }
        }
        if Instant::now() >= wait_deadline {
            panic!("timed out waiting for the detected-plan click action");
        }
        sleep(Duration::from_millis(100)).await;
    };
    sleep(Duration::from_millis(300)).await;
    let actions = engine.actions().expect("read actions after story");
    let story = engine
        .story(&action.id)
        .expect("read final story")
        .expect("final story should exist");
    let failures = collect_story_failures(&actions, &action, &story);
    if !failures.is_empty() {
        panic!(
            "detected-plan flow checks failed:\n{}\nstory:\n{}",
            failures.join("\n"),
            describe_story(&story)
        );
    }

    engine.stop_session().await.expect("session should stop");
    let sessions_dir = data_dir.join("sessions");
    let remaining = fs::read_dir(&sessions_dir)
        .map(|entries| entries.filter_map(Result::ok).count())
        .unwrap_or(0);
    assert_eq!(
        remaining, 0,
        "detected-plan stop should remove every session record"
    );
}
