use crate::{AGENT_PROTOCOL_VERSION, AgentHello, GatewayMessage};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use opentelemetry_proto::tonic::collector::trace::v1::{
    ExportTraceServiceRequest, ExportTraceServiceResponse,
};
use prost::Message;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const MAX_INGEST_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct IngestState {
    pub(crate) token: Arc<str>,
    pub(crate) tx: mpsc::Sender<GatewayMessage>,
    pub(crate) allowed_hosts: Arc<Vec<String>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
    pub(crate) last_hello: Arc<Mutex<Option<Instant>>>,
}

pub(crate) fn router(state: IngestState) -> Router {
    Router::new()
        .route("/v1/traces", post(receive_traces))
        .route("/v1/agent/hello", post(receive_agent_hello))
        .layer(DefaultBodyLimit::max(MAX_INGEST_BODY_BYTES))
        .with_state(state)
}

async fn receive_traces(
    State(state): State<IngestState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(response) = reject_unauthenticated(&headers, &state) {
        return response;
    }

    let media_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "application/json".to_owned());
    let protobuf = match media_type.as_str() {
        "application/json" => false,
        "application/x-protobuf" | "application/protobuf" => true,
        _ => {
            return text(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "expected application/json or application/x-protobuf",
            );
        }
    };

    let value = if protobuf {
        match convert_protobuf(&body) {
            Some(value) => value,
            None => return text(StatusCode::BAD_REQUEST, "invalid OTLP protobuf"),
        }
    } else {
        match serde_json::from_slice::<serde_json::Value>(body.as_ref()) {
            Ok(value) => value,
            Err(_) => return text(StatusCode::BAD_REQUEST, "invalid JSON"),
        }
    };

    if state
        .tx
        .send(GatewayMessage::OtlpJson(value))
        .await
        .is_err()
    {
        return text(
            StatusCode::SERVICE_UNAVAILABLE,
            "engine evidence channel is closed",
        );
    }

    if protobuf {
        let payload = ExportTraceServiceResponse::default().encode_to_vec();
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/x-protobuf")
            .body(Body::from(payload))
            .expect("static OTLP protobuf response is valid")
    } else {
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .expect("static OTLP response is valid")
    }
}

async fn receive_agent_hello(
    State(state): State<IngestState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if let Some(response) = reject_unauthenticated(&headers, &state) {
        return response;
    }
    if body.len() > 16 * 1024 {
        return text(StatusCode::PAYLOAD_TOO_LARGE, "agent hello is too large");
    }
    let hello = match serde_json::from_slice::<AgentHello>(body.as_ref()) {
        Ok(hello) => hello,
        Err(_) => return text(StatusCode::BAD_REQUEST, "invalid agent hello"),
    };
    if hello.agent_id.trim().is_empty() || hello.agent_version.trim().is_empty() {
        return text(StatusCode::BAD_REQUEST, "agent id and version are required");
    }
    if hello.protocol_version != AGENT_PROTOCOL_VERSION {
        return text(
            StatusCode::BAD_REQUEST,
            "unsupported agent protocol version",
        );
    }
    {
        let mut last_hello = state
            .last_hello
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if last_hello.is_some_and(|previous| previous.elapsed() < Duration::from_millis(100)) {
            return text(StatusCode::TOO_MANY_REQUESTS, "agent hello is rate limited");
        }
        *last_hello = Some(Instant::now());
    }
    if state
        .tx
        .send(GatewayMessage::AgentHello(hello))
        .await
        .is_err()
    {
        return text(
            StatusCode::SERVICE_UNAVAILABLE,
            "engine evidence channel is closed",
        );
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("static agent hello response is valid")
}

fn reject_unauthenticated(headers: &HeaderMap, state: &IngestState) -> Option<Response> {
    if !crate::request_origin_allowed(headers, &state.allowed_hosts, &state.allowed_origins) {
        return Some(text(StatusCode::FORBIDDEN, "forbidden"));
    }
    if !authorized_bearer(headers, state.token.as_ref()) {
        return Some(
            Response::builder()
                .status(StatusCode::UNAUTHORIZED)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .header(header::WWW_AUTHENTICATE, "Bearer")
                .body(Body::from("unauthorized"))
                .expect("static unauthorized response is valid"),
        );
    }
    None
}

fn convert_protobuf(body: &[u8]) -> Option<serde_json::Value> {
    let request = ExportTraceServiceRequest::decode(body).ok()?;
    serde_json::to_value(&request).ok()
}

pub(crate) fn authorized_bearer(headers: &HeaderMap, expected: &str) -> bool {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    authorized_bearer_value(value, expected)
}

pub(crate) fn authorized_bearer_value(value: &str, expected: &str) -> bool {
    let Some((scheme, token)) = value.split_once(' ') else {
        return false;
    };
    scheme.eq_ignore_ascii_case("bearer") && crate::constant_time_eq(token, expected)
}

fn text(status: StatusCode, message: &'static str) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(message))
        .expect("static text response is valid")
}
