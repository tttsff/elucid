//! Parallel agent turns keep separate workspaces, approvals and cancel flags.

use engine::{
    AgentApprovalDecision, AgentMode, AgentSendRequest, AgentSessionCreateRequest,
    AgentStreamEvent, AiProviderInput, Engine,
};
use engine_ai::ProviderKind;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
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
    format!("```engine-tool\n{block}\n```")
}

struct ScriptStub {
    base_url: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ScriptStub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn script_stub() -> ScriptStub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let _ = handle(socket).await;
            });
        }
    });
    ScriptStub {
        base_url: format!("http://{address}"),
        task,
    }
}

async fn handle(mut socket: tokio::net::TcpStream) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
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
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body: Value =
        serde_json::from_slice(&buffer[header_end..header_end + length]).unwrap_or(json!({}));
    let text = body.to_string();
    let answer = if text.contains("WRITE_ALPHA") && !text.contains("alpha.txt") {
        tool_answer(
            "write_file",
            json!({"path": "alpha.txt", "content": "alpha from the first session\n"}),
        )
    } else if text.contains("WRITE_BETA") && !text.contains("beta.txt") {
        tool_answer(
            "write_file",
            json!({"path": "beta.txt", "content": "beta from the second session\n"}),
        )
    } else if text.contains("WRITE_README") && !text.contains("edited readme") {
        tool_answer(
            "write_file",
            json!({"path": "README.md", "content": "edited readme\n"}),
        )
    } else if text.contains("WRITE_ALPHA") {
        "alpha done".to_owned()
    } else {
        "beta done".to_owned()
    };
    let sse = sse_answer(&answer);
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{sse}",
        sse.len()
    );
    socket.write_all(response.as_bytes()).await?;
    socket.shutdown().await?;
    Ok(())
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(args)
        .current_dir(root)
        .env("GIT_AUTHOR_NAME", "Elucid")
        .env("GIT_AUTHOR_EMAIL", "elucid@example.test")
        .env("GIT_COMMITTER_NAME", "Elucid")
        .env("GIT_COMMITTER_EMAIL", "elucid@example.test")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

async fn engine_with_repo(git_repo: bool) -> (tempfile::TempDir, Engine, ScriptStub) {
    let root = tempdir().unwrap();
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("README.md"), "shared\n").unwrap();
    if git_repo {
        git(&project, &["init", "-q"]);
        git(&project, &["add", "README.md"]);
        git(&project, &["commit", "-q", "-m", "init"]);
    }
    let engine = Engine::new(&root.path().join("data")).unwrap();
    engine.set_skills_home_for_tests(Some(root.path().join("home")));
    std::fs::create_dir_all(root.path().join("home")).unwrap();
    engine.open_project(&project).await.unwrap();
    let stub = script_stub().await;
    engine
        .ai_save_provider(AiProviderInput {
            id: Some("agent-test".to_owned()),
            name: "Agent test provider".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url: stub.base_url.clone(),
            model: "agent-test-model".to_owned(),
            timeout_ms: 8_000,
            context_tokens: 32_000,
            is_default: true,
        })
        .unwrap();
    (root, engine, stub)
}

fn send_request(session_id: &str, prompt: &str) -> AgentSendRequest {
    AgentSendRequest {
        session_id: session_id.to_owned(),
        prompt: prompt.to_owned(),
        profile_id: None,
        consent_remote: false,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: Vec::new(),
    }
}

#[tokio::test]
async fn a_second_turn_gets_its_own_copy_and_does_not_rewrite_the_open_project() {
    let (root, engine, _stub) = engine_with_repo(true).await;
    let project = root.path().join("project");
    let first = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let second = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();

    let (sink_a, mut receiver_a) = tokio::sync::mpsc::unbounded_channel();
    let engine_a = engine.clone();
    let first_id = first.id.clone();
    let first_turn = tokio::spawn(async move {
        engine_a
            .agent_send(send_request(&first_id, "WRITE_ALPHA"), sink_a)
            .await
            .unwrap();
    });
    let call_a = wait_for_approval(&mut receiver_a).await;

    let (sink_b, mut receiver_b) = tokio::sync::mpsc::unbounded_channel();
    let engine_b = engine.clone();
    let second_id = second.id.clone();
    let second_turn = tokio::spawn(async move {
        engine_b
            .agent_send(send_request(&second_id, "WRITE_BETA"), sink_b)
            .await
            .unwrap();
    });
    let call_b = wait_for_approval(&mut receiver_b).await;
    engine
        .agent_approve(&call_a, AgentApprovalDecision::Approve)
        .unwrap();
    engine
        .agent_approve(&call_b, AgentApprovalDecision::Approve)
        .unwrap();
    let first_events = collect_until_done(&mut receiver_a).await;
    let second_events = collect_until_done(&mut receiver_b).await;
    first_turn.await.unwrap();
    second_turn.await.unwrap();
    assert!(
        first_events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{first_events:?}"
    );
    assert!(
        second_events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{second_events:?}"
    );

    assert_eq!(
        std::fs::read_to_string(project.join("alpha.txt")).unwrap(),
        "alpha from the first session\n"
    );
    assert!(
        !project.join("beta.txt").exists(),
        "the isolated session must not write the open project"
    );

    let sessions = engine.agent_sessions().await.unwrap();
    let isolated = sessions
        .iter()
        .find(|session| session.id == second.id)
        .unwrap();
    assert!(isolated.isolated);
    let workspace = isolated.workspace_root.clone().unwrap();
    assert_eq!(
        std::fs::read_to_string(Path::new(&workspace).join("beta.txt")).unwrap(),
        "beta from the second session\n"
    );
    assert!(!Path::new(&workspace).join("alpha.txt").exists());
    assert!(isolated.workspace_port.unwrap() > 0);

    let applied = engine.agent_apply_workspace(&second.id).await.unwrap();
    assert!(applied.iter().any(|path| path == "beta.txt"));
    assert_eq!(
        std::fs::read_to_string(project.join("beta.txt")).unwrap(),
        "beta from the second session\n"
    );
    assert!(engine.agent_delete_session(&second.id).await.unwrap());
    assert!(!Path::new(&workspace).exists());
}

#[tokio::test]
async fn apply_refuses_a_file_the_project_changed_after_the_copy() {
    let (root, engine, _stub) = engine_with_repo(true).await;
    let project = root.path().join("project");
    let first = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let second = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();

    let (sink_a, mut receiver_a) = tokio::sync::mpsc::unbounded_channel();
    let engine_a = engine.clone();
    let first_id = first.id.clone();
    let first_turn = tokio::spawn(async move {
        engine_a
            .agent_send(send_request(&first_id, "WRITE_ALPHA"), sink_a)
            .await
    });
    let call_a = wait_for_approval(&mut receiver_a).await;

    let (sink_b, mut receiver_b) = tokio::sync::mpsc::unbounded_channel();
    let engine_b = engine.clone();
    let second_id = second.id.clone();
    let second_turn = tokio::spawn(async move {
        engine_b
            .agent_send(send_request(&second_id, "WRITE_README"), sink_b)
            .await
            .unwrap();
    });
    let call_b = wait_for_approval(&mut receiver_b).await;
    engine
        .agent_approve(&call_b, AgentApprovalDecision::Approve)
        .unwrap();
    let second_events = collect_until_done(&mut receiver_b).await;
    second_turn.await.unwrap();
    assert!(
        second_events
            .iter()
            .any(|event| matches!(event, AgentStreamEvent::Done { .. })),
        "{second_events:?}"
    );

    engine
        .agent_approve(&call_a, AgentApprovalDecision::Deny)
        .unwrap();
    timeout(Duration::from_secs(5), first_turn)
        .await
        .unwrap()
        .unwrap()
        .unwrap();

    std::fs::write(project.join("README.md"), "user edit\n").unwrap();
    let error = engine.agent_apply_workspace(&second.id).await.unwrap_err();
    assert!(
        error
            .to_string()
            .contains("changed after this copy was made"),
        "{error}"
    );
    assert_eq!(
        std::fs::read_to_string(project.join("README.md")).unwrap(),
        "user edit\n"
    );
}

#[tokio::test]
async fn a_parallel_turn_without_git_is_refused() {
    let (_root, engine, _stub) = engine_with_repo(false).await;
    let first = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let second = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let (sink_a, mut receiver_a) = tokio::sync::mpsc::unbounded_channel();
    let engine_a = engine.clone();
    let first_id = first.id.clone();
    let turn_a = tokio::spawn(async move {
        engine_a
            .agent_send(send_request(&first_id, "WRITE_ALPHA"), sink_a)
            .await
    });
    let call_a = wait_for_approval(&mut receiver_a).await;
    let (sink_b, _receiver_b) = tokio::sync::mpsc::unbounded_channel();
    let error = engine
        .agent_send(send_request(&second.id, "WRITE_BETA"), sink_b)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Git repository"), "{error}");
    engine.agent_cancel_session(&first.id);
    let _ = call_a;
    timeout(Duration::from_secs(5), turn_a)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn cancelling_one_session_leaves_the_other_approval_pending() {
    let (_root, engine, _stub) = engine_with_repo(true).await;
    let first = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();
    let second = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Build,
        })
        .await
        .unwrap();

    let (sink_a, mut receiver_a) = tokio::sync::mpsc::unbounded_channel();
    let (sink_b, mut receiver_b) = tokio::sync::mpsc::unbounded_channel();
    let engine_a = engine.clone();
    let first_id = first.id.clone();
    let turn_a = tokio::spawn(async move {
        engine_a
            .agent_send(send_request(&first_id, "WRITE_ALPHA"), sink_a)
            .await
    });
    let call_a = wait_for_approval(&mut receiver_a).await;

    let engine_b = engine.clone();
    let second_id = second.id.clone();
    let turn_b = tokio::spawn(async move {
        engine_b
            .agent_send(send_request(&second_id, "WRITE_BETA"), sink_b)
            .await
    });
    let call_b = wait_for_approval(&mut receiver_b).await;

    engine.agent_cancel_session(&first.id);
    timeout(Duration::from_secs(5), turn_a)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(
        engine
            .agent_approve(&call_a, AgentApprovalDecision::Approve)
            .is_err()
    );
    engine
        .agent_approve(&call_b, AgentApprovalDecision::Deny)
        .unwrap();
    timeout(Duration::from_secs(5), turn_b)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

async fn collect_until_done(
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<AgentStreamEvent>,
) -> Vec<AgentStreamEvent> {
    timeout(Duration::from_secs(8), async {
        let mut events = Vec::new();
        loop {
            match receiver.recv().await {
                Some(event) => {
                    let done = matches!(
                        event,
                        AgentStreamEvent::Done { .. }
                            | AgentStreamEvent::Error { .. }
                            | AgentStreamEvent::Cancelled { .. }
                    );
                    events.push(event);
                    if done {
                        return events;
                    }
                }
                None => return events,
            }
        }
    })
    .await
    .expect("turn finished")
}

async fn wait_for_approval(
    receiver: &mut tokio::sync::mpsc::UnboundedReceiver<AgentStreamEvent>,
) -> String {
    timeout(Duration::from_secs(8), async {
        loop {
            match receiver.recv().await {
                Some(AgentStreamEvent::ApprovalRequested { call_id, .. }) => return call_id,
                Some(_) => {}
                None => panic!("stream ended before approval"),
            }
        }
    })
    .await
    .expect("approval")
}
