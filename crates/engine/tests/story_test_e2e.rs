use engine::{Engine, IndexRunState, StoryTestPreviewRequest, StoryTestSaveRequest};
use engine_evidence::{StoryTestKind, StoryTestOptions, StoryTestRunner};
use engine_launch::PlanSource;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::time::sleep;

fn fixture_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/web-story-tests")
        .canonicalize()
        .expect("story test fixture")
}

fn copy_fixture(destination: &Path) {
    let source = fixture_source();
    assert!(
        source
            .join("node_modules/@playwright/test/package.json")
            .is_file(),
        "story test fixture dependencies are missing; run: cd fixtures/web-story-tests && npm ci"
    );
    fs::create_dir_all(destination).unwrap();
    for name in [
        "package.json",
        "package-lock.json",
        "playwright.config.mjs",
        "index.html",
        "server.mjs",
    ] {
        fs::copy(source.join(name), destination.join(name)).unwrap();
    }
    fs::create_dir_all(destination.join("e2e")).unwrap();
    fs::copy(
        source.join("e2e/record.mjs"),
        destination.join("e2e/record.mjs"),
    )
    .unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        source.join("node_modules"),
        destination.join("node_modules"),
    )
    .unwrap();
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
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

fn run_playwright(root: &Path, file: &str, base_url: &str) -> std::process::Output {
    Command::new("npx")
        .args(["playwright", "test", file, "--reporter=line"])
        .current_dir(root)
        .env("STORY_TEST_BASE_URL", base_url)
        .output()
        .expect("playwright")
}

fn run_vitest(root: &Path, file: &str, base_url: &str) -> std::process::Output {
    Command::new("npx")
        .args(["vitest", "run", file])
        .current_dir(root)
        .env("STORY_TEST_BASE_URL", base_url)
        .output()
        .expect("vitest")
}

#[tokio::test]
async fn generated_story_tests_pass_on_the_sample_app_and_fail_when_it_breaks() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    copy_fixture(&root);
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;

    let view = engine.run_plan_view().await.unwrap();
    let candidate = view
        .detected
        .expect("detection")
        .candidates
        .into_iter()
        .find(|plan| {
            plan.source == PlanSource::GenericLauncher
                && plan.nodes.iter().any(|node| {
                    node.command.program == "npm" && node.command.args == ["run", "start"]
                })
        })
        .expect("npm start plan");
    engine.save_run_plan(candidate).await.unwrap();
    engine.confirm_run_plan().await.unwrap();
    let info = engine.start_plan().await.unwrap();
    engine.set_values_mode(true).await.unwrap();

    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let preview = info.preview_url.clone();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if client
            .get(&preview)
            .send()
            .await
            .is_ok_and(|response| response.status().is_success())
        {
            break;
        }
        assert!(Instant::now() < deadline, "preview did not answer");
        sleep(Duration::from_millis(100)).await;
    }

    let browser_root = root.clone();
    let browser_url = preview.clone();
    let output = tokio::task::spawn_blocking(move || {
        Command::new("node")
            .arg("e2e/record.mjs")
            .arg(&browser_url)
            .current_dir(&browser_root)
            .output()
    })
    .await
    .unwrap()
    .unwrap();
    assert!(
        output.status.success(),
        "recording failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let wait_deadline = Instant::now() + Duration::from_secs(15);
    let save_action = loop {
        let actions = engine.project_actions().await.unwrap();
        if let Some(action) = actions.iter().find(|action| {
            action.status == engine_domain::ActionStatus::Completed
                && engine
                    .story(&action.id)
                    .ok()
                    .flatten()
                    .is_some_and(|story| {
                        story.steps.iter().any(|story_step| {
                            let step = &story_step.step;
                            step.attributes
                                .get("http.request.method")
                                .and_then(|value| value.as_str())
                                == Some("POST")
                                && step
                                    .values
                                    .iter()
                                    .any(|value| value.label.as_deref() == Some("request body"))
                        })
                    })
        }) {
            break action.clone();
        }
        assert!(
            Instant::now() < wait_deadline,
            "save action was not recorded: {actions:#?}"
        );
        sleep(Duration::from_millis(100)).await;
    };

    let draft = engine
        .preview_story_test(StoryTestPreviewRequest {
            action_id: save_action.id.to_string(),
            options: StoryTestOptions {
                kind: StoryTestKind::Browser,
                runner: None,
                include_earlier: true,
                values: BTreeMap::new(),
                request_step_id: None,
            },
        })
        .await
        .unwrap();
    assert!(draft.diff.contains("+++ b/"));
    assert!(!root.join(&draft.suggested_path).exists());
    let mut values = BTreeMap::new();
    for placeholder in &draft.placeholders {
        if !placeholder.confidential {
            values.insert(placeholder.id.clone(), "Ada Lovelace".to_owned());
        }
    }
    let draft = engine
        .preview_story_test(StoryTestPreviewRequest {
            action_id: save_action.id.to_string(),
            options: StoryTestOptions {
                kind: StoryTestKind::Browser,
                runner: None,
                include_earlier: true,
                values,
                request_step_id: None,
            },
        })
        .await
        .unwrap();
    assert!(draft.content.contains("Ada Lovelace"));
    assert!(!draft.content.contains("todo(\"Customer name\")"));
    let saved = engine
        .save_story_test(StoryTestSaveRequest {
            path: draft.suggested_path.clone(),
            content: draft.content.clone(),
        })
        .await
        .unwrap();

    let port = info
        .nodes
        .iter()
        .flat_map(|node| node.ports.values().copied())
        .next()
        .expect("app port");
    let base = format!("http://127.0.0.1:{port}");
    let passed = run_playwright(&root, &saved.path, &base);
    assert!(
        passed.status.success(),
        "generated browser test failed on the working app\n{}\n{}",
        String::from_utf8_lossy(&passed.stdout),
        String::from_utf8_lossy(&passed.stderr)
    );

    let api = engine
        .preview_story_test(StoryTestPreviewRequest {
            action_id: save_action.id.to_string(),
            options: StoryTestOptions {
                kind: StoryTestKind::Api,
                runner: Some(StoryTestRunner::Vitest),
                include_earlier: false,
                values: BTreeMap::new(),
                request_step_id: None,
            },
        })
        .await
        .unwrap();
    let api_saved = engine
        .save_story_test(StoryTestSaveRequest {
            path: api.suggested_path.clone(),
            content: api.content.clone(),
        })
        .await
        .unwrap();
    let api_passed = run_vitest(&root, &api_saved.path, &base);
    assert!(
        api_passed.status.success(),
        "generated API test failed on the working app\n{}\n{}\n{}",
        api.content,
        String::from_utf8_lossy(&api_passed.stdout),
        String::from_utf8_lossy(&api_passed.stderr)
    );

    if Command::new("npx")
        .args(["--yes", "jest", "--version"])
        .current_dir(&root)
        .output()
        .is_ok_and(|output| output.status.success())
    {
        let jest = engine
            .preview_story_test(StoryTestPreviewRequest {
                action_id: save_action.id.to_string(),
                options: StoryTestOptions {
                    kind: StoryTestKind::Api,
                    runner: Some(StoryTestRunner::Jest),
                    include_earlier: false,
                    values: BTreeMap::new(),
                    request_step_id: None,
                },
            })
            .await
            .unwrap();
        let jest_path = jest.suggested_path.clone();
        if let Some(parent) = root.join(&jest_path).parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(root.join(&jest_path), &jest.content).unwrap();
        let jest_run = Command::new("npx")
            .args(["--yes", "jest", &jest_path, "--runInBand"])
            .current_dir(&root)
            .env("STORY_TEST_BASE_URL", &base)
            .output()
            .unwrap();
        assert!(
            jest_run.status.success(),
            "generated Jest test failed\n{}\n{}",
            String::from_utf8_lossy(&jest_run.stdout),
            String::from_utf8_lossy(&jest_run.stderr)
        );
    }

    if Command::new("python3")
        .args(["-m", "pytest", "--version"])
        .output()
        .is_ok_and(|output| output.status.success())
    {
        let pytest = engine
            .preview_story_test(StoryTestPreviewRequest {
                action_id: save_action.id.to_string(),
                options: StoryTestOptions {
                    kind: StoryTestKind::Api,
                    runner: Some(StoryTestRunner::Pytest),
                    include_earlier: false,
                    values: BTreeMap::new(),
                    request_step_id: None,
                },
            })
            .await
            .unwrap();
        fs::write(root.join("test_story_api.py"), &pytest.content).unwrap();
        let pytest_run = Command::new("python3")
            .args(["-m", "pytest", "test_story_api.py"])
            .current_dir(&root)
            .env("STORY_TEST_BASE_URL", &base)
            .output()
            .unwrap();
        assert!(
            pytest_run.status.success(),
            "generated pytest failed\n{}\n{}\n{}",
            pytest.content,
            String::from_utf8_lossy(&pytest_run.stdout),
            String::from_utf8_lossy(&pytest_run.stderr)
        );
    }

    engine.stop_session().await.unwrap();

    for broken in ["api500", "missingbutton", "deadhandler"] {
        let child_root = root.clone();
        let mut child = Command::new("node")
            .arg("server.mjs")
            .current_dir(&child_root)
            .env("PORT", "8794")
            .env("BREAK", broken)
            .spawn()
            .unwrap();
        let broken_base = "http://127.0.0.1:8794";
        let ready = Instant::now() + Duration::from_secs(5);
        loop {
            if client.get(broken_base).send().await.is_ok() {
                break;
            }
            assert!(Instant::now() < ready, "broken server did not start");
            sleep(Duration::from_millis(50)).await;
        }
        let failed = run_playwright(&root, &saved.path, broken_base);
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            !failed.status.success(),
            "browser test should fail when the app is broken with {broken}\n{}\n{}",
            String::from_utf8_lossy(&failed.stdout),
            String::from_utf8_lossy(&failed.stderr)
        );
    }
}
