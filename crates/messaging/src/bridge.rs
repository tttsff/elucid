use crate::http::{attachment_from_bytes, client, http_error};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message,
};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_MESSAGE_CHARS: usize = 16000;

struct BridgeShared {
    token: String,
    outbound_url: Option<String>,
    client: reqwest::Client,
    events: Mutex<Option<UnboundedSender<AdapterEvent>>>,
    outbox: Mutex<VecDeque<OutboundMessage>>,
}

pub struct BridgeAdapter {
    port: u16,
    shared: Arc<BridgeShared>,
}

impl BridgeAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let port = settings
            .get("listen_port")
            .unwrap_or("3919")
            .parse::<u16>()
            .map_err(|_| "bridge listen_port must be a number".to_owned())?;
        if port == 0 {
            return Err("bridge listen_port must be greater than zero".to_owned());
        }
        let token = settings
            .get("token")
            .ok_or_else(|| "Bridge requires a token".to_owned())?
            .to_owned();
        Ok(Self {
            port,
            shared: Arc::new(BridgeShared {
                token,
                outbound_url: settings.get("outbound_url").map(str::to_owned),
                client: client()?,
                events: Mutex::new(None),
                outbox: Mutex::new(VecDeque::new()),
            }),
        })
    }
}

fn authorized(shared: &BridgeShared, headers: &HeaderMap) -> bool {
    let expected = shared.token.as_bytes();
    let supplied = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .or_else(|| {
            headers
                .get("x-elucid-token")
                .and_then(|value| value.to_str().ok())
        });
    let Some(supplied) = supplied else {
        return false;
    };
    constant_time_eq(supplied.as_bytes(), expected)
}

fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right) {
        diff |= a ^ b;
    }
    diff == 0
}

#[derive(Deserialize)]
struct BridgeInbound {
    #[serde(default)]
    conversation_id: Option<String>,
    #[serde(default)]
    sender_id: Option<String>,
    #[serde(default)]
    sender_name: Option<String>,
    #[serde(default)]
    message_id: Option<String>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    images: Vec<String>,
}

async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "service": "elucid-bridge" }))
}

async fn inbound(
    State(shared): State<Arc<BridgeShared>>,
    headers: HeaderMap,
    Json(input): Json<BridgeInbound>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&shared, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        );
    }
    let mut attachments = Vec::new();
    for (index, data_url) in input.images.iter().take(4).enumerate() {
        let Some((header, body)) = data_url.split_once(',') else {
            continue;
        };
        let Some(meta) = header.strip_prefix("data:") else {
            continue;
        };
        if !meta.contains(";base64") {
            continue;
        }
        let mime = meta.split(';').next().unwrap_or("");
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(body) else {
            continue;
        };
        if let Some(attachment) =
            attachment_from_bytes(&format!("bridge-image-{index}"), mime, &bytes)
        {
            attachments.push(attachment);
        }
    }
    let text = input.text.trim().to_owned();
    if text.is_empty() && attachments.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "empty message" })),
        );
    }
    let sender = shared.events.lock().ok().and_then(|guard| guard.clone());
    let Some(sender) = sender else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "bridge is not running" })),
        );
    };
    let message = InboundMessage {
        platform: "bridge".to_owned(),
        conversation_id: input
            .conversation_id
            .unwrap_or_else(|| "default".to_owned()),
        conversation_label: "Bridge chat".to_owned(),
        sender_id: input.sender_id.unwrap_or_else(|| "bridge".to_owned()),
        sender_name: input
            .sender_name
            .unwrap_or_else(|| "Bridge user".to_owned()),
        message_id: input
            .message_id
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()),
        text,
        attachments,
    };
    let _ = sender.send(AdapterEvent::Message(message));
    (StatusCode::OK, Json(json!({ "ok": true })))
}

async fn outbox(
    State(shared): State<Arc<BridgeShared>>,
    headers: HeaderMap,
) -> (StatusCode, Json<Value>) {
    if !authorized(&shared, &headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "unauthorized" })),
        );
    }
    let messages = shared
        .outbox
        .lock()
        .ok()
        .map(|mut queue| queue.drain(..).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|message| {
            json!({
                "conversationId": message.conversation_id,
                "text": message.text,
                "replyTo": message.reply_to,
                "buttons": message.buttons.into_iter().map(|button| json!({
                    "value": button.value,
                    "label": button.label,
                })).collect::<Vec<_>>()
            })
        })
        .collect::<Vec<_>>();
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "messages": messages })),
    )
}

impl MessagingAdapter for BridgeAdapter {
    fn platform(&self) -> &'static str {
        "bridge"
    }

    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Ok(mut guard) = self.shared.events.lock() {
                *guard = Some(events.clone());
            }
            let app = Router::new()
                .route("/health", get(health))
                .route("/v1/message", post(inbound))
                .route("/v1/outbox", get(outbox))
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024))
                .with_state(Arc::clone(&self.shared));
            let mut backoff = Duration::from_secs(1);
            loop {
                if events.is_closed() {
                    break;
                }
                let address = std::net::SocketAddr::from(([127, 0, 0, 1], self.port));
                match tokio::net::TcpListener::bind(address).await {
                    Ok(listener) => {
                        let _ = events.send(AdapterEvent::Connected(format!(
                            "Bridge listening on http://127.0.0.1:{}",
                            self.port
                        )));
                        backoff = Duration::from_secs(1);
                        if let Err(error) = axum::serve(listener, app.clone()).await {
                            let _ =
                                events.send(AdapterEvent::Disconnected(Some(redact_error(error))));
                        } else {
                            let _ = events.send(AdapterEvent::Disconnected(None));
                        }
                    }
                    Err(error) => {
                        let _ = events.send(AdapterEvent::Disconnected(Some(format!(
                            "Bridge could not listen on 127.0.0.1:{}: {error}",
                            self.port
                        ))));
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        })
    }

    fn send(&self, message: OutboundMessage) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if let Some(url) = &self.shared.outbound_url {
                for chunk in split_message(&message.text, MAX_MESSAGE_CHARS) {
                    let response = self
                        .shared
                        .client
                        .post(url)
                        .json(&json!({
                            "conversationId": message.conversation_id,
                            "text": chunk,
                            "replyTo": message.reply_to,
                            "buttons": message.buttons.iter().map(|button| json!({
                                "value": button.value,
                                "label": button.label,
                            })).collect::<Vec<_>>(),
                        }))
                        .timeout(Duration::from_secs(30))
                        .send()
                        .await
                        .map_err(|error| redact_error(http_error(error)))?;
                    if !response.status().is_success() {
                        return Err(format!(
                            "bridge outbound webhook returned {}",
                            response.status()
                        ));
                    }
                }
                return Ok(());
            }
            if let Ok(mut queue) = self.shared.outbox.lock() {
                queue.push_back(message);
                while queue.len() > 200 {
                    queue.pop_front();
                }
            }
            Ok(())
        })
    }
}
