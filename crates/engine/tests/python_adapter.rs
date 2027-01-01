use engine::{AdapterRegistry, Engine, IndexRunState, ManualStart};
use engine_adapters::{PythonAdapter, PythonAgentPaths};
use engine_domain::{StepKind, StepStatus};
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
    repo_root().join("fixtures/python-sql")
}

fn venv_python(fixture: &Path) -> PathBuf {
    if cfg!(windows) {
        fixture.join(".venv/Scripts/python.exe")
    } else {
        fixture.join(".venv/bin/python")
    }
}

fn command_ok(program: &Path, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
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

fn query_text(step: &engine_domain::Step) -> Option<&str> {
    step.attributes
        .get("db.statement")
        .or_else(|| step.attributes.get("db.query.text"))
        .and_then(|value| value.as_str())
}

#[tokio::test(flavor = "multi_thread")]
async fn python_adapter_records_http_and_database_steps() {
    let root = repo_root();
    let paths = PythonAgentPaths::from_environment(&root);
    let missing = paths.missing();
    let fixture = fixture_root();
    let python = venv_python(&fixture);
    let ready =
        missing.is_empty() && python.is_file() && command_ok(&python, &["-c", "import flask"]);
    if !ready {
        let reason = format!(
            "agent {:?}, fixture interpreter {}",
            missing,
            python.display()
        );
        if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
            panic!("Python adapter e2e prerequisites missing: {reason}");
        }
        eprintln!("skipping Python adapter e2e: {reason}");
        return;
    }

    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    let adapter = PythonAdapter::new(paths.clone());
    let switch = adapter.tracing_switch();
    registry.register_runtime(Arc::new(adapter));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    engine.set_python_tracing_switch(switch);
    engine.open_project(&fixture).await.unwrap();
    wait_for_index(&engine).await;

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let info = engine
        .start_manual(ManualStart {
            program: python.to_string_lossy().into_owned(),
            args: vec!["app.py".into()],
            port,
        })
        .await
        .expect("python fixture should start");
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let orders_url = format!("{}orders/1", info.preview_url);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(response) = client.get(&orders_url).send().await {
            let body = response.text().await.unwrap_or_default();
            if body.contains("Espresso") {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "fixture did not answer; logs {:?}",
            engine.session_logs("app").await.unwrap_or_default()
        );
        sleep(Duration::from_millis(200)).await;
    }

    let deadline = Instant::now() + Duration::from_secs(20);
    let story = loop {
        let actions = engine.actions().unwrap();
        let mut found = None;
        for action in &actions {
            let Some(story) = engine.story(&action.id).unwrap() else {
                continue;
            };
            let has_server = story
                .steps
                .iter()
                .any(|step| step.step.kind == StepKind::HttpServer);
            let has_query = story.steps.iter().any(|step| {
                step.step.kind == StepKind::DbQuery
                    && query_text(&step.step).is_some_and(|statement| statement.contains("orders"))
            });
            if has_server && has_query {
                found = Some(story);
                break;
            }
        }
        if found.is_some() {
            break found.unwrap();
        }
        assert!(
            Instant::now() < deadline,
            "story did not arrive; actions {:?}\nlogs {:?}",
            engine.actions().unwrap(),
            engine.session_logs("app").await.unwrap_or_default()
        );
        sleep(Duration::from_millis(200)).await;
    };
    let query = story
        .steps
        .iter()
        .find(|step| step.step.kind == StepKind::DbQuery)
        .expect("database step");
    assert_eq!(query.step.status, StepStatus::Unset);
    assert_eq!(
        query
            .step
            .adapter
            .as_ref()
            .map(|adapter| adapter.adapter_id.as_str()),
        Some("python")
    );
    assert_eq!(query.step.language.as_deref(), Some("python"));

    let error_url = format!("{}error", info.preview_url);
    let response = client.get(&error_url).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 500);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let actions = engine.actions().unwrap();
        let failed = actions.iter().any(|action| {
            engine
                .story(&action.id)
                .ok()
                .flatten()
                .is_some_and(|story| {
                    story.steps.iter().any(|step| {
                        step.step.kind == StepKind::DbQuery && step.step.status == StepStatus::Error
                    })
                })
        });
        if failed {
            break;
        }
        assert!(Instant::now() < deadline, "error span did not arrive");
        sleep(Duration::from_millis(200)).await;
    }

    let capabilities = engine.capabilities().await;
    assert!(
        capabilities
            .agents
            .iter()
            .any(|agent| agent.agent_id == "engine-python"),
        "agents {:?}",
        capabilities.agents
    );

    assert!(
        !command_ok(&python, &["-c", "import opentelemetry"]),
        "agent packages leaked into the project virtualenv"
    );

    engine.stop_session().await.unwrap();
    engine.set_python_tracing_enabled(false).await.unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let info = engine
        .start_manual(ManualStart {
            program: python.to_string_lossy().into_owned(),
            args: vec!["app.py".into()],
            port,
        })
        .await
        .expect("the app starts when tracing is off");
    let health = format!("{}health", info.preview_url);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if client
            .get(&health)
            .send()
            .await
            .ok()
            .is_some_and(|response| response.status().is_success())
        {
            break;
        }
        assert!(Instant::now() < deadline, "untraced app did not start");
        sleep(Duration::from_millis(200)).await;
    }
    engine.stop_session().await.unwrap();

    assert_child_environment_is_clean(&python, &paths);
    assert_broken_agent_still_starts(&python, &fixture);
}

fn assert_child_environment_is_clean(python: &Path, paths: &PythonAgentPaths) {
    let script = r#"
import os, subprocess, sys
child = subprocess.run(
    [sys.executable, "-c", "import os\nprint(os.environ.get('PYTHONPATH', ''))\nimport opentelemetry"],
    text=True,
    capture_output=True,
)
print("PARENT=" + os.environ.get("PYTHONPATH", ""))
print("CHILD_OUT=" + child.stdout.replace("\n", " "))
print("CHILD_ERR=" + child.stderr.replace("\n", " "))
"#;
    let output = Command::new(python)
        .args(["-c", script])
        .env("PYTHONPATH", paths.bootstrap())
        .env("ENGINE_PYTHONPATH", "")
        .env("ENGINE_PYTHON_AGENT", &paths.agent_dir)
        .env("ENGINE_PYTHON_PACKAGES", paths.packages())
        .env("ENGINE_PROJECT_ROOT", repo_root())
        .env("ENGINE_OTLP_ENDPOINT", "http://127.0.0.1:9/v1/traces")
        .env("ENGINE_OTLP_TOKEN", "token")
        .output()
        .expect("isolation probe");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "isolation probe failed: {stderr}");
    assert!(
        stdout.contains("PARENT="),
        "parent PYTHONPATH was not restored: {stdout} {stderr}"
    );
    assert!(
        stdout.lines().any(|line| line == "PARENT="),
        "parent kept PYTHONPATH: {stdout}"
    );
    assert!(
        stdout.contains("CHILD_OUT= "),
        "child inherited PYTHONPATH: {stdout}"
    );
    assert!(
        stdout.contains("No module named") || stdout.contains("ModuleNotFoundError"),
        "child imported the agent packages: {stdout} {stderr}"
    );
}

fn health_ok(port: u16) -> bool {
    use std::io::{Read, Write};
    let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    if stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut body = String::new();
    stream.read_to_string(&mut body).is_ok() && body.contains("200") && body.contains("ok")
}

fn assert_broken_agent_still_starts(python: &Path, fixture: &Path) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut child = Command::new(python)
        .arg("app.py")
        .current_dir(fixture)
        .env("PORT", port.to_string())
        .env("PYTHONPATH", fixture.join("missing-bootstrap"))
        .env("ENGINE_PYTHON_AGENT", fixture.join("missing-agent"))
        .env("ENGINE_PYTHON_PACKAGES", fixture.join("missing-packages"))
        .env("ENGINE_OTLP_ENDPOINT", "http://127.0.0.1:9/v1/traces")
        .env("ENGINE_OTLP_TOKEN", "token")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("broken tracing launch");
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut started = false;
    while Instant::now() < deadline {
        if health_ok(port) {
            started = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(started, "the app did not start when tracing was broken");
}
