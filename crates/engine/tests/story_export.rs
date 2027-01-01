//! Story export stays off, local, keyed, and masked.

use engine::Engine;
use engine_domain::{
    Action, ActionId, ActionKind, ActionStatus, SessionId, SpanId, Step, StepKind, StepStatus,
    TraceId,
};
use engine_store::{RunSessionRecord, Store};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::Duration;

const SESSION: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
const OTHER_SESSION: &str = "01ARZ3NDEKTSV4RRFFQ69G5FAY";
const FAILED_STORY: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA2";
const OTHER_STORY: &str = "01ARZ3NDEKTSV4RRFFQ69G5FA3";

fn action(id: &str, session_id: &str, label: &str) -> Action {
    Action {
        id: ActionId::parse(id).unwrap(),
        session_id: SessionId::parse(session_id).unwrap(),
        kind: ActionKind::Ui,
        label: label.to_owned(),
        trigger: None,
        root_trace_ids: Vec::new(),
        started_at_ms: 1_000,
        ended_at_ms: Some(1_020),
        duration_ms: Some(20),
        status: ActionStatus::Failed,
        source_refs: Vec::new(),
        root_provenance: None,
    }
}

fn failing_step() -> Step {
    Step {
        id: SpanId::parse("0000000000000002").unwrap(),
        trace_id: TraceId::parse("0123456789abcdef0123456789abcdef").unwrap(),
        action_id: Some(ActionId::parse(FAILED_STORY).unwrap()),
        parent_id: None,
        kind: StepKind::DbQuery,
        stage: engine_domain::Stage::Data,
        name: "SELECT secret".to_owned(),
        service: None,
        status: StepStatus::Error,
        error: Some("no such column for kund@example.com password=hunter2-long".to_owned()),
        started_at_ms: 1_002,
        duration_ms: 3,
        attributes: json!({
            "db.statement": "SELECT id FROM users WHERE email = 'kund@example.com'",
            "http.request.header.authorization": "Bearer header-value"
        }),
        source: None,
        source_resolution: engine_domain::SourceResolution::Unknown,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: None,
        process_id: None,
        adapter: None,
        raw_evidence: None,
        values: Vec::new(),
    }
}

async fn open_shop() -> (tempfile::TempDir, Engine, String) {
    let dir = tempfile::tempdir().unwrap();
    let other = dir.path().join("other");
    let project = dir.path().join("shop");
    for root in [&other, &project] {
        fs::create_dir_all(root).unwrap();
        fs::write(root.join("main.js"), "console.log(1)\n").unwrap();
    }
    let data = dir.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let other_root = engine.open_project(&other).await.unwrap().root;
    let root = engine.open_project(&project).await.unwrap().root;
    let store = Store::open(&data).unwrap();
    for (session_id, project_root) in [
        (SESSION, root.as_str()),
        (OTHER_SESSION, other_root.as_str()),
    ] {
        store
            .save_run_session(&RunSessionRecord {
                session_id: session_id.to_owned(),
                project_root: project_root.to_owned(),
                plan_json: "{}".to_owned(),
                state: "stopped".to_owned(),
                started_at_ms: 1_000,
                finished_at_ms: None,
                error: None,
            })
            .unwrap();
    }
    store
        .insert_action(&action(FAILED_STORY, SESSION, "Click Load order"))
        .unwrap();
    store
        .insert_action(&action(OTHER_STORY, OTHER_SESSION, "Other project"))
        .unwrap();
    store.insert_step(&failing_step()).unwrap();
    (dir, engine, root)
}

fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

async fn rpc(url: &str, key: Option<&str>, body: Value) -> reqwest::Response {
    let mut request = client()
        .post(url)
        .header("content-type", "application/json")
        .header("accept", "application/json")
        .json(&body);
    if let Some(key) = key {
        request = request.header("authorization", format!("Bearer {key}"));
    }
    request.send().await.unwrap()
}

async fn call(url: &str, key: &str, name: &str, arguments: Value) -> Value {
    let response = rpc(
        url,
        Some(key),
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        }),
    )
    .await;
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

fn tool_text(response: &Value) -> &str {
    response["result"]["content"][0]["text"].as_str().unwrap()
}

#[tokio::test]
async fn story_export_is_off_until_the_project_turns_it_on() {
    let (dir, engine, _root) = open_shop().await;
    let status = engine.story_export_status().await.unwrap();
    assert!(!status.enabled);
    assert!(!status.listening);
    assert!(status.key.is_none());
    assert!(!dir.path().join("data").join("story-export.json").exists());

    let enabled = engine.set_story_export_enabled(true).await.unwrap();
    assert!(enabled.enabled);
    assert!(enabled.listening);
    let url = enabled.url.clone().unwrap();
    assert!(url.starts_with("http://127.0.0.1:"));
    let key = enabled.key.clone().unwrap();
    assert!(key.len() >= 32);

    let endpoint = fs::read_to_string(dir.path().join("data").join("story-export.json")).unwrap();
    assert!(
        !endpoint.contains(&key),
        "endpoint file must not store the key"
    );

    let denied = rpc(
        &url,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    assert_eq!(denied.status(), 401);

    let wrong = rpc(
        &url,
        Some("not-the-project-key"),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    assert_eq!(wrong.status(), 401);

    let listed = rpc(
        &url,
        Some(&key),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    )
    .await;
    assert_eq!(listed.status(), 200);
    let listed: Value = listed.json().await.unwrap();
    let names = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    assert_eq!(names, ["list_stories", "read_story", "read_run_logs"]);

    let stories = call(&url, &key, "list_stories", json!({})).await;
    let text = tool_text(&stories);
    assert!(text.contains(FAILED_STORY), "{text}");
    assert!(!text.contains(OTHER_STORY), "{text}");
    assert!(!text.contains("Other project"), "{text}");

    let story = call(
        &url,
        &key,
        "read_story",
        json!({"story_id": FAILED_STORY, "step_id": "0000000000000002"}),
    )
    .await;
    let text = tool_text(&story);
    assert!(text.contains("no such column"), "{text}");
    for hidden in ["kund@example.com", "hunter2-long", "header-value"] {
        assert!(!text.contains(hidden), "{hidden} leaked in {text}");
    }
    assert!(text.contains("untrusted"), "{text}");

    let unknown = call(&url, &key, "patch_file", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32602);

    let origin = client()
        .post(&url)
        .header("authorization", format!("Bearer {key}"))
        .header("origin", "http://evil.example")
        .header("content-type", "application/json")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(origin.status(), 403);

    let host = client()
        .post(&url)
        .header("authorization", format!("Bearer {key}"))
        .header("host", "evil.example")
        .header("content-type", "application/json")
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await
        .unwrap();
    assert_eq!(host.status(), 403);

    let rotated = engine.rotate_story_export_key().await.unwrap();
    let next_key = rotated.key.unwrap();
    assert_ne!(next_key, key);
    let stale = rpc(
        &url,
        Some(&key),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(stale.status(), 401);
    let fresh = rpc(
        &url,
        Some(&next_key),
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
    )
    .await;
    assert_eq!(fresh.status(), 200);

    engine.set_story_export_enabled(false).await.unwrap();
    let stopped = engine.story_export_status().await.unwrap();
    assert!(!stopped.enabled);
    assert!(!stopped.listening);
    let refused = client()
        .post(&url)
        .timeout(Duration::from_secs(2))
        .header("authorization", format!("Bearer {next_key}"))
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"ping"}))
        .send()
        .await;
    assert!(refused.is_err() || refused.unwrap().status() != 200);
}

#[tokio::test]
async fn switching_to_a_project_with_export_off_stops_the_listener() {
    let (dir, engine, _root) = open_shop().await;
    let enabled = engine.set_story_export_enabled(true).await.unwrap();
    let url = enabled.url.unwrap();
    let key = enabled.key.unwrap();
    engine
        .open_project(&dir.path().join("other"))
        .await
        .unwrap();
    let status = engine.story_export_status().await.unwrap();
    assert!(!status.enabled);
    assert!(!status.listening);
    let refused = client()
        .post(&url)
        .timeout(Duration::from_secs(2))
        .header("authorization", format!("Bearer {key}"))
        .json(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
        .send()
        .await;
    assert!(refused.is_err() || refused.unwrap().status() != 200);
}

#[test]
fn stories_mcp_requires_a_project_directory() {
    let error = engine::story_mcp_project(&[]).unwrap_err();
    assert!(error.contains("--project"), "{error}");
    let project = engine::story_mcp_project(&[
        "--project".into(),
        "/tmp/shop".into(),
        "--data-dir".into(),
        "/tmp/data".into(),
    ])
    .unwrap();
    assert_eq!(project, Path::new("/tmp/shop"));
}
