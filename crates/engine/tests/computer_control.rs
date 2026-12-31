use engine::{
    AgentApprovalDecision, AgentSendRequest, AgentStreamEvent, AiProviderInput, Engine,
    VoiceControl,
};
use engine_ai::ProviderKind;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("elucid-{name}-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn spawn_mock_openai(replies: Vec<String>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for reply in replies {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut buf = [0u8; 65536];
            let _ = stream.read(&mut buf);
            let payload = serde_json::json!({
                "choices": [{
                    "delta": { "content": reply },
                    "finish_reason": "stop"
                }]
            });
            let body = format!("data: {payload}\n\ndata: [DONE]\n\n");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (format!("http://{addr}/v1"), handle)
}

#[tokio::test]
async fn voice_agent_runs_shell_local_files_windows_clipboard_and_watcher_without_project() {
    let data = temp_dir("voice-computer-data");
    let scratch = temp_dir("voice-computer-scratch");
    let file_path = scratch.join("nested/note.txt");
    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();

    let (base_url, server) = spawn_mock_openai(vec![
        format!(
            "Writing note.\n```engine-tool\n{{\"tool\":\"write_local_file\",\"arguments\":{{\"path\":\"{}\",\"content\":\"hej åäö\"}}}}\n```",
            file_path.display()
        ),
        format!(
            "Checking with shell.\n```engine-tool\n{{\"tool\":\"run_shell\",\"arguments\":{{\"command\":\"cat '{}' | tr a-z A-Z\"}}}}\n```",
            file_path.display()
        ),
        format!(
            "Reading back.\n```engine-tool\n{{\"tool\":\"read_local_file\",\"arguments\":{{\"path\":\"{}\"}}}}\n```",
            file_path.display()
        ),
        "Listing windows.\n```engine-tool\n{\"tool\":\"list_windows\",\"arguments\":{}}\n```".to_owned(),
        "Saving routine.\n```engine-tool\n{\"tool\":\"save_routine\",\"arguments\":{\"trigger\":\"demo setup\",\"steps\":[\"what time is it\"]}}\n```".to_owned(),
        format!(
            "Setting watch.\n```engine-tool\n{{\"tool\":\"watch_condition\",\"arguments\":{{\"kind\":\"process_exited\",\"target\":\"{}\",\"message\":\"done\"}}}}\n```",
            999_999_999
        ),
        "All done! Verified end to end.".to_owned(),
    ]);

    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-local".to_owned()),
            name: "Mock Local".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let engine_for_approvals = engine.clone();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let approved = Arc::new(Mutex::new(Vec::<String>::new()));
    let approved_clone = approved.clone();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Write a note, verify via shell, list windows, save routine, watch"
                        .to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    let mut final_text = String::new();
    let mut done = false;
    let mut tool_outputs = Vec::new();
    while let Some(event) = rx.recv().await {
        match event {
            AgentStreamEvent::ApprovalRequested { call_id, tool, .. } => {
                approved_clone.lock().unwrap().push(tool);
                engine_for_approvals
                    .agent_approve(&call_id, AgentApprovalDecision::Approve)
                    .unwrap();
            }
            AgentStreamEvent::Message { message } if message.role == "tool" => {
                tool_outputs.push(message.content);
            }
            AgentStreamEvent::Message { message } if message.role == "assistant" => {
                final_text = message.content;
            }
            AgentStreamEvent::Done { .. } => {
                done = true;
                break;
            }
            AgentStreamEvent::Error { message, .. } => {
                panic!("Unexpected agent error: {message}");
            }
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    assert!(done);
    assert!(final_text.contains("All done!"));
    assert_eq!(fs::read_to_string(&file_path).unwrap(), "hej åäö");
    assert_eq!(
        *approved.lock().unwrap(),
        vec!["write_local_file", "run_shell", "read_local_file"]
    );
    assert!(tool_outputs.iter().any(|o| o.contains("HEJ")));
    assert!(tool_outputs.iter().any(|o| o.contains("hej åäö")));
    assert!(tool_outputs.iter().any(|o| o.contains("windows")
        || o.contains("window control is not available")
        || o.contains("osascript")));
    assert!(tool_outputs.iter().any(|o| o.contains("demo setup")));
    assert!(
        tool_outputs
            .iter()
            .any(|o| o.contains("Watching in the background"))
    );
    assert_eq!(engine.list_routines().unwrap().len(), 1);

    let _ = fs::remove_dir_all(&data);
    let _ = fs::remove_dir_all(&scratch);
}

#[tokio::test]
async fn voice_agent_self_corrects_a_malformed_tool_block() {
    let data = temp_dir("voice-retry-data");
    let engine = Engine::new(&data).unwrap();
    let session = engine.agent_create_voice_session().await.unwrap();

    let (base_url, server) = spawn_mock_openai(vec![
        "Trying.\n```engine-tool\n{\"action\":\"click\",\"ref\":\"e1-3\"}\n```".to_owned(),
        "Fixed it and ready.".to_owned(),
    ]);

    let profile = engine
        .ai_save_provider(AiProviderInput {
            id: Some("mock-retry".to_owned()),
            name: "Mock Retry".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "mock-model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 16384,
            is_default: true,
        })
        .unwrap();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move {
        send_engine
            .agent_send_voice(
                AgentSendRequest {
                    session_id: session.id,
                    prompt: "Press accept".to_owned(),
                    profile_id: Some(profile.id),
                    consent_remote: false,
                    skill_activations: vec![],
                    context_items: vec![],
                    images: vec![],
                },
                tx,
            )
            .await
    });

    let mut final_text = String::new();
    let mut saw_error = false;
    while let Some(event) = rx.recv().await {
        match event {
            AgentStreamEvent::Message { message } if message.role == "assistant" => {
                final_text = message.content;
            }
            AgentStreamEvent::Error { message, .. } => {
                saw_error = true;
                eprintln!("ERROR: {message}");
                break;
            }
            AgentStreamEvent::Done { .. } => break,
            _ => {}
        }
    }

    send_task.await.unwrap().unwrap();
    server.join().unwrap();
    assert!(
        !saw_error,
        "should self-correct instead of emitting malformed_tool error"
    );
    assert_eq!(final_text, "Fixed it and ready.");
    let _ = fs::remove_dir_all(&data);
}

#[tokio::test]
async fn voice_routines_and_reminders_persist_and_run_end_to_end() {
    let data = temp_dir("voice-routines-data");
    let engine = Engine::new(&data).unwrap();

    let saved = engine
        .add_routine("work mode", vec!["what time is it".to_owned()])
        .unwrap();
    assert_eq!(engine.list_routines().unwrap()[0].id, saved.id);
    assert!(engine.remove_routine(&saved.id).unwrap());

    let outcome = engine
        .voice_typed("Can you remind me to stretch in 50 minutes?".to_owned())
        .await
        .unwrap();
    assert!(outcome.rest.is_empty());
    let schedules = engine.list_schedules().unwrap();
    assert_eq!(schedules.len(), 1);
    assert_eq!(schedules[0].command, "stretch");
    assert_eq!(schedules[0].delay_minutes, Some(50));

    let r_out = engine
        .voice_typed("When I say morning focus, what time is it".to_owned())
        .await
        .unwrap();
    assert!(r_out.rest.is_empty());
    assert_eq!(engine.list_routines().unwrap()[0].trigger, "morning focus");

    let run_out = engine
        .voice_typed("morning focus".to_owned())
        .await
        .unwrap();
    assert!(run_out.rest.is_empty());
    assert!(!run_out.done.is_empty());

    let daily = engine
        .voice_typed("Every day at 9:00 take medicine".to_owned())
        .await
        .unwrap();
    assert!(daily.rest.is_empty());
    assert!(
        engine
            .list_schedules()
            .unwrap()
            .iter()
            .any(|s| s.repeat == "daily" && s.command == "take medicine")
    );

    let caps = engine.computer_capabilities();
    assert!(caps.shell && caps.local_files);

    let stop = engine.voice_typed("stop".to_owned()).await.unwrap();
    assert_eq!(stop.control, Some(VoiceControl::Stop));

    let _ = fs::remove_dir_all(&data);
}
