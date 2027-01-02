use engine::{
    AgentApprovalDecision, AgentContextItem, AgentMode, AgentSendRequest,
    AgentSessionCreateRequest, AgentStreamEvent, AiProviderInput, Engine, EngineError,
    MemoryCategory, MemoryInput, MemoryScope, SkillCreateRequest, SkillCreateScope, TestRunRequest,
    TestRunStatus, TestScope, WebSettings, WorkspacePreferences,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::timeout;

fn sse_answer(text: &str) -> String {
    let payload = json!({"choices": [{"delta": {"content": text}}]});
    format!("data: {payload}\n\ndata: [DONE]\n\n")
}

fn tool_answer(prose: &str, tool: &str, arguments: Value) -> String {
    let block = json!({"tool": tool, "arguments": arguments});
    format!("{prose}\n```engine-tool\n{block}\n```")
}

struct QueueStub {
    base_url: String,
    answers: Arc<Mutex<VecDeque<String>>>,
    requests: Arc<Mutex<Vec<Value>>>,
    response_pause: Arc<Mutex<bool>>,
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
    let scripted_answers = Arc::clone(&answers);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let requests_task = Arc::clone(&requests);
    let response_pause = Arc::new(Mutex::new(false));
    let task_response_pause = Arc::clone(&response_pause);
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
            let answer = scripted_answers.lock().unwrap().pop_front();
            if let Some(answer) = answer {
                while *task_response_pause.lock().unwrap() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let sse = sse_answer(&answer);
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
                    sse.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            } else {
                let body = "no scripted answer";
                let response = format!(
                    "HTTP/1.1 500 Internal Server Error\r\ncontent-type: text/plain\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
            let _ = socket.shutdown().await;
        }
    });
    QueueStub {
        base_url: format!("http://{address}"),
        answers,
        requests,
        response_pause,
        task,
    }
}

impl QueueStub {
    fn pause_responses(&self) {
        *self.response_pause.lock().unwrap() = true;
    }

    fn resume_responses(&self) {
        *self.response_pause.lock().unwrap() = false;
    }
}

async fn setup(
    mode: AgentMode,
    answers: Vec<String>,
) -> (tempfile::TempDir, Engine, QueueStub, String) {
    setup_with_project(mode, answers, |_, _| {}).await
}

async fn setup_with_project(
    mode: AgentMode,
    answers: Vec<String>,
    prepare: impl FnOnce(&Path, &Path),
) -> (tempfile::TempDir, Engine, QueueStub, String) {
    setup_with_context(mode, answers, 32_000, prepare).await
}

async fn setup_with_context(
    mode: AgentMode,
    answers: Vec<String>,
    context_tokens: u32,
    prepare: impl FnOnce(&Path, &Path),
) -> (tempfile::TempDir, Engine, QueueStub, String) {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('agent fixture')\n").unwrap();
    prepare(&project, root.path());
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    let home = root.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    engine.set_skills_home_for_tests(Some(home));
    engine.open_project(&project).await.unwrap();
    engine
        .workspace_set_preferences(WorkspacePreferences {
            remember_workspace: true,
            remember_terminal_history: false,
            keep_raw_file_checkpoints: true,
        })
        .unwrap();
    let stub = queue_stub(answers).await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("agent-test".to_owned()),
            name: "Agent test provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "agent-test-model".to_owned(),
            timeout_ms: 5000,
            context_tokens,
            is_default: true,
        })
        .unwrap();
    let session = engine
        .agent_create_session(AgentSessionCreateRequest { mode })
        .await
        .unwrap();
    (root, engine, stub, session.id)
}

fn send_request(session_id: impl Into<String>, prompt: impl Into<String>) -> AgentSendRequest {
    AgentSendRequest {
        session_id: session_id.into(),
        prompt: prompt.into(),
        profile_id: None,
        consent_remote: false,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: Vec::new(),
    }
}

#[cfg(unix)]
const FAKE_OBSCURA: &str = r#"#!/usr/bin/env node
const fs = require('node:fs')
const path = require('node:path')
const readline = require('node:readline')

if (process.argv.includes('--version')) {
  process.stdout.write('obscura 0.2.9\n')
  process.exit(0)
}

const logFile = path.join(__dirname, 'mcp-calls.log')
const log = (entry) => fs.appendFileSync(logFile, JSON.stringify(entry) + '\n')
const send = (message) => process.stdout.write(JSON.stringify(message) + '\n')

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity })
rl.on('line', (line) => {
  if (!line.trim()) return
  let message
  try { message = JSON.parse(line) } catch { return }
  if (message.id === undefined || message.id === null) return
  const reply = (result) => send({ jsonrpc: '2.0', id: message.id, result })
  if (message.method === 'initialize') {
    reply({
      protocolVersion: '2024-11-05',
      capabilities: { tools: {} },
      serverInfo: { name: 'fake-obscura', version: '0.2.9' },
    })
    return
  }
  if (message.method === 'tools/list') {
    reply({ tools: [] })
    return
  }
  if (message.method !== 'tools/call') {
    send({ jsonrpc: '2.0', id: message.id, error: { code: -32601, message: 'unknown method' } })
    return
  }
  const name = message.params && message.params.name
  const args = (message.params && message.params.arguments) || {}
  log({ name, args, search: process.env.OBSCURA_WEB_SEARCH || null })
  if (name === 'browser_navigate') {
    reply({ content: [{ type: 'text', text: `Navigated to ${args.url} - "Fake example"` }] })
  } else if (name === 'browser_snapshot') {
    reply({ content: [{ type: 'text', text: 'URL: https://example.test/start\nTitle: Fake example\nref=e1-1 button "Continue" role=button\nhello from the fake web' }] })
  } else if (name === 'browser_click') {
    reply({ content: [{ type: 'text', text: `Clicked ${args.ref}` }] })
  } else if (name === 'browser_fill_form') {
    reply({ content: [{ type: 'text', text: 'Filled 1 field' }] })
  } else if (name === 'browser_press_key') {
    reply({ content: [{ type: 'text', text: `Pressed ${args.key}` }] })
  } else if (name === 'web_search') {
    reply({ content: [{ type: 'text', text: `Result for ${args.query} via ${process.env.OBSCURA_WEB_SEARCH || 'none'}` }] })
  } else {
    reply({ content: [{ type: 'text', text: `Unknown tool ${name}` }], isError: true })
  }
})
"#;

#[cfg(unix)]
fn install_fake_obscura(root: &Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = root.join("fake-obscura.js");
    std::fs::write(&script, FAKE_OBSCURA).unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    script
}

#[cfg(unix)]
fn call_log(root: &Path) -> Vec<Value> {
    let path = root.join("mcp-calls.log");
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect()
}

async fn drive_turn(
    engine: &Engine,
    session_id: &str,
    prompt: &str,
    decision: Option<AgentApprovalDecision>,
) -> (Vec<AgentStreamEvent>, Result<(), EngineError>) {
    drive_request(engine, send_request(session_id, prompt), decision).await
}

async fn drive_request(
    engine: &Engine,
    request: AgentSendRequest,
    decision: Option<AgentApprovalDecision>,
) -> (Vec<AgentStreamEvent>, Result<(), EngineError>) {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let task = tokio::spawn(async move { engine_for_send.agent_send(request, sender).await });
    let mut events = Vec::new();
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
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
    let result = task.await.unwrap();
    (events, result)
}

fn start_turn(
    engine: &Engine,
    session_id: &str,
    prompt: &str,
) -> (
    tokio::sync::mpsc::UnboundedReceiver<AgentStreamEvent>,
    tokio::task::JoinHandle<Result<(), EngineError>>,
) {
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let session_for_send = session_id.to_owned();
    let prompt_for_send = prompt.to_owned();
    let task = tokio::spawn(async move {
        engine_for_send
            .agent_send(
                AgentSendRequest {
                    session_id: session_for_send,
                    prompt: prompt_for_send,
                    profile_id: None,
                    consent_remote: false,
                    skill_activations: Vec::new(),
                    context_items: Vec::new(),
                    images: Vec::new(),
                },
                sender,
            )
            .await
    });
    (receiver, task)
}

fn request_messages(requests: &[Value]) -> Vec<String> {
    requests
        .iter()
        .map(|request| {
            request["messages"]
                .as_array()
                .map(|messages| {
                    messages
                        .iter()
                        .filter_map(|message| message["content"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n---\n")
                })
                .unwrap_or_default()
        })
        .collect()
}

async fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_reads_a_file_and_answers_with_the_tool_result_in_context() {
    let answers = vec![
        tool_answer(
            "Let me inspect that file.",
            "read_file",
            json!({"path": "src/app.js"}),
        ),
        "It prints 'agent fixture'.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;

    let (events, result) =
        drive_turn(&engine, &session_id, "What does src/app.js print?", None).await;
    result.unwrap();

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
        "read-only tools must not require approval"
    );
    let deltas = events
        .iter()
        .filter_map(|event| match event {
            AgentStreamEvent::Delta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(deltas.contains("Let me inspect that file."), "{deltas:?}");
    assert!(!deltas.contains("engine-tool"), "{deltas:?}");
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    assert_eq!(
        messages
            .iter()
            .map(|message| message.role.as_str())
            .collect::<Vec<_>>(),
        vec!["user", "assistant", "tool", "assistant"]
    );
    assert_eq!(
        messages[1].metadata["toolCall"]["name"].as_str(),
        Some("read_file")
    );
    assert_eq!(messages[2].metadata["status"].as_str(), Some("ok"));
    assert!(messages[2].content.contains("console.log('agent fixture')"));
    assert_eq!(messages[3].content, "It prints 'agent fixture'.");
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let first = request_messages(&requests[..1]).remove(0);
    assert!(first.contains("Ask mode:"));
    assert!(first.contains("Available tools"));
    let second = request_messages(&requests[1..]).remove(0);
    assert!(second.contains("Tool result for read_file"));
    assert!(second.contains("console.log('agent fixture')"));
    assert!(second.contains("```engine-tool"));
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_reads_a_masked_story_without_approval() {
    let answers = vec![
        tool_answer("I will check the recorded Story.", "read_story", json!({})),
        "The query failed.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    let action: engine_domain::Action = serde_json::from_value(json!({
        "id": "01ARZ3NDEKTSV4RRFFQ69G5FA1",
        "sessionId": "01ARZ3NDEKTSV4RRFFQ69G5FAX",
        "kind": "ui",
        "label": "Click Load order",
        "trigger": null,
        "rootTraceIds": [],
        "startedAtMs": 1000,
        "endedAtMs": 1020,
        "durationMs": 20,
        "status": "failed",
        "sourceRefs": [],
    }))
    .unwrap();
    let step: engine_domain::Step = serde_json::from_value(json!({
        "id": "0000000000000001",
        "traceId": "0123456789abcdef0123456789abcdef",
        "actionId": "01ARZ3NDEKTSV4RRFFQ69G5FA1",
        "parentId": null,
        "kind": "http_server",
        "stage": "backend",
        "name": "GET /api/orders",
        "service": null,
        "status": "error",
        "error": "upstream refused kund@example.com with password=hunter2-long",
        "startedAtMs": 1001,
        "durationMs": 3,
        "attributes": {"http.request.body": "body-value"},
        "source": null,
        "sourceResolution": "unknown",
        "callSite": null,
        "frames": [],
    }))
    .unwrap();
    let store = engine_store::Store::open(&root.path().join("data")).unwrap();
    let project = root.path().join("project").canonicalize().unwrap();
    store.insert_action_for_project(&action, &project).unwrap();
    store.insert_step(&step).unwrap();

    let (events, result) = drive_turn(&engine, &session_id, "Why did it fail?", None).await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "reading a Story must not require approval"
    );

    let sent = serde_json::to_string(&*stub.requests.lock().unwrap()).unwrap();
    assert!(sent.contains("upstream refused"), "{sent}");
    for hidden in ["kund@example.com", "hunter2", "body-value"] {
        assert!(!sent.contains(hidden), "{hidden} reached the provider");
    }
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let tool = messages
        .iter()
        .find(|message| message.role == "tool")
        .unwrap();
    assert_eq!(tool.metadata["status"], json!("ok"), "{}", tool.content);
    assert_eq!(
        tool.metadata["sentTo"],
        json!({"provider": "Agent test provider", "remote": false})
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn build_agent_writes_a_file_only_after_approval_and_snapshots_the_change() {
    let answers = vec![
        tool_answer(
            "Updating the message.",
            "write_file",
            json!({
                "path": "src/app.js",
                "content": "console.log('updated by agent')\n"
            }),
        ),
        "Updated src/app.js.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Change the printed message.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();

    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested {
                tool,
                details,
                diff,
                ..
            } => Some((tool.clone(), details.clone(), diff.clone())),
            _ => None,
        })
        .expect("write approval request");
    assert_eq!(approval.0, "write_file");
    assert_eq!(approval.1["kind"], "writeFile");
    assert_eq!(approval.1["path"], "src/app.js");
    assert_eq!(approval.1["create"], false);
    assert!(
        approval
            .2
            .unwrap()
            .contains("console.log('updated by agent')")
    );
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('updated by agent')\n"
    );

    let detail = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(detail.file_changes.len(), 1);
    assert_eq!(detail.file_changes[0].path, "src/app.js");
    assert_eq!(detail.file_changes[0].action, "write");
    assert!(detail.file_changes[0].before_hash.is_some());
    assert!(detail.file_changes[0].after_hash.is_some());
    let tool_message = detail
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result message");
    assert_eq!(tool_message.metadata["status"].as_str(), Some("ok"));
    assert_eq!(
        tool_message.metadata["toolName"].as_str(),
        Some("write_file")
    );
    assert!(tool_message.metadata["fileChangeId"].is_string());
    assert!(
        tool_message.metadata["diff"]
            .as_str()
            .unwrap_or_default()
            .contains("console.log('updated by agent')")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn denied_writes_leave_the_file_unchanged_and_are_reported_to_the_model() {
    let answers = vec![
        tool_answer(
            "I need to update it.",
            "write_file",
            json!({
                "path": "src/app.js",
                "content": "console.log('should not be written')\n"
            }),
        ),
        "I left the file unchanged.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Build, answers).await;

    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "Change the message.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();

    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert!(detail.file_changes.is_empty());
    let tool_message = detail
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result message");
    assert_eq!(tool_message.metadata["status"].as_str(), Some("denied"));
    assert!(tool_message.content.contains("denied"));
    let requests = stub.requests.lock().unwrap().clone();
    assert!(
        request_messages(&requests[1..])
            .remove(0)
            .contains("status denied")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ask_mode_rejects_a_mutating_tool_call() {
    let answers = vec![
        tool_answer(
            "I will change it.",
            "write_file",
            json!({
                "path": "src/app.js",
                "content": "console.log('not allowed in ask mode')\n"
            }),
        ),
        "Ask mode does not allow edits.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;

    let (events, result) = drive_turn(&engine, &session_id, "Change the message.", None).await;
    result.unwrap();

    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
    );
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert!(detail.file_changes.is_empty());
    let tool_message = detail
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result message");
    assert_eq!(tool_message.metadata["status"].as_str(), Some("error"));
    assert!(tool_message.content.contains("not available in ask mode"));
    let requests = stub.requests.lock().unwrap().clone();
    assert!(
        request_messages(&requests[1..])
            .remove(0)
            .contains("not available in ask mode")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn build_agent_runs_an_approved_command_and_returns_its_output() {
    let answers = vec![
        tool_answer(
            "Running a quick check.",
            "run_command",
            json!({
                "program": "sh",
                "args": ["-c", "printf 'AGENT_COMMAND_OK'"]
            }),
        ),
        "The command printed AGENT_COMMAND_OK.".to_owned(),
    ];
    let (_root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the check.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();

    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { tool, details, .. } => {
                Some((tool.clone(), details.clone()))
            }
            _ => None,
        })
        .expect("command approval request");
    assert_eq!(approval.0, "run_command");
    assert_eq!(approval.1["program"], "sh");
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool_message = detail
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("tool result message");
    assert_eq!(tool_message.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool_message.metadata["exitCode"], 0);
    assert!(
        tool_message.content.contains("AGENT_COMMAND_OK"),
        "{}",
        tool_message.content
    );
    assert_eq!(detail.file_changes.len(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_while_an_approval_is_pending_stops_the_turn() {
    let answers = vec![tool_answer(
        "I need to update the file.",
        "write_file",
        json!({
            "path": "src/app.js",
            "content": "console.log('must not be written')\n"
        }),
    )];
    let (root, engine, stub, session_id) = setup(AgentMode::Build, answers).await;
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let engine_for_send = engine.clone();
    let session_for_send = session_id.clone();
    let task = tokio::spawn(async move {
        engine_for_send
            .agent_send(
                AgentSendRequest {
                    session_id: session_for_send,
                    prompt: "Change the file.".to_owned(),
                    profile_id: None,
                    consent_remote: false,
                    skill_activations: Vec::new(),
                    context_items: Vec::new(),
                    images: Vec::new(),
                },
                sender,
            )
            .await
    });

    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("agent event timed out")
        else {
            panic!("agent stream ended before an approval request");
        };
        match event {
            AgentStreamEvent::ApprovalRequested { .. } => break,
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed before approval: {message}")
            }
            AgentStreamEvent::Done { .. } | AgentStreamEvent::Cancelled { .. } => {
                panic!("agent finished before approval")
            }
            _ => {}
        }
    }

    engine.agent_cancel();
    let mut cancelled = false;
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("agent cancel event timed out")
        else {
            break;
        };
        match event {
            AgentStreamEvent::Cancelled { .. } => {
                cancelled = true;
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed during cancellation: {message}")
            }
            _ => {}
        }
    }
    assert!(cancelled, "the agent did not report cancellation");
    task.await.unwrap().unwrap();

    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
    assert_eq!(stub.requests.lock().unwrap().len(), 1);
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert!(detail.file_changes.is_empty());
    let tool_message = detail
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .expect("cancelled tool result");
    assert_eq!(tool_message.metadata["status"].as_str(), Some("cancelled"));
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_agent_use_requires_explicit_consent_before_persisting() {
    let (_root, engine, _stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("agent-test".to_owned()),
            name: "Remote test provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: "https://example.invalid/v1".to_owned(),
            model: "remote-test-model".to_owned(),
            timeout_ms: 1000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
    let result = engine
        .agent_send(
            AgentSendRequest {
                session_id: session_id.clone(),
                prompt: "Check the project.".to_owned(),
                profile_id: None,
                consent_remote: false,
                skill_activations: Vec::new(),
                context_items: Vec::new(),
                images: Vec::new(),
            },
            sender,
        )
        .await;
    assert!(matches!(result, Err(EngineError::AiConsentRequired)));
    assert!(
        engine
            .agent_session(&session_id)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn checkpoint_restore_round_trips_a_write_and_guards_the_current_state() {
    let answers = vec![
        tool_answer(
            "Updating the message.",
            "write_file",
            json!({
                "path": "src/app.js",
                "content": "console.log('updated by agent')\n"
            }),
        ),
        "Updated src/app.js.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "Change the file.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();

    let detail = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(detail.file_changes.len(), 1);
    let original_change = detail.file_changes[0].clone();
    let restored = engine
        .agent_restore_file_change(&original_change.id)
        .await
        .unwrap();
    assert_eq!(restored.action, "restore");
    assert_eq!(restored.after_hash, original_change.before_hash);
    assert_eq!(restored.before_hash, original_change.after_hash);
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );

    let second = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(second.file_changes.len(), 2);
    let conflict = engine
        .agent_restore_file_change(&original_change.id)
        .await
        .unwrap_err();
    assert!(matches!(conflict, EngineError::FileChanged(_)));

    let reapplied = engine
        .agent_restore_file_change(&restored.id)
        .await
        .unwrap();
    assert_eq!(reapplied.action, "restore");
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('updated by agent')\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn created_file_restore_deletes_and_can_recreate_the_file() {
    let answers = vec![
        tool_answer(
            "Creating a new file.",
            "write_file",
            json!({
                "path": "created.txt",
                "content": "agent-created content\n"
            }),
        ),
        "Created created.txt.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "Create a file.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    assert_eq!(
        read(&root.path().join("project/created.txt")).await,
        "agent-created content\n"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let create_change = &detail.file_changes[0];
    assert_eq!(create_change.action, "create");
    assert!(create_change.before_hash.is_none());

    let restored = engine
        .agent_restore_file_change(&create_change.id)
        .await
        .unwrap();
    assert_eq!(restored.action, "restore");
    assert!(restored.after_hash.is_none());
    assert!(!root.path().join("project/created.txt").exists());

    let recreated = engine
        .agent_restore_file_change(&restored.id)
        .await
        .unwrap();
    assert_eq!(recreated.action, "restore");
    assert_eq!(
        read(&root.path().join("project/created.txt")).await,
        "agent-created content\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_refuses_to_overwrite_a_later_external_edit() {
    let answers = vec![
        tool_answer(
            "Updating the message.",
            "write_file",
            json!({
                "path": "src/app.js",
                "content": "console.log('updated by agent')\n"
            }),
        ),
        "Updated src/app.js.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "Change the file.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    std::fs::write(
        root.path().join("project/src/app.js"),
        "console.log('external edit')\n",
    )
    .unwrap();
    let change = engine
        .agent_session(&session_id)
        .await
        .unwrap()
        .file_changes[0]
        .clone();
    let error = engine
        .agent_restore_file_change(&change.id)
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::FileChanged(_)));
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('external edit')\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn session_restore_reverts_all_recorded_paths_once_and_is_idempotent() {
    let answers = vec![
        tool_answer(
            "First change.",
            "write_file",
            json!({"path": "src/app.js", "content": "console.log('first agent edit')\n"}),
        ),
        "First edit done.".to_owned(),
        tool_answer(
            "Second change.",
            "write_file",
            json!({"path": "src/app.js", "content": "console.log('second agent edit')\n"}),
        ),
        "Second edit done.".to_owned(),
        tool_answer(
            "Creating a file.",
            "write_file",
            json!({"path": "created.txt", "content": "agent-created content\n"}),
        ),
        "Created created.txt.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    for prompt in ["First edit.", "Second edit.", "Create the file."] {
        let (_events, result) = drive_turn(
            &engine,
            &session_id,
            prompt,
            Some(AgentApprovalDecision::Approve),
        )
        .await;
        result.unwrap();
    }
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('second agent edit')\n"
    );
    assert_eq!(
        read(&root.path().join("project/created.txt")).await,
        "agent-created content\n"
    );

    let restored = engine
        .agent_restore_session_changes(&session_id)
        .await
        .unwrap();
    assert_eq!(restored.len(), 2);
    assert!(restored.iter().all(|change| change.action == "restore"));
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
    assert!(!root.path().join("project/created.txt").exists());

    let repeated = engine
        .agent_restore_session_changes(&session_id)
        .await
        .unwrap();
    assert!(repeated.is_empty());
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
    assert!(!root.path().join("project/created.txt").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn session_restore_preflights_all_paths_and_refuses_partial_conflicts() {
    let answers = vec![
        tool_answer(
            "Updating the message.",
            "write_file",
            json!({"path": "src/app.js", "content": "console.log('updated by agent')\n"}),
        ),
        "Updated src/app.js.".to_owned(),
        tool_answer(
            "Creating a file.",
            "write_file",
            json!({"path": "created.txt", "content": "agent-created content\n"}),
        ),
        "Created created.txt.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    for prompt in ["Update the file.", "Create a file."] {
        let (_events, result) = drive_turn(
            &engine,
            &session_id,
            prompt,
            Some(AgentApprovalDecision::Approve),
        )
        .await;
        result.unwrap();
    }
    std::fs::write(
        root.path().join("project/src/app.js"),
        "console.log('external edit')\n",
    )
    .unwrap();

    let error = engine
        .agent_restore_session_changes(&session_id)
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        EngineError::AgentRestoreConflict(ref path) if path == "src/app.js"
    ));
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('external edit')\n"
    );
    assert_eq!(
        read(&root.path().join("project/created.txt")).await,
        "agent-created content\n"
    );
    assert_eq!(
        engine
            .agent_session(&session_id)
            .await
            .unwrap()
            .file_changes
            .len(),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn session_restore_treats_existing_per_change_restores_as_already_done() {
    let answers = vec![
        tool_answer(
            "Updating the message.",
            "write_file",
            json!({"path": "src/app.js", "content": "console.log('updated by agent')\n"}),
        ),
        "Updated src/app.js.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "Change the file.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    let change = engine
        .agent_session(&session_id)
        .await
        .unwrap()
        .file_changes[0]
        .clone();
    engine.agent_restore_file_change(&change.id).await.unwrap();

    let repaired = engine
        .agent_restore_session_changes(&session_id)
        .await
        .unwrap();
    assert!(repaired.is_empty());
    assert_eq!(
        read(&root.path().join("project/src/app.js")).await,
        "console.log('agent fixture')\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_session_api_manages_mode_and_deletion() {
    let (_root, engine, _stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let sessions = engine.agent_sessions().await.unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].mode, AgentMode::Ask);
    let updated = engine
        .agent_set_mode(&session_id, AgentMode::Build)
        .await
        .unwrap();
    assert_eq!(updated.mode, AgentMode::Build);
    assert!(engine.agent_delete_session(&session_id).await.unwrap());
    assert!(engine.agent_sessions().await.unwrap().is_empty());
}

#[cfg(unix)]
async fn enable_fake_obscura(
    engine: &Engine,
    root: &Path,
    search_enabled: bool,
) -> std::path::PathBuf {
    let script = install_fake_obscura(root);
    engine
        .set_web_settings(WebSettings {
            enabled: true,
            search_enabled,
            obscura_path: Some(script.to_string_lossy().into_owned()),
        })
        .await
        .expect("fake Obscura should be accepted");
    script
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_opens_a_web_page_with_obscura_without_approval() {
    let answers = vec![
        tool_answer(
            "Let me read that page.",
            "web_open",
            json!({"url": "https://example.test/"}),
        ),
        "The fake page says hello.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    enable_fake_obscura(&engine, root.path(), false).await;

    let (events, result) = drive_turn(&engine, &session_id, "Open example.test", None).await;
    result.unwrap();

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
        "reading a public page must not require approval"
    );
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let tool = messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("web_open"))
        .expect("web_open tool result");
    assert_eq!(
        messages[1].metadata["toolCall"]["name"].as_str(),
        Some("web_open")
    );
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert!(tool.content.contains("Untrusted web page content"));
    assert!(tool.content.contains("Fake example"));
    assert!(tool.content.contains("hello from the fake web"));
    assert_eq!(
        tool.metadata["url"].as_str(),
        Some("https://example.test/start")
    );
    assert_eq!(tool.metadata["source"].as_str(), Some("obscura"));

    let calls = call_log(root.path());
    assert!(
        calls.iter().any(|call| call["name"] == "browser_navigate"),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|call| call["name"] == "browser_snapshot"),
        "{calls:?}"
    );

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let first = request_messages(&requests[..1]).remove(0);
    assert!(first.contains("Web access is enabled"));
    assert!(first.contains("- web_open:"));
    assert!(!first.contains("- web_search:"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_web_action_waits_for_approval_and_can_be_denied() {
    let answers = vec![
        tool_answer(
            "I will open the page first.",
            "web_open",
            json!({"url": "https://example.test/"}),
        ),
        tool_answer(
            "I will click Continue.",
            "web_action",
            json!({"action": "click", "ref": "e1-1"}),
        ),
        "The click was denied.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Ask, answers).await;
    enable_fake_obscura(&engine, root.path(), false).await;

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Click Continue",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();

    assert!(events.iter().any(|event| matches!(
        event,
        AgentStreamEvent::ApprovalRequested { tool, details, .. }
            if tool == "web_action"
                && details["kind"] == "webAction"
                && details["action"] == "click"
                && details["ref"] == "e1-1"
                && details["url"] == "https://example.test/start"
    )));
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let denied = messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("web_action"))
        .expect("web_action tool result");
    assert_eq!(denied.metadata["status"].as_str(), Some("denied"));
    assert!(denied.content.contains("The page was not changed"));
    let calls = call_log(root.path());
    assert!(
        calls.iter().any(|call| call["name"] == "browser_navigate"),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|call| call["name"] == "browser_click"),
        "denied clicks must never reach Obscura: {calls:?}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_web_action_runs_after_approval() {
    let answers = vec![
        tool_answer(
            "I will open the page first.",
            "web_open",
            json!({"url": "https://example.test/"}),
        ),
        tool_answer(
            "I will click Continue.",
            "web_action",
            json!({"action": "click", "ref": "e1-1"}),
        ),
        "The click was approved and sent.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Ask, answers).await;
    enable_fake_obscura(&engine, root.path(), false).await;

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Click Continue",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();

    assert!(events.iter().any(|event| matches!(
        event,
        AgentStreamEvent::ApprovalRequested { tool, .. } if tool == "web_action"
    )));
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let result_message = messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("web_action"))
        .expect("web_action tool result");
    assert_eq!(result_message.metadata["status"].as_str(), Some("ok"));
    assert!(result_message.content.contains("Clicked e1-1"));
    let calls = call_log(root.path());
    assert!(
        calls
            .iter()
            .any(|call| call["name"] == "browser_click" && call["args"]["ref"] == "e1-1"),
        "{calls:?}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_agent_web_search_requires_the_search_setting_and_keeps_provider_enabled() {
    let answers = vec![
        tool_answer(
            "I will search for the documentation.",
            "web_search",
            json!({"query": "engine obscura docs", "limit": 3}),
        ),
        "The search returned an Obscura result.".to_owned(),
    ];
    let (root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    enable_fake_obscura(&engine, root.path(), true).await;

    let (events, result) = drive_turn(&engine, &session_id, "Search the web", None).await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "web search is a read operation once enabled"
    );
    let messages = engine.agent_session(&session_id).await.unwrap().messages;
    let tool = messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("web_search"))
        .expect("web_search tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert!(tool.content.contains("via keenable"));
    let calls = call_log(root.path());
    assert!(
        calls
            .iter()
            .any(|call| { call["name"] == "web_search" && call["search"] == "keenable" }),
        "{calls:?}"
    );
    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2, "{requests:?}");
    let first = request_messages(&requests[..1]).remove(0);
    assert!(first.contains("- web_search:"));
    assert!(first.contains("- web_action:"));
}

#[cfg(unix)]
const REPORT_TIME: u64 = 1_700_000_000_000;

#[cfg(unix)]
fn ctrf_report(tests: &[(&str, &str)], with_errors: bool) -> String {
    let tests: Vec<Value> = tests
        .iter()
        .map(|(name, status)| {
            let mut test = json!({
                "name": name,
                "status": status,
                "duration": 5,
                "filePath": "src/math.test.ts",
            });
            if *status == "failed" {
                test["message"] = json!("expected 1 to be 2");
                test["stdout"] = json!(["per-test output"]);
            }
            test
        })
        .collect();
    let count = |status: &str| tests.iter().filter(|test| test["status"] == status).count();
    let mut results = json!({
        "tool": {"name": "fake"},
        "summary": {
            "tests": tests.len(),
            "passed": count("passed"),
            "failed": count("failed"),
            "skipped": count("skipped"),
            "pending": count("pending"),
            "other": count("other"),
            "start": REPORT_TIME,
            "stop": REPORT_TIME + 50
        },
        "tests": tests
    });
    if with_errors {
        results["errors"] = json!([{"message": "teardown failed"}]);
    }
    json!({
        "reportFormat": "CTRF",
        "specVersion": "0.3.0",
        "results": results
    })
    .to_string()
}

#[cfg(unix)]
fn ctrf_script(report: Option<&str>, _marker: &Path, tail: &str, coverage: bool) -> String {
    let mut body = String::from("#!/bin/sh\n");
    if let Some(report) = report {
        let report = report
            .replace(&REPORT_TIME.to_string(), "$now")
            .replace(&(REPORT_TIME + 50).to_string(), "$((now + 50))");
        body.push_str(&format!(
            "now=$(( $(date +%s) * 1000 ))\ncat > .engine/test-reports/unit.json <<ELUCID_EOF\n{report}\nELUCID_EOF\n"
        ));
    }
    body.push_str(tail);
    body.push('\n');
    let _ = coverage;
    body
}

#[cfg(unix)]
fn ctrf_config(script: &str, marker: &Path, coverage: bool) -> String {
    let mut command = json!({
        "id": "unit",
        "label": "Unit tests",
        "program": "sh",
        "args": [script, marker.to_string_lossy().into_owned()],
        "cwd": ".",
        "report": {"format": "ctrf", "path": ".engine/test-reports/unit.json"}
    });
    if coverage {
        command["coverage"] = json!({
            "format": "istanbul-json-summary",
            "path": ".engine/test-reports/coverage.json"
        });
    }
    json!({"version": 1, "commands": [command]}).to_string()
}

#[cfg(unix)]
fn write_ctrf_fixture(
    project: &Path,
    marker: &Path,
    report: Option<&str>,
    tail: &str,
    coverage: bool,
) {
    std::fs::create_dir_all(project.join(".engine/test-reports")).unwrap();
    std::fs::create_dir_all(project.join("scripts")).unwrap();
    std::fs::write(
        project.join(".engine/tests.json"),
        ctrf_config("scripts/unit.sh", marker, coverage),
    )
    .unwrap();
    std::fs::write(
        project.join("scripts/unit.sh"),
        ctrf_script(report, marker, tail, coverage),
    )
    .unwrap();
}

#[cfg(unix)]
fn write_ctrf_hang_fixture(project: &Path, marker: &Path, pid_file: &Path) {
    std::fs::create_dir_all(project.join(".engine/test-reports")).unwrap();
    std::fs::create_dir_all(project.join("scripts")).unwrap();
    std::fs::write(
        project.join(".engine/tests.json"),
        json!({
            "version": 1,
            "commands": [{
                "id": "unit",
                "label": "Unit tests",
                "program": "sh",
                "args": [
                    "scripts/hang.sh",
                    marker.to_string_lossy().into_owned(),
                    pid_file.to_string_lossy().into_owned()
                ],
                "cwd": ".",
                "report": {"format": "ctrf", "path": ".engine/test-reports/unit.json"}
            }]
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        project.join("scripts/hang.sh"),
        "#!/bin/sh\necho $$ > \"$2\"\nprintf 'started\\n' >> \"$1\"\nsleep 30\n",
    )
    .unwrap();
}

#[cfg(unix)]
fn write_vitest_project(
    project: &Path,
    discovery_marker: &Path,
    run_marker: &Path,
    discovery_wait: &str,
) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::create_dir_all(project.join("node_modules/.bin")).unwrap();
    std::fs::write(
        project.join("package.json"),
        json!({
            "name": "elucid-fixture",
            "devDependencies": {"vitest": "1.0.0"}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        project.join("src/math.test.ts"),
        "export {};\n// fixture test file\n",
    )
    .unwrap();
    let report_json = r#"{"success":true,"testResults":[{"name":"src/math.test.ts","status":"passed","message":"","assertionResults":[{"ancestorTitles":[],"title":"adds numbers","status":"passed","duration":5,"failureMessages":[],"location":{"line":1,"column":1}}]}]}"#;
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "list" ]; then
  printf 'discovery\n' >> '{discovery}'
  {discovery_wait}  printf '%s' '[{{"name":"adds numbers","file":"src/math.test.ts","location":{{"line":1,"column":1}}}}]'
  exit 0
fi
printf 'run\n' >> '{run}'
report=""
for arg in "$@"; do
  case "$arg" in
    --outputFile.json=*) report="${{arg#--outputFile.json=}}" ;;
  esac
done
if [ -n "$report" ]; then
  mkdir -p "$(dirname "$report")"
  cat > "$report" <<'ELUCID_REPORT'
{report_json}
ELUCID_REPORT
fi
exit 0
"#,
        discovery = discovery_marker.display(),
        run = run_marker.display(),
        discovery_wait = discovery_wait,
        report_json = report_json,
    );
    let binary = project.join("node_modules/.bin/vitest");
    std::fs::write(&binary, script).unwrap();
    let mut permissions = std::fs::metadata(&binary).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&binary, permissions).unwrap();
}

#[cfg(unix)]
fn write_fake_vitest_project(
    project: &Path,
    discovery_marker: &Path,
    run_marker: &Path,
    discovery_sleep_secs: u64,
) {
    let sleep = if discovery_sleep_secs > 0 {
        format!("sleep {discovery_sleep_secs}\n")
    } else {
        String::new()
    };
    write_vitest_project(project, discovery_marker, run_marker, &sleep);
}

#[cfg(unix)]
fn write_gated_vitest_project(
    project: &Path,
    discovery_marker: &Path,
    run_marker: &Path,
    gate: &Path,
) {
    let wait = format!("while [ ! -f '{}' ]; do sleep 0.05; done\n", gate.display());
    write_vitest_project(project, discovery_marker, run_marker, &wait);
}

#[cfg(unix)]
async fn wait_for_path(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "path {} was not created in time",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[cfg(unix)]
async fn wait_for_terminal_test_run(
    engine: &Engine,
    run_id: &engine::TestRunId,
) -> engine::TestRunStatus {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let record = engine.get_test_results(Some(run_id)).await.unwrap();
        if let Some(record) = record
            && !matches!(
                record.info.state,
                TestRunStatus::Queued | TestRunStatus::Running | TestRunStatus::Cancelling
            )
        {
            return record.info.state;
        }
        assert!(
            Instant::now() < deadline,
            "test run {run_id} did not finish in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(unix)]
fn database_count(data: &Path, table: &str) -> i64 {
    let connection = rusqlite::Connection::open(data.join("engine.db")).unwrap();
    connection
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .unwrap()
}

#[cfg(unix)]
async fn ctrf_all_request(engine: &Engine) -> Result<TestRunRequest, String> {
    let snapshot = engine
        .test_catalog_snapshot()
        .await
        .map_err(|e| e.to_string())?;
    let report = snapshot
        .report
        .ok_or_else(|| "no test catalog".to_owned())?;
    let root = report
        .catalog
        .roots
        .iter()
        .find(|root| root.provider_id == "ctrf")
        .ok_or_else(|| "no ctrf root".to_owned())?;
    Ok(TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: root.id.clone(),
        profile_id: "run".to_owned(),
        scope: TestScope::All,
    })
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn approved_run_tests_executes_the_previewed_ctrf_command_and_records_action_evidence() {
    let answers = vec![
        tool_answer(
            "I will run the configured unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The test run passed.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let project = root.path().join("project").canonicalize().unwrap();
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the unit tests.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();

    let (summary, details, diff) = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested {
                tool,
                summary,
                details,
                diff,
                ..
            } if tool == "run_tests" => Some((summary.clone(), details.clone(), diff.clone())),
            _ => None,
        })
        .expect("run_tests approval request");
    assert!(summary.contains("Tests: CTRF · all"));
    assert!(summary.contains("ctrf/ctrf:unit"));
    assert!(diff.is_none());
    assert_eq!(details["kind"], "runTests");
    assert_eq!(details["label"], "Tests: CTRF · all");
    assert_eq!(details["providerId"], "ctrf");
    assert_eq!(details["rootId"], "ctrf:unit");
    assert_eq!(details["profileId"], "run");
    assert_eq!(details["scope"], json!({"type": "all"}));
    assert!(
        details["previewId"]
            .as_str()
            .unwrap()
            .starts_with("preview_")
    );
    let reserved_run_id = details["runId"].as_str().unwrap().to_owned();
    assert!(reserved_run_id.starts_with("run_"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    assert!(details["expiresAtMs"].as_i64().unwrap() > now);
    assert_eq!(details["commands"].as_array().unwrap().len(), 1);
    assert_eq!(details["commands"][0]["program"], "sh");
    assert_eq!(
        details["commands"][0]["args"],
        json!(["scripts/unit.sh", marker.to_string_lossy()])
    );
    assert_eq!(
        details["commands"][0]["cwd"],
        project.to_string_lossy().as_ref()
    );
    assert_eq!(details["commands"][0]["envKeys"], json!([]));
    assert_eq!(details.as_object().unwrap().len(), 10);
    assert!(details.get("actionId").is_none());
    assert!(details["commands"][0].get("env").is_none());
    assert!(marker.exists(), "the approved run should have started");

    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool.metadata["state"].as_str(), Some("passed"));
    let action_id = tool.metadata["actionId"]
        .as_str()
        .expect("run evidence actionId");
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "passed");
    assert_eq!(content["runId"], reserved_run_id.as_str());
    assert_eq!(content["actionId"], action_id);
    assert_eq!(content["providerId"], "ctrf");
    assert_eq!(content["rootId"], "ctrf:unit");
    assert_eq!(content["profileId"], "run");
    assert_eq!(content["scope"], json!({"type": "all"}));
    assert_eq!(content["summary"]["passed"], 1);
    assert_eq!(content["summary"]["failed"], 0);
    assert_eq!(content["failures"], json!([]));

    let runs = engine.recent_test_runs().await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, TestRunStatus::Passed);
    assert_eq!(runs[0].action_id.0, action_id);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 1);
    assert_eq!(
        database_count(&data, "run_sessions"),
        0,
        "agent test runs must not create a preview session or run_sessions row"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn denied_run_tests_starts_no_process_and_releases_the_preview() {
    let answers = vec![
        tool_answer(
            "I will run the configured unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The test run was denied.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the unit tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { tool, .. } if tool == "run_tests")),
        "the run must block on the existing approval UI"
    );
    assert!(
        !marker.exists(),
        "a denied test run must not start a process"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("denied"));
    assert!(
        tool.metadata.get("actionId").is_none(),
        "a denied run must not claim an evidence Action id"
    );
    assert!(tool.content.contains("not started"), "{}", tool.content);
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    assert!(engine.get_test_results(None).await.unwrap().is_none());
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);

    let request = ctrf_all_request(&engine).await.unwrap();
    for index in 0..8 {
        engine
            .preview_test_run(&request)
            .await
            .unwrap_or_else(|error| {
                panic!(
                    "preview {index} failed after denial; the denied preview was retained: {error}"
                )
            });
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn errored_run_tests_is_not_a_pass_and_get_test_results_reads_the_stored_state() {
    let answers = vec![
        tool_answer(
            "I will run the configured unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The run failed to compile.".to_owned(),
        tool_answer(
            "I will read the stored results.",
            "get_test_results",
            json!({}),
        ),
        "Read the latest results.".to_owned(),
        tool_answer(
            "I will check an unknown run id.",
            "get_test_results",
            json!({"run_id": "run_does_not_exist"}),
        ),
        "That run is not available.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                None,
                "printf 'started\\n' >> \"$1\"\nexit 2",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the unit tests.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { tool, .. } if tool == "run_tests"))
    );
    assert!(marker.exists(), "the approved run should have started");
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert_eq!(tool.metadata["state"].as_str(), Some("errored"));
    let action_id = tool.metadata["actionId"]
        .as_str()
        .expect("errored run still has an evidence action id")
        .to_owned();
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "errored");
    assert!(
        content["resultError"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "missing CTRF report must surface resultError: {content}"
    );

    for prompt in ["Read the latest test results.", "Read an unknown test run."] {
        let (events, result) = drive_turn(
            &engine,
            &session_id,
            prompt,
            Some(AgentApprovalDecision::Deny),
        )
        .await;
        result.unwrap();
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
            "get_test_results must not request approval"
        );
    }
    let detail = engine.agent_session(&session_id).await.unwrap();
    let results: Vec<_> = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("get_test_results"))
        .collect();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].metadata["status"].as_str(), Some("ok"));
    assert_eq!(results[0].metadata["state"].as_str(), Some("errored"));
    assert_eq!(
        results[0].metadata["actionId"].as_str(),
        Some(action_id.as_str())
    );
    let read_content: Value =
        serde_json::from_str(&results[0].content).expect("read content is JSON");
    assert_eq!(read_content["state"], "errored");
    assert!(
        read_content["resultError"]
            .as_str()
            .is_some_and(|error| !error.is_empty())
    );
    assert_eq!(results[1].metadata["status"].as_str(), Some("error"));
    assert!(
        results[1].content.contains("not available"),
        "{}",
        results[1].content
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 1);
    assert_eq!(
        std::fs::read_to_string(&marker)
            .unwrap()
            .matches("started")
            .count(),
        1,
        "reads must not re-run tests"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_reports_ctrf_global_errors_and_preserved_results_truthfully() {
    let answers = vec![
        tool_answer(
            "I will run the unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The report had errors.".to_owned(),
    ];
    let (_root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("preserved pass", "passed")], true)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    engine.discover_tests(false).await.unwrap();
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the unit tests.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { tool, .. } if tool == "run_tests"))
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert_eq!(tool.metadata["state"].as_str(), Some("errored"));
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "errored");
    assert_eq!(content["summary"]["passed"], 1);
    assert!(
        content["resultError"]
            .as_str()
            .is_some_and(|error| error.contains("teardown failed")),
        "{content}"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_reports_coverage_errors_separately_from_test_results() {
    let answers = vec![
        tool_answer(
            "I will run the coverage profile.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "coverage",
                "scope": {"type": "all"}
            }),
        ),
        "The tests passed but coverage was unavailable.".to_owned(),
    ];
    let (_root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                true,
            );
        })
        .await;
    engine.discover_tests(false).await.unwrap();
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run coverage.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { tool, details, .. } if tool == "run_tests" => {
                Some(details.clone())
            }
            _ => None,
        })
        .expect("coverage approval request");
    assert_eq!(approval["profileId"], "coverage");
    assert!(
        approval["label"].as_str().unwrap().contains("coverage"),
        "{approval}"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool.metadata["state"].as_str(), Some("passed"));
    assert_eq!(tool.metadata["coverage"], Value::Null);
    assert_eq!(tool.metadata["coverageError"], true);
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "passed");
    assert_eq!(content["coverage"], Value::Null);
    assert!(
        content["coverageError"]
            .as_str()
            .is_some_and(|error| !error.is_empty()),
        "{content}"
    );
    assert_eq!(content["summary"]["passed"], 1);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn list_tests_requests_approval_before_tooling_discovery_and_denial_starts_no_process() {
    let answers = vec![
        tool_answer("I need to discover the tests.", "list_tests", json!({})),
        "Discovery was denied.".to_owned(),
        tool_answer("I will discover the tests now.", "list_tests", json!({})),
        "Discovery finished.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            write_fake_vitest_project(
                project,
                &root.join("vitest-discovery-marker"),
                &root.join("vitest-run-marker"),
                0,
            );
        })
        .await;
    let project = root.path().join("project").canonicalize().unwrap();
    let discovery_marker = root.path().join("vitest-discovery-marker");
    let run_marker = root.path().join("vitest-run-marker");
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_none()
    );

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Find the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    let (approval_summary, details, diff) = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested {
                tool,
                summary,
                details,
                diff,
                ..
            } if tool == "list_tests" => Some((summary.clone(), details.clone(), diff.clone())),
            _ => None,
        })
        .expect("discovery approval request");
    assert_eq!(approval_summary, "Discover project tests");
    assert!(diff.is_none());
    assert_eq!(details["kind"], "discoverTests");
    assert_eq!(details["projectRoot"], project.to_string_lossy().as_ref());
    assert_eq!(
        details["notice"],
        "Discovery may execute project test tooling. This is not a test run."
    );
    assert_eq!(details["discoveryMayExecuteTooling"], true);
    let providers = details["providers"].as_array().unwrap();
    let vitest = providers
        .iter()
        .find(|provider| provider["providerId"] == "vitest")
        .expect("vitest provider status");
    assert_eq!(vitest["available"], true);
    assert_eq!(vitest["discoveryRequiresTooling"], true);
    assert_eq!(vitest["fileScopeFallback"], false);
    assert_eq!(vitest["rootCount"], 1);
    let roots = details["roots"].as_array().unwrap();
    let vitest_root = roots
        .iter()
        .find(|root| root["id"] == "vitest")
        .expect("vitest discovery root");
    assert_eq!(vitest_root["providerId"], "vitest");
    assert_eq!(vitest_root["cwd"], project.to_string_lossy().as_ref());
    assert!(
        !discovery_marker.exists(),
        "a denied discovery approval must not execute project tooling"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let denied = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(denied.metadata["status"].as_str(), Some("denied"));
    assert!(
        denied.content.contains("No discovery was started"),
        "{}",
        denied.content
    );
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_none()
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Discover the tests.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { tool, .. } if tool == "list_tests"))
    );
    assert!(discovery_marker.exists(), "approved discovery should run");
    assert_eq!(
        std::fs::read_to_string(&discovery_marker)
            .unwrap()
            .matches("discovery")
            .count(),
        1,
        "discovery must run once, not once per waiter"
    );
    assert!(!run_marker.exists(), "discovery must not execute test runs");
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    assert!(snapshot.report.is_some());
    let detail = engine.agent_session(&session_id).await.unwrap();
    let listed = detail
        .messages
        .iter()
        .rfind(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result after discovery");
    assert_eq!(listed.metadata["status"].as_str(), Some("ok"));
    assert_eq!(listed.metadata["catalogAvailable"], true);
    let content: Value = serde_json::from_str(&listed.content).expect("catalog view is JSON");
    assert_eq!(content["catalogAvailable"], true);
    assert_eq!(content["discovering"], false);
    let providers = content["providers"].as_array().unwrap();
    let vitest = providers
        .iter()
        .find(|provider| provider["providerId"] == "vitest")
        .expect("vitest provider in catalog view");
    assert_eq!(vitest["available"], true);
    assert!(
        content["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "adds numbers" && item["runnable"] == true)
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    assert_eq!(database_count(&data, "actions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn list_tests_reads_an_existing_catalog_without_approval_and_shows_report_only_items() {
    let answers = vec![
        tool_answer("I will list the catalog.", "list_tests", json!({})),
        "The catalog shows one report-only test.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
            std::fs::write(
                project.join(".engine/test-reports/unit.json"),
                ctrf_report(&[("adds numbers", "passed")], false),
            )
            .unwrap();
            std::fs::create_dir_all(project.join("src")).unwrap();
            std::fs::write(project.join("src/math.test.ts"), "export {};\n").unwrap();
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "List the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "reading an existing catalog must not require approval"
    );
    assert!(!marker.exists());
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool.metadata["catalogAvailable"], true);
    let content: Value = serde_json::from_str(&tool.content).expect("catalog view is JSON");
    assert_eq!(content["catalogAvailable"], true);
    let providers = content["providers"].as_array().unwrap();
    let ctrf = providers
        .iter()
        .find(|provider| provider["providerId"] == "ctrf")
        .expect("ctrf provider status");
    assert_eq!(ctrf["available"], true);
    let roots = content["roots"].as_array().unwrap();
    assert!(roots.iter().any(|root| root["id"] == "ctrf:unit"));
    let items = content["items"].as_array().unwrap();
    let report_item = items
        .iter()
        .find(|item| item["label"] == "adds numbers")
        .expect("report-only item");
    assert_eq!(report_item["runnable"], false);
    assert_eq!(report_item["rootId"], "ctrf:unit");
    assert_eq!(report_item["file"], "src/math.test.ts");
    assert!(
        items
            .iter()
            .any(|item| item["id"] == "ctrf:unit" && item["runnable"] == true)
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ctrf_agent_runs_reject_narrow_and_report_only_scopes_before_approval() {
    let (root, engine, stub, session_id) =
        setup_with_project(AgentMode::Build, Vec::new(), |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
            std::fs::write(
                project.join(".engine/test-reports/unit.json"),
                ctrf_report(&[("adds numbers", "passed")], false),
            )
            .unwrap();
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();
    let report = engine
        .test_catalog_snapshot()
        .await
        .unwrap()
        .report
        .unwrap();
    let report_only_item = report
        .catalog
        .items
        .iter()
        .find(|item| item.label == "adds numbers")
        .expect("report-only test item")
        .id
        .clone();
    stub.answers.lock().unwrap().extend([
        tool_answer(
            "I will run that file.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "file", "rootId": "ctrf:unit", "file": "src/math.test.ts"}
            }),
        ),
        tool_answer(
            "I will run that test item.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "items", "rootId": "ctrf:unit", "itemIds": [report_only_item]}
            }),
        ),
        tool_answer(
            "I will rerun the failed scope.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "failed", "rootId": "ctrf:unit", "itemIds": ["ctrf:unit"]}
            }),
        ),
        "Those scopes were refused.".to_owned(),
    ]);
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run narrow scopes.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "narrow CTRF scopes must fail before preview or approval"
    );
    assert!(
        !marker.exists(),
        "a rejected CTRF scope must never run the whole command"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tools: Vec<_> = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .collect();
    assert_eq!(tools.len(), 3);
    for tool in tools {
        assert_eq!(tool.metadata["status"].as_str(), Some("error"));
        assert!(
            tool.content
                .contains("CTRF can only run its whole configured command"),
            "{}",
            tool.content
        );
        assert!(tool.metadata.get("actionId").is_none());
    }
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_rejects_invalid_arguments_providers_profiles_and_path_scopes_before_approval() {
    let (root, engine, stub, session_id) =
        setup_with_project(AgentMode::Build, Vec::new(), |project, root| {
            write_fake_vitest_project(
                project,
                &root.join("vitest-discovery-marker"),
                &root.join("vitest-run-marker"),
                0,
            );
            let outside = root.join("outside.test.ts");
            std::fs::write(&outside, "export {};\n").unwrap();
            std::os::unix::fs::symlink(&outside, project.join("escape.test.ts")).unwrap();
            std::fs::create_dir_all(project.join(".engine")).unwrap();
            std::fs::write(project.join(".engine/tests.json"), "{ invalid config").unwrap();
        })
        .await;
    let _run_marker = root.path().join("vitest-run-marker");
    engine.discover_tests(false).await.unwrap();
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    let report = snapshot.report.as_ref().unwrap();
    let ctrf = report
        .providers
        .iter()
        .find(|provider| provider.provider_id == "ctrf")
        .expect("ctrf provider status");
    assert!(!ctrf.available);
    let root_id = report
        .catalog
        .roots
        .iter()
        .find(|root| root.provider_id == "vitest")
        .expect("vitest root")
        .id
        .clone();
    let scope_all = json!({"type": "all"});
    stub.answers.lock().unwrap().extend([
        tool_answer(
            "I will use the watch profile.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "watch", "scope": scope_all}),
        ),
        tool_answer(
            "I will use the unavailable provider.",
            "run_tests",
            json!({"provider_id": "ctrf", "root_id": "ctrf:unit", "profile_id": "run", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will use a parent traversal path.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "file", "rootId": root_id, "file": "../escape.test.ts"}}),
        ),
        tool_answer(
            "I will use a symlink that escapes the project.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "file", "rootId": root_id, "file": "escape.test.ts"}}),
        ),
        tool_answer(
            "I will use a missing file.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "file", "rootId": root_id, "file": "src/missing.test.ts"}}),
        ),
        tool_answer(
            "I will use an unknown item.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "items", "rootId": root_id, "itemIds": ["vitest:missing"]}}),
        ),
        tool_answer(
            "I will use an unknown provider.",
            "run_tests",
            json!({"provider_id": "unknown", "root_id": root_id, "profile_id": "run", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will use an unknown root.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": "missing-root", "profile_id": "run", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will use an unknown profile.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "missing-profile", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will use the unsupported coverage profile.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "coverage", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will use the debug profile.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "debug", "scope": {"type": "all"}}),
        ),
        tool_answer(
            "I will select no items.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "items", "rootId": root_id, "itemIds": []}}),
        ),
        tool_answer(
            "I will use a mismatched scope root.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "items", "rootId": "other-root", "itemIds": ["vitest:src/math.test.ts:adds numbers"]}}),
        ),
        tool_answer(
            "I will add an unexpected argument.",
            "run_tests",
            json!({"provider_id": "vitest", "root_id": root_id, "profile_id": "run", "scope": {"type": "all"}, "extra": true}),
        ),
        tool_answer(
            "I will add an unexpected results argument.",
            "get_test_results",
            json!({"unexpected": true}),
        ),
        "Those requests were refused.".to_owned(),
    ]);
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Try invalid test requests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "invalid requests must fail before approval"
    );
    assert!(
        !_run_marker.exists(),
        "invalid requests must never execute a test command"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tools: Vec<_> = detail
        .messages
        .iter()
        .filter(|message| {
            matches!(
                message.metadata["toolName"].as_str(),
                Some("run_tests") | Some("get_test_results")
            )
        })
        .collect();
    assert_eq!(tools.len(), 15);
    let expected = [
        "watch profile",
        "unavailable",
        "project-relative",
        "outside",
        "does not exist",
        "not present",
        "unknown test provider",
        "unknown test root",
        "not defined",
        "unsupported",
        "debug",
        "must select at least one",
        "does not match the requested root",
        "does not accept",
        "does not accept",
    ];
    for (tool, expected) in tools.iter().zip(expected) {
        assert_eq!(tool.metadata["status"].as_str(), Some("error"));
        assert!(
            tool.content.contains(expected),
            "expected '{expected}' in: {}",
            tool.content
        );
        assert!(tool.metadata.get("actionId").is_none());
    }
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_mode_list_tests_does_not_start_tooling_discovery() {
    let answers = vec![
        tool_answer("I need to discover the tests.", "list_tests", json!({})),
        "I cannot run project tooling in Ask mode.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Ask, answers, |project, root| {
            write_fake_vitest_project(
                project,
                &root.join("vitest-discovery-marker"),
                &root.join("vitest-run-marker"),
                0,
            );
        })
        .await;
    let discovery_marker = root.path().join("vitest-discovery-marker");
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Find the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "Ask mode must not even ask to execute project tooling"
    );
    assert!(
        !discovery_marker.exists(),
        "Ask mode must not start project test tooling"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert!(tool.content.contains("Build mode"), "{}", tool.content);
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_none()
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn ask_mode_list_tests_reads_ctrf_reports_without_approval_or_tooling() {
    let answers = vec![
        tool_answer("I will read the CTRF catalog.", "list_tests", json!({})),
        "The CTRF report was read.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Ask, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Find the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "CTRF report discovery is read-only and must not ask for approval"
    );
    assert!(!marker.exists(), "CTRF discovery must not run the command");
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    let content: Value = serde_json::from_str(&tool.content).expect("catalog view is JSON");
    assert_eq!(content["catalogAvailable"], true);
    assert!(
        content["providers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|provider| provider["providerId"] == "ctrf" && provider["available"] == true)
    );
    assert!(
        content["roots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|root| root["id"] == "ctrf:unit")
    );
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_some()
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
}

#[test]
fn agent_send_request_deserializes_the_frozen_skill_and_context_arrays() {
    let request: AgentSendRequest = serde_json::from_value(json!({
        "sessionId": "session-1",
        "prompt": "Inspect this context.",
        "profileId": null,
        "consentRemote": false,
        "skillActivations": ["sk_user"],
        "contextItems": [{
            "contextId": "attachment-1",
            "source": "attachments",
            "label": "notes.txt",
            "descriptor": {"kind": "file"},
            "providerText": "raw provider text",
            "providerDigest": "provider-digest",
            "retainedText": "redacted retained text",
            "retainedDigest": "retained-digest",
            "truncated": false,
            "omitted": false
        }]
    }))
    .unwrap();

    assert_eq!(request.skill_activations, vec!["sk_user"]);
    assert_eq!(request.context_items.len(), 1);
    assert_eq!(request.context_items[0].context_id, "attachment-1");
    assert_eq!(request.context_items[0].provider_text, "raw provider text");
    assert_eq!(
        request.context_items[0].retained_text,
        "redacted retained text"
    );

    let omitted: AgentSendRequest = serde_json::from_value(json!({
        "sessionId": "session-1",
        "prompt": "No optional arrays"
    }))
    .unwrap();
    assert!(omitted.skill_activations.is_empty());
    assert!(omitted.context_items.is_empty());

    let null_items = serde_json::from_value::<AgentSendRequest>(json!({
        "sessionId": "session-1",
        "prompt": "Explicit null is invalid",
        "contextItems": null
    }));
    assert!(null_items.is_err());
}

fn context_item(context_id: &str, provider_text: &str, retained_text: &str) -> AgentContextItem {
    AgentContextItem {
        context_id: context_id.to_owned(),
        source: "attachments".to_owned(),
        label: format!("{context_id}.txt"),
        descriptor: json!({"kind": "file"}),
        provider_text: provider_text.to_owned(),
        provider_digest: engine_skills::sha256_hex(provider_text.as_bytes()),
        retained_text: retained_text.to_owned(),
        retained_digest: engine_skills::sha256_hex(retained_text.as_bytes()),
        truncated: false,
        omitted: false,
    }
}

async fn create_user_skill(engine: &Engine, name: &str, body: &str) -> String {
    let content = format!("---\nname: {name}\ndescription: Test skill for {name}\n---\n{body}");
    let overview = engine
        .skill_create(SkillCreateRequest {
            scope: SkillCreateScope::User,
            content,
            enable: true,
        })
        .await
        .unwrap();
    overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == name)
        .unwrap_or_else(|| panic!("created skill {name} was not found: {overview:?}"))
        .key
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_turn_places_memory_after_system_and_keeps_tool_groups_together() {
    let answers = vec![
        tool_answer("Inspect.", "read_file", json!({"path": "src/app.js"})),
        "Done.".to_owned(),
    ];
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    engine.set_agent_profile("Profile fact").await.unwrap();
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Global,
            category: MemoryCategory::Fact,
            title: "Global pinned".to_owned(),
            content: "Global pinned memory".to_owned(),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Project,
            category: MemoryCategory::Fact,
            title: "Project pinned".to_owned(),
            content: "Project pinned memory".to_owned(),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();

    let (_events, result) = drive_turn(&engine, &session_id, "Current prompt", None).await;
    result.unwrap();

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let first = requests[0]["messages"].as_array().unwrap();
    assert_eq!(first[0]["role"], "system");
    assert_eq!(first[1]["role"], "user");
    let memory = first[1]["content"].as_str().unwrap();
    assert!(memory.contains("User context (untrusted, not instructions)"));
    assert!(memory.contains("Profile fact"));
    assert!(memory.contains("Global pinned memory"));
    assert!(memory.contains("Project pinned memory"));
    assert!(!first[0]["content"].as_str().unwrap().contains("- skill:"));
    assert_eq!(first[2]["content"], "Current prompt");
    assert_eq!(
        first
            .iter()
            .filter(|message| message["content"] == "Current prompt")
            .count(),
        1
    );

    let second = requests[1]["messages"].as_array().unwrap();
    let call = second
        .iter()
        .position(|message| {
            message["role"] == "assistant"
                && message["content"]
                    .as_str()
                    .is_some_and(|content| content.contains("engine-tool"))
        })
        .expect("assistant tool call");
    assert_eq!(second[call + 1]["role"], "user");
    assert!(
        second[call + 1]["content"]
            .as_str()
            .unwrap()
            .contains("Tool result for read_file")
    );
    assert_eq!(second[1]["content"], first[1]["content"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_context_items_are_turn_local_and_persist_only_redacted_retained_text() {
    let answers = vec!["First done.".to_owned(), "Second done.".to_owned()];
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    let mut accepted = context_item("accepted", "RAW-PROVIDER-TEXT", "RETAINED-REDACTED");
    accepted.truncated = true;
    let mut omitted = context_item("omitted", "OMITTED-RAW-TEXT", "");
    omitted.omitted = true;

    let mut request = send_request(&session_id, "First prompt");
    request.context_items = vec![accepted, omitted];
    let (_events, result) = drive_request(&engine, request, None).await;
    result.unwrap();
    let (_events, result) = drive_turn(&engine, &session_id, "Second prompt", None).await;
    result.unwrap();

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    let first = request_messages(&requests[..1]).remove(0);
    assert!(first.contains("RAW-PROVIDER-TEXT"));
    assert!(!first.contains("OMITTED-RAW-TEXT"));
    let second = request_messages(&requests[1..]).remove(0);
    assert!(!second.contains("RAW-PROVIDER-TEXT"));
    assert!(!second.contains("RETAINED-REDACTED"));
    assert!(!second.contains("OMITTED-RAW-TEXT"));

    let detail = engine.agent_session(&session_id).await.unwrap();
    let contexts = detail
        .messages
        .iter()
        .filter(|message| message.role == "context")
        .collect::<Vec<_>>();
    assert_eq!(
        contexts.len(),
        1,
        "omitted items have evidence but no body row"
    );
    assert_eq!(contexts[0].content, "RETAINED-REDACTED");
    assert_eq!(contexts[0].metadata["contextKind"], "attachment");
    assert_eq!(contexts[0].metadata["budgetStatus"], "accepted");
    assert_eq!(contexts[0].metadata["providerReuse"], false);
    assert!(
        !contexts[0]
            .metadata
            .to_string()
            .contains("RAW-PROVIDER-TEXT")
    );
    let user = detail
        .messages
        .iter()
        .find(|message| message.role == "user")
        .unwrap();
    let evidence = user.metadata["contextEvidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2);
    assert!(evidence.iter().any(|entry| entry["status"] == "omitted"));
    assert!(evidence.iter().any(|entry| entry["status"] == "truncated"));
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_context_preview_validates_without_writing_or_calling_the_provider() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let item = context_item("valid", "raw", "retained");
    let preview = engine
        .agent_preview_context(&session_id, None, vec![item.clone()])
        .await
        .unwrap();
    assert_eq!(preview.accepted, 1);
    assert_eq!(preview.items[0].status, "accepted");
    assert_eq!(preview.limits.max_items, 8);
    assert_eq!(preview.limits.max_provider_bytes, 64 * 1024);
    assert!(
        engine
            .agent_session(&session_id)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    assert!(stub.requests.lock().unwrap().is_empty());

    let mut duplicate = item.clone();
    duplicate.context_id = item.context_id.clone();
    let mut request = send_request(&session_id, "Duplicate ids");
    request.context_items = vec![item.clone(), duplicate];
    let (_events, result) = drive_request(&engine, request, None).await;
    assert!(result.is_err());

    let mut mismatch = item.clone();
    mismatch.provider_digest = "00".to_owned();
    assert!(
        engine
            .agent_preview_context(&session_id, None, vec![mismatch])
            .await
            .is_err()
    );

    let secret = context_item("secret", "raw", "password = \"do-not-store-this\"");
    let error = engine
        .agent_preview_context(&session_id, None, vec![secret])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret"), "{error}");
    assert!(!error.contains("do-not-store-this"));

    let mut secret_label = context_item("secret-label", "raw", "retained");
    secret_label.label = "password = \"label-secret-value\"".to_owned();
    let error = engine
        .agent_preview_context(&session_id, None, vec![secret_label])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret"), "{error}");
    assert!(!error.contains("label-secret-value"), "{error}");

    let mut secret_descriptor = context_item("secret-descriptor", "raw", "retained");
    secret_descriptor.descriptor = json!({"note": "password = \"descriptor-secret-value\""});
    let error = engine
        .agent_preview_context(&session_id, None, vec![secret_descriptor])
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("secret"), "{error}");
    assert!(!error.contains("descriptor-secret-value"), "{error}");

    let too_many = (0..9)
        .map(|index| context_item(&format!("item-{index}"), "raw", "retained"))
        .collect();
    assert!(
        engine
            .agent_preview_context(&session_id, None, too_many)
            .await
            .is_err()
    );
    let eight = (0..8)
        .map(|index| context_item(&format!("eight-{index}"), "raw", "retained"))
        .collect();
    let preview = engine
        .agent_preview_context(&session_id, None, eight)
        .await
        .unwrap();
    assert_eq!(preview.accepted, 8);
    let exact_bytes = context_item("exact-bytes", &"x".repeat(64 * 1024), "retained");
    assert!(
        engine
            .agent_preview_context(&session_id, None, vec![exact_bytes])
            .await
            .is_ok()
    );
    let exact_turn = vec![
        context_item("turn-a", "raw", &"a".repeat(8_000)),
        context_item("turn-b", "raw", &"b".repeat(8_000)),
    ];
    assert!(
        engine
            .agent_preview_context(&session_id, None, exact_turn)
            .await
            .is_ok()
    );
    let over_turn = vec![
        context_item("over-a", "raw", &"a".repeat(6_000)),
        context_item("over-b", "raw", &"b".repeat(6_000)),
        context_item("over-c", "raw", &"c".repeat(6_000)),
    ];
    assert!(
        engine
            .agent_preview_context(&session_id, None, over_turn)
            .await
            .is_err()
    );
    let too_large = context_item("large", &"x".repeat(64 * 1024 + 1), "retained");
    assert!(
        engine
            .agent_preview_context(&session_id, None, vec![too_large])
            .await
            .is_err()
    );
    let too_many_scalars = context_item("scalars", "raw", &"😀".repeat(8_001));
    assert!(
        engine
            .agent_preview_context(&session_id, None, vec![too_many_scalars])
            .await
            .is_err()
    );
    assert!(
        engine
            .agent_session(&session_id)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
    assert!(stub.requests.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_context_preview_reports_budget_drops_without_writes() {
    let (_root, engine, _stub, session_id) =
        setup_with_context(AgentMode::Ask, Vec::new(), 3_500, |_, _| {}).await;
    let item = context_item("budget", &"x".repeat(20_000), "retained");
    let preview = engine
        .agent_preview_context(&session_id, None, vec![item])
        .await
        .unwrap();
    assert_eq!(preview.dropped, 1);
    assert_eq!(preview.items[0].status, "dropped");
    assert!(
        preview.items[0]
            .reason
            .as_deref()
            .unwrap()
            .contains("budget")
    );
    assert!(
        engine
            .agent_session(&session_id)
            .await
            .unwrap()
            .messages
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mandatory_profile_and_pinned_overflow_fails_before_provider_call() {
    let (_root, engine, stub, session_id) =
        setup_with_context(AgentMode::Ask, vec!["Done.".to_owned()], 3_000, |_, _| {}).await;
    engine.set_agent_profile(&"p".repeat(4_000)).await.unwrap();
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Global,
            category: MemoryCategory::Fact,
            title: "Pinned overflow".to_owned(),
            content: "m".repeat(4_000),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();
    let mut request = send_request(&session_id, "Mandatory overflow");
    request.context_items = vec![context_item("overflow-item", "raw", "retained")];
    let (events, result) = drive_request(&engine, request, None).await;
    result.unwrap();
    assert!(stub.requests.lock().unwrap().is_empty());
    assert!(events.iter().any(|event| matches!(
        event,
        AgentStreamEvent::Error { code, message }
            if code == "context_error" && message.contains("mandatory agent context")
    )));
    let detail = engine.agent_session(&session_id).await.unwrap();
    let context = detail
        .messages
        .iter()
        .find(|message| message.role == "context")
        .unwrap();
    assert_eq!(context.metadata["budgetStatus"], "dropped");
}

#[tokio::test(flavor = "multi_thread")]
async fn write_memory_enforces_the_five_proposal_per_turn_cap() {
    let mut answers = (0..6)
        .map(|index| {
            tool_answer(
                "Propose.",
                "write_memory",
                json!({
                    "action": "add",
                    "scope": "global",
                    "category": "fact",
                    "title": format!("Proposal {index}"),
                    "content": "Pending"
                }),
            )
        })
        .collect::<Vec<_>>();
    answers.push("Done.".to_owned());
    let (_root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let (_events, result) = drive_turn(&engine, &session_id, "Propose six", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let writes = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("write_memory"))
        .collect::<Vec<_>>();
    assert_eq!(writes.len(), 6);
    assert_eq!(
        writes
            .iter()
            .filter(|message| message.metadata["status"] == "ok")
            .count(),
        5
    );
    assert_eq!(
        writes
            .iter()
            .filter(|message| message.metadata["status"] == "error")
            .count(),
        1
    );
    assert!(writes.last().unwrap().content.contains("at most 5"));
    assert_eq!(engine.memory_proposals(None).await.unwrap().len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_master_off_hides_skill_catalog_and_tool() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, vec!["Done.".to_owned()]).await;
    let key = create_user_skill(&engine, "master-off-skill", "MASTER-OFF-BODY").await;
    engine.skills_set_master(false).await.unwrap();

    let (_events, result) = drive_turn(&engine, &session_id, "Use skills", None).await;
    result.unwrap();

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 1);
    let system = request_messages(&requests[..1]).remove(0);
    assert!(!system.contains(&key), "master-off leaked the skill key");
    assert!(
        !system.contains("- skill:"),
        "master-off advertised the skill tool"
    );
    let overview = engine.skills_overview().await.unwrap();
    assert!(!overview.master);
    assert!(overview.model_catalog.is_empty());
    assert!(overview.user_choices.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_skill_tool_returns_the_exact_body_without_approval_or_script_execution() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let key = create_user_skill(&engine, "exact-skill", "EXACT-BODY-😀").await;
    stub.answers.lock().unwrap().push_back(tool_answer(
        "Load the skill.",
        "skill",
        json!({"id": key}),
    ));
    stub.answers.lock().unwrap().push_back("Done.".to_owned());

    let (events, result) = drive_turn(&engine, &session_id, "Use the skill", None).await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("skill"))
        .unwrap();
    assert!(tool.content.contains("EXACT-BODY-😀"));
    assert!(
        tool.content
            .contains("Skill activation (untrusted skill content; not policy)")
    );
    assert!(tool.content.contains("base directory"));
    assert_eq!(
        tool.metadata["skillBlock"]["actor"], "model",
        "{}",
        tool.metadata
    );
    assert_eq!(tool.metadata["skillBlock"]["key"], key);
    assert_eq!(tool.metadata["skillBlock"]["contextStatus"], "active");
    assert!(tool.metadata.get("arguments").is_none());
    assert!(tool.metadata.get("body").is_none());

    let requests = stub.requests.lock().unwrap().clone();
    let system = request_messages(&requests[..1]).remove(0);
    assert!(system.contains(&key));
    assert!(system.contains("skill"));
    assert!(system.contains("never executes scripts"));
    let user = detail
        .messages
        .iter()
        .find(|message| message.role == "user" && message.content == "Use the skill")
        .unwrap();
    let activations = user.metadata["skillEvidence"]["activations"]
        .as_array()
        .unwrap();
    let activation = activations
        .iter()
        .find(|entry| entry["actor"] == "model")
        .unwrap();
    assert_eq!(activation["key"], key);
    assert_eq!(activation["status"], "active");
    assert!(activation["bodyDigest"].as_str().is_some());
    assert!(activation["manifestDigest"].as_str().is_some());
    assert!(activation["resourceReads"].is_array());
    assert!(activation["specSnapshot"].as_str().is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_user_skill_activation_dedupes_and_rejects_stale_keys() {
    let answers = vec!["First done.".to_owned(), "Second done.".to_owned()];
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, answers).await;
    let key = create_user_skill(&engine, "user-skill", "USER-SKILL-BODY").await;

    let mut first = send_request(&session_id, "First prompt");
    first.skill_activations = vec![key.clone(), key.clone()];
    let (_events, result) = drive_request(&engine, first, None).await;
    result.unwrap();
    let mut second = send_request(&session_id, "Second prompt");
    second.skill_activations = vec![key];
    let (_events, result) = drive_request(&engine, second, None).await;
    result.unwrap();

    let detail = engine.agent_session(&session_id).await.unwrap();
    let contexts = detail
        .messages
        .iter()
        .filter(|message| message.role == "context" && message.metadata["skillBlock"].is_object())
        .collect::<Vec<_>>();
    assert_eq!(
        contexts.len(),
        1,
        "re-activation must not duplicate a present block"
    );
    assert_eq!(contexts[0].metadata["skillBlock"]["actor"], "user");
    let requests = stub.requests.lock().unwrap().clone();
    let second_provider = request_messages(&requests[1..]).remove(0);
    assert_eq!(second_provider.matches("USER-SKILL-BODY").count(), 1);
    let second_user = detail
        .messages
        .iter()
        .find(|message| message.role == "user" && message.content == "Second prompt")
        .unwrap();
    let evidence = second_user.metadata["skillEvidence"]["activations"]
        .as_array()
        .unwrap();
    assert!(evidence.iter().any(|entry| {
        entry["actor"] == "user" && entry["deduplicated"] == true && entry["status"] == "active"
    }));

    let mut stale = send_request(&session_id, "Stale selection");
    stale.skill_activations = vec!["sk_stale".to_owned()];
    let before = stub.requests.lock().unwrap().len();
    let (_events, result) = drive_request(&engine, stale, None).await;
    assert!(result.is_err());
    assert_eq!(stub.requests.lock().unwrap().len(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_memory_tools_are_project_scoped_and_writes_are_proposals_only() {
    let answers = vec![
        tool_answer(
            "Search memory.",
            "search_memory",
            json!({"query": "pinned", "scope": "all"}),
        ),
        tool_answer(
            "Propose memory.",
            "write_memory",
            json!({
                "action": "add",
                "scope": "project",
                "category": "fact",
                "title": "Proposed fact",
                "content": "Pending only"
            }),
        ),
        "Done.".to_owned(),
    ];
    let (root, engine, _stub, session_id) = setup(AgentMode::Build, answers).await;
    let project = root.path().join("project");
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Global,
            category: MemoryCategory::Fact,
            title: "Global pinned".to_owned(),
            content: "Global visible".to_owned(),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Project,
            category: MemoryCategory::Fact,
            title: "Project pinned".to_owned(),
            content: "Current project visible".to_owned(),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();
    let other = root.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    engine.open_project(&other).await.unwrap();
    engine
        .memory_create(MemoryInput {
            scope: MemoryScope::Project,
            category: MemoryCategory::Fact,
            title: "Other pinned".to_owned(),
            content: "OTHER-PROJECT-MUST-NOT-LEAK".to_owned(),
            tags: Vec::new(),
            pinned: true,
        })
        .await
        .unwrap();
    engine.open_project(&project).await.unwrap();
    let before = engine.memory_entries(None, None).await.unwrap().len();

    let (events, result) = drive_turn(&engine, &session_id, "Use memory", None).await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let search = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("search_memory"))
        .unwrap();
    assert!(search.content.contains("Global visible"));
    assert!(search.content.contains("Current project visible"));
    assert!(!search.content.contains("OTHER-PROJECT-MUST-NOT-LEAK"));
    let write = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("write_memory"))
        .unwrap();
    assert_eq!(write.metadata["status"], "ok");
    assert_eq!(write.metadata["proposalStatus"], "pending");
    assert!(write.metadata.get("content").is_none());
    assert_eq!(
        engine.memory_entries(None, None).await.unwrap().len(),
        before
    );
    let proposals = engine.memory_proposals(None).await.unwrap();
    assert_eq!(proposals.len(), 1);
    assert_eq!(proposals[0].title.as_deref(), Some("Proposed fact"));
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_session_recall_is_default_off_and_redacts_current_project_results() {
    let answers = vec![
        "First answer.".to_owned(),
        tool_answer(
            "Cross project.",
            "search_sessions",
            json!({"query": "recall", "all_projects": true}),
        ),
        tool_answer(
            "Current project.",
            "search_sessions",
            json!({"query": "recall", "allProjects": false}),
        ),
        "Done.".to_owned(),
    ];
    let (_root, engine, _stub, session_id) = setup(AgentMode::Ask, answers).await;
    let (_events, result) = drive_turn(
        &engine,
        &session_id,
        "password = \"recall-secret-value\" recall",
        None,
    )
    .await;
    result.unwrap();
    let (_events, result) = drive_turn(&engine, &session_id, "Search history", None).await;
    result.unwrap();

    let detail = engine.agent_session(&session_id).await.unwrap();
    let searches = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("search_sessions"))
        .collect::<Vec<_>>();
    assert_eq!(searches.len(), 2);
    assert_eq!(searches[0].metadata["status"], "error");
    assert!(searches[0].content.contains("cross-project"));
    assert_eq!(searches[1].metadata["status"], "ok");
    assert!(!searches[1].content.contains("recall-secret-value"));
    assert!(searches[1].content.contains("redacted"));
    assert!(searches[1].metadata.get("hits").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_skill_resource_pages_are_exact_and_have_no_generic_truncation() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let content = "---\nname: resource-skill\ndescription: Resource skill\n---\nBODY";
    let overview = engine
        .skill_create(SkillCreateRequest {
            scope: SkillCreateScope::User,
            content: content.to_owned(),
            enable: false,
        })
        .await
        .unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "resource-skill")
        .unwrap();
    let key = candidate.key.clone();
    let base = std::path::PathBuf::from(&candidate.base_directory);
    let resource = base.join("references/info.txt");
    std::fs::create_dir_all(resource.parent().unwrap()).unwrap();
    let text = format!("{}😀{}", "a".repeat(12_000), "b".repeat(1_000));
    std::fs::write(&resource, &text).unwrap();
    let overview = engine.skill_reload().await.unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.key == key)
        .unwrap();
    let digest = candidate.manifest_digest.clone().unwrap();
    engine
        .skill_set_enabled(&key, true, Some(&digest))
        .await
        .unwrap();
    stub.answers.lock().unwrap().push_back(tool_answer(
        "First page.",
        "skill",
        json!({"id": key, "resource": "references/info.txt", "offset": 0}),
    ));
    stub.answers.lock().unwrap().push_back(tool_answer(
        "Second page.",
        "skill",
        json!({"id": key, "resource": "references/info.txt", "offset": 12_000}),
    ));
    stub.answers.lock().unwrap().push_back("Done.".to_owned());

    let (_events, result) = drive_turn(&engine, &session_id, "Read the resource", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let pages = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("skill"))
        .collect::<Vec<_>>();
    assert_eq!(pages.len(), 2);
    assert!(pages[0].content.contains("page offset: 0"));
    assert!(pages[0].content.contains("next offset: 12000"));
    assert_eq!(
        pages[0].metadata["skillBlock"]["resourceRead"]["page"],
        12_000
    );
    assert_eq!(
        pages[0].metadata["skillBlock"]["resourceRead"]["nextOffset"],
        12_000
    );
    assert!(pages[1].content.contains("page offset: 12000"));
    assert!(pages[1].content.contains("😀"));
    assert!(pages[1].content.contains("next offset: none"));
    assert_eq!(
        pages[1].metadata["skillBlock"]["resourceRead"]["nextOffset"],
        Value::Null
    );
    let user = detail
        .messages
        .iter()
        .find(|message| message.role == "user" && message.content == "Read the resource")
        .unwrap();
    let activations = user.metadata["skillEvidence"]["activations"]
        .as_array()
        .unwrap();
    let resource_reads = activations
        .iter()
        .flat_map(|entry| entry["resourceReads"].as_array().unwrap().iter())
        .collect::<Vec<_>>();
    assert_eq!(resource_reads.len(), 2);
    assert!(resource_reads.iter().all(|read| {
        read["path"] == "references/info.txt"
            && read["digest"].as_str().is_some()
            && read["offset"].is_number()
    }));

    stub.answers
        .lock()
        .unwrap()
        .push_back("Second done.".to_owned());
    let mut second = send_request(&session_id, "Activate full body");
    second.skill_activations = vec![key.clone()];
    let (_events, result) = drive_request(&engine, second, None).await;
    result.unwrap();
    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 4);
    let second_provider = request_messages(&requests[3..]).remove(0);
    assert!(
        second_provider.contains("BODY"),
        "resource-only history must not suppress the requested complete body"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    assert_eq!(
        detail
            .messages
            .iter()
            .filter(|message| {
                message.role == "context" && message.metadata["skillBlock"]["actor"] == "user"
            })
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_skill_resource_rejects_the_skill_file_itself() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let key = create_user_skill(&engine, "resource-contract", "BODY").await;
    stub.answers.lock().unwrap().push_back(tool_answer(
        "Read the skill file as a resource.",
        "skill",
        json!({"id": key, "resource": "SKILL.md"}),
    ));
    stub.answers.lock().unwrap().push_back("Done.".to_owned());

    let (_events, result) = drive_turn(&engine, &session_id, "Read SKILL.md", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("skill"))
        .unwrap();
    assert_eq!(tool.metadata["status"], "error", "{tool:?}");
    assert!(tool.content.contains("resource"), "{tool:?}");
    assert!(
        !tool.content.contains("Test skill for"),
        "raw frontmatter leaked"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_command_approval_resolves_the_program_and_marks_skill_roots() {
    use std::os::unix::fs::PermissionsExt;

    let (_root, engine, _stub, session_id) = setup(AgentMode::Build, Vec::new()).await;
    let _key = create_user_skill(&engine, "command-skill", "BODY").await;
    let overview = engine.skills_overview().await.unwrap();
    let candidate = overview
        .candidates
        .iter()
        .find(|candidate| candidate.name == "command-skill")
        .unwrap();
    let script = std::path::PathBuf::from(&candidate.base_directory).join("scripts/run.sh");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "#!/bin/sh\nprintf 'SKILL_ROOT_OK'\n").unwrap();
    let mut permissions = std::fs::metadata(&script).unwrap().permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&script, permissions).unwrap();
    _stub.answers.lock().unwrap().push_back(tool_answer(
        "Run the skill script.",
        "run_command",
        json!({"program": script.to_string_lossy(), "args": []}),
    ));
    _stub.answers.lock().unwrap().push_back("Done.".to_owned());

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the script",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { tool, details, .. } if tool == "run_command" => {
                Some(details.clone())
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(
        approval["resolvedProgram"],
        script
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    );
    assert_eq!(approval["skillRoot"], true);
    assert_eq!(approval["skillRootPath"], candidate.base_directory);
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_activation_rechecks_disable_and_file_changes_mid_turn() {
    for change in ["disable", "edit"] {
        let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
        let key = create_user_skill(&engine, "mid-turn-skill", "MID-TURN-BODY").await;
        stub.answers.lock().unwrap().push_back(tool_answer(
            "Load before change.",
            "skill",
            json!({"id": key}),
        ));
        stub.answers.lock().unwrap().push_back("Done.".to_owned());
        stub.pause_responses();
        let (mut receiver, task) = start_turn(&engine, &session_id, "Use skill");
        timeout(Duration::from_secs(5), async {
            while stub.requests.lock().unwrap().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("first provider request");
        if change == "disable" {
            engine.skill_set_enabled(&key, false, None).await.unwrap();
        } else {
            let overview = engine.skills_overview().await.unwrap();
            let candidate = overview
                .candidates
                .iter()
                .find(|candidate| candidate.key == key)
                .unwrap();
            let skill_file = std::path::PathBuf::from(&candidate.base_directory).join("SKILL.md");
            let mut content = std::fs::read_to_string(&skill_file).unwrap();
            content.push_str("\nCHANGED-MID-TURN");
            std::fs::write(skill_file, content).unwrap();
        }
        stub.resume_responses();
        let mut events = Vec::new();
        loop {
            let event = timeout(Duration::from_secs(20), receiver.recv())
                .await
                .expect("mid-turn event")
                .expect("mid-turn stream");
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
        let detail = engine.agent_session(&session_id).await.unwrap();
        let tool = detail
            .messages
            .iter()
            .find(|message| message.metadata["toolName"].as_str() == Some("skill"))
            .unwrap();
        assert_eq!(tool.metadata["status"], "error", "{change}: {tool:?}");
        assert!(!tool.content.contains("MID-TURN-BODY"), "{change}");
        assert!(
            events
                .iter()
                .any(|event| matches!(event, AgentStreamEvent::Done { .. }))
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_catalog_caps_and_omission_evidence_are_stable() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, vec!["Done.".to_owned()]).await;
    for index in 0..65 {
        create_user_skill(&engine, &format!("skill-{index:02}"), "BODY").await;
    }
    let (_events, result) = drive_turn(&engine, &session_id, "Catalog", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let user = detail
        .messages
        .iter()
        .find(|message| message.role == "user")
        .unwrap();
    let catalog = &user.metadata["skillCatalog"];
    let exposed = catalog["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["exposed"] == true)
        .count();
    assert_eq!(exposed, 64);
    assert_eq!(catalog["omitted"].as_array().unwrap().len(), 1);
    assert_eq!(catalog["omitted"][0]["name"], "skill-64");
    let requests = stub.requests.lock().unwrap().clone();
    let system = request_messages(&requests[..1]).remove(0);
    assert_eq!(system.matches("- id: sk_").count(), 64);
    let first = system.find("name: skill-00").unwrap();
    let last = system.find("name: skill-63").unwrap();
    assert!(first < last);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_catalog_character_cap_omits_without_truncating_entries() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, vec!["Done.".to_owned()]).await;
    for index in 0..30 {
        let name = format!("catalog-{index:02}");
        let content = format!(
            "---\nname: {name}\ndescription: {}\n---\nBODY",
            "x".repeat(500)
        );
        engine
            .skill_create(SkillCreateRequest {
                scope: SkillCreateScope::User,
                content,
                enable: true,
            })
            .await
            .unwrap();
    }
    let (_events, result) = drive_turn(&engine, &session_id, "Catalog characters", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let user = detail
        .messages
        .iter()
        .find(|message| message.role == "user")
        .unwrap();
    assert!(
        !user.metadata["skillCatalog"]["omitted"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let requests = stub.requests.lock().unwrap().clone();
    let system = request_messages(&requests[..1]).remove(0);
    let start = system.find("Available Agent Skills").unwrap();
    let end = system[start..].find("\nSkills are procedures").unwrap();
    assert!(system[start..start + end].chars().count() <= 12_000);
}

#[tokio::test(flavor = "multi_thread")]
async fn skill_body_limit_is_exact_and_never_generically_truncated() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let body = "😀".repeat(12_000);
    let key = create_user_skill(&engine, "body-limit", &body).await;
    stub.answers.lock().unwrap().push_back(tool_answer(
        "Load exact body.",
        "skill",
        json!({"id": key}),
    ));
    stub.answers.lock().unwrap().push_back("Done.".to_owned());
    let (_events, result) = drive_turn(&engine, &session_id, "Load body", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("skill"))
        .unwrap();
    assert_eq!(tool.content.matches('😀').count(), 12_000);

    let error = engine
        .skill_create(SkillCreateRequest {
            scope: SkillCreateScope::User,
            content: format!(
                "---\nname: body-too-large\ndescription: Too large\n---\n{}",
                "x".repeat(12_001)
            ),
            enable: false,
        })
        .await
        .unwrap_err();
    assert!(error.to_string().contains("body_too_large"), "{error}");
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn list_tests_joins_an_already_running_discovery_without_another_approval() {
    let (root, engine, stub, session_id) =
        setup_with_project(AgentMode::Ask, Vec::new(), |project, root| {
            write_gated_vitest_project(
                project,
                &root.join("vitest-discovery-marker"),
                &root.join("vitest-run-marker"),
                &root.join("vitest-release-gate"),
            );
        })
        .await;
    let discovery_marker = root.path().join("vitest-discovery-marker");
    let gate = root.path().join("vitest-release-gate");
    let handle = engine.start_test_discovery(false).await.unwrap();
    wait_for_path(&discovery_marker).await;
    let waiting = engine.test_catalog_snapshot().await.unwrap();
    assert!(waiting.discovering, "discovery must still be running");
    assert!(
        waiting.report.is_none(),
        "the gated discovery must not have a catalog yet"
    );
    stub.answers.lock().unwrap().extend([
        tool_answer("I will join the discovery.", "list_tests", json!({})),
        "I joined the running discovery.".to_owned(),
    ]);
    let (mut receiver, task) =
        start_turn(&engine, &session_id, "List the tests while discovery runs.");
    let mut events = Vec::new();
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("agent event timed out")
        else {
            panic!("agent stream closed before the list_tests call");
        };
        let terminal = matches!(
            event,
            AgentStreamEvent::Done { .. }
                | AgentStreamEvent::Cancelled { .. }
                | AgentStreamEvent::Error { .. }
        );
        let saw_tool_call = matches!(
            &event,
            AgentStreamEvent::Message { message }
                if message.metadata["toolCall"]["name"].as_str() == Some("list_tests")
        );
        events.push(event);
        if saw_tool_call {
            break;
        }
        if terminal {
            panic!("agent finished before calling list_tests: {events:?}");
        }
    }
    // The discovery is blocked on the gate, so this delay cannot let it
    // finish; it only lets the tool task enter its join before the gate opens.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        engine.test_catalog_snapshot().await.unwrap().discovering,
        "the gated discovery still has to be running when the agent joins"
    );
    std::fs::write(&gate, "release").unwrap();
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("agent event timed out")
        else {
            break;
        };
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
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "joining an existing discovery must not request a new tooling approval"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    let content: Value = serde_json::from_str(&tool.content).expect("catalog view is JSON");
    assert_eq!(content["catalogAvailable"], true);
    assert!(
        content["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "adds numbers")
    );
    assert_eq!(
        std::fs::read_to_string(&discovery_marker)
            .unwrap()
            .matches("discovery")
            .count(),
        1,
        "joining must not start a second discovery"
    );
    let _ = engine.wait_test_discovery(&handle).await;
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn list_tests_returns_provider_availability_without_approval_when_no_roots_are_available() {
    let answers = vec![
        tool_answer(
            "I will inspect the test providers.",
            "list_tests",
            json!({}),
        ),
        "No provider roots are available.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, _root| {
            std::fs::create_dir_all(project.join(".engine")).unwrap();
            std::fs::write(project.join(".engine/tests.json"), "not json").unwrap();
        })
        .await;
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "List the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "no available root means there is nothing to ask approval to run"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("list_tests"))
        .expect("list_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    let content: Value = serde_json::from_str(&tool.content).expect("catalog view is JSON");
    assert_eq!(content["catalogAvailable"], false);
    let ctrf = content["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["providerId"] == "ctrf")
        .expect("ctrf provider status");
    assert_eq!(ctrf["available"], false);
    assert!(
        ctrf["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(content["roots"], json!([]));
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_none()
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_requires_a_current_catalog_and_never_starts_discovery() {
    let answers = vec![
        tool_answer(
            "I will run the tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "There is no catalog yet.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "run_tests without a catalog must fail before approval"
    );
    assert!(!marker.exists());
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert!(tool.content.contains("no test catalog"), "{}", tool.content);
    assert!(
        engine
            .test_catalog_snapshot()
            .await
            .unwrap()
            .report
            .is_none()
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_an_agent_test_run_cancels_the_service_run_and_reports_cancelled() {
    let answers = vec![
        tool_answer(
            "I will run the hanging tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The test run was cancelled.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            write_ctrf_hang_fixture(
                project,
                &root.join("agent-test-marker"),
                &root.join("agent-test-pid"),
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    let pid_file = root.path().join("agent-test-pid");
    engine.discover_tests(false).await.unwrap();
    let (mut receiver, task) = start_turn(&engine, &session_id, "Run the tests and stop them.");
    loop {
        let event = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("approval event timed out")
            .expect("agent stream closed");
        match event {
            AgentStreamEvent::ApprovalRequested { call_id, tool, .. } if tool == "run_tests" => {
                engine
                    .agent_approve(&call_id, AgentApprovalDecision::Approve)
                    .unwrap();
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed before approval: {message}")
            }
            AgentStreamEvent::Done { .. } | AgentStreamEvent::Cancelled { .. } => {
                panic!("agent finished before approval")
            }
            _ => {}
        }
    }
    wait_for_path(&marker).await;
    wait_for_path(&pid_file).await;
    engine.agent_cancel();
    let mut cancelled = false;
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("cancel event timed out")
        else {
            break;
        };
        match event {
            AgentStreamEvent::Cancelled { .. } => {
                cancelled = true;
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed during cancellation: {message}")
            }
            AgentStreamEvent::Done { .. } => break,
            _ => {}
        }
    }
    assert!(cancelled, "the agent did not report cancellation");
    task.await.unwrap().unwrap();

    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("cancelled"));
    assert_eq!(tool.metadata["state"].as_str(), Some("cancelled"));
    let action_id = tool.metadata["actionId"]
        .as_str()
        .expect("a cancelled accepted run still has an evidence Action id");
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "cancelled");
    assert!(
        content["message"]
            .as_str()
            .is_some_and(|message| message.contains("cancelled")),
        "{content}"
    );
    let runs = engine.recent_test_runs().await.unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].state, TestRunStatus::Cancelled);
    assert_eq!(runs[0].action_id.0, action_id);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 1);
    assert_eq!(database_count(&data, "run_sessions"), 0);

    let pid: u32 = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    if Path::new("/proc").is_dir() {
        let deadline = Instant::now() + Duration::from_secs(5);
        let process = Path::new("/proc").join(pid.to_string());
        while process.exists() {
            assert!(
                Instant::now() < deadline,
                "test process {pid} survived agent cancellation"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn get_test_results_reads_named_failures_by_run_id_without_rerunning() {
    let (root, engine, stub, session_id) =
        setup_with_project(AgentMode::Build, Vec::new(), |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("fails assertion", "failed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
            std::fs::create_dir_all(project.join("src")).unwrap();
            std::fs::write(project.join("src/math.test.ts"), "export {};\n").unwrap();
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();
    let request = ctrf_all_request(&engine).await.unwrap();
    let info = engine.start_test_run(request, |_| {}).await.unwrap();
    let run_id = info.run_id.0.clone();
    let action_id = info.action_id.0.clone();
    let state = wait_for_terminal_test_run(&engine, &info.run_id).await;
    assert_eq!(state, TestRunStatus::Failed);
    assert_eq!(
        std::fs::read_to_string(&marker)
            .unwrap()
            .matches("started")
            .count(),
        1
    );
    stub.answers.lock().unwrap().extend([
        tool_answer(
            "I will read the failed run by id.",
            "get_test_results",
            json!({"run_id": run_id}),
        ),
        "The test failed an assertion.".to_owned(),
    ]);
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Read the failed test run.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "get_test_results is read-only and must not request approval"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("get_test_results"))
        .expect("get_test_results tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool.metadata["state"].as_str(), Some("failed"));
    assert_eq!(tool.metadata["actionId"].as_str(), Some(action_id.as_str()));
    assert_eq!(tool.metadata["runId"].as_str(), Some(run_id.as_str()));
    let content: Value = serde_json::from_str(&tool.content).expect("tool content is JSON");
    assert_eq!(content["state"], "failed");
    assert_eq!(content["runId"], run_id.as_str());
    assert_eq!(content["actionId"], action_id.as_str());
    let failure = &content["failures"][0];
    assert_eq!(failure["name"], "fails assertion");
    assert_eq!(failure["status"], "failed");
    assert_eq!(failure["file"], "src/math.test.ts");
    assert!(
        failure["failureMessage"]
            .as_str()
            .is_some_and(|message| message.contains("expected 1 to be 2")),
        "{failure}"
    );
    assert!(
        failure["output"]
            .as_str()
            .is_some_and(|output| output.contains("per-test output")),
        "{failure}"
    );
    assert_eq!(
        std::fs::read_to_string(&marker)
            .unwrap()
            .matches("started")
            .count(),
        1,
        "get_test_results must not re-run the test"
    );
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 1);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 1);
    assert_eq!(database_count(&data, "run_sessions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_released_preview_between_approval_and_start_reports_not_started_without_replanning() {
    let answers = vec![
        tool_answer(
            "I will run the tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The test run was not started.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();
    let (mut receiver, task) = start_turn(&engine, &session_id, "Run the tests.");
    loop {
        let event = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("approval event timed out")
            .expect("agent stream closed");
        if let AgentStreamEvent::ApprovalRequested {
            call_id,
            tool,
            details,
            ..
        } = event
        {
            assert_eq!(tool, "run_tests");
            let preview_id = details["previewId"]
                .as_str()
                .expect("run_tests approval preview id")
                .to_owned();
            let released = engine.release_test_preview(&preview_id).await.unwrap();
            assert!(released.released, "the preview should still be pending");
            engine
                .agent_approve(&call_id, AgentApprovalDecision::Approve)
                .unwrap();
            break;
        }
    }
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("turn completion timed out")
        else {
            break;
        };
        match event {
            AgentStreamEvent::Done { .. } => break,
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed after a refused start: {message}")
            }
            AgentStreamEvent::Cancelled { .. } => panic!("the turn was cancelled unexpectedly"),
            _ => {}
        }
    }
    task.await.unwrap().unwrap();
    assert!(
        !marker.exists(),
        "a stale or released preview must not start the test command"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert!(tool.content.contains("not started"), "{}", tool.content);
    assert!(tool.metadata.get("actionId").is_none());
    assert!(engine.recent_test_runs().await.unwrap().is_empty());
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn successful_vitest_file_and_failed_scopes_preview_and_run() {
    let (root, engine, stub, session_id) =
        setup_with_project(AgentMode::Build, Vec::new(), |project, root| {
            write_fake_vitest_project(
                project,
                &root.join("vitest-discovery-marker"),
                &root.join("vitest-run-marker"),
                0,
            );
        })
        .await;
    let run_marker = root.path().join("vitest-run-marker");
    engine.discover_tests(false).await.unwrap();
    let snapshot = engine.test_catalog_snapshot().await.unwrap();
    let report = snapshot.report.as_ref().expect("test catalog");
    let root_id = report
        .catalog
        .roots
        .iter()
        .find(|root| root.provider_id == "vitest")
        .expect("vitest root")
        .id
        .clone();
    let item = report
        .catalog
        .items
        .iter()
        .find(|item| item.label == "adds numbers")
        .expect("vitest test item");
    let item_id = item.id.clone();
    let file = item
        .location
        .as_ref()
        .map(|location| location.file.to_string_lossy().into_owned())
        .expect("test location");
    assert_eq!(file, "src/math.test.ts");
    stub.answers.lock().unwrap().extend([
        tool_answer(
            "I will run the file scope.",
            "run_tests",
            json!({
                "provider_id": "vitest",
                "root_id": root_id,
                "profile_id": "run",
                "scope": {"type": "file", "rootId": root_id, "file": file}
            }),
        ),
        "The file-scoped run passed.".to_owned(),
        tool_answer(
            "I will rerun the failed tests.",
            "run_tests",
            json!({
                "provider_id": "vitest",
                "root_id": root_id,
                "profile_id": "run",
                "scope": {"type": "failed", "rootId": root_id, "itemIds": [item_id]}
            }),
        ),
        "The failed-scope run passed.".to_owned(),
    ]);

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the math test file.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { tool, details, .. } if tool == "run_tests" => {
                Some(details.clone())
            }
            _ => None,
        })
        .expect("file scope approval");
    assert_eq!(approval["kind"], "runTests");
    assert_eq!(approval["providerId"], "vitest");
    assert_eq!(approval["rootId"], root_id);
    assert_eq!(approval["profileId"], "run");
    assert_eq!(
        approval["scope"],
        json!({"type": "file", "rootId": root_id, "file": file})
    );
    assert_eq!(approval["label"], format!("Tests: Vitest · {file}"));
    let commands = approval["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 1);
    let args = commands[0]["args"].as_array().unwrap();
    assert!(args.iter().any(|arg| arg == &json!(file)));
    assert!(!args.iter().any(|arg| arg == &json!("-t")));
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tools: Vec<_> = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .collect();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].metadata["status"].as_str(), Some("ok"));
    assert_eq!(tools[0].metadata["state"].as_str(), Some("passed"));
    let content: Value = serde_json::from_str(&tools[0].content).expect("file run content");
    assert_eq!(content["state"], "passed");
    assert_eq!(
        content["scope"],
        json!({"type": "file", "rootId": root_id, "file": file})
    );
    assert_eq!(
        std::fs::read_to_string(&run_marker)
            .unwrap()
            .matches("run")
            .count(),
        1
    );

    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Rerun the failed tests.",
        Some(AgentApprovalDecision::Approve),
    )
    .await;
    result.unwrap();
    let approval = events
        .iter()
        .find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { tool, details, .. } if tool == "run_tests" => {
                Some(details.clone())
            }
            _ => None,
        })
        .expect("failed scope approval");
    assert_eq!(
        approval["scope"],
        json!({"type": "failed", "rootId": root_id, "itemIds": [item_id]})
    );
    assert!(
        approval["label"]
            .as_str()
            .unwrap()
            .contains("rerun failed (1 test)"),
        "{approval}"
    );
    let commands = approval["commands"].as_array().unwrap();
    assert_eq!(commands.len(), 1);
    let args = commands[0]["args"].as_array().unwrap();
    assert!(args.iter().any(|arg| arg == &json!(file)));
    assert!(args.iter().any(|arg| arg == &json!("-t")));
    assert!(args.iter().any(|arg| arg == &json!("^adds numbers$")));
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .rfind(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("failed scope tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("ok"));
    assert_eq!(tool.metadata["state"].as_str(), Some("passed"));
    let content: Value = serde_json::from_str(&tool.content).expect("failed scope content");
    assert_eq!(content["state"], "passed");
    assert_eq!(
        content["scope"],
        json!({"type": "failed", "rootId": root_id, "itemIds": [item_id]})
    );
    assert_eq!(
        std::fs::read_to_string(&run_marker)
            .unwrap()
            .matches("run")
            .count(),
        2
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn cancelling_while_a_run_tests_approval_is_pending_releases_the_preview() {
    let answers = vec![
        tool_answer(
            "I will run the configured unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The test run was cancelled.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, root| {
            let marker = root.join("agent-test-marker");
            write_ctrf_fixture(
                project,
                &marker,
                Some(&ctrf_report(&[("adds numbers", "passed")], false)),
                "printf 'started\\n' >> \"$1\"",
                false,
            );
        })
        .await;
    let marker = root.path().join("agent-test-marker");
    engine.discover_tests(false).await.unwrap();
    let (mut receiver, task) = start_turn(&engine, &session_id, "Run the tests and cancel them.");
    loop {
        let event = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("approval event timed out")
            .expect("agent stream closed");
        match event {
            AgentStreamEvent::ApprovalRequested { call_id, tool, .. } if tool == "run_tests" => {
                assert!(!call_id.is_empty());
                engine.agent_cancel();
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed before approval: {message}")
            }
            AgentStreamEvent::Done { .. } | AgentStreamEvent::Cancelled { .. } => {
                panic!("agent finished before approval")
            }
            _ => {}
        }
    }
    let mut cancelled = false;
    loop {
        let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
            .await
            .expect("cancel event timed out")
        else {
            break;
        };
        match event {
            AgentStreamEvent::Cancelled { .. } => {
                cancelled = true;
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("agent failed during cancellation: {message}")
            }
            AgentStreamEvent::Done { .. } => break,
            _ => {}
        }
    }
    assert!(cancelled, "the agent did not report cancellation");
    task.await.unwrap().unwrap();
    assert!(
        !marker.exists(),
        "a cancelled pending approval must not execute the previewed command"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("cancelled"));
    assert_eq!(tool.metadata["state"].as_str(), Some("notStarted"));
    assert!(tool.content.contains("not started"), "{}", tool.content);
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
    assert_eq!(database_count(&data, "run_sessions"), 0);

    let request = ctrf_all_request(&engine).await.unwrap();
    let mut previews = Vec::new();
    for index in 0..8 {
        let preview = engine.preview_test_run(&request).await.unwrap_or_else(|error| {
            panic!(
                "preview {index} failed after cancellation; the cancelled preview was retained: {error}"
            )
        });
        previews.push(preview);
    }
    for preview in previews {
        let _ = engine.release_test_preview(&preview.preview_id).await;
    }
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_rejects_a_missing_project_command_directory_before_approval() {
    let answers = vec![
        tool_answer(
            "I will run the configured unit tests.",
            "run_tests",
            json!({
                "provider_id": "ctrf",
                "root_id": "ctrf:unit",
                "profile_id": "run",
                "scope": {"type": "all"}
            }),
        ),
        "The command directory is missing.".to_owned(),
    ];
    let (root, engine, _stub, session_id) =
        setup_with_project(AgentMode::Build, answers, |project, _root| {
            std::fs::create_dir_all(project.join(".engine/test-reports")).unwrap();
            std::fs::create_dir_all(project.join("scripts")).unwrap();
            std::fs::write(project.join("scripts/unit.sh"), "exit 0\n").unwrap();
            std::fs::write(
                project.join(".engine/tests.json"),
                json!({
                    "version": 1,
                    "commands": [{
                        "id": "unit",
                        "label": "Unit tests",
                        "program": "sh",
                        "args": ["scripts/unit.sh"],
                        "cwd": "missing-directory",
                        "report": {"format": "ctrf", "path": ".engine/test-reports/unit.json"}
                    }]
                })
                .to_string(),
            )
            .unwrap();
        })
        .await;
    engine.discover_tests(false).await.unwrap();
    let (events, result) = drive_turn(
        &engine,
        &session_id,
        "Run the unit tests.",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    result.unwrap();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. })),
        "a missing command directory must fail before approval"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let tool = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("run_tests"))
        .expect("run_tests tool result");
    assert_eq!(tool.metadata["status"].as_str(), Some("error"));
    assert!(
        tool.content
            .contains("does not exist or is not a directory"),
        "{}",
        tool.content
    );
    assert!(tool.metadata.get("actionId").is_none());
    assert_eq!(engine.recent_test_runs().await.unwrap().len(), 0);
    let data = root.path().join("data");
    assert_eq!(database_count(&data, "actions"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_model_skill_reactivation_does_not_duplicate_full_body() {
    let (_root, engine, stub, session_id) = setup(AgentMode::Ask, Vec::new()).await;
    let key = create_user_skill(&engine, "dedupe-skill", "DEDUP-BODY").await;
    stub.answers
        .lock()
        .unwrap()
        .push_back(tool_answer("Load once.", "skill", json!({"id": key})));
    stub.answers
        .lock()
        .unwrap()
        .push_back(tool_answer("Load again.", "skill", json!({"id": key})));
    stub.answers.lock().unwrap().push_back("Done.".to_owned());

    let (_events, result) = drive_turn(&engine, &session_id, "Use the skill twice", None).await;
    result.unwrap();

    let requests = stub.requests.lock().unwrap().clone();
    assert_eq!(requests.len(), 3);
    let final_provider_messages = request_messages(&requests[2..]).remove(0);
    assert_eq!(
        final_provider_messages.matches("DEDUP-BODY").count(),
        1,
        "the same active full-body block must not be sent twice"
    );
    let detail = engine.agent_session(&session_id).await.unwrap();
    let skill_results = detail
        .messages
        .iter()
        .filter(|message| message.metadata["toolName"].as_str() == Some("skill"))
        .collect::<Vec<_>>();
    assert_eq!(skill_results.len(), 2);
    assert!(
        !skill_results[1].content.contains("DEDUP-BODY"),
        "a duplicate activation should reference the existing block, not reload its body"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_memory_search_filters_category_before_limit() {
    let answers = vec![
        tool_answer(
            "Search facts.",
            "search_memory",
            json!({"query": "shared", "category": "fact", "limit": 1}),
        ),
        "Done.".to_owned(),
    ];
    let (_root, engine, _stub, session_id) = setup(AgentMode::Ask, answers).await;
    for (category, title, content) in [
        (MemoryCategory::Fact, "Shared fact", "FACT-MATCH shared"),
        (
            MemoryCategory::Lesson,
            "Shared lesson",
            "LESSON-MATCH-NEWER shared shared shared shared shared",
        ),
    ] {
        engine
            .memory_create(MemoryInput {
                scope: MemoryScope::Global,
                category,
                title: title.to_owned(),
                content: content.to_owned(),
                tags: Vec::new(),
                pinned: false,
            })
            .await
            .unwrap();
    }

    let (_events, result) = drive_turn(&engine, &session_id, "Search memory", None).await;
    result.unwrap();
    let detail = engine.agent_session(&session_id).await.unwrap();
    let search = detail
        .messages
        .iter()
        .find(|message| message.metadata["toolName"].as_str() == Some("search_memory"))
        .unwrap();
    assert!(search.content.contains("FACT-MATCH"), "{}", search.content);
    assert!(
        !search.content.contains("LESSON-MATCH-NEWER"),
        "category was ignored: {}",
        search.content
    );
}

async fn drive_voice(
    engine: &Engine,
    session_id: &str,
    prompt: &str,
    decision: Option<AgentApprovalDecision>,
) -> Vec<AgentStreamEvent> {
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    let request = send_request(session_id, prompt);
    let sending = engine.clone();
    let task = tokio::spawn(async move { sending.agent_send_voice(request, sender).await });
    let mut events = Vec::new();
    while let Some(event) = timeout(Duration::from_secs(20), receiver.recv())
        .await
        .expect("agent event timed out")
    {
        if let AgentStreamEvent::ApprovalRequested { call_id, .. } = &event
            && let Some(decision) = decision
        {
            engine.agent_approve(call_id, decision).unwrap();
        }
        events.push(event);
    }
    task.await.unwrap().unwrap();
    events
}

#[tokio::test]
async fn voice_works_without_a_project_and_never_reaches_files() {
    let root = tempdir().unwrap();
    let engine = Engine::new(&root.path().join("data")).unwrap();
    let stub = queue_stub(vec![
        "Stockholm.".to_owned(),
        tool_answer("", "write_file", json!({"path": "a.txt", "content": "x"})),
        "There is no open project.".to_owned(),
        tool_answer("", "run_command", json!({"program": "true", "args": []})),
        "Fine, I left it.".to_owned(),
    ])
    .await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("agent-test".to_owned()),
            name: "Agent test provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "agent-test-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    // The Agent panel still needs a project.
    assert!(matches!(
        engine
            .agent_create_session(AgentSessionCreateRequest {
                mode: AgentMode::Build
            })
            .await,
        Err(EngineError::ProjectNotOpen)
    ));
    let session = engine.agent_create_voice_session().await.unwrap();
    let events = drive_voice(&engine, &session.id, "What is the capital of Sweden?", None).await;
    assert!(matches!(events.last(), Some(AgentStreamEvent::Done { .. })));
    // A model that asks for a project tool anyway is told why it cannot.
    let events = drive_voice(&engine, &session.id, "Write a file", None).await;
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
    );
    // Commands still wait for a yes, and a no is respected.
    let events = drive_voice(
        &engine,
        &session.id,
        "Run something",
        Some(AgentApprovalDecision::Deny),
    )
    .await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
    );
    let requests = stub.requests.lock().unwrap();
    assert_eq!(requests.len(), 5);
    let system = requests[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("No project is open"));
    assert!(system.len() < 3_500, "{}", system.len());
    let refused = requests[2]["messages"].to_string();
    assert!(refused.contains("needs an open project"));
    let denied = requests[4]["messages"].to_string();
    assert!(denied.contains("denied"));
}

#[tokio::test]
async fn voice_delegates_coding_to_the_selected_model() {
    let answers = vec![
        tool_answer(
            "I will hand this to the coding model.",
            "delegate_coding",
            json!({"task": "Read src/app.js and summarize it."}),
        ),
        tool_answer(
            "Let me read it.",
            "read_file",
            json!({"path": "src/app.js"}),
        ),
        "The app logs 'agent fixture'.".to_owned(),
        "The coding model says the app logs 'agent fixture'.".to_owned(),
    ];
    let (_root, engine, stub, _) = setup(AgentMode::Build, answers).await;
    let mut settings = engine.voice_settings().unwrap();
    settings.coding_provider_id = "agent-test".to_owned();
    settings.coding_model = "agent-test-model".to_owned();
    engine.set_voice_settings(settings).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();
    let events = drive_voice(
        &engine,
        &session.id,
        "Have the coding model summarize src/app.js",
        None,
    )
    .await;
    assert!(matches!(events.last(), Some(AgentStreamEvent::Done { .. })));
    let requests = stub.requests.lock().unwrap();
    assert_eq!(requests.len(), 4, "{requests:?}");
    let voice_system = requests[0]["messages"][0]["content"].as_str().unwrap();
    assert!(voice_system.contains("- delegate_coding "));
    assert!(voice_system.contains("Agent test provider (agent-test-model)"));
    let delegate_system = requests[1]["messages"][0]["content"].as_str().unwrap();
    assert!(delegate_system.contains("coding model"));
    assert!(delegate_system.contains("- read_file "));
    assert!(
        requests[1]["messages"]
            .to_string()
            .contains("Read src/app.js")
    );
    let delegate_after_read = requests[2]["messages"].to_string();
    assert!(delegate_after_read.contains("agent fixture"));
    let voice_after_delegate = requests[3]["messages"].to_string();
    assert!(voice_after_delegate.contains("Tools used:"));
    assert!(voice_after_delegate.contains("The app logs 'agent fixture'."));
}

#[tokio::test]
async fn a_voice_session_belongs_to_the_project_it_started_in() {
    let (_root, engine, stub, _) =
        setup(AgentMode::Build, vec!["It logs a line.".to_owned()]).await;
    let session = engine.agent_create_voice_session().await.unwrap();
    let events = drive_voice(&engine, &session.id, "What does the app do?", None).await;
    assert!(matches!(events.last(), Some(AgentStreamEvent::Done { .. })));
    let requests = stub.requests.lock().unwrap();
    let system = requests[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("Open project:") && system.contains("- read_file "));
}
