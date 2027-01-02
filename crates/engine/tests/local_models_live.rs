use engine::{AgentMode, AgentSendRequest, AgentSessionCreateRequest, AgentStreamEvent, Engine};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tempfile::tempdir;

#[tokio::test(flavor = "multi_thread")]
#[ignore = "downloads a real 2.3 GB model and starts llama-server; run explicitly"]
async fn downloads_verifies_and_runs_an_uncensored_local_agent_model() {
    let temp_data = tempdir().unwrap();
    let data_dir = std::env::var_os("ELUCID_LIVE_MODEL_DATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| temp_data.path().join("data"));
    let project = tempdir().unwrap();
    std::fs::write(
        project.path().join("README.md"),
        "# Local model live test\n",
    )
    .unwrap();
    let engine = Engine::new(&data_dir).unwrap();
    engine.open_project(project.path()).await.unwrap();

    let model_id = "deepseek-v4-pro-qwen3.5-4b";
    let quant_id = "q3-k-m";
    let started = Instant::now();
    let status = engine.local_model_download(model_id, quant_id).unwrap();
    assert!(
        status
            .models
            .iter()
            .find(|model| model.id == model_id)
            .and_then(|model| model.quants.iter().find(|quant| quant.id == quant_id))
            .is_some_and(|quant| matches!(
                quant.state.as_str(),
                "downloading" | "verifying" | "ready"
            )),
        "{:?}",
        status.models
    );
    let mut last_print = Instant::now();
    loop {
        let status = engine.local_models_status();
        let quant = status
            .models
            .iter()
            .find(|model| model.id == model_id)
            .unwrap()
            .quants
            .iter()
            .find(|quant| quant.id == quant_id)
            .unwrap();
        if last_print.elapsed() >= Duration::from_secs(5) {
            last_print = Instant::now();
            eprintln!(
                "download: {:.0}% ({:.2} / {:.2} GB) state={}",
                100.0 * quant.bytes_downloaded as f64 / quant.total_bytes as f64,
                quant.bytes_downloaded as f64 / 1024.0 / 1024.0 / 1024.0,
                quant.total_bytes as f64 / 1024.0 / 1024.0 / 1024.0,
                quant.state
            );
        }
        if quant.state == "failed" {
            panic!("download failed: {:?}", quant.error);
        }
        if quant.downloaded && quant.state == "ready" {
            break;
        }
        if started.elapsed() > Duration::from_secs(1800) {
            panic!("timed out downloading the live model");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    eprintln!("download finished in {:?}", started.elapsed());

    let status = engine.local_model_use(model_id, quant_id).await.unwrap();
    assert_eq!(status.server.model_id.as_deref(), Some(model_id));
    let endpoint = status.server.endpoint.clone().unwrap();
    let server_started = Instant::now();
    loop {
        let status = engine.local_models_status();
        if status.server.state == "failed" {
            panic!("llama-server failed: {:?}", status.server.error);
        }
        if status.server.state == "ready" {
            eprintln!(
                "llama-server ready in {:?} at {endpoint}",
                server_started.elapsed()
            );
            break;
        }
        if server_started.elapsed() > Duration::from_secs(300) {
            panic!("timed out waiting for llama-server: {:?}", status.server);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    let providers = engine.ai_providers().unwrap();
    let provider = providers
        .iter()
        .find(|provider| provider.name.contains("DeepSeek-V4-Pro Qwen3.5 4B"))
        .expect("local provider was created");
    assert!(provider.local, "{provider:?}");
    assert!(provider.is_default, "{provider:?}");
    assert!(
        provider.base_url.starts_with("http://127.0.0.1:"),
        "{provider:?}"
    );
    assert_eq!(provider.model, model_id);

    let client = reqwest::Client::new();
    let response = client
        .post(format!("{endpoint}/chat/completions"))
        .json(&json!({
            "model": model_id,
            "messages": [{"role": "user", "content": "Reply with the single word OK."}],
            "max_tokens": 64,
            "temperature": 0
        }))
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .unwrap();
    assert!(
        response.status().is_success(),
        "provider request failed: {}",
        response.status()
    );
    let body: Value = response.json().await.unwrap();
    let direct = body
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    eprintln!("direct model reply: {direct:?}");
    assert!(direct.to_ascii_uppercase().contains("OK"), "{body}");

    // The catalog quant also fetches the model's mmproj projector, so the
    // same local server must understand OpenAI-style image_url input.
    const RED_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAMklEQVR4nGP4z8BAU0Rb00ctGA2i0VQ0mg9Gi4rR0nS0PhitMkdbFaPtotGm43/q5QMAMsP8LqKijEUAAAAASUVORK5CYII=";
    let image_data_url = format!("data:image/png;base64,{RED_PNG}");
    let vision_response = client
        .post(format!("{endpoint}/chat/completions"))
        .json(&json!({
            "model": model_id,
            "messages": [{
                "role": "user",
                "content": [
                    {"type": "text", "text": "Look at this image. What is its main color? Answer with one word: red, green, or blue."},
                    {"type": "image_url", "image_url": {"url": image_data_url}}
                ]
            }],
            "max_tokens": 32,
            "temperature": 0
        }))
        .timeout(Duration::from_secs(240))
        .send()
        .await
        .unwrap();
    assert!(
        vision_response.status().is_success(),
        "vision provider request failed: {}",
        vision_response.status()
    );
    let vision_body: Value = vision_response.json().await.unwrap();
    let vision_reply = vision_body
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("");
    eprintln!("direct vision reply: {vision_reply:?}");
    assert!(
        vision_reply.to_ascii_lowercase().contains("red"),
        "{vision_body}"
    );

    let session = engine
        .agent_create_session(AgentSessionCreateRequest {
            mode: AgentMode::Ask,
        })
        .await
        .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let request = AgentSendRequest {
        session_id: session.id.clone(),
        prompt: "Look at the attached image. Which color is it? Reply with one word.".to_owned(),
        profile_id: None,
        consent_remote: true,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: vec![image_data_url.clone()],
    };
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move { send_engine.agent_send(request, tx).await });
    let mut final_text = None;
    let mut failed = None;
    tokio::time::timeout(Duration::from_secs(240), async {
        while let Some(event) = rx.recv().await {
            match event {
                AgentStreamEvent::Message { message } if message.role == "assistant" => {
                    if !message.metadata.get("toolCall").is_some()
                        && !message.content.trim().is_empty()
                    {
                        final_text = Some(message.content);
                    }
                }
                AgentStreamEvent::Error { message, .. } => failed = Some(message),
                _ => {}
            }
        }
    })
    .await
    .expect("agent turn timed out");
    let result = send_task.await.unwrap();
    assert!(result.is_ok(), "{result:?}");
    assert!(failed.is_none(), "agent error: {failed:?}");
    let final_text = final_text.expect("agent produced a final answer");
    eprintln!("agent reply: {final_text:?}");
    assert!(
        final_text.to_ascii_lowercase().contains("red"),
        "agent vision reply: {final_text:?}"
    );

    let stopped = engine.local_model_stop().unwrap();
    assert_eq!(stopped.server.state, "stopped");
}
