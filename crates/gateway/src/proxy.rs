use crate::{GatewayMessage, RECORDER_JS};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::{get, post};
use std::collections::HashSet;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;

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

#[derive(Clone)]
pub(crate) struct PreviewState {
    pub(crate) client: reqwest::Client,
    pub(crate) target_origin: Arc<RwLock<String>>,
    pub(crate) recorder_token: Arc<str>,
    pub(crate) tx: mpsc::Sender<GatewayMessage>,
}

pub(crate) fn router(state: PreviewState) -> Router {
    Router::new()
        .route("/_engine/recorder.js", get(recorder_js))
        .route("/_engine/events", post(receive_event))
        .fallback(proxy_fallback)
        .with_state(state)
}

async fn recorder_js() -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(RECORDER_JS))
        .expect("static recorder script response is valid")
}

async fn receive_event(
    State(state): State<PreviewState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let authorized = headers
        .get("x-engine-token")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|token| token == state.recorder_token.as_ref());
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

async fn proxy_fallback(
    State(state): State<PreviewState>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let path = uri.path();
    if path == "/_engine" || path.starts_with("/_engine/") {
        return text(StatusCode::NOT_FOUND, "not found", None);
    }
    if method != Method::GET {
        return text(
            StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed",
            Some("GET"),
        );
    }

    let path_and_query = uri
        .path_and_query()
        .map(|path_and_query| path_and_query.as_str())
        .unwrap_or("/");
    let target = state
        .target_origin
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    let upstream_url = format!("{target}{path_and_query}");
    let upstream_headers = request_headers(&headers);

    let upstream = match state
        .client
        .get(upstream_url)
        .headers(upstream_headers)
        .send()
        .await
    {
        Ok(response) => response,
        Err(_) => return bad_gateway(),
    };
    let status = upstream.status();
    let response_headers = upstream.headers().clone();
    let body = match upstream.bytes().await {
        Ok(body) => body,
        Err(_) => return bad_gateway(),
    };

    let is_html = is_html_response(&response_headers, status);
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
            continue;
        }
        outgoing_headers.append(name.clone(), value.clone());
    }

    let outgoing_body = if is_html {
        let injected = inject_recorder(&body, &state.recorder_token);
        let content_length = HeaderValue::from_str(&injected.len().to_string())
            .expect("content length is a valid header value");
        outgoing_headers.insert(header::CONTENT_LENGTH, content_length);
        injected
    } else {
        body.to_vec()
    };

    let mut outgoing = Response::new(Body::from(outgoing_body));
    *outgoing.status_mut() = status;
    *outgoing.headers_mut() = outgoing_headers;
    outgoing
}

fn request_headers(headers: &HeaderMap) -> HeaderMap {
    let listed = connection_header_names(headers);
    let mut outgoing = HeaderMap::new();
    for (name, value) in headers.iter() {
        if is_hop_by_hop(name) || listed.contains(name.as_str()) {
            continue;
        }
        if matches!(
            name.as_str(),
            "host" | "content-length" | "accept-encoding" | "x-engine-token"
        ) {
            continue;
        }
        outgoing.append(name.clone(), value.clone());
    }
    outgoing.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    outgoing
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

fn inject_recorder(body: &[u8], token: &str) -> Vec<u8> {
    let token_json = serde_json::to_string(token).unwrap_or_else(|_| "\"\"".to_owned());
    let injection = format!(
        "<script>window.__ENGINE_RECORDER__={{\"token\":{token_json},\"events\":\"/_engine/events\"}};</script><script src=\"/_engine/recorder.js\"></script>"
    )
    .into_bytes();

    match find_head_close(body) {
        Some(index) => {
            let mut output = Vec::with_capacity(body.len() + injection.len());
            output.extend_from_slice(&body[..index]);
            output.extend_from_slice(&injection);
            output.extend_from_slice(&body[index..]);
            output
        }
        None => {
            let mut output = injection;
            output.extend_from_slice(body);
            output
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
