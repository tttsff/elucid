//! Fast fill-in-the-middle code completion against a local model runner.
//!
//! Code completion sends source code on every pause in typing, so this module
//! only ever talks to a loopback runner (Ollama, llama.cpp or another local
//! OpenAI-compatible server). Requests are short, non-streaming and stop at the
//! end of the current line or after a few lines, and the caller can cancel an
//! in-flight request by dropping it or by setting the cancel flag.

use crate::{
    AiError, ProviderKind, ProviderProfile, classify_status, client, join_url, transport_error,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Characters of code before the cursor sent as context.
pub const COMPLETION_PREFIX_CHARS: usize = 3_000;
/// Characters of code after the cursor sent as context.
pub const COMPLETION_SUFFIX_CHARS: usize = 800;
/// Upper bound on generated tokens for one suggestion.
pub const COMPLETION_MAX_TOKENS: u32 = 64;
/// Longest suggestion that is shown; longer output is cut at a line boundary.
pub const COMPLETION_MAX_CHARS: usize = 400;
/// Most lines a multi-line suggestion may contain.
pub const COMPLETION_MAX_LINES: usize = 6;
/// Completion requests never wait longer than this, whatever the profile says.
pub const COMPLETION_TIMEOUT_MS: u64 = 20_000;

/// Code around the cursor. `prefix` ends at the cursor, `suffix` starts there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompletionContext {
    pub prefix: String,
    pub suffix: String,
    #[serde(default)]
    pub language: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeCompletion {
    /// Text to insert at the cursor. Empty when the model had nothing useful.
    pub text: String,
    pub model: String,
}

/// Which local runner answered, so later requests can skip probing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompletionBackend {
    Ollama,
    LlamaCpp,
    OpenAiCompatible,
}

/// Why a local provider cannot serve inline suggestions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "detail")]
pub enum CompletionUnavailable {
    /// The provider is not on this computer.
    NotLocal,
    /// Only OpenAI-compatible local runners are supported.
    UnsupportedProvider,
    /// The runner is not reachable.
    Unreachable(String),
    /// The runner does not have the configured model.
    ModelMissing,
    /// The model cannot fill in the middle of a file.
    NoFillInMiddle,
}

impl CompletionUnavailable {
    pub fn message(&self, profile: &ProviderProfile) -> String {
        match self {
            Self::NotLocal => format!(
                "{} is not a local model server. Inline suggestions only use models on this computer.",
                profile.name
            ),
            Self::UnsupportedProvider => format!(
                "{} is not an OpenAI-compatible local server. Use Ollama, llama.cpp or LM Studio.",
                profile.name
            ),
            Self::Unreachable(_) => format!(
                "The local model server {} is not reachable at {}.",
                profile.name, profile.base_url
            ),
            Self::ModelMissing => format!(
                "The model {} is not installed in {}.",
                profile.model, profile.name
            ),
            Self::NoFillInMiddle => format!(
                "The model {} cannot fill in code in the middle of a file. Choose a code model such as qwen2.5-coder.",
                profile.model
            ),
        }
    }
}

/// The runner origin without the OpenAI-compatible `/v1` suffix.
fn origin(profile: &ProviderProfile) -> String {
    let base = profile.base_url.trim_end_matches('/');
    base.strip_suffix("/v1").unwrap_or(base).to_owned()
}

fn completion_profile(profile: &ProviderProfile) -> ProviderProfile {
    let mut short = profile.clone();
    short.timeout_ms = profile.timeout_ms.clamp(1, COMPLETION_TIMEOUT_MS);
    short
}

/// Keep the tail of the prefix and the head of the suffix on char boundaries.
pub fn trim_context(context: &CompletionContext) -> CompletionContext {
    let prefix_start = context
        .prefix
        .char_indices()
        .rev()
        .nth(COMPLETION_PREFIX_CHARS.saturating_sub(1))
        .map(|(index, _)| index)
        .unwrap_or(0);
    let suffix_end = context
        .suffix
        .char_indices()
        .nth(COMPLETION_SUFFIX_CHARS)
        .map(|(index, _)| index)
        .unwrap_or(context.suffix.len());
    CompletionContext {
        prefix: context.prefix[prefix_start..].to_owned(),
        suffix: context.suffix[..suffix_end].to_owned(),
        language: context.language.clone(),
    }
}

/// Turn raw model output into a suggestion that is safe to show inline.
///
/// The suggestion stops before it repeats code that already follows the
/// cursor, loses trailing blank lines and is dropped when it only repeats the
/// suffix or contains fill-in-the-middle markers.
pub fn clean_completion(raw: &str, context: &CompletionContext) -> String {
    let mut text = raw.replace("\r\n", "\n");
    for marker in [
        "<|fim_prefix|>",
        "<|fim_suffix|>",
        "<|fim_middle|>",
        "<|endoftext|>",
        "<|file_separator|>",
        "<|repo_name|>",
        "<fim_prefix>",
        "<fim_suffix>",
        "<fim_middle>",
        "<|EOT|>",
        "<EOT>",
        "<PRE>",
        "<SUF>",
        "<MID>",
        "<|im_end|>",
        "</s>",
    ] {
        if let Some(index) = text.find(marker) {
            text.truncate(index);
        }
    }
    if text.trim().is_empty() {
        return String::new();
    }
    // Stop where the model starts repeating the code after the cursor.
    let suffix_line = context
        .suffix
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if !suffix_line.is_empty()
        && let Some(index) = text[1..].find(suffix_line)
    {
        text.truncate(index + 1);
    }
    // A suggestion that only repeats what is already there is not useful.
    let trimmed = text.trim();
    if !trimmed.is_empty() && context.suffix.trim_start().starts_with(trimmed) {
        return String::new();
    }
    // Limit size at line boundaries.
    let mut limited = String::new();
    for (count, line) in text.split_inclusive('\n').enumerate() {
        if count >= COMPLETION_MAX_LINES || limited.len() + line.len() > COMPLETION_MAX_CHARS {
            break;
        }
        limited.push_str(line);
    }
    let limited = limited.trim_end_matches(['\n', ' ', '\t']);
    if limited.trim().is_empty() {
        return String::new();
    }
    // Keep the leading space the model produced, but never trailing blank lines.
    limited.to_owned()
}

async fn wait_for_cancel(cancel: &AtomicBool) {
    while !cancel.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn send_json(
    builder: reqwest::RequestBuilder,
    cancel: &AtomicBool,
) -> Result<serde_json::Value, AiError> {
    let response = tokio::select! {
        response = builder.send() => response.map_err(transport_error)?,
        _ = wait_for_cancel(cancel) => return Err(AiError::Cancelled),
    };
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        // Keep the runner's own explanation: a model without fill-in-the-middle
        // answers 400 with a message that names the missing capability.
        if status.is_client_error() && !matches!(status.as_u16(), 401 | 403 | 404 | 429) {
            return Err(AiError::Provider(format!(
                "HTTP {}: {}",
                status.as_u16(),
                body.chars().take(300).collect::<String>()
            )));
        }
        return Err(classify_status(status, &body));
    }
    let body = tokio::select! {
        body = response.text() => body.map_err(transport_error)?,
        _ = wait_for_cancel(cancel) => return Err(AiError::Cancelled),
    };
    serde_json::from_str(&body).map_err(|error| AiError::Malformed(error.to_string()))
}

async fn get_json(builder: reqwest::RequestBuilder) -> Option<serde_json::Value> {
    let response = builder.send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json().await.ok()
}

fn authorized(builder: reqwest::RequestBuilder, api_key: Option<&str>) -> reqwest::RequestBuilder {
    match api_key.filter(|key| !key.is_empty()) {
        Some(key) => builder.bearer_auth(key),
        None => builder,
    }
}

fn mentions_fill_in_middle(error: &AiError) -> bool {
    match error {
        AiError::Provider(text) | AiError::Malformed(text) => {
            let lower = text.to_ascii_lowercase();
            lower.contains("insert") || lower.contains("suffix") || lower.contains("infill")
        }
        _ => false,
    }
}

/// Find out whether the profile's local runner can fill in code, and how.
pub async fn probe_completion_backend(
    profile: &ProviderProfile,
    api_key: Option<&str>,
) -> Result<CompletionBackend, CompletionUnavailable> {
    if !profile.is_local() {
        return Err(CompletionUnavailable::NotLocal);
    }
    if profile.kind != ProviderKind::OpenAiCompatible {
        return Err(CompletionUnavailable::UnsupportedProvider);
    }
    let short = completion_profile(profile);
    let http =
        client(&short).map_err(|error| CompletionUnavailable::Unreachable(error.to_string()))?;
    let root = origin(profile);
    // Ollama answers /api/version and reports fill-in-the-middle as "insert".
    if get_json(http.get(join_url(&root, "api/version")))
        .await
        .is_some()
    {
        let shown = authorized(
            http.post(join_url(&root, "api/show"))
                .json(&serde_json::json!({ "model": profile.model })),
            api_key,
        )
        .send()
        .await
        .map_err(|error| CompletionUnavailable::Unreachable(error.to_string()))?;
        if shown.status().as_u16() == 404 {
            return Err(CompletionUnavailable::ModelMissing);
        }
        let value: serde_json::Value = shown.json().await.unwrap_or_default();
        let insert = value
            .get("capabilities")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("insert")));
        return if insert {
            Ok(CompletionBackend::Ollama)
        } else {
            Err(CompletionUnavailable::NoFillInMiddle)
        };
    }
    // llama.cpp serves /props and the native /infill endpoint.
    if get_json(http.get(join_url(&root, "props"))).await.is_some() {
        return Ok(CompletionBackend::LlamaCpp);
    }
    // Any other local OpenAI-compatible server: the model must at least exist.
    let models = get_json(authorized(
        http.get(join_url(&profile.base_url, "models")),
        api_key,
    ))
    .await
    .ok_or_else(|| {
        CompletionUnavailable::Unreachable(format!("{} did not answer", profile.base_url))
    })?;
    let listed = models
        .get("data")
        .and_then(serde_json::Value::as_array)
        .is_none_or(|items| {
            items.is_empty()
                || items.iter().any(|item| {
                    item.get("id").and_then(serde_json::Value::as_str)
                        == Some(profile.model.as_str())
                })
        });
    if listed {
        Ok(CompletionBackend::OpenAiCompatible)
    } else {
        Err(CompletionUnavailable::ModelMissing)
    }
}

/// Ask the local model to fill in code at the cursor.
pub async fn complete_code(
    profile: &ProviderProfile,
    api_key: Option<&str>,
    backend: CompletionBackend,
    context: &CompletionContext,
    cancel: Arc<AtomicBool>,
) -> Result<CodeCompletion, AiError> {
    profile.validate()?;
    if !profile.is_local() {
        return Err(AiError::InvalidProfile(
            "inline suggestions only use local model servers".to_owned(),
        ));
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    let context = trim_context(context);
    let short = completion_profile(profile);
    let root = origin(profile);
    let raw = match backend {
        CompletionBackend::Ollama => {
            let body = serde_json::json!({
                "model": profile.model,
                "prompt": context.prefix,
                "suffix": context.suffix,
                "stream": false,
                "keep_alive": "30m",
                "options": {
                    "num_predict": COMPLETION_MAX_TOKENS,
                    "temperature": 0,
                    "stop": ["\n\n"],
                    "num_ctx": 4096,
                },
            });
            let value = send_json(
                authorized(
                    client(&short)?
                        .post(join_url(&root, "api/generate"))
                        .json(&body),
                    api_key,
                ),
                &cancel,
            )
            .await?;
            value
                .get("response")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| AiError::Malformed("missing response".to_owned()))?
        }
        CompletionBackend::LlamaCpp => {
            let body = serde_json::json!({
                "input_prefix": context.prefix,
                "input_suffix": context.suffix,
                "prompt": "",
                "n_predict": COMPLETION_MAX_TOKENS,
                "temperature": 0,
                "stop": ["\n\n"],
                "stream": false,
                "cache_prompt": true,
            });
            let value = send_json(
                authorized(
                    client(&short)?.post(join_url(&root, "infill")).json(&body),
                    api_key,
                ),
                &cancel,
            )
            .await?;
            value
                .get("content")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| AiError::Malformed("missing content".to_owned()))?
        }
        CompletionBackend::OpenAiCompatible => {
            let body = serde_json::json!({
                "model": profile.model,
                "prompt": context.prefix,
                "suffix": context.suffix,
                "max_tokens": COMPLETION_MAX_TOKENS,
                "temperature": 0,
                "stop": ["\n\n"],
                "stream": false,
            });
            let value = send_json(
                authorized(
                    client(&short)?
                        .post(join_url(&profile.base_url, "completions"))
                        .json(&body),
                    api_key,
                ),
                &cancel,
            )
            .await
            .map_err(|error| {
                if mentions_fill_in_middle(&error) {
                    AiError::Provider(format!(
                        "the model {} cannot fill in code ({error})",
                        profile.model
                    ))
                } else {
                    error
                }
            })?;
            value
                .get("choices")
                .and_then(serde_json::Value::as_array)
                .and_then(|choices| choices.first())
                .and_then(|choice| choice.get("text"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| AiError::Malformed("missing completion text".to_owned()))?
        }
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    Ok(CodeCompletion {
        text: clean_completion(&raw, &context),
        model: profile.model.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    type Route = (&'static str, u16, String);

    struct Server {
        base_url: String,
        bodies: Arc<tokio::sync::Mutex<Vec<(String, String)>>>,
        task: tokio::task::JoinHandle<()>,
    }

    /// Serve canned JSON per request path; `delay_ms` holds every response.
    async fn serve(routes: Vec<Route>, delay_ms: u64) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let bodies = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let captured = Arc::clone(&bodies);
        let routes: HashMap<String, (u16, String)> = routes
            .into_iter()
            .map(|(path, status, body)| (path.to_owned(), (status, body)))
            .collect();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let routes = routes.clone();
                let captured = Arc::clone(&captured);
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
                    let path = headers
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_owned();
                    captured.lock().await.push((
                        path.clone(),
                        String::from_utf8_lossy(&buffer[header_end..]).to_string(),
                    ));
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    let (status, body) = routes
                        .get(&path)
                        .cloned()
                        .unwrap_or((404, "{\"error\":\"not found\"}".to_owned()));
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Server {
            base_url: format!("http://{address}/v1"),
            bodies,
            task,
        }
    }

    fn profile(base_url: String) -> ProviderProfile {
        ProviderProfile {
            id: "local".to_owned(),
            name: "Local".to_owned(),
            kind: ProviderKind::OpenAiCompatible,
            base_url,
            model: "qwen2.5-coder:1.5b".to_owned(),
            timeout_ms: 60_000,
            context_tokens: 32_000,
        }
    }

    fn context() -> CompletionContext {
        CompletionContext {
            prefix: "fn total(items: &[Item]) -> u32 {\n    ".to_owned(),
            suffix: "\n}\n".to_owned(),
            language: Some("rust".to_owned()),
        }
    }

    #[test]
    fn cleaning_stops_at_repeated_suffix_markers_and_size_limits() {
        let ctx = context();
        assert_eq!(
            clean_completion("items.iter().map(|i| i.n).sum()\n}\n", &ctx),
            "items.iter().map(|i| i.n).sum()"
        );
        assert_eq!(clean_completion("   \n", &ctx), "");
        assert_eq!(clean_completion("}\n", &ctx), "");
        assert_eq!(
            clean_completion("todo!() <|fim_middle|> junk", &ctx),
            "todo!()"
        );
        let long = (0..20).map(|i| format!("line{i}\n")).collect::<String>();
        assert_eq!(
            clean_completion(&long, &ctx).lines().count(),
            COMPLETION_MAX_LINES
        );
    }

    #[test]
    fn context_is_trimmed_on_char_boundaries() {
        let ctx = CompletionContext {
            prefix: "å".repeat(COMPLETION_PREFIX_CHARS + 10),
            suffix: "ö".repeat(COMPLETION_SUFFIX_CHARS + 10),
            language: None,
        };
        let trimmed = trim_context(&ctx);
        assert_eq!(trimmed.prefix.chars().count(), COMPLETION_PREFIX_CHARS);
        assert_eq!(trimmed.suffix.chars().count(), COMPLETION_SUFFIX_CHARS);
    }

    #[tokio::test]
    async fn ollama_uses_native_fill_in_middle_and_short_options() {
        let server = serve(
            vec![
                ("/api/version", 200, "{\"version\":\"0.40.0\"}".to_owned()),
                (
                    "/api/show",
                    200,
                    "{\"capabilities\":[\"completion\",\"insert\"]}".to_owned(),
                ),
                (
                    "/api/generate",
                    200,
                    "{\"response\":\"items.len() as u32\",\"done\":true}".to_owned(),
                ),
            ],
            0,
        )
        .await;
        let profile = profile(server.base_url.clone());
        let backend = probe_completion_backend(&profile, None).await.unwrap();
        assert_eq!(backend, CompletionBackend::Ollama);
        let answer = complete_code(
            &profile,
            None,
            backend,
            &context(),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "items.len() as u32");
        let bodies = server.bodies.lock().await;
        let generate = bodies
            .iter()
            .find(|(path, _)| path == "/api/generate")
            .unwrap();
        assert!(generate.1.contains("\"suffix\":\"\\n}\\n\""));
        assert!(generate.1.contains("\"num_predict\":64"));
        assert!(generate.1.contains("\"stream\":false"));
        server.task.abort();
    }

    #[tokio::test]
    async fn ollama_models_without_insert_are_reported_as_unsuitable() {
        let server = serve(
            vec![
                ("/api/version", 200, "{\"version\":\"0.40.0\"}".to_owned()),
                (
                    "/api/show",
                    200,
                    "{\"capabilities\":[\"completion\",\"tools\"]}".to_owned(),
                ),
            ],
            0,
        )
        .await;
        let profile = profile(server.base_url.clone());
        assert_eq!(
            probe_completion_backend(&profile, None).await.unwrap_err(),
            CompletionUnavailable::NoFillInMiddle
        );
        server.task.abort();

        let missing = serve(
            vec![
                ("/api/version", 200, "{\"version\":\"0.40.0\"}".to_owned()),
                (
                    "/api/show",
                    404,
                    "{\"error\":\"model not found\"}".to_owned(),
                ),
            ],
            0,
        )
        .await;
        let profile = super::tests::profile(missing.base_url.clone());
        assert_eq!(
            probe_completion_backend(&profile, None).await.unwrap_err(),
            CompletionUnavailable::ModelMissing
        );
        missing.task.abort();
    }

    #[tokio::test]
    async fn llama_cpp_uses_the_infill_endpoint() {
        let server = serve(
            vec![
                (
                    "/props",
                    200,
                    "{\"model_path\":\"/models/coder.gguf\"}".to_owned(),
                ),
                (
                    "/infill",
                    200,
                    "{\"content\":\"items.len() as u32\",\"stop\":true}".to_owned(),
                ),
            ],
            0,
        )
        .await;
        let profile = profile(server.base_url.clone());
        let backend = probe_completion_backend(&profile, None).await.unwrap();
        assert_eq!(backend, CompletionBackend::LlamaCpp);
        let answer = complete_code(
            &profile,
            None,
            backend,
            &context(),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "items.len() as u32");
        let bodies = server.bodies.lock().await;
        let infill = bodies.iter().find(|(path, _)| path == "/infill").unwrap();
        assert!(infill.1.contains("\"input_prefix\""));
        assert!(infill.1.contains("\"input_suffix\""));
        server.task.abort();
    }

    #[tokio::test]
    async fn other_local_servers_use_openai_completions_with_suffix() {
        let server = serve(
            vec![
                (
                    "/v1/models",
                    200,
                    "{\"data\":[{\"id\":\"qwen2.5-coder:1.5b\"}]}".to_owned(),
                ),
                (
                    "/v1/completions",
                    200,
                    "{\"choices\":[{\"text\":\"items.len() as u32\"}]}".to_owned(),
                ),
            ],
            0,
        )
        .await;
        let profile = profile(server.base_url.clone());
        let backend = probe_completion_backend(&profile, None).await.unwrap();
        assert_eq!(backend, CompletionBackend::OpenAiCompatible);
        let answer = complete_code(
            &profile,
            Some("local-key"),
            backend,
            &context(),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "items.len() as u32");
        server.task.abort();

        let refusing = serve(
            vec![(
                "/v1/completions",
                400,
                "{\"error\":\"model does not support insert\"}".to_owned(),
            )],
            0,
        )
        .await;
        let profile = super::tests::profile(refusing.base_url.clone());
        let error = complete_code(
            &profile,
            None,
            CompletionBackend::OpenAiCompatible,
            &context(),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("cannot fill in code"), "{error}");
        refusing.task.abort();
    }

    #[tokio::test]
    async fn remote_providers_are_refused_before_any_request() {
        let mut remote = profile("https://api.example.com/v1".to_owned());
        assert_eq!(
            probe_completion_backend(&remote, Some("key"))
                .await
                .unwrap_err(),
            CompletionUnavailable::NotLocal
        );
        let error = complete_code(
            &remote,
            Some("key"),
            CompletionBackend::OpenAiCompatible,
            &context(),
            Arc::new(AtomicBool::new(false)),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, AiError::InvalidProfile(_)));
        remote.kind = ProviderKind::Anthropic;
        remote.base_url = "http://127.0.0.1:9/v1".to_owned();
        assert_eq!(
            probe_completion_backend(&remote, None).await.unwrap_err(),
            CompletionUnavailable::UnsupportedProvider
        );
        let unreachable = profile("http://127.0.0.1:9/v1".to_owned());
        assert!(matches!(
            probe_completion_backend(&unreachable, None)
                .await
                .unwrap_err(),
            CompletionUnavailable::Unreachable(_)
        ));
    }

    #[tokio::test]
    async fn a_cancelled_request_returns_quickly_while_the_model_is_still_working() {
        let server = serve(
            vec![(
                "/api/generate",
                200,
                "{\"response\":\"late\",\"done\":true}".to_owned(),
            )],
            3_000,
        )
        .await;
        let profile = profile(server.base_url.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            flag.store(true, Ordering::SeqCst);
        });
        let started = std::time::Instant::now();
        let error = complete_code(
            &profile,
            None,
            CompletionBackend::Ollama,
            &context(),
            cancel,
        )
        .await
        .unwrap_err();
        assert_eq!(error, AiError::Cancelled);
        assert!(started.elapsed() < Duration::from_secs(2));
        server.task.abort();
    }
}
