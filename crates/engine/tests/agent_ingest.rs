use engine::{Engine, IndexRunState, ManualStart};
use std::fs;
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

async fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if path.exists() && fs::metadata(path).is_ok_and(|meta| meta.len() > 0) {
            return;
        }
        assert!(Instant::now() < deadline, "env file was not written");
        sleep(Duration::from_millis(20)).await;
    }
}

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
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

#[tokio::test]
async fn session_exposes_grpc_and_agent_env_and_tracks_agent_hello() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;

    let script = format!(
        "printf '%s\\n%s\\n%s\\n%s\\n%s\\n' \"$ENGINE_OTLP_GRPC_ENDPOINT\" \"$ENGINE_AGENT_ENDPOINT\" \"$ENGINE_AGENT_TOKEN\" \"$ENGINE_OTLP_TOKEN\" \"$ENGINE_SESSION_ID\" > agent-env.txt; echo ready; exec node -e '{}'",
        MANUAL_HTTP_SCRIPT
    );
    let info = engine
        .start_manual(ManualStart {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    assert_eq!(
        info.capabilities.otlp.reason.as_deref(),
        Some("loopback OTLP JSON/protobuf and gRPC endpoints")
    );
    assert!(info.capabilities.agents.is_empty());
    let env_file = root.join("agent-env.txt");
    wait_for_file(&env_file).await;
    let lines: Vec<String> = fs::read_to_string(&env_file)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(lines.len(), 5);
    let grpc_endpoint = &lines[0];
    let agent_endpoint = &lines[1];
    let agent_token = &lines[2];
    let otlp_token = &lines[3];
    assert!(grpc_endpoint.starts_with("http://127.0.0.1:"));
    assert!(!grpc_endpoint.contains("/v1/traces"));
    assert!(agent_endpoint.ends_with("/v1/agent/hello"));
    assert!(!agent_token.is_empty());
    assert_eq!(agent_token, otlp_token);

    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let hello = serde_json::json!({
        "agentId": "engine-jvm",
        "agentVersion": "0.1.0",
        "protocolVersion": 1,
        "pid": 4242,
        "attributes": {"vendor": "engine"}
    })
    .to_string();
    let rejected = client
        .post(agent_endpoint)
        .header("content-type", "application/json")
        .body(hello.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(rejected.status().as_u16(), 401);
    let accepted = client
        .post(agent_endpoint)
        .bearer_auth(agent_token)
        .header("content-type", "application/json")
        .body(hello)
        .send()
        .await
        .unwrap();
    assert_eq!(accepted.status().as_u16(), 200);

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let capabilities = engine.capabilities().await;
        if let Some(agent) = capabilities.agents.first() {
            assert_eq!(agent.agent_id, "engine-jvm");
            assert_eq!(agent.agent_version, "0.1.0");
            assert_eq!(agent.protocol_version, 1);
            assert_eq!(agent.pid, Some(4242));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "agent handshake was accepted but never appeared in capabilities"
        );
        sleep(Duration::from_millis(20)).await;
    }
    let session = engine.session_status().await.unwrap().unwrap();
    assert_eq!(session.capabilities.agents.len(), 1);
    engine.stop_session().await.unwrap();
    assert!(engine.capabilities().await.agents.is_empty());
}
