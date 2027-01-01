//! Provider-neutral AI chat client. It never reads repository state and never
//! makes a request unless a caller asks for one.

use futures_util::StreamExt;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use thiserror::Error;

mod usage;
pub use usage::TokenUsage;
use usage::UsageTracker;
pub mod completion;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    OpenAiCompatible,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderProfile {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    pub base_url: String,
    pub model: String,
    pub timeout_ms: u64,
    #[serde(default = "default_context_tokens")]
    pub context_tokens: u32,
}

fn default_context_tokens() -> u32 {
    32_000
}

impl ProviderProfile {
    pub fn is_local(&self) -> bool {
        is_loopback_url(&self.base_url)
    }

    pub fn validate(&self) -> Result<(), AiError> {
        if self.id.trim().is_empty() || self.name.trim().is_empty() {
            return Err(AiError::InvalidProfile(
                "provider id and name are required".to_owned(),
            ));
        }
        if self.model.trim().is_empty() {
            return Err(AiError::InvalidProfile("a model is required".to_owned()));
        }
        let url = url::Url::parse(&self.base_url)
            .map_err(|error| AiError::InvalidProfile(format!("invalid base URL: {error}")))?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
            return Err(AiError::InvalidProfile(
                "base URL must be http(s) with a host".to_owned(),
            ));
        }
        if self.timeout_ms == 0 || self.timeout_ms > 600_000 {
            return Err(AiError::InvalidProfile(
                "timeout must be between 1 and 600000 ms".to_owned(),
            ));
        }
        if !(512..=2_000_000).contains(&self.context_tokens) {
            return Err(AiError::InvalidProfile(
                "context tokens must be between 512 and 2000000".to_owned(),
            ));
        }
        Ok(())
    }
}

pub fn is_loopback_url(raw: &str) -> bool {
    let Ok(url) = url::Url::parse(raw) else {
        return false;
    };
    url.host_str()
        .map(|host| host.trim_start_matches('[').trim_end_matches(']'))
        .is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            host == "localhost"
                || host
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|address| address.is_loopback())
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatRequest {
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    /// PNG/JPEG/WebP data URLs attached to the last user message.
    #[serde(default)]
    pub images: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAnswer {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AiError {
    #[error("no AI provider is configured")]
    NotConfigured,
    #[error("invalid provider profile: {0}")]
    InvalidProfile(String),
    #[error("the provider endpoint is unreachable: {0}")]
    Unreachable(String),
    #[error("TLS verification failed: {0}")]
    Tls(String),
    #[error("authentication failed (check the API key)")]
    Auth,
    #[error("rate limit or quota exceeded")]
    RateLimit,
    #[error("the context is too long for this model")]
    ContextTooLong,
    #[error("the model is unknown or unavailable")]
    UnknownModel,
    #[error("the provider returned a malformed or empty response: {0}")]
    Malformed(String),
    #[error("the AI request was cancelled")]
    Cancelled,
    #[error("the AI request timed out")]
    Timeout,
    #[error("the local model runner is not reachable: {0}")]
    LocalRunner(String),
    #[error("provider error: {0}")]
    Provider(String),
    #[error("remote AI use requires explicit consent")]
    ConsentRequired,
    #[error("no API key is configured for this provider")]
    NoKey,
}

impl AiError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::InvalidProfile(_) => "invalid_profile",
            Self::Unreachable(_) => "unreachable",
            Self::Tls(_) => "tls",
            Self::Auth => "auth",
            Self::RateLimit => "rate_limit",
            Self::ContextTooLong => "context_too_long",
            Self::UnknownModel => "unknown_model",
            Self::Malformed(_) => "malformed",
            Self::Cancelled => "cancelled",
            Self::Timeout => "timeout",
            Self::LocalRunner(_) => "local_runner",
            Self::Provider(_) => "provider",
            Self::ConsentRequired => "consent_required",
            Self::NoKey => "no_key",
        }
    }
}

pub(crate) fn client(profile: &ProviderProfile) -> Result<reqwest::Client, AiError> {
    reqwest::Client::builder()
        .timeout(Duration::from_millis(profile.timeout_ms))
        .build()
        .map_err(|error| AiError::Provider(error.to_string()))
}

fn key_error(status: reqwest::StatusCode) -> Option<AiError> {
    match status.as_u16() {
        401 | 403 => Some(AiError::Auth),
        429 => Some(AiError::RateLimit),
        _ => None,
    }
}

fn redact_error_text(text: &str) -> String {
    static PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        vec![
            Regex::new(
                r#"(?i)((?:api[_-]?key|access[_-]?token|token|secret|password|authorization|cookie|set-cookie|key)\s*["']?\s*[:=]\s*["']?)([^\s&"',;]+)"#,
            )
            .expect("valid credential-key regex"),
            Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]+")
                .expect("valid bearer regex"),
            Regex::new(r"\bsk-[A-Za-z0-9_-]{8,}\b").expect("valid cloud-key regex"),
        ]
    });
    let mut result = text.to_owned();
    for pattern in PATTERNS.iter() {
        result = pattern
            .replace_all(&result, |captures: &regex::Captures| {
                if captures.len() >= 2 && !captures[1].is_empty() {
                    format!("{}<redacted>", &captures[1])
                } else {
                    "<redacted>".to_owned()
                }
            })
            .into_owned();
    }
    result
}

pub(crate) fn classify_status(status: reqwest::StatusCode, body: &str) -> AiError {
    if let Some(error) = key_error(status) {
        return error;
    }
    let body = redact_error_text(body);
    let lower = body.to_ascii_lowercase();
    match status.as_u16() {
        404 => AiError::UnknownModel,
        400 | 413 | 422 if lower.contains("context") || lower.contains("too long") => {
            AiError::ContextTooLong
        }
        400 if lower.contains("model") => AiError::UnknownModel,
        _ => AiError::Provider(format!(
            "HTTP {}: {}",
            status.as_u16(),
            body.chars().take(400).collect::<String>()
        )),
    }
}

pub(crate) fn transport_error(error: reqwest::Error) -> AiError {
    let text = redact_error_text(&error.to_string());
    let lower = text.to_ascii_lowercase();
    if error.is_timeout() {
        AiError::Timeout
    } else if lower.contains("certificate") || lower.contains("tls") {
        AiError::Tls(text)
    } else if error.is_connect() {
        AiError::Unreachable(text)
    } else {
        AiError::Provider(text)
    }
}

fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub(crate) fn join_url(base: &str, suffix: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        suffix.trim_start_matches('/')
    )
}

fn openai_request(
    profile: &ProviderProfile,
    request: &ChatRequest,
    api_key: Option<&str>,
    stream: bool,
    include_usage: bool,
) -> Result<reqwest::RequestBuilder, AiError> {
    let last_user_index = request
        .messages
        .iter()
        .rposition(|message| message.role == ChatRole::User);
    let messages = request
        .messages
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let role = match message.role {
                ChatRole::System => "system",
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            };
            if Some(index) == last_user_index && !request.images.is_empty() {
                let mut content = vec![serde_json::json!({
                    "type": "text",
                    "text": message.content,
                })];
                for image in &request.images {
                    content.push(serde_json::json!({
                        "type": "image_url",
                        "image_url": { "url": image },
                    }));
                }
                serde_json::json!({ "role": role, "content": content })
            } else {
                serde_json::json!({ "role": role, "content": message.content })
            }
        })
        .collect::<Vec<_>>();
    let mut body = serde_json::json!({
        "model": profile.model,
        "messages": messages,
        "max_tokens": request.max_tokens,
        "stream": stream,
    });
    if include_usage {
        body["stream_options"] = serde_json::json!({ "include_usage": true });
    }
    let mut builder = client(profile)?
        .post(join_url(&profile.base_url, "chat/completions"))
        .json(&body);
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        builder = builder.bearer_auth(key);
    }
    Ok(builder)
}

fn anthropic_request(
    profile: &ProviderProfile,
    request: &ChatRequest,
    api_key: Option<&str>,
    stream: bool,
) -> Result<reqwest::RequestBuilder, AiError> {
    let key = api_key
        .filter(|key| !key.is_empty())
        .ok_or(AiError::NoKey)?;
    let system = request
        .messages
        .iter()
        .filter(|message| message.role == ChatRole::System)
        .map(|message| message.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let messages = request
        .messages
        .iter()
        .filter(|message| message.role != ChatRole::System)
        .map(|message| {
            serde_json::json!({
                "role": match message.role {
                    ChatRole::Assistant => "assistant",
                    _ => "user",
                },
                "content": message.content,
            })
        })
        .collect::<Vec<_>>();
    let mut body = serde_json::json!({
        "model": profile.model,
        "max_tokens": request.max_tokens,
        "messages": messages,
        "stream": stream,
    });
    if !system.is_empty() {
        body["system"] = serde_json::Value::String(system);
    }
    Ok(client(profile)?
        .post(join_url(&profile.base_url, "v1/messages"))
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body))
}

fn gemini_request(
    profile: &ProviderProfile,
    request: &ChatRequest,
    api_key: Option<&str>,
    stream: bool,
) -> Result<reqwest::RequestBuilder, AiError> {
    let key = api_key
        .filter(|key| !key.is_empty())
        .ok_or(AiError::NoKey)?;
    let system = request
        .messages
        .iter()
        .filter(|message| message.role == ChatRole::System)
        .map(|message| message.content.as_str())
        .collect::<Vec<_>>()
        .join("\n\n");
    let contents = request
        .messages
        .iter()
        .filter(|message| message.role != ChatRole::System)
        .map(|message| {
            serde_json::json!({
                "role": if message.role == ChatRole::Assistant { "model" } else { "user" },
                "parts": [{"text": message.content}],
            })
        })
        .collect::<Vec<_>>();
    let mut body = serde_json::json!({
        "contents": contents,
        "generationConfig": {"maxOutputTokens": request.max_tokens},
    });
    if !system.is_empty() {
        body["systemInstruction"] = serde_json::json!({"parts": [{"text": system}]});
    }
    let action = if stream {
        "streamGenerateContent"
    } else {
        "generateContent"
    };
    let suffix = format!(
        "v1beta/models/{}:{action}",
        encode_path_segment(&profile.model)
    );
    let url = if stream {
        format!("{}?alt=sse", join_url(&profile.base_url, &suffix))
    } else {
        join_url(&profile.base_url, &suffix)
    };
    Ok(client(profile)?
        .post(url)
        .header("x-goog-api-key", key)
        .json(&body))
}

fn parse_openai(value: &serde_json::Value) -> Option<String> {
    value
        .get("choices")?
        .as_array()?
        .iter()
        .filter_map(|choice| {
            choice
                .get("message")
                .and_then(|message| message.get("content"))
                .or_else(|| choice.get("delta").and_then(|delta| delta.get("content")))
                .or_else(|| choice.get("text"))
        })
        .filter_map(serde_json::Value::as_str)
        .collect::<String>()
        .into()
}

fn parse_anthropic(value: &serde_json::Value) -> Option<String> {
    if let Some(text) = value
        .get("delta")
        .and_then(|delta| delta.get("text"))
        .and_then(serde_json::Value::as_str)
    {
        return Some(text.to_owned());
    }
    value
        .get("content")
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("text").and_then(serde_json::Value::as_str))
                .collect::<String>()
        })
        .filter(|text| !text.is_empty())
}

fn parse_gemini(value: &serde_json::Value) -> Option<String> {
    let text = value
        .get("candidates")?
        .as_array()?
        .iter()
        .filter_map(|candidate| {
            candidate
                .get("content")
                .and_then(|content| content.get("parts"))
                .and_then(serde_json::Value::as_array)
        })
        .flatten()
        .filter_map(|part| part.get("text").and_then(serde_json::Value::as_str))
        .collect::<String>();
    (!text.is_empty()).then_some(text)
}

fn parse_full(kind: ProviderKind, value: &serde_json::Value) -> Option<String> {
    match kind {
        ProviderKind::OpenAiCompatible => parse_openai(value),
        ProviderKind::Anthropic => parse_anthropic(value),
        ProviderKind::Gemini => parse_gemini(value),
    }
}

fn parse_sse_chunk(kind: ProviderKind, data: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(data).ok()?;
    match kind {
        ProviderKind::OpenAiCompatible => parse_openai(&value),
        ProviderKind::Anthropic => parse_anthropic(&value),
        ProviderKind::Gemini => parse_gemini(&value),
    }
}

/// Send a chat request. Streaming is attempted first; a normal JSON completion
/// is accepted as a fallback, and the text is delivered through `on_delta`.
pub async fn stream_chat<F>(
    profile: &ProviderProfile,
    api_key: Option<&str>,
    request: &ChatRequest,
    cancel: Arc<AtomicBool>,
    on_delta: F,
) -> Result<ChatAnswer, AiError>
where
    F: FnMut(&str) -> bool + Send,
{
    stream_chat_inner(profile, api_key, request, cancel, None, on_delta).await
}

/// Like [`stream_chat`], but also asks for token counts. `usage` receives what
/// the provider reported, also when the request fails or is cancelled.
pub async fn stream_chat_metered<F>(
    profile: &ProviderProfile,
    api_key: Option<&str>,
    request: &ChatRequest,
    cancel: Arc<AtomicBool>,
    usage: &mut TokenUsage,
    on_delta: F,
) -> Result<ChatAnswer, AiError>
where
    F: FnMut(&str) -> bool + Send,
{
    stream_chat_inner(profile, api_key, request, cancel, Some(usage), on_delta).await
}

async fn send_openai(
    profile: &ProviderProfile,
    request: &ChatRequest,
    api_key: Option<&str>,
    metered: bool,
) -> Result<reqwest::Response, AiError> {
    let include_usage = metered && usage::accepts_stream_usage(&profile.base_url);
    let response = openai_request(profile, request, api_key, true, include_usage)?
        .send()
        .await
        .map_err(transport_error)?;
    if !include_usage || !matches!(response.status().as_u16(), 400 | 422) {
        return Ok(response);
    }
    let status = response.status();
    let error = classify_status(status, &response.text().await.unwrap_or_default());
    if error == AiError::ContextTooLong {
        return Err(error);
    }
    // Strict servers do not always name the field they reject, so retry without
    // it once. A request that is wrong for another reason fails the same way.
    let retry = openai_request(profile, request, api_key, true, false)?
        .send()
        .await
        .map_err(transport_error)?;
    if retry.status().is_success() {
        usage::remember_stream_usage_rejected(&profile.base_url);
    }
    Ok(retry)
}

async fn stream_chat_inner<F>(
    profile: &ProviderProfile,
    api_key: Option<&str>,
    request: &ChatRequest,
    cancel: Arc<AtomicBool>,
    usage: Option<&mut TokenUsage>,
    mut on_delta: F,
) -> Result<ChatAnswer, AiError>
where
    F: FnMut(&str) -> bool + Send,
{
    let metered = usage.is_some();
    let mut ignored = TokenUsage::default();
    let usage = usage.unwrap_or(&mut ignored);
    let mut tracker = UsageTracker::new(profile.kind);
    profile.validate()?;
    if request.messages.is_empty() {
        return Err(AiError::Malformed("no messages".to_owned()));
    }
    let response = match profile.kind {
        ProviderKind::OpenAiCompatible => send_openai(profile, request, api_key, metered).await?,
        ProviderKind::Anthropic => anthropic_request(profile, request, api_key, true)?
            .send()
            .await
            .map_err(transport_error)?,
        ProviderKind::Gemini => gemini_request(profile, request, api_key, true)?
            .send()
            .await
            .map_err(transport_error)?,
    };
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(classify_status(status, &body));
    }
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !content_type.contains("text/event-stream") {
        let body = response.text().await.map_err(transport_error)?;
        let value: serde_json::Value =
            serde_json::from_str(&body).map_err(|error| AiError::Malformed(error.to_string()))?;
        tracker.observe(&value);
        *usage = tracker.finish();
        let text = parse_full(profile.kind, &value)
            .ok_or_else(|| AiError::Malformed(body.chars().take(200).collect()))?;
        if cancel.load(Ordering::Relaxed) || !on_delta(&text) {
            return Err(AiError::Cancelled);
        }
        return Ok(ChatAnswer { text });
    }
    let mut stream = response.bytes_stream();
    let mut raw: Vec<u8> = Vec::new();
    let mut answer = String::new();
    let mut finished = false;
    loop {
        let next = tokio::select! {
            next = stream.next() => next,
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if cancel.load(Ordering::Relaxed) {
                    return Err(AiError::Cancelled);
                }
                continue;
            }
        };
        let Some(chunk) = next else {
            break;
        };
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let bytes = chunk.map_err(transport_error)?;
        raw.extend_from_slice(&bytes);
        while let Some(index) = raw.iter().position(|byte| *byte == b'\n') {
            let line_bytes: Vec<u8> = raw.drain(..=index).collect();
            let line = String::from_utf8_lossy(&line_bytes)
                .trim_end_matches(['\r', '\n'])
                .to_owned();
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() {
                continue;
            }
            if data == "[DONE]" {
                finished = true;
                break;
            }
            tracker.observe_data(data);
            usage.input_tokens = tracker.input_tokens();
            // Anthropic can emit content_block_stop without text; ignore it.
            if let Some(delta) = parse_sse_chunk(profile.kind, data) {
                if delta.is_empty() {
                    continue;
                }
                answer.push_str(&delta);
                if !on_delta(&delta) {
                    return Err(AiError::Cancelled);
                }
            }
        }
        if finished {
            break;
        }
    }
    if let Some(data) = String::from_utf8_lossy(&raw).strip_prefix("data:") {
        tracker.observe_data(data.trim());
    }
    *usage = tracker.finish();
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    if answer.is_empty() {
        // Some compatible servers close without [DONE]; try any buffered JSON.
        let remainder = String::from_utf8_lossy(&raw);
        if let Some(data) = remainder.strip_prefix("data:")
            && let Some(delta) = parse_sse_chunk(profile.kind, data.trim())
        {
            answer.push_str(&delta);
            if !on_delta(&delta) {
                return Err(AiError::Cancelled);
            }
        }
    }
    if answer.is_empty() {
        return Err(AiError::Malformed("empty streamed response".to_owned()));
    }
    Ok(ChatAnswer { text: answer })
}

pub async fn list_models(
    profile: &ProviderProfile,
    api_key: Option<&str>,
) -> Result<Vec<String>, AiError> {
    profile.validate()?;
    let builder = match profile.kind {
        ProviderKind::OpenAiCompatible => {
            let mut builder = client(profile)?.get(join_url(&profile.base_url, "models"));
            if let Some(key) = api_key.filter(|key| !key.is_empty()) {
                builder = builder.bearer_auth(key);
            }
            builder
        }
        ProviderKind::Anthropic => {
            let key = api_key
                .filter(|key| !key.is_empty())
                .ok_or(AiError::NoKey)?;
            client(profile)?
                .get(join_url(&profile.base_url, "v1/models"))
                .header("x-api-key", key)
                .header("anthropic-version", "2023-06-01")
        }
        ProviderKind::Gemini => {
            let key = api_key
                .filter(|key| !key.is_empty())
                .ok_or(AiError::NoKey)?;
            client(profile)?
                .get(join_url(&profile.base_url, "v1beta/models"))
                .header("x-goog-api-key", key)
        }
    };
    let response = builder.send().await.map_err(transport_error)?;
    if !response.status().is_success() {
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        return Err(classify_status(status, &body));
    }
    let value: serde_json::Value = response.json().await.map_err(transport_error)?;
    let mut models = Vec::new();
    if let Some(items) = value.get("data").and_then(serde_json::Value::as_array) {
        for item in items {
            if let Some(id) = item.get("id").and_then(serde_json::Value::as_str) {
                models.push(id.to_owned());
            }
        }
    }
    if let Some(items) = value.get("models").and_then(serde_json::Value::as_array) {
        for item in items {
            if let Some(name) = item.get("name").and_then(serde_json::Value::as_str) {
                models.push(name.strip_prefix("models/").unwrap_or(name).to_owned());
            }
        }
    }
    Ok(models)
}

pub async fn test_connection(
    profile: &ProviderProfile,
    api_key: Option<&str>,
) -> Result<String, AiError> {
    let request = ChatRequest {
        messages: vec![ChatMessage {
            role: ChatRole::User,
            content: "Reply with the single word OK.".to_owned(),
        }],
        max_tokens: 16,
        images: Vec::new(),
    };
    let mut text = String::new();
    let cancel = Arc::new(AtomicBool::new(false));
    let answer = stream_chat(profile, api_key, &request, cancel, |delta| {
        text.push_str(delta);
        true
    })
    .await?;
    if answer.text.trim().is_empty() {
        return Err(AiError::Malformed(
            "empty connection test response".to_owned(),
        ));
    }
    Ok(answer.text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    type Received = Vec<(String, HashMap<String, String>, String)>;

    struct Stub {
        base_url: String,
        received: Arc<tokio::sync::Mutex<Received>>,
        task: tokio::task::JoinHandle<()>,
    }

    async fn stub(status: u16, content_type: &'static str, body: &'static str) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let received = Arc::new(tokio::sync::Mutex::new(Vec::new()));
        let captured = Arc::clone(&received);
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
                    if let Some(position) =
                        buffer.windows(4).position(|window| window == b"\r\n\r\n")
                    {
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
                let body_text = String::from_utf8_lossy(
                    &buffer[header_end..buffer.len().min(header_end + length)],
                )
                .to_string();
                let first_line = headers.lines().next().unwrap_or_default().to_owned();
                let mut parsed = HashMap::new();
                for line in headers.lines().skip(1) {
                    if let Some((key, value)) = line.split_once(':') {
                        parsed.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
                    }
                }
                captured.lock().await.push((first_line, parsed, body_text));
                let response = format!(
                    "HTTP/1.1 {status} OK\r\ncontent-type: {content_type}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Stub {
            base_url: format!("http://{address}"),
            received,
            task,
        }
    }

    fn make_profile(kind: ProviderKind, base_url: String) -> ProviderProfile {
        ProviderProfile {
            id: "test".to_owned(),
            name: "Test".to_owned(),
            kind,
            base_url,
            model: "model".to_owned(),
            timeout_ms: 5000,
            context_tokens: 32_000,
        }
    }

    fn request() -> ChatRequest {
        ChatRequest {
            messages: vec![ChatMessage {
                role: ChatRole::User,
                content: "Hello".to_owned(),
            }],
            max_tokens: 32,
            images: Vec::new(),
        }
    }

    #[tokio::test]
    async fn openai_streams_text_and_sends_bearer_auth() {
        let server = stub(
            200,
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\ndata: [DONE]\n\n",
        ).await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, server.base_url.clone());
        let mut text = String::new();
        let answer = stream_chat(
            &profile,
            Some("secret"),
            &request(),
            Arc::new(AtomicBool::new(false)),
            |delta| {
                text.push_str(delta);
                true
            },
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "Hello");
        assert_eq!(text, "Hello");
        let received = server.received.lock().await;
        assert!(
            received[0].0.contains("/chat/completions"),
            "{}",
            received[0].0
        );
        assert_eq!(received[0].1["authorization"], "Bearer secret");
        assert!(received[0].2.contains("\"stream\":true"));
        assert!(!received[0].2.contains("repository"));
        server.task.abort();
    }

    #[tokio::test]
    async fn openai_non_streaming_json_is_accepted_as_fallback() {
        let server = stub(
            200,
            "application/json",
            "{\"choices\":[{\"message\":{\"content\":\"fallback answer\"}}]}",
        )
        .await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, server.base_url.clone());
        let answer = stream_chat(
            &profile,
            None,
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| true,
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "fallback answer");
        server.task.abort();
    }

    #[tokio::test]
    async fn anthropic_and_gemini_streaming_shapes_work() {
        let anthropic = stub(
            200,
            "text/event-stream",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"An\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"th\"}}\n\n",
        ).await;
        let profile = make_profile(ProviderKind::Anthropic, anthropic.base_url.clone());
        let answer = stream_chat(
            &profile,
            Some("key"),
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| true,
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "Anth");
        assert_eq!(anthropic.received.lock().await[0].1["x-api-key"], "key");
        assert!(
            anthropic.received.lock().await[0]
                .0
                .contains("/v1/messages")
        );
        anthropic.task.abort();

        let gemini = stub(
            200,
            "text/event-stream",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Ge\"}]}}]}\n\ndata: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"mini\"}]}}]}\n\n",
        ).await;
        let profile = make_profile(ProviderKind::Gemini, gemini.base_url.clone());
        let answer = stream_chat(
            &profile,
            Some("gkey"),
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| true,
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "Gemini");
        let received = gemini.received.lock().await;
        assert!(
            received[0]
                .0
                .contains("/v1beta/models/model:streamGenerateContent"),
            "{}",
            received[0].0
        );
        assert_eq!(received[0].1["x-goog-api-key"], "gkey");
        assert!(received[0].0.contains("alt=sse"));
        gemini.task.abort();
    }

    #[tokio::test]
    async fn auth_rate_limit_and_cancel_are_actionable() {
        let auth = stub(401, "application/json", "{\"error\":\"bad key\"}").await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, auth.base_url.clone());
        let error = stream_chat(
            &profile,
            Some("bad"),
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| true,
        )
        .await
        .unwrap_err();
        assert_eq!(error, AiError::Auth);
        auth.task.abort();

        let rate = stub(429, "application/json", "{\"error\":\"slow down\"}").await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, rate.base_url.clone());
        let error = stream_chat(
            &profile,
            None,
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| true,
        )
        .await
        .unwrap_err();
        assert_eq!(error, AiError::RateLimit);
        rate.task.abort();

        let server = stub(
            200,
            "text/event-stream",
            "data: {\"choices\":[{\"delta\":{\"content\":\"one\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"two\"}}]}\n\n",
        ).await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, server.base_url.clone());
        let cancelled = stream_chat(
            &profile,
            None,
            &request(),
            Arc::new(AtomicBool::new(false)),
            |_| false,
        )
        .await
        .unwrap_err();
        assert_eq!(cancelled, AiError::Cancelled);
        server.task.abort();
    }

    #[tokio::test]
    async fn connection_test_is_minimal_and_local_detection_is_honest() {
        let server = stub(
            200,
            "application/json",
            "{\"choices\":[{\"message\":{\"content\":\"OK\"}}]}",
        )
        .await;
        let profile = make_profile(ProviderKind::OpenAiCompatible, server.base_url.clone());
        assert!(profile.is_local());
        assert_eq!(test_connection(&profile, None).await.unwrap(), "OK");
        let received = server.received.lock().await;
        assert!(received[0].2.contains("Reply with the single word OK."));
        assert!(!received[0].2.contains("Action") && !received[0].2.contains("source"));
        server.task.abort();
        assert!(
            !make_profile(
                ProviderKind::OpenAiCompatible,
                "https://api.example.com/v1".to_owned()
            )
            .is_local()
        );
        assert!(AiError::NotConfigured.code() == "not_configured");
    }
    #[test]
    fn key_material_in_error_bodies_is_redacted() {
        let redacted =
            redact_error_text("request failed: https://host/v1?key=super-secret&alt=sse");
        assert!(!redacted.contains("super-secret"));
        assert!(redacted.contains("key=<redacted>"));
        let note = classify_status(
            reqwest::StatusCode::BAD_REQUEST,
            "bad request with api_key=leak-me and key=also-leak",
        );
        let text = note.to_string();
        assert!(!text.contains("leak-me"));
        assert!(!text.contains("also-leak"));
    }
}
