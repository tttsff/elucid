use crate::{MAX_STT_RESPONSE_BYTES, MAX_TTS_RESPONSE_BYTES, SpeechError};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguageMode {
    None,
    Language,
    Languages,
}

impl LanguageMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Language => "language",
            Self::Languages => "languages",
        }
    }
}

#[derive(Debug, Clone)]
pub struct SttRequest {
    pub base_url: String,
    pub model: String,
    pub language_mode: LanguageMode,
    pub language: String,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
}

#[derive(Debug, Clone)]
pub struct TtsRequest {
    pub base_url: String,
    pub model: String,
    pub voice: String,
    pub format: String,
    pub api_key: Option<String>,
    pub timeout_ms: u64,
}

#[derive(Debug)]
pub struct SynthesizedAudio {
    pub bytes: Vec<u8>,
    pub mime: String,
}

pub async fn transcribe(request: &SttRequest, wav: Vec<u8>) -> Result<String, SpeechError> {
    let endpoint = audio_endpoint(&request.base_url, "transcriptions")?;
    let client = client_for(&endpoint, request.timeout_ms)?;
    let mut form = reqwest::multipart::Form::new()
        .part(
            "file",
            reqwest::multipart::Part::bytes(wav)
                .file_name("voice.wav")
                .mime_str("audio/wav")
                .map_err(|error| SpeechError::InvalidSettings(error.to_string()))?,
        )
        .text("response_format", "json");
    if !request.model.trim().is_empty() {
        form = form.text("model", request.model.trim().to_owned());
    }
    match request.language_mode {
        LanguageMode::None => {}
        LanguageMode::Language => {
            let language = request.language.trim();
            if language.is_empty() {
                return Err(SpeechError::InvalidSettings(
                    "a language hint is required for language mode".to_owned(),
                ));
            }
            form = form.text("language", language.to_owned());
        }
        LanguageMode::Languages => {
            let languages = request.language.trim();
            let parsed: Vec<String> = serde_json::from_str(languages).map_err(|_| {
                SpeechError::InvalidSettings(
                    "languages mode expects a JSON array of language codes".to_owned(),
                )
            })?;
            if parsed.is_empty() {
                return Err(SpeechError::InvalidSettings(
                    "languages mode expects at least one language code".to_owned(),
                ));
            }
            form = form.text("languages", languages.to_owned());
        }
    }
    let mut builder = client.post(endpoint);
    if let Some(key) = request
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        builder = builder.bearer_auth(key);
    }
    let response = builder
        .multipart(form)
        .send()
        .await
        .map_err(map_request_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(http_error(status, response).await);
    }
    let body = read_limited(response, MAX_STT_RESPONSE_BYTES).await?;
    let parsed: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|error| SpeechError::Malformed(format!("invalid JSON: {error}")))?;
    let text = parsed
        .get("text")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| {
            SpeechError::Malformed("the response did not contain transcript text".to_owned())
        })?;
    Ok(text.to_owned())
}

pub async fn synthesize(request: &TtsRequest, text: &str) -> Result<SynthesizedAudio, SpeechError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(SpeechError::InvalidSettings(
            "the text to speak is empty".to_owned(),
        ));
    }
    let endpoint = audio_endpoint(&request.base_url, "speech")?;
    let client = client_for(&endpoint, request.timeout_ms)?;
    let mut payload = serde_json::Map::new();
    payload.insert("input".to_owned(), serde_json::json!(text));
    if !request.model.trim().is_empty() {
        payload.insert("model".to_owned(), serde_json::json!(request.model.trim()));
    }
    if !request.voice.trim().is_empty() {
        payload.insert("voice".to_owned(), serde_json::json!(request.voice.trim()));
    }
    if !request.format.trim().is_empty() {
        payload.insert(
            "response_format".to_owned(),
            serde_json::json!(request.format.trim()),
        );
    }
    let mut builder = client
        .post(endpoint)
        .json(&serde_json::Value::Object(payload));
    if let Some(key) = request
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty())
    {
        builder = builder.bearer_auth(key);
    }
    let response = builder.send().await.map_err(map_request_error)?;
    let status = response.status();
    if !status.is_success() {
        return Err(http_error(status, response).await);
    }
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            if request.format.trim().eq_ignore_ascii_case("mp3") {
                "audio/mpeg".to_owned()
            } else {
                "audio/wav".to_owned()
            }
        });
    let bytes = read_limited(response, MAX_TTS_RESPONSE_BYTES).await?;
    if bytes.is_empty() {
        return Err(SpeechError::Malformed(
            "the speech endpoint returned no audio".to_owned(),
        ));
    }
    Ok(SynthesizedAudio { bytes, mime })
}

/// Validate a configured audio base URL without making a request.
pub fn validate_audio_base(base: &str) -> Result<(), SpeechError> {
    audio_endpoint(base, "transcriptions").map(|_| ())
}

fn audio_endpoint(base: &str, route: &str) -> Result<Url, SpeechError> {
    let base = base.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(SpeechError::NotConfigured);
    }
    let parsed = Url::parse(base)
        .map_err(|error| SpeechError::InvalidSettings(format!("invalid base URL: {error}")))?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(SpeechError::InvalidSettings(
            "speech URLs must be http(s) with a host".to_owned(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(SpeechError::InvalidSettings(
            "speech URLs must not contain credentials".to_owned(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(SpeechError::InvalidSettings(
            "speech URLs must not contain a query or fragment".to_owned(),
        ));
    }
    let suffix = format!("/audio/{route}");
    if parsed.path().ends_with(&suffix) {
        return Ok(parsed);
    }
    let value = format!("{base}{suffix}");
    Url::parse(&value)
        .map_err(|error| SpeechError::InvalidSettings(format!("invalid speech endpoint: {error}")))
}

fn client_for(endpoint: &Url, timeout_ms: u64) -> Result<reqwest::Client, SpeechError> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(1_000, 300_000)))
        .redirect(reqwest::redirect::Policy::none());
    if is_loopback(endpoint) {
        builder = builder.no_proxy();
    }
    builder
        .build()
        .map_err(|error| SpeechError::Http(error.to_string()))
}

fn is_loopback(url: &Url) -> bool {
    url.host_str().is_some_and(|host| {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

fn map_request_error(error: reqwest::Error) -> SpeechError {
    if error.is_timeout() {
        SpeechError::Timeout
    } else {
        SpeechError::Unreachable(error.to_string())
    }
}

async fn read_limited(response: reqwest::Response, limit: usize) -> Result<Vec<u8>, SpeechError> {
    if let Some(length) = response.content_length()
        && length > limit as u64
    {
        return Err(SpeechError::ResponseTooLarge);
    }
    let mut stream = response.bytes_stream();
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(map_request_error)?;
        if bytes.len() + chunk.len() > limit {
            return Err(SpeechError::ResponseTooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn http_error(status: reqwest::StatusCode, response: reqwest::Response) -> SpeechError {
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return SpeechError::Auth;
    }
    if status.as_u16() == 429 {
        return SpeechError::RateLimit;
    }
    let detail = read_limited(response, 1024)
        .await
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
        .map(|text| text.chars().take(300).collect::<String>())
        .unwrap_or_default();
    if detail.is_empty() {
        SpeechError::Http(format!("HTTP {}", status.as_u16()))
    } else {
        SpeechError::Http(format!("HTTP {}: {detail}", status.as_u16()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_endpoints_append_the_route_and_reject_bad_urls() {
        assert_eq!(
            audio_endpoint("http://127.0.0.1:8099/v1", "transcriptions")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8099/v1/audio/transcriptions"
        );
        assert_eq!(
            audio_endpoint("https://example.com/v1/audio/speech", "speech")
                .unwrap()
                .as_str(),
            "https://example.com/v1/audio/speech"
        );
        assert!(matches!(
            audio_endpoint("", "transcriptions"),
            Err(SpeechError::NotConfigured)
        ));
        assert!(audio_endpoint("ftp://example.com", "transcriptions").is_err());
        assert!(audio_endpoint("https://user:pass@example.com", "speech").is_err());
        assert!(audio_endpoint("https://example.com/v1?x=1", "speech").is_err());
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn response_server(
        status: &str,
        content_type: &str,
        body: Vec<u8>,
    ) -> (String, Arc<Mutex<Vec<u8>>>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(Vec::new()));
        let captured_by_server = Arc::clone(&captured);
        let head = format!(
            "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            *captured_by_server.lock().unwrap() = request;
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(&body).await.unwrap();
        });
        (format!("http://{address}"), captured, handle)
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    fn header_end(buffer: &[u8]) -> Option<usize> {
        find(buffer, b"\r\n\r\n").map(|index| index + 4)
    }

    fn complete(buffer: &[u8]) -> bool {
        let Some(end) = header_end(buffer) else {
            return false;
        };
        let head = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
        let body = &buffer[end..];
        if let Some(length) = head.lines().find_map(|line| {
            line.strip_prefix("content-length:")
                .and_then(|value| value.trim().parse::<usize>().ok())
        }) {
            return body.len() >= length;
        }
        if head.contains("transfer-encoding: chunked") {
            return chunked_complete(body);
        }
        true
    }

    fn chunked_complete(body: &[u8]) -> bool {
        let mut position = 0;
        loop {
            let Some(line_end) = find(&body[position..], b"\r\n") else {
                return false;
            };
            let line = &body[position..position + line_end];
            let Ok(size) = usize::from_str_radix(
                String::from_utf8_lossy(line)
                    .split(';')
                    .next()
                    .unwrap_or("")
                    .trim(),
                16,
            ) else {
                return false;
            };
            position += line_end + 2;
            if size == 0 {
                return body.len() >= position + 2;
            }
            if body.len() < position + size + 2 {
                return false;
            }
            position += size + 2;
        }
    }

    async fn read_request(socket: &mut TcpStream) -> Vec<u8> {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            if complete(&buffer) {
                break;
            }
            let read = socket.read(&mut chunk).await.unwrap();
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        buffer
    }

    fn request_text(captured: &Arc<Mutex<Vec<u8>>>) -> String {
        String::from_utf8_lossy(&captured.lock().unwrap()).to_ascii_lowercase()
    }

    #[tokio::test]
    async fn transcription_uses_multipart_fields_and_bearer_auth() {
        let (base, captured, server) =
            response_server("200 OK", "application/json", br#"{"text":"hej"}"#.to_vec()).await;
        let request = SttRequest {
            base_url: format!("{base}/v1"),
            model: "qwen3-asr".to_owned(),
            language_mode: LanguageMode::Language,
            language: "sv".to_owned(),
            api_key: Some("speech-secret".to_owned()),
            timeout_ms: 5_000,
        };
        let text = transcribe(&request, b"RIFFfake-wav".to_vec())
            .await
            .unwrap();
        assert_eq!(text, "hej");
        let raw = request_text(&captured);
        assert!(raw.starts_with("post /v1/audio/transcriptions http/1.1"));
        assert!(raw.contains("authorization: bearer speech-secret"));
        assert!(raw.contains("name=\"file\""));
        assert!(raw.contains("filename=\"voice.wav\""));
        assert!(raw.contains("audio/wav"));
        assert!(raw.contains("name=\"model\""));
        assert!(raw.contains("qwen3-asr"));
        assert!(raw.contains("name=\"language\""));
        assert!(raw.contains("name=\"response_format\""));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn transcription_can_send_the_languages_array_dialect() {
        let (base, captured, server) =
            response_server("200 OK", "application/json", br#"{"text":"ok"}"#.to_vec()).await;
        let request = SttRequest {
            base_url: format!("{base}/v1"),
            model: String::new(),
            language_mode: LanguageMode::Languages,
            language: r#"["sv","en"]"#.to_owned(),
            api_key: None,
            timeout_ms: 5_000,
        };
        transcribe(&request, b"RIFFfake-wav".to_vec())
            .await
            .unwrap();
        let raw = request_text(&captured);
        assert!(raw.contains("name=\"languages\""));
        assert!(raw.contains("[\"sv\",\"en\"]"));
        assert!(!raw.contains("name=\"language\""));
        assert!(!raw.contains("authorization:"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn synthesis_sends_json_and_returns_audio() {
        let (base, captured, server) =
            response_server("200 OK", "audio/wav", b"RIFFsynthesized".to_vec()).await;
        let request = TtsRequest {
            base_url: format!("{base}/v1"),
            model: "tts-model".to_owned(),
            voice: "voice-a".to_owned(),
            format: "wav".to_owned(),
            api_key: Some("tts-secret".to_owned()),
            timeout_ms: 5_000,
        };
        let audio = synthesize(&request, "Hello there").await.unwrap();
        assert_eq!(audio.mime, "audio/wav");
        assert_eq!(audio.bytes, b"RIFFsynthesized");
        let raw = request_text(&captured);
        assert!(raw.starts_with("post /v1/audio/speech http/1.1"));
        assert!(raw.contains("authorization: bearer tts-secret"));
        assert!(raw.contains("\"input\":\"hello there\""));
        assert!(raw.contains("\"model\":\"tts-model\""));
        assert!(raw.contains("\"voice\":\"voice-a\""));
        assert!(raw.contains("\"response_format\":\"wav\""));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn authentication_and_rate_limit_failures_are_classified() {
        let (base, _captured, server) =
            response_server("401 Unauthorized", "text/plain", b"no".to_vec()).await;
        let request = SttRequest {
            base_url: format!("{base}/v1"),
            model: String::new(),
            language_mode: LanguageMode::None,
            language: String::new(),
            api_key: None,
            timeout_ms: 5_000,
        };
        let error = transcribe(&request, b"RIFFfake-wav".to_vec())
            .await
            .unwrap_err();
        assert!(matches!(error, SpeechError::Auth));
        server.await.unwrap();

        let (base, _captured, server) =
            response_server("429 Too Many Requests", "text/plain", b"slow down".to_vec()).await;
        let request = TtsRequest {
            base_url: format!("{base}/v1"),
            model: String::new(),
            voice: String::new(),
            format: "wav".to_owned(),
            api_key: None,
            timeout_ms: 5_000,
        };
        let error = synthesize(&request, "Hello").await.unwrap_err();
        assert!(matches!(error, SpeechError::RateLimit));
        server.await.unwrap();
    }
}
