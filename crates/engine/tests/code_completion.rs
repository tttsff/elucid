use engine::{AiProviderInput, CodeCompletionRequest, Engine};
use engine_ai::ProviderKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A fake Ollama: reports an insert-capable model and answers fill-in-middle
/// requests after `delay`, counting how many it received.
async fn fake_ollama(delay: Duration, answer: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let generated = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&generated);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let counter = Arc::clone(&counter);
            tokio::spawn(async move {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let header_end = loop {
                    let Ok(read) = socket.read(&mut chunk).await else {
                        return;
                    };
                    if read == 0 {
                        return;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                    if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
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
                    let Ok(read) = socket.read(&mut chunk).await else {
                        break;
                    };
                    if read == 0 {
                        break;
                    }
                    buffer.extend_from_slice(&chunk[..read]);
                }
                let path = headers.split_whitespace().nth(1).unwrap_or("").to_owned();
                let body = match path.as_str() {
                    "/api/version" => "{\"version\":\"0.40.0\"}".to_owned(),
                    "/api/show" => "{\"capabilities\":[\"completion\",\"insert\"]}".to_owned(),
                    "/api/generate" => {
                        counter.fetch_add(1, Ordering::SeqCst);
                        tokio::time::sleep(delay).await;
                        format!("{{\"response\":{answer:?},\"done\":true}}")
                    }
                    _ => String::new(),
                };
                let status = if body.is_empty() { 404 } else { 200 };
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (format!("http://{address}/v1"), generated)
}

fn provider(id: &str, base_url: String) -> AiProviderInput {
    AiProviderInput {
        id: Some(id.to_owned()),
        name: format!("Provider {id}"),
        kind: ProviderKind::OpenAiCompatible,
        base_url,
        model: "qwen2.5-coder:1.5b".to_owned(),
        timeout_ms: 30_000,
        context_tokens: 32_000,
        is_default: true,
    }
}

fn request(path: &str) -> CodeCompletionRequest {
    CodeCompletionRequest {
        path: path.to_owned(),
        prefix: "fn main() {\n    ".to_owned(),
        suffix: "\n}\n".to_owned(),
        language: Some("rust".to_owned()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn local_model_suggests_code_and_secret_files_are_refused() {
    let (base_url, generated) = fake_ollama(Duration::ZERO, "println!(\"hi\");").await;
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine
        .ai_save_provider(provider("ollama", base_url))
        .unwrap();

    let status = engine.code_completion_status().await;
    assert!(status.available, "{status:?}");
    assert_eq!(status.model.as_deref(), Some("qwen2.5-coder:1.5b"));

    let view = engine
        .code_complete(1, request("src/main.rs"))
        .await
        .unwrap();
    assert_eq!(view.text, "println!(\"hi\");");
    assert!(!view.cancelled);
    assert_eq!(generated.load(Ordering::SeqCst), 1);

    let refused = engine.code_complete(2, request(".env")).await.unwrap_err();
    assert!(refused.to_string().contains("secrets"), "{refused}");
    assert!(
        engine
            .code_complete(3, request("config/.env.local"))
            .await
            .is_err()
    );
    assert_eq!(generated.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_request_cancels_the_older_one_without_waiting_for_the_model() {
    let (base_url, generated) = fake_ollama(Duration::from_millis(1500), "slow();").await;
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    engine
        .ai_save_provider(provider("ollama", base_url))
        .unwrap();

    let first_engine = engine.clone();
    let first = tokio::spawn(async move { first_engine.code_complete(1, request("a.rs")).await });
    let deadline = Instant::now() + Duration::from_secs(5);
    while generated.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the first request never reached the model"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    let second = engine.code_complete(2, request("a.rs")).await.unwrap();
    let first = first.await.unwrap().unwrap();
    assert!(first.cancelled, "{first:?}");
    assert!(first.text.is_empty());
    assert_eq!(second.text, "slow();");
    assert!(started.elapsed() < Duration::from_millis(2500));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_local_models_and_remote_only_providers_explain_what_is_needed() {
    let data = tempdir().unwrap();
    let engine = Engine::new(data.path()).unwrap();
    let none = engine.code_completion_status().await;
    assert!(!none.available);
    assert!(none.message.unwrap().contains("Models & AI"));

    engine
        .ai_save_provider(provider("cloud", "https://api.example.com/v1".to_owned()))
        .unwrap();
    let remote = engine.code_completion_status().await;
    assert!(!remote.available);
    assert!(remote.message.unwrap().contains("local"));
    let view = engine.code_complete(1, request("a.rs")).await.unwrap();
    assert!(view.unavailable.unwrap().contains("local"));
    assert!(view.text.is_empty());

    engine
        .ai_save_provider(provider("down", "http://127.0.0.1:9/v1".to_owned()))
        .unwrap();
    let down = engine.code_completion_status().await;
    assert!(!down.available);
    assert!(down.message.unwrap().contains("not reachable"));
}
