//! Token counts as reported by each provider format. Nothing here estimates:
//! a number the provider did not send stays `None`.

use crate::ProviderKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

/// Tokens one request used, according to the provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    /// Everything the model read, including cached input.
    pub input_tokens: Option<u64>,
    /// Everything the model wrote, including hidden reasoning. Only known once
    /// the response is complete.
    pub output_tokens: Option<u64>,
}

/// Collects usage across the chunks of one response. Providers repeat or split
/// the numbers over several chunks, so the latest value of each field wins.
#[derive(Debug)]
pub(crate) struct UsageTracker {
    kind: ProviderKind,
    input: Option<u64>,
    cached_input: u64,
    cache_writes: u64,
    output: Option<u64>,
    thoughts: u64,
    total: Option<u64>,
    gemini_finished: bool,
}

impl UsageTracker {
    pub(crate) fn new(kind: ProviderKind) -> Self {
        Self {
            kind,
            input: None,
            cached_input: 0,
            cache_writes: 0,
            output: None,
            thoughts: 0,
            total: None,
            gemini_finished: false,
        }
    }

    pub(crate) fn observe_data(&mut self, data: &str) {
        // Most chunks carry only text; skip the second JSON parse for those.
        if !data.contains("usage") && !data.contains("finishReason") {
            return;
        }
        if let Ok(value) = serde_json::from_str::<Value>(data) {
            self.observe(&value);
        }
    }

    pub(crate) fn observe(&mut self, value: &Value) {
        match self.kind {
            ProviderKind::OpenAiCompatible => {
                let usage = &value["usage"];
                if let Some(input) = count(usage, "prompt_tokens") {
                    self.input = Some(input);
                }
                if let Some(output) = count(usage, "completion_tokens") {
                    self.output = Some(output);
                }
            }
            ProviderKind::Anthropic => {
                // `message_start` nests usage under `message`. Its output count
                // is a placeholder; the real one arrives in `message_delta`.
                self.observe_anthropic_input(&value["message"]["usage"]);
                let usage = &value["usage"];
                self.observe_anthropic_input(usage);
                if let Some(output) = count(usage, "output_tokens") {
                    self.output = Some(output);
                }
            }
            ProviderKind::Gemini => {
                let usage = &value["usageMetadata"];
                if let Some(input) = count(usage, "promptTokenCount") {
                    self.input = Some(input);
                }
                if let Some(output) = count(usage, "candidatesTokenCount") {
                    self.output = Some(output);
                }
                if let Some(thoughts) = count(usage, "thoughtsTokenCount") {
                    self.thoughts = thoughts;
                }
                if let Some(total) = count(usage, "totalTokenCount") {
                    self.total = Some(total);
                }
                self.gemini_finished |= value["candidates"]
                    .as_array()
                    .is_some_and(|items| items.iter().any(|item| item["finishReason"].is_string()));
            }
        }
    }

    fn observe_anthropic_input(&mut self, usage: &Value) {
        if let Some(input) = count(usage, "input_tokens") {
            self.input = Some(input);
        }
        if let Some(cached) = count(usage, "cache_read_input_tokens") {
            self.cached_input = cached;
        }
        if let Some(written) = count(usage, "cache_creation_input_tokens") {
            self.cache_writes = written;
        }
    }

    /// Input is final as soon as it is reported, also when the stream is cut.
    pub(crate) fn input_tokens(&self) -> Option<u64> {
        // Anthropic's `input_tokens` leaves out cached input; the other formats
        // already include it in their total.
        let cached = self.cached_input.saturating_add(self.cache_writes);
        match self.input {
            Some(input) => Some(input.saturating_add(cached)),
            None => (cached > 0).then_some(cached),
        }
    }

    /// Usage after the response ended normally.
    pub(crate) fn finish(&self) -> TokenUsage {
        let output = match self.kind {
            // Gemini sends running counts, which are final only together with a
            // finish reason.
            ProviderKind::Gemini if !self.gemini_finished => None,
            ProviderKind::Gemini => match self.output {
                Some(output) => Some(output.saturating_add(self.thoughts)),
                None => self
                    .total
                    .zip(self.input)
                    .and_then(|(total, input)| total.checked_sub(input))
                    .filter(|output| *output > 0),
            },
            ProviderKind::OpenAiCompatible | ProviderKind::Anthropic => self.output,
        };
        TokenUsage {
            input_tokens: self.input_tokens(),
            output_tokens: output,
        }
    }
}

/// Zero means "not counted" for servers that fill in the field without knowing
/// it, because neither a request nor a reply is ever empty.
fn count(usage: &Value, field: &str) -> Option<u64> {
    usage.get(field)?.as_u64().filter(|value| *value > 0)
}

static WITHOUT_STREAM_USAGE: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

/// Whether to send `stream_options`. OpenAI only reports streamed usage when
/// asked, but some compatible servers reject the field.
pub(crate) fn accepts_stream_usage(base_url: &str) -> bool {
    !WITHOUT_STREAM_USAGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains(base_url)
}

pub(crate) fn remember_stream_usage_rejected(base_url: &str) {
    WITHOUT_STREAM_USAGE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(base_url.to_owned());
}

#[cfg(test)]
mod tests {
    use crate::{
        AiError, ChatMessage, ChatRequest, ChatRole, ProviderKind, ProviderProfile, TokenUsage,
        stream_chat, stream_chat_metered,
    };
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct Server {
        base_url: String,
        bodies: Arc<Mutex<Vec<String>>>,
        task: tokio::task::JoinHandle<()>,
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.task.abort();
        }
    }

    /// Answers each request with `respond(request body)`.
    async fn server(
        respond: impl Fn(&str) -> (u16, &'static str, String) + Send + 'static,
    ) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let bodies = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&bodies);
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                let body = loop {
                    let read = socket.read(&mut chunk).await.unwrap_or(0);
                    buffer.extend_from_slice(&chunk[..read]);
                    let text = String::from_utf8_lossy(&buffer).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|value| value.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if body.len() >= length || read == 0 {
                            break body.to_owned();
                        }
                    } else if read == 0 {
                        break String::new();
                    }
                };
                let (status, content_type, answer) = respond(&body);
                captured.lock().unwrap().push(body);
                let response = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{answer}",
                    answer.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        Server {
            base_url,
            bodies,
            task,
        }
    }

    fn profile(kind: ProviderKind, base_url: &str) -> ProviderProfile {
        ProviderProfile {
            id: "test".to_owned(),
            name: "Test".to_owned(),
            kind,
            base_url: base_url.to_owned(),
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

    async fn run(
        kind: ProviderKind,
        content_type: &'static str,
        body: &str,
        keep_going: bool,
    ) -> (Result<String, AiError>, TokenUsage) {
        let body = body.to_owned();
        let server = server(move |_| (200, content_type, body.clone())).await;
        let mut usage = TokenUsage::default();
        let answer = stream_chat_metered(
            &profile(kind, &server.base_url),
            Some("key"),
            &request(),
            Arc::new(AtomicBool::new(false)),
            &mut usage,
            |_| keep_going,
        )
        .await
        .map(|answer| answer.text);
        (answer, usage)
    }

    fn sse(chunks: &[&str]) -> String {
        chunks
            .iter()
            .map(|chunk| format!("data: {chunk}\n\n"))
            .collect()
    }

    fn usage(input: impl Into<Option<u64>>, output: impl Into<Option<u64>>) -> TokenUsage {
        TokenUsage {
            input_tokens: input.into(),
            output_tokens: output.into(),
        }
    }

    const SSE: &str = "text/event-stream";
    const JSON: &str = "application/json";

    #[tokio::test]
    async fn openai_stream_reports_usage_in_the_choiceless_last_chunk() {
        let (answer, tokens) = run(
            ProviderKind::OpenAiCompatible,
            SSE,
            &sse(&[
                r#"{"choices":[{"delta":{"content":"Hel"}}],"usage":null}"#,
                r#"{"choices":[{"delta":{"content":"lo"}}],"usage":null}"#,
                r#"{"choices":[],"usage":{"prompt_tokens":1200,"completion_tokens":34,"total_tokens":1234,"prompt_tokens_details":{"cached_tokens":1000}}}"#,
                "[DONE]",
            ]),
            true,
        )
        .await;
        assert_eq!(answer.unwrap(), "Hello");
        // Cached tokens are already part of `prompt_tokens`.
        assert_eq!(tokens, usage(1200, 34));
    }

    #[tokio::test]
    async fn openai_usage_survives_a_missing_done_and_trailing_newline() {
        let (answer, tokens) = run(
            ProviderKind::OpenAiCompatible,
            SSE,
            "data: {\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":2}}",
            true,
        )
        .await;
        assert_eq!(answer.unwrap(), "Hi");
        assert_eq!(tokens, usage(9, 2));
    }

    #[tokio::test]
    async fn plain_json_answers_report_usage_for_every_format() {
        for (kind, body, expected) in [
            (
                ProviderKind::OpenAiCompatible,
                r#"{"choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":10,"completion_tokens":3}}"#,
                usage(10, 3),
            ),
            (
                ProviderKind::Anthropic,
                r#"{"type":"message","content":[{"type":"text","text":"ok"}],"usage":{"input_tokens":10,"cache_read_input_tokens":5,"output_tokens":3}}"#,
                usage(15, 3),
            ),
            (
                ProviderKind::Gemini,
                r#"{"candidates":[{"content":{"parts":[{"text":"ok"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":3,"totalTokenCount":13}}"#,
                usage(10, 3),
            ),
        ] {
            let (answer, tokens) = run(kind, JSON, body, true).await;
            assert_eq!(answer.unwrap(), "ok");
            assert_eq!(tokens, expected, "{kind:?}");
        }
    }

    #[tokio::test]
    async fn anthropic_stream_adds_cached_input_and_ignores_the_placeholder_output() {
        let (answer, tokens) = run(
            ProviderKind::Anthropic,
            SSE,
            &sse(&[
                r#"{"type":"message_start","message":{"content":[],"usage":{"input_tokens":21,"cache_creation_input_tokens":300,"cache_read_input_tokens":4000,"output_tokens":1}}}"#,
                r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}"#,
                r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":57}}"#,
                r#"{"type":"message_stop"}"#,
            ]),
            true,
        )
        .await;
        assert_eq!(answer.unwrap(), "Hi");
        assert_eq!(tokens, usage(4321, 57));
    }

    #[tokio::test]
    async fn a_cut_anthropic_stream_keeps_input_but_not_the_placeholder_output() {
        let body = sse(&[
            r#"{"type":"message_start","message":{"usage":{"input_tokens":21,"output_tokens":1}}}"#,
            r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}"#,
        ]);
        for keep_going in [true, false] {
            let (answer, tokens) = run(ProviderKind::Anthropic, SSE, &body, keep_going).await;
            assert_eq!(answer.is_ok(), keep_going);
            assert_eq!(tokens, usage(21, None));
        }
    }

    #[tokio::test]
    async fn gemini_stream_uses_the_last_counts_and_includes_thoughts() {
        let (answer, tokens) = run(
            ProviderKind::Gemini,
            SSE,
            &sse(&[
                r#"{"candidates":[{"content":{"parts":[{"text":"Ge"}]}}],"usageMetadata":{"promptTokenCount":80,"candidatesTokenCount":2,"totalTokenCount":82}}"#,
                r#"{"candidates":[{"content":{"parts":[{"text":"mini"}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":80,"cachedContentTokenCount":64,"candidatesTokenCount":5,"thoughtsTokenCount":11,"totalTokenCount":96}}"#,
            ]),
            true,
        )
        .await;
        assert_eq!(answer.unwrap(), "Gemini");
        assert_eq!(tokens, usage(80, 16));
    }

    #[tokio::test]
    async fn gemini_running_counts_are_not_final_without_a_finish_reason() {
        let (_, tokens) = run(
            ProviderKind::Gemini,
            SSE,
            &sse(&[
                r#"{"candidates":[{"content":{"parts":[{"text":"Ge"}]}}],"usageMetadata":{"promptTokenCount":80,"candidatesTokenCount":2}}"#,
            ]),
            true,
        )
        .await;
        assert_eq!(tokens, usage(80, None));
    }

    #[tokio::test]
    async fn a_gemini_reply_spent_on_thoughts_still_reports_what_it_used() {
        let (answer, tokens) = run(
            ProviderKind::Gemini,
            SSE,
            &sse(&[
                r#"{"candidates":[{"content":{},"finishReason":"MAX_TOKENS"}],"usageMetadata":{"promptTokenCount":80,"thoughtsTokenCount":32,"totalTokenCount":112}}"#,
            ]),
            true,
        )
        .await;
        assert!(matches!(answer, Err(AiError::Malformed(_))));
        assert_eq!(tokens, usage(80, 32));
    }

    #[tokio::test]
    async fn missing_zero_and_invalid_counts_stay_unknown() {
        for (kind, body) in [
            (
                ProviderKind::OpenAiCompatible,
                r#"{"choices":[{"delta":{"content":"ok"}}]}"#,
            ),
            (
                ProviderKind::OpenAiCompatible,
                r#"{"choices":[{"delta":{"content":"ok"}}],"usage":{"prompt_tokens":0,"completion_tokens":0,"total_tokens":0}}"#,
            ),
            (
                ProviderKind::OpenAiCompatible,
                r#"{"choices":[{"delta":{"content":"ok"}}],"usage":{"prompt_tokens":-4,"completion_tokens":"12"}}"#,
            ),
            (
                ProviderKind::Anthropic,
                r#"{"type":"content_block_delta","delta":{"text":"ok"}}"#,
            ),
            (
                ProviderKind::Gemini,
                r#"{"candidates":[{"content":{"parts":[{"text":"ok"}]},"finishReason":"STOP"}]}"#,
            ),
        ] {
            let (answer, tokens) = run(kind, SSE, &sse(&[body]), true).await;
            assert_eq!(answer.unwrap(), "ok");
            assert_eq!(tokens, TokenUsage::default(), "{body}");
        }
    }

    #[tokio::test]
    async fn only_metered_requests_ask_for_streamed_usage() {
        let server = server(|_| {
            (
                200,
                SSE,
                sse(&[r#"{"choices":[{"delta":{"content":"ok"}}]}"#, "[DONE]"]),
            )
        })
        .await;
        let profile = profile(ProviderKind::OpenAiCompatible, &server.base_url);
        let cancel = Arc::new(AtomicBool::new(false));
        stream_chat(&profile, None, &request(), Arc::clone(&cancel), |_| true)
            .await
            .unwrap();
        let mut tokens = TokenUsage::default();
        stream_chat_metered(&profile, None, &request(), cancel, &mut tokens, |_| true)
            .await
            .unwrap();
        let bodies = server.bodies.lock().unwrap();
        assert!(!bodies[0].contains("stream_options"));
        assert!(bodies[1].contains(r#""stream_options":{"include_usage":true}"#));
    }

    #[tokio::test]
    async fn a_server_that_rejects_stream_options_still_answers() {
        let server = server(|body| {
            if body.contains("stream_options") {
                (
                    422,
                    JSON,
                    r#"{"detail":"Extra inputs are not permitted"}"#.to_owned(),
                )
            } else {
                (
                    200,
                    SSE,
                    sse(&[r#"{"choices":[{"delta":{"content":"ok"}}]}"#, "[DONE]"]),
                )
            }
        })
        .await;
        let profile = profile(ProviderKind::OpenAiCompatible, &server.base_url);
        for _ in 0..2 {
            let mut tokens = TokenUsage::default();
            let answer = stream_chat_metered(
                &profile,
                None,
                &request(),
                Arc::new(AtomicBool::new(false)),
                &mut tokens,
                |_| true,
            )
            .await
            .unwrap();
            assert_eq!(answer.text, "ok");
            assert_eq!(tokens, TokenUsage::default());
        }
        // Rejected once, retried once, then remembered.
        assert_eq!(server.bodies.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn a_request_that_fails_for_another_reason_keeps_its_error() {
        let server = server(|_| (400, JSON, r#"{"error":"unknown model"}"#.to_owned())).await;
        let profile = profile(ProviderKind::OpenAiCompatible, &server.base_url);
        let mut tokens = TokenUsage::default();
        let error = stream_chat_metered(
            &profile,
            None,
            &request(),
            Arc::new(AtomicBool::new(false)),
            &mut tokens,
            |_| true,
        )
        .await
        .unwrap_err();
        assert_eq!(error, AiError::UnknownModel);
        assert_eq!(tokens, TokenUsage::default());
        assert!(super::accepts_stream_usage(&server.base_url));
    }
}
