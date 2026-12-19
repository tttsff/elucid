use crate::GatewayMessage;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::post;
use std::sync::Arc;
use tokio::sync::mpsc;

#[derive(Clone)]
pub(crate) struct IngestState {
    pub(crate) token: Arc<str>,
    pub(crate) tx: mpsc::Sender<GatewayMessage>,
    pub(crate) allowed_hosts: Arc<Vec<String>>,
    pub(crate) allowed_origins: Arc<Vec<String>>,
}

pub(crate) fn router(state: IngestState) -> Router {
    Router::new()
        .route("/v1/traces", post(receive_traces))
        .with_state(state)
}

async fn receive_traces(
    State(state): State<IngestState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !crate::request_origin_allowed(&headers, &state.allowed_hosts, &state.allowed_origins) {
        return text(StatusCode::FORBIDDEN, "forbidden");
    }
    if !authorized_bearer(&headers, state.token.as_ref()) {
        return Response::builder()
            .status(StatusCode::UNAUTHORIZED)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .header(header::WWW_AUTHENTICATE, "Bearer")
            .body(Body::from("unauthorized"))
            .expect("static unauthorized response is valid");
    }

    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body.as_ref()) else {
        return text(StatusCode::BAD_REQUEST, "invalid JSON");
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

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .expect("static OTLP response is valid")
}

fn authorized_bearer(headers: &HeaderMap, expected: &str) -> bool {
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some((scheme, token)) = value.split_once(' ') else {
        return false;
    };
    scheme.eq_ignore_ascii_case("bearer") && token == expected
}

fn text(status: StatusCode, message: &'static str) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(message))
        .expect("static text response is valid")
}
