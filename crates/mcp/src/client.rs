//! One live connection to a server.

use crate::target::{
    Secret, Transport, base_environment, header_name, parse_url, resolve_program, working_directory,
};
use crate::text::brief;
use crate::tools::ToolListing;
use crate::{McpError, visible};
use http::HeaderValue;
use rmcp::model::{
    CallToolRequestParams, ClientCapabilities, ClientConfig, ContentBlock, Implementation,
    ProtocolVersion, ResourceContents,
};
use rmcp::service::{ClientCacheConfig, ClientInitializeError, RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::child_process::TokioChildProcess;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::{ServiceError, ServiceExt};
use serde_json::{Map, Value};
use std::collections::{HashMap, VecDeque};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::timeout;

const MAX_MESSAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_TOOL_PAGES: usize = 20;
const STDERR_TAIL_BYTES: usize = 2 * 1024;
const ERROR_CHARS: usize = 600;

/// How long to wait for each step.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub connect: Duration,
    pub list: Duration,
    pub call: Duration,
}

/// What a tool returned, as text. Untrusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallOutput {
    pub text: String,
    pub is_error: bool,
    pub truncated: bool,
}

/// Dropping a connection closes it and stops the local process tree in the
/// background: first by closing its input, then by signals.
pub struct Connection {
    service: RunningService<RoleClient, ClientConfig>,
    stderr: Option<StderrTail>,
    limits: Limits,
}

impl Connection {
    /// Start or reach the server and complete the MCP handshake.
    pub async fn open(
        transport: &Transport,
        secrets: &[Secret],
        limits: Limits,
    ) -> Result<Self, McpError> {
        transport.validate()?;
        // No roots, sampling or elicitation: a server cannot ask for files,
        // use the user's model or prompt the user.
        // 2026-07-28 dropped the initialize handshake. Public servers still
        // expect initialize, so ask for the newest version that uses it.
        let client = ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("Elucid", env!("CARGO_PKG_VERSION")),
        )
        .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE);
        let (handshake, stderr) = match transport {
            Transport::Stdio { command, args } => {
                let (process, stderr) = spawn(command, args, secrets)?;
                let stderr = stderr.map(StderrTail::follow);
                (timeout(limits.connect, client.serve(process)).await, stderr)
            }
            Transport::Http { url } => {
                let transport =
                    StreamableHttpClientTransport::from_config(http_config(url, secrets)?);
                (timeout(limits.connect, client.serve(transport)).await, None)
            }
        };
        let service = match handshake {
            Ok(Ok(service)) => service,
            Ok(Err(error)) => return Err(connect_error(&error, stderr.as_ref()).await),
            Err(_) => {
                return Err(McpError::Timeout {
                    what: "answer",
                    after: limits.connect,
                });
            }
        };
        // Cached tool lists would hide a description that changed.
        service
            .set_response_cache_config(ClientCacheConfig::disabled())
            .await;
        Ok(Self {
            service,
            stderr,
            limits,
        })
    }

    pub async fn list_tools(&self) -> Result<ToolListing, McpError> {
        let listed = timeout(
            self.limits.list,
            self.service.list_all_tools_with_max_pages(MAX_TOOL_PAGES),
        )
        .await;
        match listed {
            Ok(Ok(list)) => Ok(ToolListing::from_server(list.items)),
            Ok(Err(error)) => Err(self.request_error(&error).await),
            Err(_) => Err(McpError::Timeout {
                what: "list its tools",
                after: self.limits.list,
            }),
        }
    }

    /// Call one tool and keep at most `max_chars` of its text. Dropping the
    /// future tells the server that the call was cancelled.
    pub async fn call_tool(
        &self,
        name: &str,
        arguments: Map<String, Value>,
        max_chars: usize,
    ) -> Result<CallOutput, McpError> {
        let request = CallToolRequestParams::new(name.to_owned()).with_arguments(arguments);
        match timeout(self.limits.call, self.service.call_tool(request)).await {
            Ok(Ok(result)) => {
                let mut text = BoundedText::new(max_chars);
                for block in &result.content {
                    push_block(&mut text, block);
                    if text.truncated {
                        break;
                    }
                }
                if text.is_empty()
                    && let Some(value) = &result.structured_content
                {
                    text.push(&value.to_string());
                }
                Ok(CallOutput {
                    text: text.text,
                    is_error: result.is_error.unwrap_or(false),
                    truncated: text.truncated,
                })
            }
            Ok(Err(error)) => Err(self.request_error(&error).await),
            Err(_) => Err(McpError::Timeout {
                what: "finish the call",
                after: self.limits.call,
            }),
        }
    }

    async fn request_error(&self, error: &ServiceError) -> McpError {
        if error.is_authorization_required() {
            return McpError::AuthRequired;
        }
        match error {
            ServiceError::McpError(error) => McpError::Server(brief(&error.message, ERROR_CHARS)),
            ServiceError::ResponseTooLarge { max_line_length } => {
                McpError::TooLarge(max_line_length / 1024 / 1024)
            }
            ServiceError::TransportClosed | ServiceError::Cancelled { .. } => {
                McpError::Closed(stderr_note(self.stderr.as_ref()).await)
            }
            ServiceError::TransportSend(error) => {
                McpError::Closed(format!(": {}", brief(&error.to_string(), ERROR_CHARS)))
            }
            ServiceError::ListPaginationExceeded { .. } => {
                McpError::Server("it kept sending more pages of tools".to_owned())
            }
            ServiceError::UnexpectedResponse => McpError::Server(
                "it asked for more input or started a background task, which is not supported"
                    .to_owned(),
            ),
            error => McpError::Server(brief(&error.to_string(), ERROR_CHARS)),
        }
    }

    /// Close and wait briefly, for callers that want the process gone.
    pub async fn close(mut self) {
        let _ = self
            .service
            .close_with_timeout(Duration::from_secs(8))
            .await;
    }
}

async fn connect_error(error: &ClientInitializeError, stderr: Option<&StderrTail>) -> McpError {
    if error.is_authorization_required() {
        return McpError::AuthRequired;
    }
    match error {
        ClientInitializeError::ConnectionClosed(_) => McpError::Closed(stderr_note(stderr).await),
        ClientInitializeError::TransportError { error, .. } => {
            let note = stderr_note(stderr).await;
            McpError::Closed(if note.is_empty() {
                format!(": {}", brief(&error.to_string(), ERROR_CHARS))
            } else {
                note
            })
        }
        ClientInitializeError::ResponseTooLarge { max_line_length } => {
            McpError::TooLarge(max_line_length / 1024 / 1024)
        }
        ClientInitializeError::JsonRpcError(error) => {
            McpError::Server(brief(&error.message, ERROR_CHARS))
        }
        error => McpError::Server(brief(&error.to_string(), ERROR_CHARS)),
    }
}

fn spawn(
    command: &str,
    args: &[String],
    secrets: &[Secret],
) -> Result<(TokioChildProcess, Option<tokio::process::ChildStderr>), McpError> {
    let mut process = Command::new(resolve_program(command)?);
    process
        .args(args)
        .current_dir(working_directory())
        .env_clear()
        .envs(base_environment())
        .envs(secrets.iter().map(|secret| (&secret.name, &secret.value)))
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        process.creation_flags(CREATE_NO_WINDOW);
    }
    TokioChildProcess::builder(process)
        .stderr(Stdio::piped())
        .max_line_length(MAX_MESSAGE_BYTES)
        .spawn()
        .map_err(|error| McpError::Start(error.to_string()))
}

fn http_config(
    url: &str,
    secrets: &[Secret],
) -> Result<StreamableHttpClientTransportConfig, McpError> {
    let mut headers = HashMap::new();
    for secret in secrets {
        let mut value = HeaderValue::from_str(&secret.value).map_err(|_| {
            McpError::Invalid(format!("the value for {} is not valid", secret.name))
        })?;
        value.set_sensitive(true);
        headers.insert(header_name(&secret.name)?, value);
    }
    Ok(
        StreamableHttpClientTransportConfig::with_uri(parse_url(url)?.to_string())
            .custom_headers(headers)
            .max_sse_event_size(MAX_MESSAGE_BYTES)
            .max_json_response_size(MAX_MESSAGE_BYTES)
            .max_error_response_size(4 * 1024),
    )
}

struct BoundedText {
    text: String,
    remaining: usize,
    truncated: bool,
}

impl BoundedText {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            remaining: limit,
            truncated: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    fn push(&mut self, part: &str) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        // Cut first: one visible character can become nine.
        let end = part
            .char_indices()
            .nth(self.remaining)
            .map(|(index, _)| index);
        let kept = &part[..end.unwrap_or(part.len())];
        self.truncated |= end.is_some();
        self.remaining -= kept.chars().count();
        self.text.push_str(&visible(kept));
    }
}

/// Media is described, not forwarded: the agent reads text.
fn push_block(text: &mut BoundedText, block: &ContentBlock) {
    match block {
        ContentBlock::Text(content) => text.push(&content.text),
        ContentBlock::Image(content) => text.push(&omitted("image", &content.mime_type)),
        ContentBlock::Audio(content) => text.push(&omitted("audio", &content.mime_type)),
        ContentBlock::Resource(content) => match &content.resource {
            ResourceContents::TextResourceContents {
                uri, text: body, ..
            } => {
                text.push(&format!("[resource {}]", brief(uri, 500)));
                text.push(body);
            }
            ResourceContents::BlobResourceContents { uri, mime_type, .. } => {
                text.push(&format!("[resource {}]", brief(uri, 500)));
                text.push(&omitted("file", mime_type.as_deref().unwrap_or("unknown")));
            }
            _ => text.push("[unsupported resource omitted]"),
        },
        ContentBlock::ResourceLink(link) => {
            text.push(&format!("[link to resource {}]", brief(&link.uri, 500)));
        }
        _ => text.push("[unsupported content omitted]"),
    }
}

fn omitted(kind: &str, mime_type: &str) -> String {
    format!("[{kind} omitted: {}]", brief(mime_type, 100))
}

/// The last lines a local server wrote to its error stream. The stream is read
/// for as long as the process lives, so a chatty server never fills the pipe.
struct StderrTail {
    tail: Arc<Mutex<VecDeque<u8>>>,
    reader: tokio::task::JoinHandle<()>,
}

impl StderrTail {
    fn follow(mut stream: impl AsyncRead + Unpin + Send + 'static) -> Self {
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let shared = Arc::clone(&tail);
        let reader = tokio::spawn(async move {
            let mut chunk = [0u8; 4096];
            while let Ok(read @ 1..) = stream.read(&mut chunk).await {
                let mut tail = shared
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                tail.extend(&chunk[..read]);
                let excess = tail.len().saturating_sub(STDERR_TAIL_BYTES);
                tail.drain(..excess);
            }
        });
        Self { tail, reader }
    }
}

/// A process that just died may still have its last words in the pipe.
async fn stderr_note(stderr: Option<&StderrTail>) -> String {
    let Some(stderr) = stderr else {
        return String::new();
    };
    for _ in 0..20 {
        if stderr.reader.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let bytes = stderr
        .tail
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .iter()
        .copied()
        .collect::<Vec<_>>();
    let text = String::from_utf8_lossy(&bytes);
    if text.trim().is_empty() {
        String::new()
    } else {
        format!(". Its last output was: {}", brief(&text, ERROR_CHARS))
    }
}
