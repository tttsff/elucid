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

const MAX_MESSAGE_CHARS: usize = 3900;

pub struct SlackAdapter {
    client: reqwest::Client,
    base: String,
    app_token: String,
    bot_token: String,
}

impl SlackAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let app_token = settings
            .get("app_token")
            .ok_or_else(|| "Slack requires an app-level token".to_owned())?
            .to_owned();
        let bot_token = settings
            .get("bot_token")
            .ok_or_else(|| "Slack requires a bot token".to_owned())?
            .to_owned();
        let base = settings
            .get("api_base")
            .unwrap_or("https://slack.com/api")
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            client: client()?,
            base,
            app_token,
            bot_token,
        })
    }

    async fn open_connection(&self) -> Result<String, String> {
        let response = self
            .client
            .post(format!("{}/apps.connections.open", self.base))
            .header("Authorization", format!("Bearer {}", self.app_token))
            .header("Content-Type", "application/x-www-form-urlencoded")
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!(
                "Slack apps.connections.open returned {}",
                response.status()
            ));
        }
        let body: Value = response.json().await.map_err(http_error)?;
        if body.get("ok").and_then(Value::as_bool) != Some(true) {
            let error = body
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown_error");
            return Err(format!("Slack Socket Mode open failed: {error}"));
        }
        body.get("url")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "Slack Socket Mode returned no url".to_owned())
    }

    async fn bot_user_id(&self) -> Option<String> {
        let response = self
            .client
            .post(format!("{}/auth.test", self.base))
            .header("Authorization", format!("Bearer {}", self.bot_token))
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .ok()?;
        let body: Value = response.json().await.ok()?;
        body.get("user_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    async fn download_file(
        &self,
        url: &str,
        name: &str,
        mime: &str,
    ) -> Option<crate::InboundAttachment> {
        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Bearer {}", self.bot_token))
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

    async fn message_from_event(
        &self,
        event: &Value,
        self_user_id: Option<&str>,
    ) -> Option<InboundMessage> {
        if event.get("type").and_then(Value::as_str) != Some("message") {
            return None;
        }
        if event.get("bot_id").is_some()
            || event.get("subtype").is_some_and(|subtype| {
                !matches!(
                    subtype.as_str(),
                    Some("file_share") | Some("thread_broadcast")
                )
            })
        {
            return None;
        }
        let user_id = event.get("user").and_then(Value::as_str)?.to_owned();
        if self_user_id == Some(user_id.as_str()) {
            return None;
        }
        let channel = event.get("channel").and_then(Value::as_str)?.to_owned();
        let channel_type = event
            .get("channel_type")
            .and_then(Value::as_str)
            .unwrap_or("channel");
        let raw_text = event.get("text").and_then(Value::as_str).unwrap_or("");
        let (text, mentioned) = clean_slack_text(raw_text);
        let is_dm = channel_type == "im";
        if !is_dm && !mentioned {
            return None;
        }
        let mut attachments = Vec::new();
        if let Some(files) = event.get("files").and_then(Value::as_array) {
            for file in files.iter().take(4) {
                let mime = file.get("mimetype").and_then(Value::as_str).unwrap_or("");
                if !mime.starts_with("image/") {
                    continue;
                }
                let Some(url) = file
                    .get("url_private_download")
                    .or_else(|| file.get("url_private"))
                    .and_then(Value::as_str)
                else {
                    continue;
                };
                let name = file
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("slack-image");
                if let Some(attachment) = self.download_file(url, name, mime).await {
                    attachments.push(attachment);
                }
            }
        }
        if text.is_empty() && attachments.is_empty() {
            return None;
        }
        let sender_name = event
            .get("username")
            .and_then(Value::as_str)
            .unwrap_or(&user_id)
            .to_owned();
        Some(InboundMessage {
            platform: "slack".to_owned(),
            conversation_id: channel.clone(),
            conversation_label: if is_dm {
                format!("Slack DM {channel}")
            } else {
                format!("Slack {channel}")
            },
            sender_id: user_id,
            sender_name,
            message_id: event
                .get("ts")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            text,
            attachments,
        })
    }

    async fn connect_and_run(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let url = self.open_connection().await?;
        let self_user_id = self.bot_user_id().await;
        let (ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|error| error.to_string())?;
        let (mut sink, mut stream) = ws.split();
        let mut connected = false;
        loop {
            let Some(incoming) = stream.next().await else {
                return Err("Slack Socket Mode closed".to_owned());
            };
            let message = incoming.map_err(|error| error.to_string())?;
            let text = match message {
                Message::Text(text) => text.to_string(),
                Message::Close(_) => return Err("Slack Socket Mode closed".to_owned()),
                _ => continue,
            };
            let payload: Value = match serde_json::from_str(&text) {
                Ok(payload) => payload,
                Err(_) => continue,
            };
            if let Some(envelope_id) = payload.get("envelope_id").and_then(Value::as_str) {
                let ack = json!({ "envelope_id": envelope_id });
                let _ = sink.send(Message::Text(ack.to_string().into())).await;
            }
            match payload.get("type").and_then(Value::as_str).unwrap_or("") {
                "hello" => {
                    if !connected {
                        connected = true;
                        let _ =
                            events.send(AdapterEvent::Connected("Slack Socket Mode".to_owned()));
                    }
                }
                "events_api" => {
                    if let Some(event) = payload.pointer("/payload/event")
                        && let Some(inbound) = self
                            .message_from_event(event, self_user_id.as_deref())
                            .await
                    {
                        let _ = events.send(AdapterEvent::Message(inbound));
                    }
                }
                "interactive" => {
                    let action = payload.pointer("/payload/actions/0").and_then(|action| {
                        let value = action
                            .get("action_id")
                            .or_else(|| action.get("value"))?
                            .as_str()?
                            .to_owned();
                        let sender_id = payload
                            .pointer("/payload/user/id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let sender_name = payload
                            .pointer("/payload/user/username")
                            .or_else(|| payload.pointer("/payload/user/name"))
                            .and_then(Value::as_str)
                            .unwrap_or("Slack user")
                            .to_owned();
                        let conversation_id = payload
                            .pointer("/payload/channel/id")
                            .or_else(|| payload.pointer("/payload/container/channel_id"))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let action_id = payload
                            .get("envelope_id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        Some(InboundAction {
                            platform: "slack".to_owned(),
                            conversation_id,
                            sender_id,
                            sender_name,
                            action_id,
                            value,
                        })
                    });
                    if let Some(action) = action {
                        let _ = events.send(AdapterEvent::Action(action));
                    }
                }
                "disconnect" => return Err("Slack requested disconnect".to_owned()),
                "ping" => {
                    let _ = sink
                        .send(Message::Text(json!({ "type": "pong" }).to_string().into()))
                        .await;
                }
                _ => {}
            }
        }
    }
}

pub fn clean_slack_text(raw: &str) -> (String, bool) {
    let mut mentioned = false;
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        let Some(end) = tail.find('>') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let inside = &tail[..end];
        if inside.starts_with('@') {
            mentioned = true;
        } else if let Some((_, label)) = inside.split_once('|') {
            out.push_str(label);
        } else {
            out.push_str(inside);
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    let cleaned = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_owned();
    (cleaned, mentioned)
}

impl MessagingAdapter for SlackAdapter {
    fn platform(&self) -> &'static str {
        "slack"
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
                    "channel": message.conversation_id,
                    "text": chunk,
                    "mrkdwn": true,
                    "unfurl_links": false,
                    "unfurl_media": false
                });
                if let Some(reply_to) = &message.reply_to {
                    body["thread_ts"] = json!(reply_to);
                }
                if index + 1 == total && !message.buttons.is_empty() {
                    let elements = message
                        .buttons
                        .iter()
                        .filter(|button| button.value.len() <= 255)
                        .map(|button| {
                            json!({
                                "type": "button",
                                "text": { "type": "plain_text", "text": crate::truncate_chars(&button.label, 75) },
                                "action_id": button.value,
                                "style": if button.label.to_ascii_lowercase().contains("deny") { "danger" } else { "primary" }
                            })
                        })
                        .collect::<Vec<_>>();
                    if !elements.is_empty() {
                        body["blocks"] = json!([
                            { "type": "section", "text": { "type": "mrkdwn", "text": crate::truncate_chars(&chunk, 2900) } },
                            { "type": "actions", "elements": elements }
                        ]);
                    }
                }
                let response = self
                    .client
                    .post(format!("{}/chat.postMessage", self.base))
                    .header("Authorization", format!("Bearer {}", self.bot_token))
                    .json(&body)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!(
                        "Slack chat.postMessage returned {}",
                        response.status()
                    ));
                }
                let payload: Value = response
                    .json()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if payload.get("ok").and_then(Value::as_bool) != Some(true) {
                    let error = payload
                        .get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown_error");
                    return Err(redact_error(format!(
                        "Slack chat.postMessage failed: {error}"
                    )));
                }
            }
            Ok(())
        })
    }
}
