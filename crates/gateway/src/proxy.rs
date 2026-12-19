use crate::{GatewayMessage, RECORDER_JS, RecorderInjection};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::ws::{Message as AxumMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const HOP_BY_HOP_HEADERS: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

const REMOVED_HTML_HEADERS: &[&str] = &[
    "content-security-policy",
    "content-security-policy-report-only",
    "content-encoding",
    "content-length",
    "x-frame-options",
];

const MAX_REQUEST_BODY: usize = 64 * 1024 * 1024;
const TRACE_PREFIX: &str = "/_engine/trace/";
const TRACEPARENT_HEADER: &str = "traceparent";
type UpstreamSocket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Clone)]
pub(crate) struct PreviewState {
    pub(crate) client: reqwest::Client,
    pub(crate) target_origin: Arc<RwLock<String>>,
    pub(crate) recorder_token: Arc<str>,
    pub(crate) tx: mpsc::Sender<GatewayMessage>,
    pub(crate) allowed_hosts: Arc<Vec<String>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
    pub(crate) recorder_injection: Arc<Mutex<Option<RecorderInjection>>>,
    pub(crate) values_mode: Arc<AtomicBool>,
    pub(crate) adapter_scripts: Arc<Vec<crate::PreviewScript>>,
}

pub(crate) fn router(state: PreviewState) -> Router {
    Router::new()
        .route("/_engine/recorder.js", get(recorder_js))
        .route("/_engine/events", post(receive_event))
        .route("/_engine/config", get(receive_config))
        .fallback(proxy_fallback)
        .with_state(state)
}

async fn recorder_js(State(state): State<PreviewState>, headers: HeaderMap) -> Response {
    if !crate::request_origin_allowed(&headers, &state.allowed_hosts, &state.allowed_origins) {
        return denied();
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(RECORDER_JS))
        .expect("static recorder script response is valid")
}

async fn receive_config(State(state): State<PreviewState>, headers: HeaderMap) -> Response {
    if !crate::request_origin_allowed(&headers, &state.allowed_hosts, &state.allowed_origins) {
        return denied();
    }
    let authorized = headers
        .get("x-engine-token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|token| crate::constant_time_eq(token, state.recorder_token.as_ref()));
    if !authorized {
        return text(StatusCode::UNAUTHORIZED, "unauthorized", None);
    }
    let values_mode = state.values_mode.load(Ordering::Relaxed);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(
            serde_json::json!({"valuesMode": values_mode}).to_string(),
        ))
        .expect("static values config response is valid")
}

async fn receive_event(
    State(state): State<PreviewState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !crate::request_origin_allowed(&headers, &state.allowed_hosts, &state.allowed_origins) {
        return denied();
    }
    let authorized = headers
        .get("x-engine-token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|token| crate::constant_time_eq(token, state.recorder_token.as_ref()));
    if !authorized {
        return text(StatusCode::UNAUTHORIZED, "unauthorized", None);
    }

    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body.as_ref()) else {
        return text(StatusCode::BAD_REQUEST, "invalid JSON", None);
    };
    if state
        .tx
        .send(GatewayMessage::BrowserEvent(value))
        .await
        .is_err()
    {
        return text(
            StatusCode::SERVICE_UNAVAILABLE,
            "engine evidence channel is closed",
            None,
        );
    }

    Response::builder()
        .status(StatusCode::NO_CONTENT)
        .body(Body::empty())
        .expect("empty 204 response is valid")
}

async fn proxy_fallback(State(state): State<PreviewState>, request: Request) -> Response {
    if !crate::request_origin_allowed(
        request.headers(),
        &state.allowed_hosts,
        &state.allowed_origins,
    ) {
        return denied();
    }
    let path = request.uri().path();
    let raw_path_and_query = request
        .uri()
        .path_and_query()
        .map(|path_and_query| path_and_query.as_str())
        .unwrap_or("/")
        .to_owned();
    let trace_request = split_trace_path(&raw_path_and_query);
    if trace_request.is_none() && (path == "/_engine" || path.starts_with("/_engine/")) {
        return text(StatusCode::NOT_FOUND, "not found", None);
    }
    if is_websocket_upgrade(request.headers()) {
        if trace_request.is_some() {
            return text(StatusCode::NOT_FOUND, "not found", None);
        }
        return proxy_websocket(state, request).await;
    }

    let (parts, body) = request.into_parts();
    let method = parts.method;
    let uri = parts.uri;
    let headers = parts.headers;
    let body = match axum::body::to_bytes(body, MAX_REQUEST_BODY).await {
        Ok(body) => body,
        Err(_) => {
            return text(
                StatusCode::PAYLOAD_TOO_LARGE,
                "request body too large",
                None,
            );
        }
    };
    let (traceparent, path_and_query) = match trace_request {
        Some((traceparent, path_and_query)) => (Some(traceparent), path_and_query),
        None => (
            None,
            uri.path_and_query()
                .map(|path_and_query| path_and_query.as_str())
                .unwrap_or("/")
                .to_owned(),
        ),
    };
    let target = current_target(&state);
    let upstream_url = format!("{target}{path_and_query}");
    let upstream_headers = request_headers(
        &headers,
        &target,
        &state.allowed_origins,
        traceparent.as_deref(),
    );

    let mut request = state
        .client
        .request(method.clone(), upstream_url)
        .headers(upstream_headers);
    if !body.is_empty() {
        request = request.body(body);
    }
    let upstream = match request.send().await {
        Ok(response) => response,
        Err(_) => {
            set_injection(&state, RecorderInjection::Failed);
            return bad_gateway();
        }
    };
    let status = upstream.status();
    let response_headers = upstream.headers().clone();
    let is_html = is_html_response(&response_headers, status);
    let document_request = is_document_request(&method, &headers);
    let encoded = response_headers
        .get(header::CONTENT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| !value.eq_ignore_ascii_case("identity"));
    let injectable = is_html && method != Method::HEAD && !encoded;

    let outgoing_body = if injectable {
        let body = match upstream.bytes().await {
            Ok(body) => body,
            Err(_) => {
                set_injection(&state, RecorderInjection::Failed);
                return bad_gateway();
            }
        };
        let values_mode = state.values_mode.load(Ordering::Relaxed);
        let (injected, outcome) = inject_recorder(
            &body,
            &state.recorder_token,
            values_mode,
            &state.adapter_scripts,
        );
        set_injection(&state, outcome);
        injected
    } else {
        let body = match upstream.bytes().await {
            Ok(body) => body,
            Err(_) => {
                if document_request {
                    set_injection(&state, RecorderInjection::Failed);
                }
                return bad_gateway();
            }
        };
        if !is_html && document_request {
            set_injection(&state, RecorderInjection::NonHtml);
        } else if is_html && encoded && document_request {
            // We could not inject into a compressed body; keep it decodable by the browser.
            set_injection(&state, RecorderInjection::Failed);
        }
        body.to_vec()
    };

    // A 304 for an HTML document updates the cached header set without
    // re-fetching the body. Keep the preview-origin header sanitization on
    // that path too, otherwise CSP/X-Frame-Options can be reintroduced and
    // block the recorder already embedded in the cached body.
    let strip_html_headers = is_html || status == StatusCode::NOT_MODIFIED;
    let listed = connection_header_names(&response_headers);
    let mut outgoing_headers = HeaderMap::new();
    for (name, value) in response_headers.iter() {
        if is_hop_by_hop(name) || listed.contains(name.as_str()) {
            continue;
        }
        if strip_html_headers && REMOVED_HTML_HEADERS.contains(&name.as_str()) {
            if encoded && (name == header::CONTENT_ENCODING || name == header::CONTENT_LENGTH) {
                // The body was not decoded or rewritten, so its encoding stays intact.
            } else {
                continue;
            }
        }
        if name.as_str().starts_with("access-control-") {
            continue;
        }
        outgoing_headers.append(name.clone(), value.clone());
    }
    if let Some(preview_origin) = state.allowed_origins.first()
        && let Some(location) = outgoing_headers.get(header::LOCATION).cloned()
        && let Ok(location) = location.to_str()
        && let Some(rewritten) =
            rewrite_location(location, &target, preview_origin, traceparent.as_deref())
        && let Ok(value) = HeaderValue::from_str(&rewritten)
    {
        outgoing_headers.insert(header::LOCATION, value);
    }
    if injectable {
        let content_length = HeaderValue::from_str(&outgoing_body.len().to_string())
            .expect("content length is a valid header value");
        outgoing_headers.insert(header::CONTENT_LENGTH, content_length);
    }

    let mut outgoing = Response::new(Body::from(outgoing_body));
    *outgoing.status_mut() = status;
    *outgoing.headers_mut() = outgoing_headers;
    outgoing
}

async fn proxy_websocket(state: PreviewState, request: Request) -> Response {
    let (mut parts, _body) = request.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &state).await {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let offered_protocols = parts
        .headers
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|protocol| !protocol.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let target = current_target(&state);
    let target_authority = target.strip_prefix("http://").unwrap_or(target.as_str());
    let path_and_query = parts
        .uri
        .path_and_query()
        .map(|path_and_query| path_and_query.as_str())
        .unwrap_or("/");
    let upstream_url = format!("ws://{target_authority}{path_and_query}");
    let mut upstream_request = match upstream_url.as_str().into_client_request() {
        Ok(request) => request,
        Err(_) => return bad_gateway(),
    };
    for (name, value) in parts.headers.iter() {
        if is_hop_by_hop(name)
            || matches!(
                name.as_str(),
                "host"
                    | "sec-websocket-key"
                    | "sec-websocket-version"
                    | "sec-websocket-extensions"
                    | "x-engine-token"
                    | "upgrade"
                    | "connection"
            )
        {
            continue;
        }
        if name == "origin" {
            if let Ok(value) = HeaderValue::from_str(&target) {
                upstream_request.headers_mut().insert(header::ORIGIN, value);
            }
            continue;
        }
        if name == "referer" {
            if let Some(rewritten) = value
                .to_str()
                .ok()
                .and_then(|referer| rewrite_referer(referer, &target, &state.allowed_origins))
                .and_then(|referer| HeaderValue::from_str(&referer).ok())
            {
                upstream_request
                    .headers_mut()
                    .insert(header::REFERER, rewritten);
            }
            continue;
        }
        upstream_request
            .headers_mut()
            .append(name.clone(), value.clone());
    }
    let (upstream, upstream_response) =
        match tokio_tungstenite::connect_async(upstream_request).await {
            Ok(pair) => pair,
            Err(_) => return bad_gateway(),
        };
    if let Some(protocol) = upstream_response
        .headers()
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
    {
        if !offered_protocols
            .iter()
            .any(|offered| offered.eq_ignore_ascii_case(&protocol))
        {
            return bad_gateway();
        }
        return upgrade
            .protocols([protocol])
            .on_upgrade(move |client| bridge_websocket(client, upstream));
    }
    upgrade.on_upgrade(move |client| bridge_websocket(client, upstream))
}

async fn bridge_websocket(mut client: WebSocket, mut upstream: UpstreamSocket) {
    loop {
        tokio::select! {
            message = client.recv() => {
                match message {
                    Some(Ok(AxumMessage::Text(text))) => {
                        if upstream.send(WsMessage::Text(text.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(AxumMessage::Binary(bytes))) => {
                        if upstream.send(WsMessage::Binary(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(AxumMessage::Ping(bytes))) => {
                        if upstream.send(WsMessage::Ping(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(AxumMessage::Pong(bytes))) => {
                        if upstream.send(WsMessage::Pong(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(AxumMessage::Close(_))) | None => {
                        let _ = upstream.send(WsMessage::Close(None)).await;
                        break;
                    }
                    Some(Err(_)) => break,
                }
            }
            message = upstream.next() => {
                match message {
                    Some(Ok(WsMessage::Text(text))) => {
                        if client.send(AxumMessage::Text(text.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(WsMessage::Binary(bytes))) => {
                        if client.send(AxumMessage::Binary(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(WsMessage::Ping(bytes))) => {
                        if client.send(AxumMessage::Ping(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(WsMessage::Pong(bytes))) => {
                        if client.send(AxumMessage::Pong(bytes.to_vec().into())).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(WsMessage::Close(_))) | None => {
                        let _ = client.send(AxumMessage::Close(None)).await;
                        break;
                    }
                    Some(Ok(WsMessage::Frame(_))) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}

fn current_target(state: &PreviewState) -> String {
    state
        .target_origin
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
}

fn request_headers(
    headers: &HeaderMap,
    target: &str,
    allowed_origins: &[String],
    traceparent: Option<&str>,
) -> HeaderMap {
    let listed = connection_header_names(headers);
    let mut outgoing = HeaderMap::new();
    for (name, value) in headers.iter() {
        if is_hop_by_hop(name) || listed.contains(name.as_str()) {
            continue;
        }
        if matches!(
            name.as_str(),
            "host"
                | "content-length"
                | "accept-encoding"
                | "x-engine-token"
                | "traceparent"
                | "tracestate"
        ) {
            continue;
        }
        if name == "origin" {
            if let Ok(value) = HeaderValue::from_str(target) {
                outgoing.insert(header::ORIGIN, value);
            }
            continue;
        }
        if name == "referer" {
            if let Some(rewritten) = value
                .to_str()
                .ok()
                .and_then(|referer| rewrite_referer(referer, target, allowed_origins))
                .and_then(|referer| HeaderValue::from_str(&referer).ok())
            {
                outgoing.insert(header::REFERER, rewritten);
            }
            continue;
        }
        outgoing.append(name.clone(), value.clone());
    }
    outgoing.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    if let Some(value) = traceparent
        && let Ok(value) = HeaderValue::from_str(value)
    {
        outgoing.insert(HeaderName::from_static(TRACEPARENT_HEADER), value);
    }
    outgoing
}

fn split_trace_path(path_and_query: &str) -> Option<(String, String)> {
    let rest = path_and_query.strip_prefix(TRACE_PREFIX)?;
    let (traceparent, remainder) = rest.split_once('/')?;
    if !valid_traceparent(traceparent) {
        return None;
    }
    Some((traceparent.to_owned(), format!("/{remainder}")))
}

fn valid_traceparent(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 55
        && value.starts_with("00-")
        && bytes[3..35].iter().all(u8::is_ascii_hexdigit)
        && bytes[35] == b'-'
        && bytes[36..52].iter().all(u8::is_ascii_hexdigit)
        && bytes[52] == b'-'
        && bytes[53..55].iter().all(u8::is_ascii_hexdigit)
        && !bytes[3..35].iter().all(|byte| *byte == b'0')
        && !bytes[36..52].iter().all(|byte| *byte == b'0')
}

fn rewrite_referer(referer: &str, target: &str, allowed_origins: &[String]) -> Option<String> {
    let url = url::Url::parse(referer).ok()?;
    let origin = url.origin().ascii_serialization();
    if !allowed_origins
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&origin))
    {
        return None;
    }
    let target = url::Url::parse(target).ok()?;
    let mut rewritten = target;
    rewritten.set_path(url.path());
    rewritten.set_query(url.query());
    rewritten.set_fragment(url.fragment());
    Some(rewritten.to_string())
}

fn rewrite_location(
    location: &str,
    target: &str,
    preview_origin: &str,
    traceparent: Option<&str>,
) -> Option<String> {
    let target = url::Url::parse(target).ok()?;
    let resolved = target.join(location).ok()?;
    let preview = url::Url::parse(preview_origin).ok()?;
    let target_origin = target.origin().ascii_serialization();
    let resolved_origin = resolved.origin().ascii_serialization();
    let preview_origin = preview.origin().ascii_serialization();
    if resolved_origin != target_origin && resolved_origin != preview_origin {
        return None;
    }
    let mut rewritten = preview;
    let prefix = traceparent.map_or_else(String::new, |traceparent| {
        format!("{TRACE_PREFIX}{traceparent}")
    });
    let path = resolved.path();
    let rewritten_path = if path.starts_with(TRACE_PREFIX) {
        path.to_owned()
    } else {
        format!("{prefix}{path}")
    };
    rewritten.set_path(&rewritten_path);
    rewritten.set_query(resolved.query());
    rewritten.set_fragment(resolved.fragment());
    Some(rewritten.to_string())
}

fn connection_header_names(headers: &HeaderMap) -> HashSet<String> {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

fn is_hop_by_hop(name: &HeaderName) -> bool {
    HOP_BY_HOP_HEADERS.contains(&name.as_str())
}

fn is_html_response(headers: &HeaderMap, status: StatusCode) -> bool {
    if status == StatusCode::NO_CONTENT
        || status == StatusCode::NOT_MODIFIED
        || (100..200).contains(&status.as_u16())
    {
        return false;
    }
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/html"))
}

fn is_document_request(method: &Method, headers: &HeaderMap) -> bool {
    if !matches!(*method, Method::GET | Method::HEAD) {
        return false;
    }
    if headers
        .get("sec-fetch-mode")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|mode| mode.eq_ignore_ascii_case("navigate"))
    {
        return true;
    }
    if let Some(destination) = headers
        .get("sec-fetch-dest")
        .and_then(|value| value.to_str().ok())
    {
        return matches!(destination, "document" | "iframe" | "frame");
    }
    headers
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| accept.to_ascii_lowercase().contains("text/html"))
}

fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    let upgrade = headers
        .get(header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let connection = connection_header_names(headers).contains("upgrade");
    upgrade && connection && headers.contains_key("sec-websocket-key")
}

fn escape_inline_script(source: &str) -> String {
    let lower = source.to_ascii_lowercase();
    let needle = "</script";
    let mut escaped = String::with_capacity(source.len());
    let mut copied_until = 0;
    let mut search_from = 0;
    while let Some(relative) = lower[search_from..].find(needle) {
        let found = search_from + relative;
        escaped.push_str(&source[copied_until..found]);
        escaped.push_str("<\\/script");
        copied_until = found + needle.len();
        search_from = copied_until;
    }
    escaped.push_str(&source[copied_until..]);
    escaped
}

fn inject_recorder(
    body: &[u8],
    token: &str,
    values_mode: bool,
    scripts: &[crate::PreviewScript],
) -> (Vec<u8>, RecorderInjection) {
    let adapters = scripts
        .iter()
        .map(|script| serde_json::json!({"id": script.id, "version": script.version}))
        .collect::<Vec<_>>();
    let adapters_json = serde_json::to_string(&adapters)
        .unwrap_or_else(|_| "[]".to_owned())
        .replace('<', "\\u003c");
    let token_json = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".to_owned());
    let mut injection = format!(
        "<script>window.__ENGINE_RECORDER__={{\"token\":{token_json},\"events\":\"/_engine/events\",\"values\":{values_mode},\"config\":\"/_engine/config\",\"adapters\":{adapters_json}}};</script><script src=\"/_engine/recorder.js\"></script>"
    );
    for script in scripts {
        injection.push_str("<script>");
        injection.push_str(&escape_inline_script(&script.source));
        injection.push_str("</script>");
    }
    let injection = injection.into_bytes();

    match find_head_close(body) {
        Some(index) => {
            let mut output = Vec::with_capacity(body.len() + injection.len());
            output.extend_from_slice(&body[..index]);
            output.extend_from_slice(&injection);
            output.extend_from_slice(&body[index..]);
            (output, RecorderInjection::Injected)
        }
        None => {
            let mut output = injection;
            output.extend_from_slice(body);
            (output, RecorderInjection::MissingHead)
        }
    }
}

fn find_head_close(body: &[u8]) -> Option<usize> {
    const NEEDLE: &[u8] = b"</head>";
    body.windows(NEEDLE.len()).position(|window| {
        window
            .iter()
            .zip(NEEDLE)
            .all(|(left, right)| left.eq_ignore_ascii_case(right))
    })
}

fn set_injection(state: &PreviewState, outcome: RecorderInjection) {
    *state
        .recorder_injection
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(outcome);
}

fn denied() -> Response {
    text(StatusCode::FORBIDDEN, "forbidden", None)
}

fn bad_gateway() -> Response {
    text(
        StatusCode::BAD_GATEWAY,
        "engine preview could not reach the target application",
        None,
    )
}

fn text(status: StatusCode, message: &'static str, allow: Option<&'static str>) -> Response {
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8");
    if let Some(allow) = allow {
        builder = builder.header(header::ALLOW, allow);
    }
    builder
        .body(Body::from(message))
        .expect("static text response is valid")
}
