use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use engine::{
    AgentApprovalDecision, AgentMode, AgentPermissionMode, AgentSendRequest,
    AgentSessionCreateRequest, AgentStreamEvent, AiProviderInput, Engine,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tempfile::tempdir;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{Duration, timeout};

#[derive(Default)]
struct ProviderState {
    answers: VecDeque<String>,
}

async fn provider_handler(
    State(state): State<Arc<Mutex<ProviderState>>>,
    _method: Method,
    _body: Bytes,
) -> Response {
    let answer = state
        .lock()
        .unwrap()
        .answers
        .pop_front()
        .unwrap_or_else(|| "Done.".to_owned());
    let sse = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        json!({"choices": [{"delta": {"content": answer}}]})
    );
    ([(header::CONTENT_TYPE, "text/event-stream")], sse).into_response()
}

struct Provider {
    base: String,
    state: Arc<Mutex<ProviderState>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Provider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn spawn_provider(answers: Vec<String>) -> Provider {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::new(Mutex::new(ProviderState {
        answers: VecDeque::from(answers),
    }));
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

fn tool_answer(prose: &str, tool: &str, arguments: Value) -> String {
    let block = json!({"tool": tool, "arguments": arguments});
    format!("{prose}\n```engine-tool\n{block}\n```")
}

struct TurnOutcome {
    approvals: Vec<String>,
    errors: Vec<String>,
    final_text: Option<String>,
    done: bool,
}

async fn send_and_collect(
    engine: &Engine,
    session_id: &str,
    prompt: &str,
    on_approval: impl Fn(&str) + Send + 'static,
) -> TurnOutcome {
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
    let mut outcome = TurnOutcome {
        approvals: Vec::new(),
        errors: Vec::new(),
        final_text: None,
        done: false,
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
                AgentStreamEvent::ApprovalRequested { call_id, tool, .. } => {
                    outcome.approvals.push(tool);
                    on_approval(&call_id);
                }
                AgentStreamEvent::Error { message, .. } => outcome.errors.push(message),
                AgentStreamEvent::Done { .. } => outcome.done = true,
                _ => {}
            }
        }
    })
    .await
    .expect("turn timed out");
    send_task.await.unwrap().expect("agent_send succeeded");
    outcome
}

async fn setup(
    project_files: &[(&str, &str)],
    answers: Vec<String>,
) -> (tempfile::TempDir, tempfile::TempDir, Engine, Provider) {
    let data = tempdir().unwrap();
    let project = tempdir().unwrap();
    for (path, content) in project_files {
        let full = project.path().join(path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(full, content).unwrap();
    }
    let engine = Engine::new(&data.path().join("data")).unwrap();
    engine.open_project(project.path()).await.unwrap();
    let provider = spawn_provider(answers).await;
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
async fn project_actions_and_permission_modes_work_end_to_end() {
    let config = r#"{
      "actions": [
        {"id": "hello", "name": "Say hi", "command": "printf 'action-ok'"},
        {"name": "Show root", "command": "pwd", "previewUrl": "http://localhost:3000"}
      ],
      "defaultPermissionMode": "auto_accept_edits"
    }"#;
    let write_answer = tool_answer(
        "Writing the file.",
        "write_file",
        json!({"path": "src/main.rs", "content": "fn main() { println!(\"auto\"); }\n"}),
    );
    let denied_answer = tool_answer(
        "Trying a supervised write.",
        "write_file",
        json!({"path": "src/main.rs", "content": "fn main() { println!(\"denied\"); }\n"}),
    );
    let command_answer = tool_answer(
        "Running the command.",
        "run_command",
        json!({"program": "sh", "args": ["-c", "printf full-ok"]}),
    );
    let (_data, _project, engine, provider) = setup(
        &[
            ("elucid.json", config),
            ("src/main.rs", "fn main() { println!(\"old\"); }\n"),
        ],
        vec![
            write_answer,
            "Auto edit done.".to_owned(),
            denied_answer,
            "Supervised denied.".to_owned(),
            command_answer,
            "Full command done.".to_owned(),
        ],
    )
    .await;

    let config = engine.project_config().await.unwrap();
    assert!(config.exists);
    assert!(config.error.is_none());
    assert_eq!(config.actions.len(), 2);
    assert_eq!(config.actions[0].id, "hello");
    assert_eq!(config.actions[1].id, "show-root");
    assert_eq!(
        config.default_permission_mode,
        Some(AgentPermissionMode::AutoAcceptEdits)
    );

    let run = engine.run_project_action("hello").await.unwrap();
    assert!(run.success, "{run:?}");
    assert_eq!(run.exit_code, Some(0));
    assert!(run.stdout.contains("action-ok"), "{run:?}");
    assert!(!run.timed_out);
    let run_root = engine.run_project_action("show-root").await.unwrap();
    assert!(run_root.success);
    assert_eq!(
        run_root.preview_url.as_deref(),
        Some("http://localhost:3000/")
    );

    // New sessions inherit defaultPermissionMode from elucid.json.
    let auto_session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    assert_eq!(
        auto_session.permission_mode,
        AgentPermissionMode::AutoAcceptEdits
    );
    let outcome = send_and_collect(&engine, &auto_session.id, "Write main.rs", |_| {}).await;
    assert!(outcome.approvals.is_empty(), "{:?}", outcome.approvals);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.done);
    assert_eq!(outcome.final_text.as_deref(), Some("Auto edit done."));
    let path = engine.project_config().await.unwrap().path;
    let root = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    let content = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
    assert!(content.contains("println!(\"auto\")"), "{content}");

    // Supervised still asks and a denial leaves the file unchanged.
    let supervised = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let supervised = engine
        .agent_set_permission_mode(&supervised.id, AgentPermissionMode::Supervised)
        .await
        .unwrap();
    assert_eq!(supervised.permission_mode, AgentPermissionMode::Supervised);
    let deny_engine = engine.clone();
    let outcome = send_and_collect(&engine, &supervised.id, "Write main.rs", move |call_id| {
        deny_engine
            .agent_approve(call_id, AgentApprovalDecision::Deny)
            .unwrap();
    })
    .await;
    assert_eq!(outcome.approvals, vec!["write_file".to_owned()]);
    assert!(outcome.done);
    let content = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
    assert!(content.contains("println!(\"auto\")"), "{content}");

    // Full access runs commands without asking.
    let full = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let full = engine
        .agent_set_permission_mode(&full.id, AgentPermissionMode::FullAccess)
        .await
        .unwrap();
    assert_eq!(full.permission_mode, AgentPermissionMode::FullAccess);
    let outcome = send_and_collect(&engine, &full.id, "Run printf", |_| {}).await;
    assert!(outcome.approvals.is_empty(), "{:?}", outcome.approvals);
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert_eq!(outcome.final_text.as_deref(), Some("Full command done."));
    let detail = engine.agent_session(&full.id).await.unwrap();
    assert!(
        detail
            .messages
            .iter()
            .any(|message| message.role == "tool" && message.content.contains("full-ok")),
        "{:?}",
        detail.messages
    );

    // Invalid configuration is reported instead of silently ignored.
    std::fs::write(
        root.join("elucid.json"),
        r#"{"actions":[{"name":"Bad","command":"x","previewUrl":"file:///etc/passwd"}]}"#,
    )
    .unwrap();
    let broken = engine.project_config().await.unwrap();
    assert!(broken.error.is_some());
    assert!(broken.actions.is_empty());
    assert!(engine.run_project_action("hello").await.is_err());
    let _ = &provider.state;
}
