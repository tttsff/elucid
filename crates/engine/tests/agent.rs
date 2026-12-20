use engine::{
    AgentApprovalDecision, AgentMode, AgentSendRequest, AgentSessionCreateRequest,
    AgentStreamEvent, AiProviderInput, Engine, EngineError, WebSettings,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;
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
        requests,
        task,
    }
}

async fn setup(
    mode: AgentMode,
    answers: Vec<String>,
) -> (tempfile::TempDir, Engine, QueueStub, String) {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/app.js"), "console.log('agent fixture')\n").unwrap();
    let data = root.path().join("data");
    let engine = Engine::new(&data).unwrap();
    engine.open_project(&project).await.unwrap();
    let stub = queue_stub(answers).await;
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
    let session = engine
        .agent_create_session(AgentSessionCreateRequest { mode })
        .await
        .unwrap();
    (root, engine, stub, session.id)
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
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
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
                },
                sender,
            )
            .await
    });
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
