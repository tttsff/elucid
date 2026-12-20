use engine::{Engine, IndexRunState, ManualStart};
use std::fs;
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
async fn values_mode_is_off_by_default_and_toggles_the_session() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("project");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("README.md"), "Demo\n").unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    assert_eq!(
        engine
            .set_values_mode(true)
            .await
            .expect_err("no session")
            .to_string(),
        "no session is active"
    );
    engine.open_project(&root).await.unwrap();
    wait_for_index(&engine).await;
    let info = engine
        .start_manual(ManualStart {
            program: "node".into(),
            args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
            port: free_port(),
        })
        .await
        .unwrap();
    assert!(!info.values_mode);
    let enabled = engine.set_values_mode(true).await.unwrap();
    assert!(enabled.values_mode);
    assert!(engine.session_status().await.unwrap().unwrap().values_mode);
    let disabled = engine.set_values_mode(false).await.unwrap();
    assert!(!disabled.values_mode);
    assert!(!engine.session_status().await.unwrap().unwrap().values_mode);
    assert!(engine.read_payload("missing").await.unwrap().is_none());
    engine.stop_session().await.unwrap();
    assert!(engine.set_values_mode(true).await.is_err());
}
