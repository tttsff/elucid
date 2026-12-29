use engine::{
    AiExplainRequest, AiPreviewRequest, AiProviderInput, AiStreamEvent, AiTarget, Engine,
    IndexRunState,
};
use engine_ai::ProviderKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio::time::sleep;

async fn wait_for_index(engine: &Engine) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let status = engine.index_status();
        if status.state != IndexRunState::Running {
            assert_eq!(status.state, IndexRunState::Ready, "{status:?}");
            return;
        }
        assert!(Instant::now() < deadline, "index timed out");
        sleep(Duration::from_millis(10)).await;
    }
}

struct Stub {
    base_url: String,
    requests: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

async fn stub(answer: &'static str) -> Stub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let captured = Arc::clone(&requests);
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
            captured.fetch_add(1, Ordering::SeqCst);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                answer.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    Stub {
        base_url: format!("http://{address}"),
        requests,
        task,
    }
}

struct GatedStub {
    base_url: String,
    received: Arc<Notify>,
    release: Arc<Notify>,
    task: tokio::task::JoinHandle<()>,
}

async fn gated_stub(answer: &'static str) -> GatedStub {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let received = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let received_task = Arc::clone(&received);
    let release_task = Arc::clone(&release);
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
            received_task.notify_one();
            release_task.notified().await;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                answer.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    GatedStub {
        base_url: format!("http://{address}"),
        received,
        release,
        task,
    }
}

fn provider(id: &str, base_url: String) -> AiProviderInput {
    AiProviderInput {
        id: Some(id.to_owned()),
        name: "Test provider".to_owned(),
        kind: ProviderKind::OpenAiCompatible,
        base_url,
        model: "mock-model".to_owned(),
        timeout_ms: 5000,
        context_tokens: 32_000,
        is_default: true,
    }
}

async fn write_project() -> tempfile::TempDir {
    let project = tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    std::fs::write(
        project.path().join("src/lib.rs"),
        "Authorization: Bearer super-secret-token\npub fn load() -> &'static str {\n    \"ok\"\n}\n",
    )
    .unwrap();
    project
}

#[tokio::test(flavor = "multi_thread")]
async fn ai_preview_is_redacted_and_explain_requires_no_startup_call() {
    let project = write_project().await;
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    wait_for_index(&engine).await;
    assert_eq!(
        engine
            .ai_preview_for_provider(
                AiPreviewRequest {
                    target: AiTarget::File {
                        path: "src/lib.rs".to_owned(),
                        start_line: Some(1),
                        end_line: Some(20),
                    },
                    include_values: false,
                },
                None,
            )
            .await
            .unwrap_err()
            .to_string(),
        "no AI provider is configured"
    );
    let server = stub("data: {\"choices\":[{\"delta\":{\"content\":\"The flow used [S1].\"}}]}\n\ndata: [DONE]\n\n").await;
    engine
        .ai_save_provider(provider("local-ai", server.base_url.clone()))
        .unwrap();
    assert_eq!(server.requests.load(Ordering::SeqCst), 0);
    let preview = engine
        .ai_preview_for_provider(
            AiPreviewRequest {
                target: AiTarget::File {
                    path: "src/lib.rs".to_owned(),
                    start_line: Some(1),
                    end_line: Some(20),
                },
                include_values: false,
            },
            None,
        )
        .await
        .unwrap();
    assert!(!preview.remote);
    assert!(
        preview
            .context
            .starts_with("Target: File: src/lib.rs\n\nObserved steps")
    );
    assert!(!preview.context.contains("super-secret-token"));
    assert!(preview.context.contains("src/lib.rs"));
    assert!(!preview.sources.is_empty());
    assert_eq!(server.requests.load(Ordering::SeqCst), 0);
    let key = engine.ai_set_key("local-ai", "session-secret").unwrap();
    assert!(key.present);
    let providers = engine.ai_providers().unwrap();
    assert!(providers[0].has_key);
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    engine
        .ai_explain(
            AiExplainRequest {
                target: AiTarget::File {
                    path: "src/lib.rs".to_owned(),
                    start_line: Some(1),
                    end_line: Some(20),
                },
                question: "Explain this file.".to_owned(),
                profile_id: Some("local-ai".to_owned()),
                include_values: false,
                consent_remote: false,
                history: Vec::new(),
                images: Vec::new(),
            },
            sender,
        )
        .await
        .unwrap();
    let mut deltas = String::new();
    let mut done = false;
    while let Some(event) = receiver.recv().await {
        match event {
            AiStreamEvent::Delta { text } => deltas.push_str(&text),
            AiStreamEvent::Done {
                citations, answer, ..
            } => {
                assert_eq!(answer, "The flow used [S1].");
                assert_eq!(citations, vec!["S1".to_owned()]);
                done = true;
            }
            AiStreamEvent::Error { message, .. } => panic!("unexpected error: {message}"),
        }
    }
    assert!(done);
    assert_eq!(deltas, "The flow used [S1].");
    assert_eq!(server.requests.load(Ordering::SeqCst), 1);
    let history = engine.ai_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].question, "Explain this file.");
    assert_eq!(history[0].target_kind, "file");
    assert!(engine.ai_delete_answer(&history[0].id).unwrap());
    assert_eq!(engine.ai_clear_history().unwrap(), 0);
    server.task.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_provider_requires_consent_before_any_request() {
    let project = write_project().await;
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    engine
        .ai_save_provider(provider(
            "remote-ai",
            "https://api.example.com/v1".to_owned(),
        ))
        .unwrap();
    let preview = engine
        .ai_preview_for_provider(
            AiPreviewRequest {
                target: AiTarget::File {
                    path: "src/lib.rs".to_owned(),
                    start_line: None,
                    end_line: None,
                },
                include_values: false,
            },
            Some("remote-ai"),
        )
        .await
        .unwrap();
    assert!(preview.remote);
    let (sender, _receiver) = tokio::sync::mpsc::unbounded_channel();
    let error = engine
        .ai_explain(
            AiExplainRequest {
                target: AiTarget::File {
                    path: "src/lib.rs".to_owned(),
                    start_line: None,
                    end_line: None,
                },
                question: "Explain.".to_owned(),
                profile_id: Some("remote-ai".to_owned()),
                include_values: false,
                consent_remote: false,
                history: Vec::new(),
                images: Vec::new(),
            },
            sender,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, engine::EngineError::AiConsentRequired));
    assert!(engine.ai_providers().unwrap()[0].is_default);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_explain_requests_are_rejected_while_one_is_streaming() {
    let project = write_project().await;
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine.open_project(project.path()).await.unwrap();
    wait_for_index(&engine).await;
    let server =
        gated_stub("data: {\"choices\":[{\"delta\":{\"content\":\"first\"}}]}\n\ndata: [DONE]\n\n")
            .await;
    engine
        .ai_save_provider(provider("gated-ai", server.base_url.clone()))
        .unwrap();
    let _ = engine.ai_set_key("gated-ai", "session-secret").unwrap();
    let first_engine = engine.clone();
    let (first_sender, _first_receiver) = tokio::sync::mpsc::unbounded_channel();
    let first = tokio::spawn(async move {
        first_engine
            .ai_explain(
                AiExplainRequest {
                    target: AiTarget::File {
                        path: "src/lib.rs".to_owned(),
                        start_line: Some(1),
                        end_line: Some(20),
                    },
                    question: "First explanation.".to_owned(),
                    profile_id: Some("gated-ai".to_owned()),
                    include_values: false,
                    consent_remote: false,
                    history: Vec::new(),
                    images: Vec::new(),
                },
                first_sender,
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), server.received.notified())
        .await
        .expect("first request did not reach the provider");

    let (second_sender, _second_receiver) = tokio::sync::mpsc::unbounded_channel();
    let second = tokio::time::timeout(
        Duration::from_millis(500),
        engine.ai_explain(
            AiExplainRequest {
                target: AiTarget::File {
                    path: "src/lib.rs".to_owned(),
                    start_line: Some(1),
                    end_line: Some(20),
                },
                question: "Second explanation.".to_owned(),
                profile_id: Some("gated-ai".to_owned()),
                include_values: false,
                consent_remote: false,
                history: Vec::new(),
                images: Vec::new(),
            },
            second_sender,
        ),
    )
    .await
    .expect("overlapping request should be rejected immediately");
    let error = second.expect_err("overlapping request must not start");
    assert!(
        error
            .to_string()
            .contains("another AI request is already running"),
        "unexpected error: {error}"
    );

    server.release.notify_one();
    let first = tokio::time::timeout(Duration::from_secs(5), first)
        .await
        .expect("first request timed out")
        .expect("first task panicked");
    assert!(first.is_ok(), "first request failed: {first:?}");
    server.task.abort();
}
