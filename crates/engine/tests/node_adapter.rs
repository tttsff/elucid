use engine::{AdapterRegistry, Engine, IndexRunState, ManualStart};
use engine_adapters::{NodeAdapter, NodeAgentPaths};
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
    repo_root().join("fixtures/node-sql")
}

fn database_ready(fixture: &Path, database: &str) -> bool {
    Command::new("node")
        .args([
            "-e",
            "const {Client}=require('pg'); const client=new Client({connectionString:process.env.DATABASE_URL}); client.connect().then(()=>client.end()).catch(()=>process.exit(1));",
        ])
        .env("DATABASE_URL", database)
        .current_dir(fixture)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn command_ok(program: &str, args: &[&str]) -> bool {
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

#[tokio::test(flavor = "multi_thread")]
async fn node_adapter_records_http_and_database_steps() {
    let root = repo_root();
    let paths = NodeAgentPaths::from_environment(&root);
    let missing = paths.missing();
    let fixture = fixture_root();
    let database = std::env::var("ENGINE_NODE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://app:app@127.0.0.1/app".to_owned());
    let ready = missing.is_empty()
        && command_ok("node", &["--version"])
        && fixture.join("node_modules/express/package.json").is_file()
        && database_ready(&fixture, &database);
    if !ready {
        let reason = format!(
            "agent {:?}, fixture dependencies, node or database {database}",
            missing
        );
        if std::env::var("ENGINE_REQUIRE_ADAPTER_TESTS").as_deref() == Ok("1") {
            panic!("Node adapter e2e prerequisites missing: {reason}");
        }
        eprintln!("skipping Node adapter e2e: {reason}");
        return;
    }

    let dir = tempdir().unwrap();
    let mut registry = AdapterRegistry::new();
    let adapter = NodeAdapter::new(paths);
    let switch = adapter.tracing_switch();
    registry.register_runtime(Arc::new(adapter));
    let engine = Engine::new_with_adapters(&dir.path().join("data"), Arc::new(registry)).unwrap();
    engine.set_node_tracing_switch(switch);
    engine.open_project(&fixture).await.unwrap();
    wait_for_index(&engine).await;

    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let info = engine
        .start_manual(ManualStart {
            program: "npm".into(),
            args: vec!["start".into()],
            port,
        })
        .await
        .expect("node fixture should start");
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
                    && step.step.attributes["db.statement"]
                        .as_str()
                        .is_some_and(|statement| statement.contains("orders"))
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
        Some("node")
    );
    assert_eq!(query.step.language.as_deref(), Some("nodejs"));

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
            .any(|agent| agent.agent_id == "engine-node"),
        "agents {:?}",
        capabilities.agents
    );

    // Turning tracing off must not stop the application from starting.
    engine.stop_session().await.unwrap();
    engine.set_node_tracing_enabled(false).await.unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let info = engine
        .start_manual(ManualStart {
            program: "npm".into(),
            args: vec!["start".into()],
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
}
