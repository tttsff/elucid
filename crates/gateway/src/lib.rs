mod grpc;
mod ingest;
mod proxy;

use axum::Router;
use axum::http::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use url::Url;

const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
pub(crate) const RECORDER_JS: &str = include_str!("../../../agents/browser/recorder.js");
/// Protocol version spoken between Engine runtime agents and the agent intake.
pub const AGENT_PROTOCOL_VERSION: u32 = 1;

pub(crate) fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    let mut difference = 0_u8;
    for (left_byte, right_byte) in left.iter().zip(right) {
        difference |= left_byte ^ right_byte;
    }
    difference == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecorderInjection {
    Injected,
    MissingHead,
    NonHtml,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GatewayMessage {
    OtlpJson(serde_json::Value),
    BrowserEvent(serde_json::Value),
    AgentHello(AgentHello),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHello {
    pub agent_id: String,
    pub agent_version: String,
    #[serde(default)]
    pub protocol_version: u32,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub attributes: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewScript {
    pub id: String,
    pub version: String,
    pub source: String,
}

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub ingest_token: String,
    pub recorder_token: String,
    pub preview_target: String,
    pub values_mode: Arc<AtomicBool>,
    pub adapter_scripts: Vec<PreviewScript>,
}

pub struct GatewayHandle {
    pub ingest_url: String,
    pub otlp_grpc_url: String,
    pub preview_url: String,
    preview_target: Arc<std::sync::RwLock<String>>,
    recorder_injection: Arc<std::sync::Mutex<Option<RecorderInjection>>>,
    shutdown: watch::Sender<bool>,
    tasks: Vec<JoinHandle<()>>,
}

impl GatewayHandle {
    /// Last recorder-injection outcome observed by the preview proxy. `None`
    /// means no page response has been classified yet.
    pub fn recorder_injection(&self) -> Option<RecorderInjection> {
        *self
            .recorder_injection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Update the loopback preview target after process supervision has
    /// resolved the preferred/ephemeral port. The preview origin and session
    /// tokens stay stable.
    pub fn set_preview_target(&self, raw: &str) -> Result<(), GatewayError> {
        let target = validate_preview_target(raw)?;
        *self
            .preview_target
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = target;
        Ok(())
    }

    pub async fn shutdown(mut self) -> Result<(), GatewayError> {
        let _ = self.shutdown.send(true);
        let mut first_error: Option<String> = None;
        for mut task in self.tasks.drain(..) {
            match tokio::time::timeout(SHUTDOWN_GRACE, &mut task).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    if first_error.is_none() {
                        first_error = Some(error.to_string());
                    }
                }
                Err(_) => {
                    task.abort();
                    let _ = task.await;
                }
            }
        }
        match first_error {
            Some(error) => Err(GatewayError::Shutdown(error)),
            None => Ok(()),
        }
    }
}

#[derive(Debug, Error)]
pub enum GatewayError {
    #[error("invalid preview target: {0}")]
    InvalidTarget(String),
    #[error("invalid gateway configuration: {0}")]
    InvalidConfig(String),
    #[error("failed to bind a loopback listener: {0}")]
    Bind(#[from] std::io::Error),
    #[error("gateway task failed: {0}")]
    Shutdown(String),
}

pub async fn start_gateway(
    config: GatewayConfig,
    tx: mpsc::Sender<GatewayMessage>,
) -> Result<GatewayHandle, GatewayError> {
    if config.ingest_token.is_empty() || config.recorder_token.is_empty() {
        return Err(GatewayError::InvalidConfig(
            "ingest and recorder tokens must not be empty".to_owned(),
        ));
    }
    let target_origin = validate_preview_target(&config.preview_target)?;
    let client = reqwest::Client::builder()
        // Only connecting is bounded: a previewed app may stream a response
        // (server-sent events, downloads) for as long as it likes.
        .connect_timeout(Duration::from_secs(5))
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .build()
        .map_err(|error| GatewayError::InvalidConfig(error.to_string()))?;

    let ingest_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let grpc_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let preview_listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let ingest_address = ingest_listener.local_addr()?;
    let grpc_address = grpc_listener.local_addr()?;
    let preview_address = preview_listener.local_addr()?;

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let preview_hosts = Arc::new(vec![
        preview_address.to_string(),
        format!("localhost:{}", preview_address.port()),
    ]);
    let preview_origins = Arc::new(vec![
        format!("http://{preview_address}"),
        format!("http://localhost:{}", preview_address.port()),
    ]);
    let ingest_hosts = Arc::new(vec![
        ingest_address.to_string(),
        format!("localhost:{}", ingest_address.port()),
    ]);
    let ingest_state = ingest::IngestState {
        token: Arc::from(config.ingest_token.clone()),
        tx: tx.clone(),
        allowed_hosts: Arc::clone(&ingest_hosts),
        allowed_origins: Arc::clone(&preview_origins),
        last_hello: Arc::new(std::sync::Mutex::new(None)),
    };
    let preview_target = Arc::new(std::sync::RwLock::new(target_origin));
    let recorder_injection = Arc::new(std::sync::Mutex::new(None));
    let preview_state = proxy::PreviewState {
        client,
        target_origin: Arc::clone(&preview_target),
        recorder_token: Arc::from(config.recorder_token),
        tx: tx.clone(),
        allowed_hosts: preview_hosts,
        allowed_origins: Arc::clone(&preview_origins),
        recorder_injection: Arc::clone(&recorder_injection),
        values_mode: Arc::clone(&config.values_mode),
        adapter_scripts: Arc::new(config.adapter_scripts.clone()),
    };
    let ingest_task = spawn_server(
        ingest_listener,
        ingest::router(ingest_state.clone()),
        shutdown_rx.clone(),
    );
    let grpc_task = grpc::spawn(
        grpc_listener,
        grpc::GrpcState {
            token: Arc::from(config.ingest_token.as_str()),
            tx,
            allowed_hosts: Arc::new(vec![
                grpc_address.to_string(),
                format!("localhost:{}", grpc_address.port()),
            ]),
            allowed_origins: Arc::clone(&preview_origins),
        },
        shutdown_rx.clone(),
    );
    let preview_task = spawn_server(preview_listener, proxy::router(preview_state), shutdown_rx);

    Ok(GatewayHandle {
        ingest_url: format!("http://{ingest_address}"),
        otlp_grpc_url: format!("http://{grpc_address}"),
        preview_url: format!("http://{preview_address}/"),
        preview_target,
        recorder_injection,
        shutdown: shutdown_tx,
        tasks: vec![ingest_task, grpc_task, preview_task],
    })
}

/// Loopback-only request policy shared by preview and ingest. DNS-rebinding
/// defenses require the Host to be one of our listeners, never an arbitrary
/// hostname that merely resolves to 127.0.0.1. An Origin header, when present,
/// must be the exact preview origin; cross-site browser requests are rejected
/// before they reach the application. No CORS response headers are ever added.
pub(crate) fn request_origin_allowed(
    headers: &HeaderMap,
    allowed_hosts: &[String],
    allowed_origins: &[String],
) -> bool {
    let Some(host) = headers.get("host").and_then(|value| value.to_str().ok()) else {
        return false;
    };
    if !allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(host.trim()))
    {
        return false;
    }
    match headers.get("origin").and_then(|value| value.to_str().ok()) {
        Some(origin) => allowed_origins
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(origin.trim())),
        None => true,
    }
}

fn spawn_server(
    listener: TcpListener,
    router: Router,
    mut shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown.wait_for(|value| *value).await;
            })
            .await;
    })
}

fn validate_preview_target(raw: &str) -> Result<String, GatewayError> {
    let target = Url::parse(raw).map_err(|_| GatewayError::InvalidTarget(raw.to_owned()))?;
    let host = target.host_str().unwrap_or_default();
    let valid_host = matches!(host, "127.0.0.1" | "localhost");
    let valid_port = match target.port() {
        Some(port) => port > 0,
        None => {
            has_explicit_port(raw) && target.port_or_known_default().is_some_and(|port| port > 0)
        }
    };
    let has_credentials = !target.username().is_empty() || target.password().is_some();
    let valid_path =
        target.path() == "/" && target.query().is_none() && target.fragment().is_none();

    if target.scheme() != "http" || !valid_host || !valid_port || has_credentials || !valid_path {
        return Err(GatewayError::InvalidTarget(raw.to_owned()));
    }
    Ok(target.as_str().trim_end_matches('/').to_owned())
}

fn has_explicit_port(raw: &str) -> bool {
    let Some((_, authority_and_path)) = raw.split_once("://") else {
        return false;
    };
    let authority = authority_and_path
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host_and_port = authority.rsplit('@').next().unwrap_or(authority);
    host_and_port.contains(':')
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::{Body, Bytes};
    use axum::extract::State;
    use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
    use axum::response::Response;
    use axum::routing::get;
    use futures_util::{SinkExt, StreamExt};
    use opentelemetry_proto::tonic::collector::trace::v1::{
        ExportTraceServiceRequest, ExportTraceServiceResponse,
        trace_service_client::TraceServiceClient,
    };
    use prost::Message;
    use serde_json::{Value, json};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::net::TcpListener;
    use tokio::sync::mpsc;
    use tokio::time::timeout;

    const INGEST_TOKEN: &str = "ingest-token-test";
    const RECORDER_TOKEN: &str = "recorder-token-test";
    const DOCUMENTED_TRACE: &str = "00-0123456789abcdef0123456789abcdef-0123456789abcdef-01";
    const UNUSED_TARGET: &str = "http://127.0.0.1:9";
    const ROOT_HTML: &str = "<!doctype html><html><head><title>Upstream</title></head><body><h1>Hello</h1></body></html>";
    const UPPER_HTML: &str = "<html><HEAD><title>Upper</title></HEAD><body>upper</body></html>";
    const NO_HEAD_HTML: &str = "<html><body>no head</body></html>";

    #[derive(Default)]
    struct UpstreamState {
        traceparent: Mutex<Option<String>>,
        hits: AtomicUsize,
    }

    impl UpstreamState {
        fn record(&self, headers: &HeaderMap) {
            let traceparent = headers
                .get("traceparent")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            *self.traceparent.lock().unwrap() = traceparent;
        }
    }

    fn html_response(body: &'static str, security_headers: bool) -> Response {
        let mut builder = Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8");
        if security_headers {
            builder = builder
                .header("content-security-policy", "default-src 'none'")
                .header("x-frame-options", "DENY")
                .header("content-encoding", "identity");
        }
        builder.body(Body::from(body)).unwrap()
    }

    async fn upstream_root(
        State(state): State<Arc<UpstreamState>>,
        headers: HeaderMap,
    ) -> Response {
        state.record(&headers);
        html_response(ROOT_HTML, true)
    }

    async fn upstream_upper(
        State(state): State<Arc<UpstreamState>>,
        headers: HeaderMap,
    ) -> Response {
        state.record(&headers);
        html_response(UPPER_HTML, false)
    }

    async fn upstream_no_head(
        State(state): State<Arc<UpstreamState>>,
        headers: HeaderMap,
    ) -> Response {
        state.record(&headers);
        html_response(NO_HEAD_HTML, false)
    }

    async fn upstream_asset(
        State(state): State<Arc<UpstreamState>>,
        headers: HeaderMap,
    ) -> Response {
        state.record(&headers);
        Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/octet-stream")
            .header("x-asset", "yes")
            .body(Body::from(vec![0u8, 1, 2, 3, 255]))
            .unwrap()
    }

    async fn upstream_fallback(State(state): State<Arc<UpstreamState>>) -> &'static str {
        state.hits.fetch_add(1, Ordering::SeqCst);
        "proxied"
    }

    async fn upstream_redirect_same() -> Response {
        Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, "/asset")
            .body(Body::empty())
            .unwrap()
    }

    async fn upstream_redirect_cross() -> Response {
        Response::builder()
            .status(StatusCode::FOUND)
            .header(header::LOCATION, "http://127.0.0.1:9/cross-origin")
            .body(Body::empty())
            .unwrap()
    }

    async fn upstream_not_modified(
        State(state): State<Arc<UpstreamState>>,
        headers: HeaderMap,
    ) -> Response {
        state.record(&headers);
        Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header("content-security-policy", "default-src 'none'")
            .header("x-frame-options", "DENY")
            .header("etag", "\"cached\"")
            .body(Body::empty())
            .unwrap()
    }

    async fn upstream_echo(method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
        let value = json!({
            "method": method.as_str(),
            "path": uri.path(),
            "query": uri.query().unwrap_or_default(),
            "body": String::from_utf8_lossy(&body),
            "xCustom": header_string(&headers, "x-custom"),
            "cookie": header_string(&headers, "cookie"),
            "origin": header_string(&headers, "origin"),
            "host": header_string(&headers, "host"),
            "acceptEncoding": header_string(&headers, "accept-encoding"),
            "engineToken": header_string(&headers, "x-engine-token"),
        });
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-upstream", "preserved")
            .header("set-cookie", "upstream=1; Path=/; HttpOnly")
            .header("access-control-allow-origin", "*")
            .body(Body::from(value.to_string()))
            .unwrap()
    }

    fn header_string(headers: &HeaderMap, name: &str) -> String {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    }

    async fn upstream_cors() -> Response {
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header("access-control-allow-origin", "*")
            .header("access-control-allow-credentials", "true")
            .body(Body::from("{}"))
            .unwrap()
    }

    async fn upstream_socket(ws: axum::extract::ws::WebSocketUpgrade) -> Response {
        ws.on_upgrade(|mut socket| async move {
            while let Some(Ok(message)) = socket.recv().await {
                if socket.send(message).await.is_err() {
                    break;
                }
            }
        })
    }

    async fn start_upstream() -> (String, Arc<UpstreamState>) {
        let state = Arc::new(UpstreamState::default());
        let app = Router::new()
            .route("/", get(upstream_root))
            .route("/upper", get(upstream_upper))
            .route("/nohead", get(upstream_no_head))
            .route("/asset", get(upstream_asset))
            .route("/cached", get(upstream_not_modified))
            .route("/redirect-same", get(upstream_redirect_same))
            .route("/redirect-cross", get(upstream_redirect_cross))
            .route("/echo", axum::routing::any(upstream_echo))
            .route("/cors", get(upstream_cors))
            .route("/socket", get(upstream_socket))
            .route("/events", get(upstream_events))
            .fallback(upstream_fallback)
            .with_state(Arc::clone(&state));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{address}"), state)
    }

    async fn start_test_gateway(target: &str) -> (GatewayHandle, mpsc::Receiver<GatewayMessage>) {
        let (tx, rx) = mpsc::channel(16);
        let handle = start_gateway(
            GatewayConfig {
                ingest_token: INGEST_TOKEN.into(),
                recorder_token: RECORDER_TOKEN.into(),
                preview_target: target.into(),
                values_mode: Arc::new(AtomicBool::new(false)),
                adapter_scripts: Vec::new(),
            },
            tx,
        )
        .await
        .unwrap();
        (handle, rx)
    }

    fn test_client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(0)
            .build()
            .unwrap()
    }

    fn expected_injection(token: &str) -> String {
        format!(
            "<script>window.__ENGINE_RECORDER__={{\"token\":\"{token}\",\"events\":\"/_engine/events\",\"values\":false,\"config\":\"/_engine/config\",\"adapters\":[]}};</script><script src=\"/_engine/recorder.js\"></script>"
        )
    }

    #[tokio::test]
    async fn preview_injects_recorder_and_strips_frame_headers() {
        let (upstream_url, upstream) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;

        let response = test_client()
            .get(&handle.preview_url)
            .header("traceparent", DOCUMENTED_TRACE)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let headers = response.headers().clone();
        assert!(headers.get("content-security-policy").is_none());
        assert!(headers.get("x-frame-options").is_none());
        assert!(headers.get("content-encoding").is_none());

        let body = response.bytes().await.unwrap();
        let text = String::from_utf8(body.to_vec()).unwrap();
        let injection = expected_injection(RECORDER_TOKEN);
        let injected_at = text.find(&injection).expect("recorder injection is absent");
        let head_end = text
            .to_ascii_lowercase()
            .find("</head>")
            .expect("head close is absent");
        assert!(injected_at < head_end);
        let content_length = headers
            .get("content-length")
            .unwrap()
            .to_str()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(content_length, body.len());

        let forwarded = upstream.traceparent.lock().unwrap().clone();
        assert_eq!(
            forwarded, None,
            "a browser-supplied traceparent must not be trusted or forwarded"
        );
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_adds_traceparent_only_from_the_origin_bound_trace_prefix() {
        let (upstream_url, upstream) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;
        let traceparent = "00-0123456789abcdef0123456789abcdef-0123456789abcdef-01";
        let path = format!("/_engine/trace/{traceparent}/asset");
        let response = test_client()
            .get(format!(
                "{}{path}",
                handle.preview_url.trim_end_matches('/')
            ))
            .header("traceparent", DOCUMENTED_TRACE)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let forwarded = upstream.traceparent.lock().unwrap().clone();
        assert_eq!(forwarded.as_deref(), Some(traceparent));
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_keeps_trace_context_on_same_origin_redirects_only() {
        let (upstream_url, upstream) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;
        let traceparent = "00-0123456789abcdef0123456789abcdef-0123456789abcdef-01";
        let base = handle.preview_url.trim_end_matches('/').to_owned();

        let response = test_client()
            .get(format!("{base}/_engine/trace/{traceparent}/redirect-same"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 302);
        let location = response
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(
            location,
            format!("{base}/_engine/trace/{traceparent}/asset"),
            "same-origin redirects must retain the trace prefix"
        );
        let follow = test_client().get(&location).send().await.unwrap();
        assert_eq!(follow.status().as_u16(), 200);
        let forwarded = upstream.traceparent.lock().unwrap().clone();
        assert_eq!(forwarded.as_deref(), Some(traceparent));

        let response = test_client()
            .get(format!("{base}/_engine/trace/{traceparent}/redirect-cross"))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 302);
        let location = response
            .headers()
            .get(header::LOCATION)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert_eq!(location, "http://127.0.0.1:9/cross-origin");
        assert!(
            !location.contains("_engine/trace"),
            "cross-origin redirects must not carry the trace prefix"
        );
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_injects_for_uppercase_head_and_no_head() {
        let (upstream_url, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;
        let client = test_client();
        let injection = expected_injection(RECORDER_TOKEN);

        let upper = client
            .get(format!("{}upper", handle.preview_url))
            .send()
            .await
            .unwrap();
        let text = String::from_utf8(upper.bytes().await.unwrap().to_vec()).unwrap();
        let injected_at = text
            .find(&injection)
            .expect("uppercase injection is absent");
        let head_end = text
            .find("</HEAD>")
            .expect("uppercase head close is absent");
        assert!(injected_at < head_end);

        let no_head = client
            .get(format!("{}nohead", handle.preview_url))
            .send()
            .await
            .unwrap();
        let text = String::from_utf8(no_head.bytes().await.unwrap().to_vec()).unwrap();
        assert!(text.starts_with(&injection));
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_serves_non_html_unchanged() {
        let (upstream_url, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;

        let response = test_client()
            .get(format!("{}asset", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert_eq!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap(),
            "application/octet-stream"
        );
        assert_eq!(
            response.headers().get("x-asset").unwrap().to_str().unwrap(),
            "yes"
        );
        let body = response.bytes().await.unwrap();
        assert_eq!(body.as_ref(), &[0u8, 1, 2, 3, 255][..]);
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_strips_security_headers_on_a_cached_html_304() {
        let (upstream_url, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;

        let response = test_client()
            .get(format!("{}cached", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 304);
        assert!(
            response.headers().get("content-security-policy").is_none(),
            "cached HTML revalidation reopened CSP"
        );
        assert!(
            response.headers().get("x-frame-options").is_none(),
            "cached HTML revalidation reopened X-Frame-Options"
        );
        assert_eq!(response.headers().get("etag").unwrap(), "\"cached\"");
        assert!(response.bytes().await.unwrap().is_empty());
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_returns_502_when_upstream_is_unreachable() {
        let held = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = held.local_addr().unwrap();
        let target = format!("http://{address}");
        let (handle, _rx) = start_test_gateway(&target).await;
        drop(held);

        let response = test_client().get(&handle.preview_url).send().await.unwrap();
        assert_eq!(response.status().as_u16(), 502);
        assert!(!response.bytes().await.unwrap().is_empty());
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_reserves_engine_paths() {
        let (upstream_url, upstream) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;

        let status = test_client()
            .get(format!("{}_engine/unknown", handle.preview_url))
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status.as_u16(), 404);
        assert_eq!(upstream.hits.load(Ordering::SeqCst), 0);
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn recorder_script_is_served() {
        let (upstream_url, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&upstream_url).await;

        let response = test_client()
            .get(format!("{}_engine/recorder.js", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status().as_u16(), 200);
        assert!(
            response
                .headers()
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("text/javascript")
        );
        let body = response.bytes().await.unwrap();
        assert!(
            String::from_utf8(body.to_vec())
                .unwrap()
                .contains("__ENGINE_RECORDER__")
        );
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn browser_events_require_token_and_forward_json() {
        let (handle, mut rx) = start_test_gateway(UNUSED_TARGET).await;
        let client = test_client();
        let url = format!("{}_engine/events", handle.preview_url);
        let payload = json!({
            "type": "action_started",
            "trace_id": "0123456789abcdef0123456789abcdef"
        });

        let missing = client.post(&url).json(&payload).send().await.unwrap();
        assert_eq!(missing.status().as_u16(), 401);
        let wrong = client
            .post(&url)
            .header("x-engine-token", "wrong")
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status().as_u16(), 401);
        let malformed = client
            .post(&url)
            .header("x-engine-token", RECORDER_TOKEN)
            .body("{")
            .send()
            .await
            .unwrap();
        assert_eq!(malformed.status().as_u16(), 400);
        assert!(rx.try_recv().is_err());

        let accepted = client
            .post(&url)
            .header("x-engine-token", RECORDER_TOKEN)
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status().as_u16(), 204);
        let message = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match message {
            GatewayMessage::BrowserEvent(value) => assert_eq!(value, payload),
            other => panic!("unexpected gateway message: {other:?}"),
        }
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn otlp_requires_bearer_token_and_rejects_malformed_json() {
        let (handle, mut rx) = start_test_gateway(UNUSED_TARGET).await;
        let client = test_client();
        let url = format!("{}/v1/traces", handle.ingest_url);
        let payload = json!({"resourceSpans": []});

        let missing = client.post(&url).json(&payload).send().await.unwrap();
        assert_eq!(missing.status().as_u16(), 401);
        let wrong = client
            .post(&url)
            .bearer_auth("wrong")
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status().as_u16(), 401);
        let malformed = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .body("{")
            .send()
            .await
            .unwrap();
        assert_eq!(malformed.status().as_u16(), 400);
        assert!(rx.try_recv().is_err());

        let accepted = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .json(&payload)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status().as_u16(), 200);
        let body = accepted.bytes().await.unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(body.as_ref()).unwrap(),
            json!({})
        );
        let message = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match message {
            GatewayMessage::OtlpJson(value) => assert_eq!(value, payload),
            other => panic!("unexpected gateway message: {other:?}"),
        }
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_forwards_post_bodies_and_all_methods_and_preserves_headers() {
        let (target, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&target).await;
        let client = test_client();
        let preview_origin = handle.preview_url.trim_end_matches('/').to_owned();

        for method in [
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ] {
            let url = format!("{}echo?q=1", handle.preview_url);
            let mut request = client
                .request(method.clone(), url)
                .header("x-custom", "kept")
                .header("cookie", "session=abc")
                .header("x-engine-token", "must-not-leak")
                .header("origin", &preview_origin)
                .header("content-type", "text/plain");
            if method != Method::HEAD {
                request = request.body("payload-body");
            }
            let response = request.send().await.unwrap();
            assert_eq!(response.status(), StatusCode::OK, "{method}");
            assert_eq!(response.headers().get("x-upstream").unwrap(), "preserved");
            assert!(
                response
                    .headers()
                    .get("access-control-allow-origin")
                    .is_none()
            );
            if method != Method::HEAD {
                let value: Value = response.json().await.unwrap();
                assert_eq!(value["method"], method.as_str());
                assert_eq!(value["path"], "/echo");
                assert_eq!(value["query"], "q=1");
                assert_eq!(value["body"], "payload-body");
                assert_eq!(value["xCustom"], "kept");
                assert_eq!(value["cookie"], "session=abc");
                assert_eq!(
                    value["origin"], target,
                    "same-origin app sees its own origin"
                );
                assert_eq!(
                    value["engineToken"], "",
                    "engine token must never reach the app"
                );
                assert_eq!(value["acceptEncoding"], "identity");
                assert_ne!(value["host"], preview_origin);
            }
        }
    }

    async fn upstream_events() -> Response {
        let stream = futures_util::stream::unfold(0u8, |sent| async move {
            if sent >= 3 {
                return None;
            }
            if sent > 0 {
                tokio::time::sleep(Duration::from_millis(1500)).await;
            }
            let chunk = Bytes::from(format!("data: event-{sent}\n\n"));
            Some((Ok::<_, std::convert::Infallible>(chunk), sent + 1))
        });
        Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from_stream(stream))
            .unwrap()
    }

    #[tokio::test]
    async fn preview_streams_server_sent_events_as_they_arrive() {
        let (target, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&target).await;
        let client = test_client();
        let began = std::time::Instant::now();
        let mut response = client
            .get(format!("{}events", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let first = timeout(Duration::from_secs(1), response.chunk())
            .await
            .expect("the first event arrives before the stream ends")
            .unwrap()
            .expect("first chunk");
        assert_eq!(&first[..], b"data: event-0\n\n");
        assert!(began.elapsed() < Duration::from_millis(1400));
        let mut rest = Vec::new();
        while let Some(chunk) = response.chunk().await.unwrap() {
            rest.extend_from_slice(&chunk);
        }
        assert_eq!(rest, b"data: event-1\n\ndata: event-2\n\n");
    }

    #[tokio::test]
    async fn preview_forwards_websocket_frames_bidirectionally() {
        let (target, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&target).await;
        let ws_url = format!(
            "{}socket",
            handle.preview_url.replacen("http://", "ws://", 1)
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(ws_url).await.unwrap();
        socket
            .send(tokio_tungstenite::tungstenite::Message::Text(
                "hello hmr".into(),
            ))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("websocket reply timed out")
            .expect("websocket stream ended")
            .expect("websocket error");
        assert_eq!(
            reply,
            tokio_tungstenite::tungstenite::Message::Text("hello hmr".into())
        );
        socket.close(None).await.unwrap();
    }

    #[tokio::test]
    async fn preview_rejects_non_loopback_host_and_cross_site_origin_and_denies_cors() {
        let (target, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&target).await;
        let client = test_client();

        let host_attack = client
            .get(&handle.preview_url)
            .header("host", "rebind.example")
            .send()
            .await
            .unwrap();
        assert_eq!(host_attack.status(), StatusCode::FORBIDDEN);
        assert!(
            host_attack
                .headers()
                .get("access-control-allow-origin")
                .is_none()
        );

        let origin_attack = client
            .post(format!("{}echo", handle.preview_url))
            .header("origin", "http://evil.example")
            .body("cross-site")
            .send()
            .await
            .unwrap();
        assert_eq!(origin_attack.status(), StatusCode::FORBIDDEN);
        assert!(
            origin_attack
                .headers()
                .get("access-control-allow-origin")
                .is_none()
        );

        let cors = client
            .get(format!("{}cors", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(cors.status(), StatusCode::OK);
        assert!(cors.headers().get("access-control-allow-origin").is_none());
        assert!(
            cors.headers()
                .get("access-control-allow-credentials")
                .is_none()
        );

        let ingest_host = client
            .post(format!("{}/v1/traces", handle.ingest_url))
            .header("authorization", format!("Bearer {INGEST_TOKEN}"))
            .header("host", "rebind.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(ingest_host.status(), StatusCode::FORBIDDEN);

        let ingest_origin = client
            .post(format!("{}/v1/traces", handle.ingest_url))
            .header("authorization", format!("Bearer {INGEST_TOKEN}"))
            .header("origin", "http://evil.example")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(ingest_origin.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn preview_reports_recorder_injection_status_for_head_missing_head_and_non_html() {
        let (target, _) = start_upstream().await;
        let (handle, _rx) = start_test_gateway(&target).await;
        let client = test_client();
        assert_eq!(handle.recorder_injection(), None);

        client.get(&handle.preview_url).send().await.unwrap();
        assert_eq!(
            handle.recorder_injection(),
            Some(RecorderInjection::Injected)
        );

        client
            .get(format!("{}nohead", handle.preview_url))
            .send()
            .await
            .unwrap();
        assert_eq!(
            handle.recorder_injection(),
            Some(RecorderInjection::MissingHead)
        );

        client
            .get(format!("{}asset", handle.preview_url))
            .header("accept", "text/html")
            .send()
            .await
            .unwrap();
        assert_eq!(
            handle.recorder_injection(),
            Some(RecorderInjection::NonHtml)
        );
    }

    #[tokio::test]
    async fn preview_reports_failed_injection_when_upstream_is_unreachable() {
        let (handle, _rx) = start_test_gateway(UNUSED_TARGET).await;
        let response = test_client().get(&handle.preview_url).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(handle.recorder_injection(), Some(RecorderInjection::Failed));
    }

    #[tokio::test]
    async fn gateway_accepts_explicit_loopback_default_port() {
        let (tx, _rx) = mpsc::channel(1);
        let handle = start_gateway(
            GatewayConfig {
                ingest_token: INGEST_TOKEN.into(),
                recorder_token: RECORDER_TOKEN.into(),
                preview_target: "http://127.0.0.1:80".into(),
                values_mode: Arc::new(AtomicBool::new(false)),
                adapter_scripts: Vec::new(),
            },
            tx,
        )
        .await
        .unwrap();
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn gateway_rejects_non_loopback_target() {
        for target in [
            "http://example.com:8080",
            "https://127.0.0.1:8080",
            "http://192.168.1.10:8080",
            "http://127.0.0.1:8080/path",
            "http://localhost",
            "http://user:pass@127.0.0.1:8080",
            "http://127.0.0.1:0",
        ] {
            let (tx, _rx) = mpsc::channel(1);
            let result = start_gateway(
                GatewayConfig {
                    ingest_token: INGEST_TOKEN.into(),
                    recorder_token: RECORDER_TOKEN.into(),
                    preview_target: target.into(),
                    values_mode: Arc::new(AtomicBool::new(false)),
                    adapter_scripts: Vec::new(),
                },
                tx,
            )
            .await;
            match result {
                Ok(handle) => {
                    handle.shutdown().await.unwrap();
                    panic!("target {target} was accepted");
                }
                Err(GatewayError::InvalidTarget(_)) => {}
                Err(error) => panic!("target {target} failed unexpectedly: {error}"),
            }
        }
    }

    #[tokio::test]
    async fn otlp_accepts_protobuf_and_rejects_malformed_protobuf_or_media_type() {
        let (handle, mut rx) = start_test_gateway(UNUSED_TARGET).await;
        let client = test_client();
        let url = format!("{}/v1/traces", handle.ingest_url);
        let request = ExportTraceServiceRequest::default();
        let body = request.encode_to_vec();

        let accepted = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .header(header::CONTENT_TYPE, "application/x-protobuf")
            .body(body.clone())
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status().as_u16(), 200);
        assert_eq!(
            accepted.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/x-protobuf"
        );
        let response =
            ExportTraceServiceResponse::decode(accepted.bytes().await.unwrap().as_ref()).unwrap();
        assert_eq!(response, ExportTraceServiceResponse::default());
        let message = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match message {
            GatewayMessage::OtlpJson(value) => {
                assert_eq!(value, json!({"resourceSpans": []}));
            }
            other => panic!("unexpected gateway message: {other:?}"),
        }

        let malformed = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .header(header::CONTENT_TYPE, "application/x-protobuf")
            .body(vec![0xff_u8])
            .send()
            .await
            .unwrap();
        assert_eq!(malformed.status().as_u16(), 400);
        let unsupported = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .header(header::CONTENT_TYPE, "text/plain")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(unsupported.status().as_u16(), 415);
        let oversized = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .header(header::CONTENT_TYPE, "application/json")
            .body(vec![b' '; 8 * 1024 * 1024 + 1])
            .send()
            .await
            .unwrap();
        assert_eq!(oversized.status().as_u16(), 413);
        assert!(rx.try_recv().is_err());
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn agent_hello_requires_auth_and_validates_the_handshake() {
        let (handle, mut rx) = start_test_gateway(UNUSED_TARGET).await;
        let client = test_client();
        let url = format!("{}/v1/agent/hello", handle.ingest_url);
        let hello = json!({
            "agentId": "engine-jvm",
            "agentVersion": "0.1.0",
            "protocolVersion": 1,
            "pid": 42,
            "attributes": {"vendor": "engine"}
        });
        assert_eq!(
            client
                .post(&url)
                .json(&hello)
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            401
        );
        assert_eq!(
            client
                .post(&url)
                .bearer_auth(INGEST_TOKEN)
                .body("{")
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            400
        );
        let unsupported = json!({
            "agentId": "engine-jvm",
            "agentVersion": "0.1.0",
            "protocolVersion": 2
        });
        assert_eq!(
            client
                .post(&url)
                .bearer_auth(INGEST_TOKEN)
                .json(&unsupported)
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            400
        );
        let accepted = client
            .post(&url)
            .bearer_auth(INGEST_TOKEN)
            .json(&hello)
            .send()
            .await
            .unwrap();
        assert_eq!(accepted.status().as_u16(), 200);
        assert_eq!(
            client
                .post(&url)
                .bearer_auth(INGEST_TOKEN)
                .json(&hello)
                .send()
                .await
                .unwrap()
                .status()
                .as_u16(),
            429
        );
        let message = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match message {
            GatewayMessage::AgentHello(hello) => {
                assert_eq!(hello.agent_id, "engine-jvm");
                assert_eq!(hello.agent_version, "0.1.0");
                assert_eq!(hello.protocol_version, AGENT_PROTOCOL_VERSION);
                assert_eq!(hello.pid, Some(42));
            }
            other => panic!("unexpected gateway message: {other:?}"),
        }
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn otlp_grpc_requires_token_and_enforces_loopback_authority() {
        let (handle, mut rx) = start_test_gateway(UNUSED_TARGET).await;
        let mut client = TraceServiceClient::connect(handle.otlp_grpc_url.clone())
            .await
            .unwrap();
        let mut request = tonic::Request::new(ExportTraceServiceRequest::default());
        request.metadata_mut().insert(
            "authorization",
            format!("Bearer {INGEST_TOKEN}").parse().unwrap(),
        );
        let response = client.export(request).await.unwrap();
        assert_eq!(response.into_inner(), ExportTraceServiceResponse::default());
        let message = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .unwrap()
            .unwrap();
        match message {
            GatewayMessage::OtlpJson(value) => assert_eq!(value, json!({"resourceSpans": []})),
            other => panic!("unexpected gateway message: {other:?}"),
        }

        let missing = client
            .export(ExportTraceServiceRequest::default())
            .await
            .unwrap_err();
        assert_eq!(missing.code(), tonic::Code::Unauthenticated);
        let wrong = client
            .export({
                let mut request = tonic::Request::new(ExportTraceServiceRequest::default());
                request
                    .metadata_mut()
                    .insert("authorization", "Bearer wrong".parse().unwrap());
                request
            })
            .await
            .unwrap_err();
        assert_eq!(wrong.code(), tonic::Code::Unauthenticated);

        let channel = tonic::transport::Channel::from_shared(handle.otlp_grpc_url.clone())
            .unwrap()
            .connect()
            .await
            .unwrap();
        let mut mixed = TraceServiceClient::new(channel);
        let mut request = tonic::Request::new(ExportTraceServiceRequest::default());
        request.metadata_mut().insert(
            "authorization",
            format!("Bearer {INGEST_TOKEN}").parse().unwrap(),
        );
        request
            .metadata_mut()
            .insert("origin", "http://evil.example".parse().unwrap());
        assert!(mixed.export(request).await.is_err());
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_reports_values_mode_and_config_endpoint_updates() {
        let (target, _state) = start_upstream().await;
        let (tx, _rx) = mpsc::channel(4);
        let values_mode = Arc::new(AtomicBool::new(false));
        let handle = start_gateway(
            GatewayConfig {
                ingest_token: INGEST_TOKEN.into(),
                recorder_token: RECORDER_TOKEN.into(),
                preview_target: target,
                values_mode: Arc::clone(&values_mode),
                adapter_scripts: Vec::new(),
            },
            tx,
        )
        .await
        .unwrap();
        let client = test_client();
        let html = client
            .get(&handle.preview_url)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains("\"values\":false"), "{html}");
        assert!(html.contains("\"config\":\"/_engine/config\""), "{html}");

        let config_url = format!("{}_engine/config", handle.preview_url);
        let unauthorized = client.get(&config_url).send().await.unwrap();
        assert_eq!(unauthorized.status().as_u16(), 401);
        let config = client
            .get(&config_url)
            .header("x-engine-token", RECORDER_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(config.status().as_u16(), 200);
        assert_eq!(
            config.json::<Value>().await.unwrap(),
            json!({"valuesMode": false})
        );

        values_mode.store(true, Ordering::SeqCst);
        let config = client
            .get(&config_url)
            .header("x-engine-token", RECORDER_TOKEN)
            .send()
            .await
            .unwrap();
        assert_eq!(
            config.json::<Value>().await.unwrap(),
            json!({"valuesMode": true})
        );
        let html = client
            .get(&handle.preview_url)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(html.contains("\"values\":true"), "{html}");
        handle.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preview_appends_adapter_scripts_after_the_recorder_and_exposes_ids() {
        let (target, _state) = start_upstream().await;
        let (tx, _rx) = mpsc::channel(4);
        let handle = start_gateway(
            GatewayConfig {
                ingest_token: INGEST_TOKEN.into(),
                recorder_token: RECORDER_TOKEN.into(),
                preview_target: target,
                values_mode: Arc::new(AtomicBool::new(false)),
                adapter_scripts: vec![PreviewScript {
                    id: "react".to_owned(),
                    version: "0.1.0".to_owned(),
                    source: "window.__REACT_PROBE__ = true;".to_owned(),
                }],
            },
            tx,
        )
        .await
        .unwrap();
        let html = test_client()
            .get(&handle.preview_url)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert!(
            html.contains("\"adapters\":[{\"id\":\"react\",\"version\":\"0.1.0\"}]"),
            "{html}"
        );
        let recorder = html.find("/_engine/recorder.js").expect("recorder script");
        let probe = html.find("window.__REACT_PROBE__").expect("adapter script");
        assert!(recorder < probe, "adapter script must follow the recorder");
        handle.shutdown().await.unwrap();
    }
}
