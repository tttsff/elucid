//! Session command rules and sandboxed execution for the agent's `run_command`.

use engine::{
    AgentApprovalDecision, AgentMode, AgentSendRequest, AgentSessionCreateRequest,
    AgentStreamEvent, AiProviderInput, Engine,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::collections::VecDeque;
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

fn tool_answer(tool: &str, arguments: Value) -> String {
    let block = json!({"tool": tool, "arguments": arguments});
    format!("Running it.\n```engine-tool\n{block}\n```")
}

fn run(program: &str, args: &[&str]) -> String {
    tool_answer("run_command", json!({"program": program, "args": args}))
}

struct Stub {
    base_url: String,
    answers: Arc<Mutex<VecDeque<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn stub(answers: Vec<String>) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let answers = Arc::new(Mutex::new(VecDeque::from(answers)));
    let queued = Arc::clone(&answers);
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buffer = Vec::new();
            let mut chunk = [0u8; 8192];
            let header_end = loop {
                let Ok(read) = socket.read(&mut chunk).await else {
                    break None;
                };
                if read == 0 {
                    break None;
                }
                buffer.extend_from_slice(&chunk[..read]);
                if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                    break Some(position + 4);
                }
            };
            let Some(header_end) = header_end else {
                continue;
            };
            let headers = String::from_utf8_lossy(&buffer[..header_end]).to_ascii_lowercase();
            let length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            while buffer.len() < header_end + length {
                match socket.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                }
            }
            let answer = queued
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| "Done.".to_owned());
            let sse = sse_answer(&answer);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
                sse.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    Stub {
        base_url: format!("http://{address}"),
        answers,
        task,
    }
}

struct Harness {
    _root: tempfile::TempDir,
    project: std::path::PathBuf,
    engine: Engine,
    stub: Stub,
    session_id: String,
}

impl Harness {
    async fn new(answers: Vec<String>) -> Self {
        let root = tempdir().unwrap();
        let project = root.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let engine = Engine::new(&root.path().join("data")).unwrap();
        engine.open_project(&project).await.unwrap();
        let stub = stub(answers).await;
        engine
            .ai_save_provider(AiProviderInput {
                id: Some("rules-test".to_owned()),
                name: "Rules test".to_owned(),
                kind: ProviderKind::OpenAiCompatible,
                base_url: stub.base_url.clone(),
                model: "rules-model".to_owned(),
                timeout_ms: 5000,
                context_tokens: 32_000,
                is_default: true,
            })
            .unwrap();
        let session = engine
            .agent_create_session(AgentSessionCreateRequest {
                mode: AgentMode::Build,
            })
            .await
            .unwrap();
        Self {
            _root: root,
            project,
            engine,
            stub,
            session_id: session.id,
        }
    }

    fn queue(&self, answers: Vec<String>) {
        self.stub.answers.lock().unwrap().extend(answers);
    }

    /// Runs one turn. `decide` receives each approval and returns true to
    /// allow the command for the session, false to approve once, or None to deny.
    async fn turn(&self, decide: impl Fn(&Value) -> Option<bool>) -> Vec<AgentStreamEvent> {
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let engine = self.engine.clone();
        let request = AgentSendRequest {
            session_id: self.session_id.clone(),
            prompt: "Run the command".to_owned(),
            profile_id: None,
            consent_remote: false,
            skill_activations: Vec::new(),
            context_items: Vec::new(),
            images: Vec::new(),
        };
        let task = tokio::spawn(async move { engine.agent_send(request, sender).await });
        let mut events = Vec::new();
        loop {
            let Some(event) = timeout(Duration::from_secs(30), receiver.recv())
                .await
                .expect("agent event timed out")
            else {
                break;
            };
            if let AgentStreamEvent::ApprovalRequested {
                call_id, details, ..
            } = &event
            {
                match decide(details) {
                    Some(true) => {
                        self.engine
                            .agent_allow_command_for_session(call_id)
                            .unwrap();
                    }
                    Some(false) => self
                        .engine
                        .agent_approve(call_id, AgentApprovalDecision::Approve)
                        .unwrap(),
                    None => self
                        .engine
                        .agent_approve(call_id, AgentApprovalDecision::Deny)
                        .unwrap(),
                }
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

    async fn last_tool_result(&self) -> engine::AgentMessageView {
        self.engine
            .agent_session(&self.session_id)
            .await
            .unwrap()
            .messages
            .into_iter()
            .rfind(|message| message.role == "tool")
            .expect("tool result")
    }
}

fn approvals(events: &[AgentStreamEvent]) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, AgentStreamEvent::ApprovalRequested { .. }))
        .count()
}

fn sandbox_ready() -> bool {
    let status = engine::sandbox_status();
    if !status.available && cfg!(any(target_os = "linux", target_os = "macos")) {
        eprintln!(
            "sandbox unavailable, rules must keep asking: {}",
            status.detail
        );
    }
    status.available
}

#[tokio::test(flavor = "multi_thread")]
async fn default_is_unchanged_every_command_asks() {
    let harness = Harness::new(vec![run("echo", &["hello"]), "Done.".to_owned()]).await;
    let events = harness.turn(|_| Some(false)).await;
    assert_eq!(approvals(&events), 1);
    assert!(
        harness
            .engine
            .agent_session_command_rules(&harness.session_id)
            .unwrap()
            .is_empty()
    );

    harness.queue(vec![run("echo", &["hello"]), "Done.".to_owned()]);
    let events = harness.turn(|_| Some(false)).await;
    assert_eq!(approvals(&events), 1, "a plain approval creates no rule");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_rule_skips_only_the_exact_same_command() {
    if !sandbox_ready() {
        return;
    }
    let harness = Harness::new(vec![run("echo", &["hello"]), "Done.".to_owned()]).await;
    let events = harness.turn(|_| Some(true)).await;
    assert_eq!(approvals(&events), 1);
    let rules = harness
        .engine
        .agent_session_command_rules(&harness.session_id)
        .unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].program, "echo");

    harness.queue(vec![run("echo", &["hello"]), "Done.".to_owned()]);
    let events = harness
        .turn(|_| panic!("the exact command must not ask again"))
        .await;
    assert_eq!(approvals(&events), 0);
    let result = harness.last_tool_result().await;
    assert_eq!(result.metadata["status"], "ok", "{result:?}");
    assert_eq!(result.metadata["allowedBySessionRule"], true);
    assert_eq!(result.metadata["sandboxed"], true);
    assert!(result.content.contains("hello"), "{result:?}");

    // Bypass attempts: each variant must ask again.
    for variant in [
        run("echo", &["hello", "world"]),
        run("echo", &["hello; rm -rf /"]),
        run("echo", &["hello && touch pwned"]),
        run("echo", &["$(touch pwned)"]),
        run("echo", &["hello", ">", "pwned"]),
        run("/bin/echo", &["hello"]),
        run("sh", &["-c", "echo hello"]),
        run("env", &["echo", "hello"]),
    ] {
        harness.queue(vec![variant.clone(), "Done.".to_owned()]);
        let events = harness.turn(|_| None).await;
        assert_eq!(approvals(&events), 1, "{variant} must ask");
    }
    assert!(!harness.project.join("pwned").exists());

    // Revoking brings the question back.
    assert!(
        harness
            .engine
            .agent_revoke_session_command_rule(&harness.session_id, &rules[0].id)
            .unwrap()
    );
    harness.queue(vec![run("echo", &["hello"]), "Done.".to_owned()]);
    let events = harness.turn(|_| Some(false)).await;
    assert_eq!(approvals(&events), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn deletion_push_network_and_wrappers_cannot_be_allowed_for_a_session() {
    let harness = Harness::new(Vec::new()).await;
    for command in [
        run("rm", &["-rf", "build"]),
        run("git", &["push"]),
        run("curl", &["https://example.com"]),
        run("npm", &["install"]),
        run("bash", &["-lc", "echo hi"]),
        run("echo", &["a; b"]),
    ] {
        harness.queue(vec![command.clone(), "Done.".to_owned()]);
        let engine = harness.engine.clone();
        let events = harness
            .turn(|details| {
                assert_eq!(details["sessionRule"]["eligible"], false, "{command}");
                assert!(
                    details["sessionRule"]["blockedReason"].is_string(),
                    "{command}"
                );
                Some(false)
            })
            .await;
        let call_id = events.iter().find_map(|event| match event {
            AgentStreamEvent::ApprovalRequested { call_id, .. } => Some(call_id.clone()),
            _ => None,
        });
        assert!(call_id.is_some(), "{command} must ask");
        // A forged allow request after the card closed is refused as well.
        assert!(
            engine
                .agent_allow_command_for_session(&call_id.unwrap())
                .is_err()
        );
    }
    assert!(
        harness
            .engine
            .agent_session_command_rules(&harness.session_id)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_allowed_command_runs_inside_the_sandbox() {
    if !sandbox_ready() {
        return;
    }
    let outside = tempfile::Builder::new()
        .prefix("elucid-rule-outside-")
        .tempdir_in(std::env::var("HOME").unwrap())
        .unwrap();
    let target = outside.path().join("escaped.txt");
    let script = format!("echo escaped > '{}'", target.display());
    let harness = Harness::new(vec![
        run("sh", &["-c", "echo inside > inside.txt"]),
        "Done.".to_owned(),
    ])
    .await;
    // `sh` itself can never get a rule, so the sandbox is exercised through a
    // project script, which is a plain program.
    let _ = script;
    let writer = harness.project.join("write.sh");
    std::fs::write(
        &writer,
        format!(
            "#!/bin/sh\necho inside > inside.txt\necho escaped > '{}' 2>/dev/null\nexit 0\n",
            target.display()
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&writer, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let program = writer.to_string_lossy().into_owned();
    harness.stub.answers.lock().unwrap().clear();
    harness.queue(vec![run(&program, &[]), "Done.".to_owned()]);
    harness.turn(|_| Some(true)).await;
    // The approved first run was not sandboxed; only later rule-allowed runs are.
    assert!(
        target.exists(),
        "the explicitly approved run writes outside"
    );
    std::fs::remove_file(&target).unwrap();
    std::fs::remove_file(harness.project.join("inside.txt")).unwrap();
    harness.queue(vec![run(&program, &[]), "Done.".to_owned()]);
    let events = harness.turn(|_| panic!("rule must apply")).await;
    assert_eq!(approvals(&events), 0);
    assert!(harness.project.join("inside.txt").is_file());
    assert!(
        !target.exists(),
        "a rule-allowed command wrote outside the project"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_session_removes_its_rules() {
    if !sandbox_ready() {
        return;
    }
    let harness = Harness::new(vec![run("echo", &["hello"]), "Done.".to_owned()]).await;
    harness.turn(|_| Some(true)).await;
    assert_eq!(
        harness
            .engine
            .agent_session_command_rules(&harness.session_id)
            .unwrap()
            .len(),
        1
    );
    harness
        .engine
        .agent_delete_session(&harness.session_id)
        .await
        .unwrap();
    assert!(
        harness
            .engine
            .agent_session_command_rules(&harness.session_id)
            .is_err()
    );
}
