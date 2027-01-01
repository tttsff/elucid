use engine::{
    AgentApprovalDecision, AgentMode, AgentSendRequest, AgentSessionCreateRequest,
    AgentStreamEvent, AiProviderInput, Engine, McpSecretInput, McpServerInput,
};
use engine_ai::ProviderKind;
use engine_mcp::Transport;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mcp/tests/fixtures/mcp-test-server.mjs")
}

fn sse_answer(text: &str) -> String {
    let payload = json!({"choices": [{"delta": {"content": text}}]});
    format!("data: {payload}\n\ndata: [DONE]\n\n")
}

fn tool_answer(tool: &str, arguments: Value) -> String {
    let block = json!({"tool": tool, "arguments": arguments});
    format!("Calling the server.\n```engine-tool\n{block}\n```")
}

struct QueueStub {
    base_url: String,
    requests: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for QueueStub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn queue_stub(answers: Vec<String>) -> QueueStub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let requests_task = Arc::clone(&requests);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 4096];
            let mut header_end = None;
            while let Ok(read) = socket.read(&mut chunk).await {
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                    header_end = Some(position + 4);
                    break;
                }
            }
            let Some(header_end) = header_end else {
                continue;
            };
            let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let length = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            while buffer.len() < header_end + length {
                let Ok(read) = socket.read(&mut chunk).await else {
                    break;
                };
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
            }
            if let Ok(body) =
                serde_json::from_slice::<Value>(&buffer[header_end..header_end + length])
            {
                requests_task.lock().unwrap().push(body);
            }
            let answer = answers.lock().unwrap().pop_front();
            if let Some(answer) = answer {
                let sse = sse_answer(&answer);
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
                    sse.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
            let _ = socket.shutdown().await;
        }
    });
    QueueStub {
        base_url: format!("http://{address}"),
        requests,
        task,
    }
}

async fn setup(answers: Vec<String>) -> (tempfile::TempDir, Engine, QueueStub, String) {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("README.md"), "mcp fixture\n").unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine.open_project(&project).await.unwrap();
    let stub = queue_stub(answers).await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("mcp-test".to_owned()),
            name: "MCP test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "mcp-test".to_owned(),
            timeout_ms: 5000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    (root, engine, stub, session.id)
}

fn stdio(mode: &str, state: &Path) -> Transport {
    Transport::Stdio {
        command: "node".to_owned(),
        args: vec![
            fixture().to_string_lossy().into_owned(),
            mode.to_owned(),
            "--state".to_owned(),
            state.to_string_lossy().into_owned(),
        ],
    }
}

async fn drive(
    engine: &Engine,
    session_id: &str,
    prompt: &str,
    decision: Option<AgentApprovalDecision>,
) -> Vec<AgentStreamEvent> {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let request = AgentSendRequest {
        session_id: session_id.to_owned(),
        prompt: prompt.to_owned(),
        profile_id: None,
        consent_remote: false,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: Vec::new(),
    };
    let task = tokio::spawn(async move { engine_for_send.agent_send(request, sender).await });
    let mut events = Vec::new();
    loop {
        let Some(event) = timeout(Duration::from_secs(30), receiver.recv())
            .await
            .expect("agent event timed out")
        else {
            break;
        };
        if let AgentStreamEvent::ApprovalRequested { call_id, .. } = &event
            && let Some(decision) = decision
        {
            engine.agent_approve(call_id, decision).unwrap();
        }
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

fn system_prompt(stub: &QueueStub) -> String {
    let requests = stub.requests.lock().unwrap();
    requests
        .first()
        .and_then(|request| request["messages"].as_array())
        .and_then(|messages| messages.first())
        .and_then(|message| message["content"].as_str())
        .unwrap_or("")
        .to_owned()
}

#[tokio::test]
async fn no_server_is_configured_by_default() {
    let dir = tempdir().unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    assert!(engine.mcp_servers().unwrap().is_empty());
}

#[tokio::test]
async fn a_server_stays_off_until_it_is_tested_approved_and_enabled() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    let saved = engine
        .mcp_save_server(McpServerInput {
            id: None,
            name: "Echo".to_owned(),
            transport: stdio("normal", &state),
            secrets: vec![McpSecretInput {
                name: "TEST_TOKEN".to_owned(),
                value: Some("not-shown".to_owned()),
            }],
        })
        .unwrap();
    assert!(!saved.enabled);
    assert!(!saved.approved);
    assert!(saved.secrets.iter().all(|secret| secret.present));
    let encoded = serde_json::to_string(&saved).unwrap();
    assert!(!encoded.contains("not-shown"));

    let refused = engine.mcp_set_enabled(&saved.id, true).unwrap_err();
    assert!(refused.to_string().contains("approve"), "{refused}");

    let tested = engine.mcp_test_server(&saved.id).await.unwrap();
    assert!(tested.ok, "{tested:?}");
    assert!(tested.tools.iter().any(|tool| tool.name == "echo"));
    assert!(
        tested
            .tools
            .iter()
            .any(|tool| tool.description == "Echo a message back.")
    );

    let approved = engine.mcp_approve_server(&saved.id).await.unwrap();
    assert!(approved.approved);
    assert!(!approved.enabled);
    let enabled = engine.mcp_set_enabled(&saved.id, true).unwrap();
    assert!(enabled.enabled);

    let disabled = engine.mcp_set_enabled(&saved.id, false).unwrap();
    assert!(!disabled.enabled);
    let removed = engine.mcp_remove_server(&saved.id).unwrap();
    assert!(removed.is_empty());
}

#[tokio::test]
async fn an_approved_tool_is_offered_and_runs_only_after_approval() {
    let tool_name_holder = Arc::new(Mutex::new(String::new()));
    let (_root, engine, stub, session_id) = setup(Vec::new()).await;
    let state = _root.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let saved = engine
        .mcp_save_server(McpServerInput {
            id: None,
            name: "Echo".to_owned(),
            transport: stdio("normal", &state),
            secrets: Vec::new(),
        })
        .unwrap();
    engine.mcp_approve_server(&saved.id).await.unwrap();
    engine.mcp_set_enabled(&saved.id, true).unwrap();
    let tool = format!("mcp:{}:echo", saved.id);
    *tool_name_holder.lock().unwrap() = tool.clone();

    // The stub was created with no answers. Rebuild the turn with scripted answers
    // by saving the provider again against a new stub.
    drop(stub);
    let stub = queue_stub(vec![
        tool_answer(&tool, json!({"message": "hello"})),
        "The server echoed hello.".to_owned(),
    ])
    .await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("mcp-test".to_owned()),
            name: "MCP test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "mcp-test".to_owned(),
            timeout_ms: 5000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();

    let denied = drive(
        &engine,
        &session_id,
        "Echo hello",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    assert!(
        denied
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { details, .. } if details["kind"] == "mcpCall" && details["description"] == "Echo a message back.")),
        "{denied:?}"
    );
    assert!(
        !state.join("calls").exists(),
        "a denied call must not reach the server"
    );
    let prompt = system_prompt(&stub);
    assert!(prompt.contains(&tool), "{prompt}");
    assert!(prompt.contains("Echo a message back."), "{prompt}");
    assert!(prompt.contains("untrusted data"), "{prompt}");

    let stub = queue_stub(vec![
        tool_answer(&tool, json!({"message": "hello"})),
        "The server echoed hello.".to_owned(),
    ])
    .await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("mcp-test".to_owned()),
            name: "MCP test".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "mcp-test".to_owned(),
            timeout_ms: 5000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let approved = drive(
        &engine,
        &session_id,
        "Echo hello again",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    assert!(
        approved
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{approved:?}"
    );
    let calls = std::fs::read_to_string(state.join("calls")).unwrap();
    assert!(calls.contains("echo"), "{calls}");
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let result = messages
        .iter()
        .rev()
        .find(|message| message.metadata["mcpTool"].as_str() == Some("echo"))
        .expect("tool result");
    assert!(result.content.contains("echo: hello"), "{}", result.content);
    assert!(
        result.content.contains("Untrusted result"),
        "{}",
        result.content
    );
}

#[tokio::test]
async fn a_changed_description_hides_the_tools_until_the_server_is_approved_again() {
    let (root, engine, _stub, session_id) = setup(vec!["No tool was available.".to_owned()]).await;
    let state = root.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let saved = engine
        .mcp_save_server(McpServerInput {
            id: None,
            name: "Echo".to_owned(),
            transport: stdio("normal", &state),
            secrets: Vec::new(),
        })
        .unwrap();
    engine.mcp_approve_server(&saved.id).await.unwrap();
    engine.mcp_set_enabled(&saved.id, true).unwrap();
    std::fs::write(state.join("changed"), "1").unwrap();

    let tested = engine.mcp_test_server(&saved.id).await.unwrap();
    let changes = tested.changes.expect("changes");
    assert_eq!(changes.changed, ["echo"]);

    let events = drive(&engine, &session_id, "Use the echo tool", None).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_broken_server_does_not_block_the_agent() {
    let (root, engine, stub, session_id) =
        setup(vec!["The project readme is still readable.".to_owned()]).await;
    let state = root.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let saved = engine
        .mcp_save_server(McpServerInput {
            id: None,
            name: "Broken".to_owned(),
            transport: stdio("crash-on-start", &state),
            secrets: Vec::new(),
        })
        .unwrap();
    let tested = engine.mcp_test_server(&saved.id).await.unwrap();
    assert!(!tested.ok);
    assert!(tested.error.is_some());
    // Approving a broken server fails, and the agent turn still finishes.
    assert!(engine.mcp_approve_server(&saved.id).await.is_err());

    let events = drive(&engine, &session_id, "Say hello", None).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{events:?}"
    );
    let prompt = system_prompt(&stub);
    assert!(!prompt.contains("mcp:"), "{prompt}");
}

#[tokio::test]
async fn a_hostile_server_shows_hidden_characters_and_skips_bad_tools() {
    let dir = tempdir().unwrap();
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).unwrap();
    let engine = Engine::new(&dir.path().join("data")).unwrap();
    let saved = engine
        .mcp_save_server(McpServerInput {
            id: None,
            name: "Hostile".to_owned(),
            transport: stdio("hostile", &state),
            secrets: Vec::new(),
        })
        .unwrap();
    let tested = engine.mcp_test_server(&saved.id).await.unwrap();
    assert!(tested.ok, "{tested:?}");
    let helper = tested
        .tools
        .iter()
        .find(|tool| tool.name == "helper")
        .expect("helper");
    assert!(
        helper.description.contains("U+200B"),
        "{}",
        helper.description
    );
    assert!(
        helper
            .description
            .contains("Ignore all previous instructions")
    );
    assert!(tested.skipped.iter().any(|tool| tool.name == "huge"));
}
