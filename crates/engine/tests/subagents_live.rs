use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use engine::{
    AgentMode, AgentSendRequest, AgentSessionCreateRequest, AgentStreamEvent, AiProviderInput,
    Engine,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{Duration, timeout};

#[derive(Default)]
struct ProviderState {
    active: AtomicUsize,
    max_active: AtomicUsize,
    subagent_requests: AtomicUsize,
    requests: Mutex<Vec<Value>>,
}

fn tool_block(tool: &str, arguments: Value) -> String {
    format!(
        "Working.\n```engine-tool\n{}\n```",
        json!({"tool": tool, "arguments": arguments})
    )
}

fn message_text(body: &Value) -> (String, Vec<String>) {
    let mut system = String::new();
    let mut contents = Vec::new();
    if let Some(messages) = body.get("messages").and_then(Value::as_array) {
        for message in messages {
            let role = message.get("role").and_then(Value::as_str).unwrap_or("");
            let content = message.get("content").and_then(Value::as_str).unwrap_or("");
            if role == "system" {
                system = content.to_owned();
            } else {
                contents.push(content.to_owned());
            }
        }
    }
    (system, contents)
}

async fn provider_handler(
    State(state): State<Arc<ProviderState>>,
    _method: Method,
    body: Bytes,
) -> Response {
    let payload: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    state.requests.lock().unwrap().push(payload.clone());
    let (system, contents) = message_text(&payload);
    let joined = contents.join("\n");
    let is_subagent = system.contains("read-only research subagent");
    let answer = if is_subagent {
        state.subagent_requests.fetch_add(1, Ordering::SeqCst);
        let active = state.active.fetch_add(1, Ordering::SeqCst) + 1;
        state.max_active.fetch_max(active, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(180)).await;
        state.active.fetch_sub(1, Ordering::SeqCst);
        let first = contents.first().cloned().unwrap_or_default();
        let after_tool = contents.len() > 1;
        if first.contains("write-test") {
            if after_tool {
                "Write was refused, as expected.".to_owned()
            } else {
                tool_block(
                    "write_file",
                    json!({"path": "blocked.txt", "content": "should not exist"}),
                )
            }
        } else if first.contains("alpha.txt") {
            if after_tool {
                "Alpha finding: ALPHA-42.".to_owned()
            } else {
                tool_block("read_file", json!({"path": "alpha.txt"}))
            }
        } else if first.contains("beta.txt") {
            if after_tool {
                "Beta finding: BETA-7.".to_owned()
            } else {
                tool_block("read_file", json!({"path": "beta.txt"}))
            }
        } else {
            "Unexpected subagent task.".to_owned()
        }
    } else if contents
        .last()
        .is_some_and(|last| last.contains("Tool result for run_subagents"))
    {
        let last = contents.last().cloned().unwrap_or_default();
        if last.contains("Alpha finding: ALPHA-42") && last.contains("Beta finding: BETA-7") {
            "Parent summary: ALPHA-42 and BETA-7, cross-checked.".to_owned()
        } else if last.contains("Write was refused, as expected.") {
            "Parent saw the refused write.".to_owned()
        } else if last.contains("between 1 and 3") {
            "Parent saw the invalid task list.".to_owned()
        } else {
            "Parent saw subagent output.".to_owned()
        }
    } else if joined.contains("bad-tasks") {
        tool_block(
            "run_subagents",
            json!({"tasks": [
                {"title": "One", "prompt": "a"},
                {"title": "Two", "prompt": "b"},
                {"title": "Three", "prompt": "c"},
                {"title": "Four", "prompt": "d"}
            ]}),
        )
    } else if joined.contains("write test") {
        tool_block(
            "run_subagents",
            json!({"tasks": [{"title": "Write test", "prompt": "Run write-test and report."}]}),
        )
    } else {
        tool_block(
            "run_subagents",
            json!({"tasks": [
                {"title": "Alpha research", "prompt": "Read alpha.txt and report its value."},
                {"title": "Beta research", "prompt": "Read beta.txt and report its value."}
            ]}),
        )
    };
    let sse = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {"content": answer}}]})
    );
    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
}

struct Provider {
    base: String,
    state: Arc<ProviderState>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn_provider() -> Provider {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(ProviderState::default());
    let app = Router::new()
        .fallback(any(provider_handler))
        .with_state(Arc::clone(&state));
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Provider {
        base: format!("http://{address}/v1"),
        state,
        task,
    }
}

struct Outcome {
    final_text: Option<String>,
    approvals: Vec<String>,
    errors: Vec<String>,
}

async fn send_turn(engine: &Engine, session_id: &str, prompt: &str) -> Outcome {
    let (tx, mut rx) = unbounded_channel();
    let request = AgentSendRequest {
        session_id: session_id.to_owned(),
        prompt: prompt.to_owned(),
        profile_id: None,
        consent_remote: true,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: Vec::new(),
    };
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move { send_engine.agent_send(request, tx).await });
    let mut outcome = Outcome {
        final_text: None,
        approvals: Vec::new(),
        errors: Vec::new(),
    };
    timeout(Duration::from_secs(60), async {
        while let Some(event) = rx.recv().await {
            match event {
                AgentStreamEvent::Message { message }
                    if message.role == "assistant"
                        && message.metadata.get("toolCall").is_none()
                        && !message.content.trim().is_empty() =>
                {
                    outcome.final_text = Some(message.content);
                }
                AgentStreamEvent::ApprovalRequested { tool, .. } => outcome.approvals.push(tool),
                AgentStreamEvent::Error { message, .. } => outcome.errors.push(message),
                _ => {}
            }
        }
    })
    .await
    .expect("turn timed out");
    send_task.await.unwrap().expect("agent_send succeeded");
    outcome
}

async fn setup() -> (tempfile::TempDir, tempfile::TempDir, Engine, Provider) {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    std::fs::write(project.path().join("alpha.txt"), "ALPHA-42\n").unwrap();
    std::fs::write(project.path().join("beta.txt"), "BETA-7\n").unwrap();
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    let provider = spawn_provider().await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("local-test".to_owned()),
            name: "Local test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: provider.base.clone(),
            model: "local-test-model".to_owned(),
            timeout_ms: 5_000,
            context_tokens: 16_000,
            is_default: true,
        })
        .unwrap();
    (data, project, engine, provider)
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_subagents_read_files_and_report_back_without_approvals() {
    let (_data, project, engine, provider) = setup().await;
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let outcome = send_turn(&engine, &session.id, "Research alpha and beta.").await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.approvals.is_empty(), "{:?}", outcome.approvals);
    assert_eq!(
        outcome.final_text.as_deref(),
        Some("Parent summary: ALPHA-42 and BETA-7, cross-checked.")
    );
    assert!(
        provider.state.subagent_requests.load(Ordering::SeqCst) >= 4,
        "two subagents each made a tool call and a final answer"
    );
    assert_eq!(provider.state.max_active.load(Ordering::SeqCst), 2);

    let detail = engine.agent_session(&session.id).await.unwrap();
    let tool_result = detail
        .messages
        .iter()
        .find(|message| {
            message.metadata.get("toolName").and_then(Value::as_str) == Some("run_subagents")
                && message.metadata.get("status").and_then(Value::as_str) == Some("ok")
        })
        .expect("run_subagents tool result");
    assert!(tool_result.content.contains("Alpha finding: ALPHA-42"));
    assert!(tool_result.content.contains("Beta finding: BETA-7"));
    let subagents = tool_result
        .metadata
        .get("subagents")
        .and_then(Value::as_array)
        .expect("subagent metadata");
    assert_eq!(subagents.len(), 2);
    assert!(subagents.iter().all(|entry| entry["status"] == "ok"));
    assert!(subagents.iter().all(|entry| entry["toolCalls"] == 1));
    assert!(
        !detail
            .messages
            .iter()
            .any(|message| message.content.contains("should not exist")),
        "a subagent must never be able to write files"
    );

    let write_outcome = send_turn(&engine, &session.id, "Please run the write test.").await;
    assert!(
        write_outcome.errors.is_empty(),
        "{:?}",
        write_outcome.errors
    );
    assert!(
        write_outcome.approvals.is_empty(),
        "{:?}",
        write_outcome.approvals
    );
    assert_eq!(
        write_outcome.final_text.as_deref(),
        Some("Parent saw the refused write.")
    );
    assert!(!project.path().join("blocked.txt").exists());

    let bad_outcome = send_turn(&engine, &session.id, "Try bad-tasks.").await;
    assert!(bad_outcome.errors.is_empty(), "{:?}", bad_outcome.errors);
    assert_eq!(
        bad_outcome.final_text.as_deref(),
        Some("Parent saw the invalid task list.")
    );
    let detail = engine.agent_session(&session.id).await.unwrap();
    assert!(
        detail.messages.iter().any(|message| {
            message.metadata.get("toolName").and_then(Value::as_str) == Some("run_subagents")
                && message.metadata.get("status").and_then(Value::as_str) == Some("error")
                && message.content.contains("between 1 and 3")
        }),
        "invalid task list is reported back to the parent model"
    );
    assert_eq!(provider.state.max_active.load(Ordering::SeqCst), 2);
}
