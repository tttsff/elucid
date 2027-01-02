use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundAction, InboundMessage, MessagingAdapter, OutboundMessage,
    PlatformSettings, redact_error, split_message,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::Message;

const MAX_MESSAGE_CHARS: usize = 2000;
const INTENTS: u32 = 1 | (1 << 9) | (1 << 12) | (1 << 15);

pub struct DiscordAdapter {
    client: reqwest::Client,
    base: String,
    token: String,
}

impl DiscordAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let token = settings
            .get("bot_token")
            .ok_or_else(|| "Discord requires a bot token".to_owned())?
            .to_owned();
        if token.chars().any(char::is_whitespace) {
            return Err("Discord bot token contains whitespace".to_owned());
        }
        let base = settings
            .get("api_base")
            .unwrap_or("https://discord.com/api/v10")
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            client: client()?,
            base,
            token,
        })
    }

    async fn gateway_url(&self) -> Result<String, String> {
        let response = self
            .client
            .get(format!("{}/gateway/bot", self.base))
            .header("Authorization", format!("Bot {}", self.token))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!(
                "Discord gateway lookup returned {}",
                response.status()
            ));
        }
        let body: Value = response.json().await.map_err(http_error)?;
        body.get("url")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "Discord gateway lookup returned no url".to_owned())
    }

    async fn download_attachment(
        &self,
        url: &str,
        name: &str,
        mime: &str,
    ) -> Option<crate::InboundAttachment> {
        let response = self
            .client
            .get(url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let (bytes, downloaded_mime) = read_limited(response, crate::MAX_IMAGE_BYTES).await.ok()?;
        attachment_from_bytes(
            name,
            if downloaded_mime.is_empty() {
                mime
            } else {
                &downloaded_mime
            },
            &bytes,
        )
    }

    async fn message_from_create(
        &self,
        data: &Value,
        self_user_id: Option<&str>,
    ) -> Option<InboundMessage> {
        let author = data.get("author")?;
        if author.get("bot").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let author_id = author.get("id")?.as_str()?.to_owned();
        if self_user_id == Some(author_id.as_str()) {
            return None;
        }
        let channel_id = data.get("channel_id")?.as_str()?.to_owned();
        let is_dm =
            data.get("guild_id").is_none() || data.get("guild_id").is_some_and(Value::is_null);
        let mut text = data
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !is_dm {
            let mentioned = self_user_id.is_some_and(|id| {
                data.get("mentions")
                    .and_then(Value::as_array)
                    .is_some_and(|mentions| {
                        mentions
                            .iter()
                            .any(|m| m.get("id").and_then(Value::as_str) == Some(id))
                    })
                    || text.contains(&format!("<@{id}>"))
                    || text.contains(&format!("<@!{id}>"))
            });
            if !mentioned {
                return None;
            }
            if let Some(id) = self_user_id {
                text = text
                    .replace(&format!("<@{id}>"), "")
                    .replace(&format!("<@!{id}>"), "");
            }
        }
        let text = text.trim().to_owned();
        let mut attachments = Vec::new();
        if let Some(items) = data.get("attachments").and_then(Value::as_array) {
            for item in items.iter().take(4) {
                let Some(url) = item.get("url").and_then(Value::as_str) else {
                    continue;
                };
                let name = item
                    .get("filename")
                    .and_then(Value::as_str)
                    .unwrap_or("discord-file");
                let mime = item
                    .get("content_type")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if !mime.starts_with("image/")
                    && !name.to_ascii_lowercase().ends_with(".png")
                    && !name.to_ascii_lowercase().ends_with(".jpg")
                    && !name.to_ascii_lowercase().ends_with(".jpeg")
                    && !name.to_ascii_lowercase().ends_with(".webp")
                {
                    continue;
                }
                if let Some(attachment) = self.download_attachment(url, name, mime).await {
                    attachments.push(attachment);
                }
            }
        }
        if text.is_empty() && attachments.is_empty() {
            return None;
        }
        let sender_name = author
            .get("global_name")
            .and_then(Value::as_str)
            .or_else(|| author.get("username").and_then(Value::as_str))
            .unwrap_or("Discord user")
            .to_owned();
        let conversation_label = if is_dm {
            format!("Discord DM with {sender_name}")
        } else {
            data.get("guild_id")
                .and_then(Value::as_str)
                .map(|id| format!("Discord #{channel_id} ({id})"))
                .unwrap_or_else(|| format!("Discord #{channel_id}"))
        };
        Some(InboundMessage {
            platform: "discord".to_owned(),
            conversation_id: channel_id,
            conversation_label,
            sender_id: author_id,
            sender_name,
            message_id: data
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            text,
            attachments,
        })
    }

    async fn ack_interaction(&self, interaction_id: &str, token: &str) -> Result<(), String> {
        let response = self
            .client
            .post(format!(
                "{}/interactions/{interaction_id}/{token}/callback",
                self.base
            ))
            .json(&json!({ "type": 6 }))
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!(
                "Discord interaction callback returned {}",
                response.status()
            ));
        }
        Ok(())
    }

    async fn connect_and_run(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let gateway = self.gateway_url().await?;
        let separator = if gateway.contains('?') { '&' } else { '?' };
        let url = format!("{gateway}{separator}v=10&encoding=json");
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| error.to_string())?;
        let (mut sink, mut stream) = ws.split();
        let hello = tokio::time::timeout(Duration::from_secs(15), stream.next())
            .await
            .map_err(|_| "Discord gateway hello timed out".to_owned())?
            .ok_or_else(|| "Discord gateway closed before hello".to_owned())?
            .map_err(|error| error.to_string())?;
        let hello_text = match hello {
            Message::Text(text) => text.to_string(),
            _ => return Err("Discord gateway sent a non-text hello".to_owned()),
        };
        let hello: Value = serde_json::from_str(&hello_text).map_err(|error| error.to_string())?;
        let heartbeat_ms = hello
            .pointer("/d/heartbeat_interval")
            .and_then(Value::as_u64)
            .unwrap_or(41_250)
            .clamp(1_000, 120_000);
        let identify = json!({
            "op": 2,
            "d": {
                "token": self.token,
                "intents": INTENTS,
                "properties": { "os": "linux", "browser": "elucid", "device": "elucid" }
            }
        });
        sink.send(Message::Text(identify.to_string().into()))
            .await
            .map_err(|error| error.to_string())?;
        let mut interval = tokio::time::interval(Duration::from_millis(heartbeat_ms));
        interval.tick().await;
        let mut sequence: Option<u64> = None;
        let mut self_user_id: Option<String> = None;
        let mut connected = false;
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let heartbeat = json!({ "op": 1, "d": sequence });
                    sink.send(Message::Text(heartbeat.to_string().into()))
                        .await
                        .map_err(|error| error.to_string())?;
                }
                incoming = stream.next() => {
                    let Some(incoming) = incoming else {
                        return Err("Discord gateway closed".to_owned());
                    };
                    let message = incoming.map_err(|error| error.to_string())?;
                    let text = match message {
                        Message::Text(text) => text.to_string(),
                        Message::Close(_) => return Err("Discord gateway closed".to_owned()),
                        _ => continue,
                    };
                    let payload: Value = match serde_json::from_str(&text) {
                        Ok(payload) => payload,
                        Err(_) => continue,
                    };
                    if let Some(seq) = payload.get("s").and_then(Value::as_u64) {
                        sequence = Some(seq);
                    }
                    match payload.get("op").and_then(Value::as_u64).unwrap_or(99) {
                        0 => {
                            let kind = payload.get("t").and_then(Value::as_str).unwrap_or("");
                            let data = payload.get("d").cloned().unwrap_or(Value::Null);
                            match kind {
                                "READY" => {
                                    self_user_id = data.pointer("/user/id").and_then(Value::as_str).map(str::to_owned);
                                    let username = data.pointer("/user/username").and_then(Value::as_str).unwrap_or("bot");
                                    if !connected {
                                        connected = true;
                                        let _ = events.send(AdapterEvent::Connected(format!("Discord @{username}")));
                                    }
                                }
                                "MESSAGE_CREATE" => {
                                    if let Some(inbound) = self.message_from_create(&data, self_user_id.as_deref()).await {
                                        let _ = events.send(AdapterEvent::Message(inbound));
                                    }
                                }
                                "INTERACTION_CREATE" => {
                                    let kind = data.get("type").and_then(Value::as_u64).unwrap_or(0);
                                    if kind == 3 {
                                        let id = data.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
                                        let token = data.get("token").and_then(Value::as_str).unwrap_or("").to_owned();
                                        let value = data.pointer("/data/custom_id").and_then(Value::as_str).unwrap_or("").to_owned();
                                        let sender_id = data
                                            .pointer("/member/user/id")
                                            .or_else(|| data.pointer("/user/id"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned();
                                        let sender_name = data
                                            .pointer("/member/user/username")
                                            .or_else(|| data.pointer("/user/username"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("Discord user")
                                            .to_owned();
                                        let conversation_id = data
                                            .get("channel_id")
                                            .or_else(|| data.pointer("/message/channel_id"))
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_owned();
                                        if !id.is_empty() && !token.is_empty() && !value.is_empty() {
                                            let _ = self.ack_interaction(&id, &token).await;
                                            let _ = events.send(AdapterEvent::Action(InboundAction {
                                                platform: "discord".to_owned(),
                                                conversation_id,
                                                sender_id,
                                                sender_name,
                                                action_id: id,
                                                value,
                                            }));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                        1 => {
                            let heartbeat = json!({ "op": 1, "d": sequence });
                            sink.send(Message::Text(heartbeat.to_string().into()))
                                .await
                                .map_err(|error| error.to_string())?;
                        }
                        7 => return Err("Discord requested reconnect".to_owned()),
                        9 => return Err("Discord invalidated the session".to_owned()),
                        _ => {}
                    }
                }
            }
        }
    }
}

impl MessagingAdapter for DiscordAdapter {
    fn platform(&self) -> &'static str {
        "discord"
    }

    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut backoff = Duration::from_secs(1);
            loop {
                if events.is_closed() {
                    break;
                }
                match self.connect_and_run(&events).await {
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
            let chunks = split_message(&message.text, MAX_MESSAGE_CHARS);
            if chunks.is_empty() {
                return Ok(());
            }
            let total = chunks.len();
            for (index, chunk) in chunks.into_iter().enumerate() {
                let mut body = json!({
                    "content": chunk,
                    "allowed_mentions": { "parse": [] }
                });
                if index + 1 == total && !message.buttons.is_empty() {
                    let mut row = Vec::new();
                    for button in message
                        .buttons
                        .iter()
                        .filter(|button| button.value.len() <= 100)
                    {
                        let danger = button.label.to_ascii_lowercase().contains("deny")
                            || button.label.to_ascii_lowercase().contains("stop");
                        row.push(json!({
                            "type": 2,
                            "style": if danger { 4 } else { 1 },
                            "label": crate::truncate_chars(&button.label, 80),
                            "custom_id": button.value
                        }));
                        if row.len() == 5 {
                            break;
                        }
                    }
                    if !row.is_empty() {
                        body["components"] = json!([{ "type": 1, "components": row }]);
                    }
                }
                if index == 0
                    && let Some(reply_to) = &message.reply_to
                {
                    body["message_reference"] = json!({ "message_id": reply_to });
                }
                let response = self
                    .client
                    .post(format!(
                        "{}/channels/{}/messages",
                        self.base, message.conversation_id
                    ))
                    .header("Authorization", format!("Bot {}", self.token))
                    .json(&body)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!("Discord send returned {}", response.status()));
                }
            }
            Ok(())
        })
    }

    fn send_typing<'a>(&'a self, conversation_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let _ = self
                .client
                .post(format!("{}/channels/{conversation_id}/typing", self.base))
                .header("Authorization", format!("Bot {}", self.token))
                .timeout(Duration::from_secs(10))
                .send()
                .await;
            Ok(())
        })
    }
}
