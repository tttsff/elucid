//! Token usage of agent sessions, from each provider format to the session view.

use engine::{
    AgentMode, AgentSendRequest, AgentSessionCreateRequest, AgentStreamEvent, AgentUsageView,
    AiProviderInput, Engine, EngineError,
};
use engine_ai::ProviderKind;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

const REPLY: &str = "It prints a greeting.";

/// Answers every request with the same body.
async fn provider_stub(
    status: u16,
    content_type: &'static str,
    body: String,
) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = Arc::clone(&requests);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let read = socket.read(&mut chunk).await.unwrap_or(0);
                buffer.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buffer).to_string();
                let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    body.len() >= length
                });
                if complete || read == 0 {
                    break;
                }
            }
            if let Some((_, body)) = String::from_utf8_lossy(&buffer).split_once("\r\n\r\n")
                && let Ok(value) = serde_json::from_str::<Value>(body)
            {
                captured.lock().unwrap().push(value);
            }
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (base_url, requests)
}

fn sse(chunks: &[Value]) -> String {
    chunks
        .iter()
        .map(|chunk| format!("data: {chunk}\n\n"))
        .collect()
}

async fn session(kind: ProviderKind, base_url: String) -> (TempDir, Engine, String) {
    let root = TempDir::new().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('hi')\n").unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine.open_project(&project).await.unwrap();
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("usage-test".to_owned()),
            name: "Usage test provider".to_owned(),
            kind,
            base_url,
            model: "usage-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();
    if kind != ProviderKind::OpenAiCompatible {
        engine.ai_set_key("usage-test", "test-key").unwrap();
    }
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    (root, engine, session.id)
}

async fn send(engine: &Engine, session_id: &str) -> Vec<AgentStreamEvent> {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let request = AgentSendRequest {
        session_id: session_id.to_owned(),
        prompt: "What does src/app.js print?".to_owned(),
        profile_id: None,
        consent_remote: false,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: Vec::new(),
    };
    let engine = engine.clone();
    let task = tokio::spawn(async move { engine.agent_send(request, sender).await });
    let mut events = Vec::new();
    while let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
        .await
        .expect("agent event timed out")
    {
        let terminal = matches!(
            event,
            AgentStreamEvent::Done { .. }
                | AgentStreamEvent::Cancelled { .. }
                | AgentStreamEvent::Error { .. }
        );
        events.push(event);
        if terminal {
            break;
        }
    }
    task.await.unwrap().unwrap();
    events
}

fn usage_events(events: &[AgentStreamEvent]) -> Vec<AgentUsageView> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentStreamEvent::Usage { usage } => Some(usage.clone()),
            _ => None,
        })
        .collect()
}

async fn check_reported(
    kind: ProviderKind,
    content_type: &'static str,
    body: String,
    input: u64,
    output: u64,
) {
    let (base_url, requests) = provider_stub(200, content_type, body).await;
    let (_root, engine, session_id) = session(kind, base_url).await;
    let events = send(&engine, &session_id).await;
    assert!(
        matches!(events.last(), Some(AgentStreamEvent::Done { .. })),
        "{events:?}"
    );

    let reported = usage_events(&events);
    assert_eq!(reported.len(), 1, "one usage event per provider request");
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(detail.usage, reported[0], "the event and the session agree");
    let usage = detail.usage;
    assert_eq!(usage.requests, 1);
    assert_eq!(usage.reported_input_tokens, input);
    assert_eq!(usage.reported_output_tokens, output);
    assert_eq!(
        usage.estimated_input_tokens + usage.estimated_output_tokens,
        0
    );
    assert_eq!(usage.incomplete_requests, 0);
    let latest = usage.latest.unwrap();
    assert_eq!(latest.input_tokens, Some(input));
    assert!(!latest.estimated);
    assert_eq!(latest.context_tokens, 16_000);
    assert_eq!(latest.model, "usage-model");

    if kind == ProviderKind::OpenAiCompatible && content_type == "text/event-stream" {
        assert_eq!(
            requests.lock().unwrap()[0]["stream_options"]["include_usage"],
            true
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn openai_stream_usage_is_stored_and_announced() {
    let body = sse(&[
        json!({"choices": [{"delta": {"content": REPLY}}], "usage": null}),
        json!({"choices": [], "usage": {"prompt_tokens": 2_310, "completion_tokens": 12}}),
    ]) + "data: [DONE]\n\n";
    check_reported(
        ProviderKind::OpenAiCompatible,
        "text/event-stream",
        body,
        2_310,
        12,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn openai_json_usage_is_stored() {
    let body = json!({
        "choices": [{"message": {"content": REPLY}}],
        "usage": {"prompt_tokens": 900, "completion_tokens": 8},
    })
    .to_string();
    check_reported(
        ProviderKind::OpenAiCompatible,
        "application/json",
        body,
        900,
        8,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn anthropic_stream_usage_includes_cached_input() {
    let body = sse(&[
        json!({"type": "message_start", "message": {"content": [], "usage": {
            "input_tokens": 25, "cache_read_input_tokens": 4_000,
            "cache_creation_input_tokens": 100, "output_tokens": 1}}}),
        json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": REPLY}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 12}}),
        json!({"type": "message_stop"}),
    ]);
    check_reported(
        ProviderKind::Anthropic,
        "text/event-stream",
        body,
        4_125,
        12,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn gemini_stream_usage_includes_thoughts() {
    let body = sse(&[
        json!({"candidates": [{"content": {"parts": [{"text": REPLY}]}}],
            "usageMetadata": {"promptTokenCount": 1_500, "candidatesTokenCount": 3}}),
        json!({"candidates": [{"content": {"parts": []}, "finishReason": "STOP"}],
            "usageMetadata": {"promptTokenCount": 1_500, "candidatesTokenCount": 12,
                "thoughtsTokenCount": 40, "totalTokenCount": 1_552}}),
    ]);
    check_reported(ProviderKind::Gemini, "text/event-stream", body, 1_500, 52).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_without_numbers_gets_marked_estimates() {
    let body = sse(&[json!({"choices": [{"delta": {"content": REPLY}}]})]) + "data: [DONE]\n\n";
    let (base_url, _) = provider_stub(200, "text/event-stream", body).await;
    let (_root, engine, session_id) = session(ProviderKind::OpenAiCompatible, base_url).await;
    send(&engine, &session_id).await;

    let usage = engine.agent_session(&session_id).await.unwrap().usage;
    assert_eq!(usage.requests, 1);
    assert_eq!(
        usage.reported_input_tokens + usage.reported_output_tokens,
        0
    );
    assert!(usage.estimated_input_tokens > 100, "{usage:?}");
    assert_eq!(
        usage.estimated_output_tokens,
        REPLY.chars().count().div_ceil(4) as u64
    );
    let latest = usage.latest.unwrap();
    assert!(latest.estimated);
    assert_eq!(latest.input_tokens, Some(usage.estimated_input_tokens));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_request_adds_nothing() {
    let (base_url, _) = provider_stub(401, "application/json", "{}".to_owned()).await;
    let (_root, engine, session_id) = session(ProviderKind::OpenAiCompatible, base_url).await;
    let events = send(&engine, &session_id).await;
    assert!(matches!(
        events.last(),
        Some(AgentStreamEvent::Error { .. })
    ));
    assert!(usage_events(&events).is_empty());
    let usage = engine.agent_session(&session_id).await.unwrap().usage;
    assert_eq!((usage.requests, usage.latest), (0, None));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_from_before_usage_still_opens_and_says_what_is_missing() {
    let body = sse(&[json!({"choices": [{"delta": {"content": REPLY}}],
        "usage": {"prompt_tokens": 50, "completion_tokens": 6}})])
        + "data: [DONE]\n\n";
    let (base_url, _) = provider_stub(200, "text/event-stream", body).await;
    let (root, engine, session_id) = session(ProviderKind::OpenAiCompatible, base_url).await;
    send(&engine, &session_id).await;
    drop(engine);

    // Roll the database back to how the previous version left it.
    let data = root.path().join("data");
    Connection::open(data.join("engine.db"))
        .unwrap()
        .execute_batch("DROP TABLE agent_usage; DELETE FROM schema_migrations WHERE version = 15;")
        .unwrap();

    let engine = Engine::new(&data).unwrap();
    engine
        .open_project(&root.path().join("project"))
        .await
        .unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(detail.messages.len(), 2);
    assert_eq!(detail.usage.requests, 0);
    assert_eq!(detail.usage.unrecorded_replies, 1);
    assert_eq!(detail.usage.latest, None);

    send(&engine, &session_id).await;
    let usage = engine.agent_session(&session_id).await.unwrap().usage;
    assert_eq!((usage.requests, usage.unrecorded_replies), (1, 1));
    assert_eq!(usage.reported_input_tokens, 50);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_session_is_still_an_error() {
    let root = TempDir::new().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    std::fs::create_dir_all(root.path().join("project")).unwrap();
    engine
        .open_project(&root.path().join("project"))
        .await
        .unwrap();
    let error: EngineError = engine.agent_session("missing").await.unwrap_err();
    assert!(error.to_string().contains("session"), "{error}");
    assert!(Path::new(root.path()).exists());
}
