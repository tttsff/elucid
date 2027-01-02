use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message, split_settings_csv,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_MESSAGE_CHARS: usize = 4000;

pub struct RocketChatAdapter {
    client: reqwest::Client,
    base: String,
    user_id: String,
    auth_token: String,
    rooms: Vec<String>,
}

impl RocketChatAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let base = settings
            .get("server_url")
            .ok_or_else(|| "Rocket.Chat requires a server URL".to_owned())?
            .trim_end_matches('/')
            .to_owned();
        let user_id = settings
            .get("user_id")
            .ok_or_else(|| "Rocket.Chat requires a user ID".to_owned())?
            .to_owned();
        let auth_token = settings
            .get("auth_token")
            .ok_or_else(|| "Rocket.Chat requires an auth token".to_owned())?
            .to_owned();
        let rooms = split_settings_csv(settings.get("room_ids"));
        if rooms.is_empty() {
            return Err("Rocket.Chat requires at least one room ID".to_owned());
        }
        Ok(Self {
            client: client()?,
            base,
            user_id,
            auth_token,
            rooms,
        })
    }

    fn auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder
            .header("X-Auth-Token", &self.auth_token)
            .header("X-User-Id", &self.user_id)
    }

    async fn download_image(&self, url: &str) -> Option<crate::InboundAttachment> {
        let response = self
            .auth(self.client.get(url))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let (bytes, mime) = read_limited(response, crate::MAX_IMAGE_BYTES).await.ok()?;
        attachment_from_bytes("rocketchat-image", &mime, &bytes)
    }

    async fn poll_room(
        &self,
        room_id: &str,
        initialized: &mut bool,
        seen: &mut VecDeque<String>,
        events: &UnboundedSender<AdapterEvent>,
    ) -> Result<(), String> {
        let response = self
            .auth(self.client.get(format!(
                "{}/api/v1/channels.messages?roomId={}&count=50",
                self.base,
                url::form_urlencoded::byte_serialize(room_id.as_bytes()).collect::<String>()
            )))
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!("Rocket.Chat returned {}", response.status()));
        }
        let body: Value = response.json().await.map_err(http_error)?;
        if body.get("success").and_then(Value::as_bool) == Some(false) {
            let error = body
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(format!("Rocket.Chat error: {error}"));
        }
        let messages = body
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut ordered = messages;
        ordered.reverse();
        if !*initialized {
            *initialized = true;
            for message in &ordered {
                if let Some(id) = message.get("_id").and_then(Value::as_str) {
                    seen.push_back(id.to_owned());
                }
            }
            return Ok(());
        }
        for message in ordered {
            let id = message
                .get("_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if id.is_empty() || seen.iter().any(|seen_id| seen_id == &id) {
                continue;
            }
            seen.push_back(id.clone());
            while seen.len() > 500 {
                seen.pop_front();
            }
            let sender_id = message
                .pointer("/u/_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            if sender_id == self.user_id {
                continue;
            }
            if message.get("t").and_then(Value::as_str).is_some() {
                continue;
            }
            let text = message
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let mut attachments = Vec::new();
            if let Some(items) = message.get("attachments").and_then(Value::as_array) {
                for item in items.iter().take(4) {
                    let Some(url) = item
                        .get("image_url")
                        .or_else(|| item.get("title_link_download"))
                        .and_then(Value::as_str)
                    else {
                        continue;
                    };
                    let absolute = if url.starts_with("http") {
                        url.to_owned()
                    } else {
                        format!(
                            "{}{}",
                            self.base,
                            if url.starts_with('/') { "" } else { "/" }
                        ) + url
                    };
                    if let Some(attachment) = self.download_image(&absolute).await {
                        attachments.push(attachment);
                    }
                }
            }
            if text.is_empty() && attachments.is_empty() {
                continue;
            }
            let sender_name = message
                .pointer("/u/username")
                .and_then(Value::as_str)
                .unwrap_or(sender_id)
                .to_owned();
            let _ = events.send(AdapterEvent::Message(InboundMessage {
                platform: "rocketchat".to_owned(),
                conversation_id: room_id.to_owned(),
                conversation_label: format!("Rocket.Chat {room_id}"),
                sender_id: sender_id.to_owned(),
                sender_name,
                message_id: id,
                text,
                attachments,
            }));
        }
        Ok(())
    }

    async fn run_inner(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let mut initialized: HashMap<String, bool> = HashMap::new();
        let mut seen: HashMap<String, VecDeque<String>> = HashMap::new();
        let mut connected = false;
        loop {
            if events.is_closed() {
                return Ok(());
            }
            for room in &self.rooms {
                let init = initialized.entry(room.clone()).or_insert(false);
                let recent = seen.entry(room.clone()).or_default();
                self.poll_room(room, init, recent, events).await?;
            }
            if !connected {
                connected = true;
                let _ = events.send(AdapterEvent::Connected("Rocket.Chat rooms".to_owned()));
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    }
}

impl MessagingAdapter for RocketChatAdapter {
    fn platform(&self) -> &'static str {
        "rocketchat"
    }

    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut backoff = Duration::from_secs(1);
            loop {
                if events.is_closed() {
                    break;
                }
                match self.run_inner(&events).await {
                    Ok(()) => {
                        let _ = events.send(AdapterEvent::Disconnected(None));
                    }
                    Err(error) => {
                        let _ = events.send(AdapterEvent::Disconnected(Some(redact_error(error))));
                    }
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            }
        })
    }

    fn send(&self, message: OutboundMessage) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            for chunk in split_message(&message.text, MAX_MESSAGE_CHARS) {
                let response = self
                    .auth(
                        self.client
                            .post(format!("{}/api/v1/chat.postMessage", self.base)),
                    )
                    .json(&json!({ "roomId": message.conversation_id, "text": chunk }))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!("Rocket.Chat post returned {}", response.status()));
                }
                let body: Value = response
                    .json()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if body.get("success").and_then(Value::as_bool) == Some(false) {
                    let error = body
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error");
                    return Err(redact_error(format!("Rocket.Chat post failed: {error}")));
                }
            }
            Ok(())
        })
    }
}
