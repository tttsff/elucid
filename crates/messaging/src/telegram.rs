use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundAction, InboundMessage, MessagingAdapter, OutboundMessage,
    PlatformSettings, redact_error, split_message,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_MESSAGE_CHARS: usize = 4096;

pub struct TelegramAdapter {
    client: reqwest::Client,
    base: String,
    token: String,
}

impl TelegramAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let token = settings
            .get("bot_token")
            .ok_or_else(|| "Telegram requires a bot token".to_owned())?
            .to_owned();
        if token.chars().any(char::is_whitespace) {
            return Err("Telegram bot token contains whitespace".to_owned());
        }
        let base = settings
            .get("api_base")
            .unwrap_or("https://api.telegram.org")
            .trim_end_matches('/')
            .to_owned();
        Ok(Self {
            client: client()?,
            base,
            token,
        })
    }

    fn api_url(&self, method: &str) -> String {
        format!("{}/bot{}/{}", self.base, self.token, method)
    }

    async fn get_file(&self, file_id: &str) -> Result<(Vec<u8>, String), String> {
        let response = self
            .client
            .post(self.api_url("getFile"))
            .json(&json!({ "file_id": file_id }))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!("Telegram getFile returned {}", response.status()));
        }
        let body: Value = response.json().await.map_err(http_error)?;
        let path = body
            .pointer("/result/file_path")
            .and_then(Value::as_str)
            .ok_or_else(|| "Telegram getFile returned no file_path".to_owned())?;
        let url = format!("{}/file/bot{}/{}", self.base, self.token, path);
        let response = self
            .client
            .get(url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!(
                "Telegram file download returned {}",
                response.status()
            ));
        }
        let (bytes, mime) = read_limited(response, crate::MAX_IMAGE_BYTES).await?;
        Ok((bytes, mime))
    }

    async fn message_from_update(&self, message: &Value) -> Option<InboundMessage> {
        let from = message.get("from")?;
        if from.get("is_bot").and_then(Value::as_bool).unwrap_or(false) {
            return None;
        }
        let chat = message.get("chat")?;
        let chat_id = match chat.get("id")? {
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.clone(),
            _ => return None,
        };
        let sender_id = match from.get("id")? {
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.clone(),
            _ => return None,
        };
        let sender_name = from
            .get("username")
            .and_then(Value::as_str)
            .or_else(|| from.get("first_name").and_then(Value::as_str))
            .unwrap_or("Telegram user")
            .to_owned();
        let conversation_label = chat
            .get("title")
            .and_then(Value::as_str)
            .or_else(|| chat.get("username").and_then(Value::as_str))
            .or_else(|| from.get("first_name").and_then(Value::as_str))
            .unwrap_or("Telegram chat")
            .to_owned();
        let text = message
            .get("text")
            .and_then(Value::as_str)
            .or_else(|| message.get("caption").and_then(Value::as_str))
            .unwrap_or("")
            .trim()
            .to_owned();
        let mut attachments = Vec::new();
        if let Some(photo) = message
            .get("photo")
            .and_then(Value::as_array)
            .and_then(|items| items.last())
            .and_then(|item| item.get("file_id"))
            .and_then(Value::as_str)
            && let Ok((bytes, mime)) = self.get_file(photo).await
            && let Some(attachment) = attachment_from_bytes("telegram-photo", &mime, &bytes)
        {
            attachments.push(attachment);
        }
        if attachments.is_empty()
            && let Some(document) = message.get("document")
        {
            let mime = document
                .get("mime_type")
                .and_then(Value::as_str)
                .unwrap_or("");
            let name = document
                .get("file_name")
                .and_then(Value::as_str)
                .unwrap_or("telegram-file");
            if mime.starts_with("image/")
                && let Some(file_id) = document.get("file_id").and_then(Value::as_str)
                && let Ok((bytes, downloaded_mime)) = self.get_file(file_id).await
                && let Some(attachment) = attachment_from_bytes(name, &downloaded_mime, &bytes)
            {
                attachments.push(attachment);
            }
        }
        if text.is_empty() && attachments.is_empty() {
            return None;
        }
        Some(InboundMessage {
            platform: "telegram".to_owned(),
            conversation_id: chat_id,
            conversation_label,
            sender_id,
            sender_name,
            message_id: message
                .get("message_id")
                .and_then(Value::as_i64)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            text,
            attachments,
        })
    }

    fn callback_action(&self, query: &Value) -> Option<InboundAction> {
        let id = query.get("id")?.as_str()?.to_owned();
        let value = query.get("data")?.as_str()?.to_owned();
        let from = query.get("from")?;
        let sender_id = match from.get("id")? {
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.clone(),
            _ => return None,
        };
        let sender_name = from
            .get("username")
            .and_then(Value::as_str)
            .or_else(|| from.get("first_name").and_then(Value::as_str))
            .unwrap_or("Telegram user")
            .to_owned();
        let chat_id = match query
            .pointer("/message/chat/id")
            .or_else(|| query.pointer("/message/chat/id"))?
        {
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.clone(),
            _ => return None,
        };
        Some(InboundAction {
            platform: "telegram".to_owned(),
            conversation_id: chat_id,
            sender_id,
            sender_name,
            action_id: id,
            value,
        })
    }
}

fn chat_id_value(conversation_id: &str) -> Value {
    conversation_id
        .parse::<i64>()
        .map(Value::from)
        .unwrap_or_else(|_| Value::from(conversation_id))
}

impl MessagingAdapter for TelegramAdapter {
    fn platform(&self) -> &'static str {
        "telegram"
    }

    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let mut offset: i64 = 0;
            let mut backoff = Duration::from_secs(1);
            let mut connected_once = false;
            loop {
                if events.is_closed() {
                    break;
                }
                let response = self
                    .client
                    .post(self.api_url("getUpdates"))
                    .json(&json!({
                        "offset": offset,
                        "timeout": 25,
                        "allowed_updates": ["message", "callback_query"]
                    }))
                    .timeout(Duration::from_secs(40))
                    .send()
                    .await;
                let response = match response {
                    Ok(response) => response,
                    Err(error) => {
                        let message = http_error(error);
                        let _ = events.send(AdapterEvent::Disconnected(Some(message)));
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(Duration::from_secs(30));
                        continue;
                    }
                };
                if !response.status().is_success() {
                    let status = response.status();
                    let _ = events.send(AdapterEvent::Disconnected(Some(format!(
                        "Telegram getUpdates returned {status}"
                    ))));
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
                let body: Value = match response.json().await {
                    Ok(body) => body,
                    Err(error) => {
                        let _ = events.send(AdapterEvent::Disconnected(Some(http_error(error))));
                        tokio::time::sleep(backoff).await;
                        continue;
                    }
                };
                if body.get("ok").and_then(Value::as_bool) != Some(true) {
                    let description = body
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("Telegram API error");
                    let _ = events.send(AdapterEvent::Disconnected(Some(description.to_owned())));
                    tokio::time::sleep(backoff).await;
                    backoff = (backoff * 2).min(Duration::from_secs(30));
                    continue;
                }
                if !connected_once {
                    connected_once = true;
                    let _ = events.send(AdapterEvent::Connected("Telegram bot polling".to_owned()));
                }
                backoff = Duration::from_secs(1);
                if let Some(updates) = body.get("result").and_then(Value::as_array) {
                    for update in updates {
                        if let Some(update_id) = update.get("update_id").and_then(Value::as_i64) {
                            offset = offset.max(update_id + 1);
                        }
                        if let Some(message) = update.get("message")
                            && let Some(inbound) = self.message_from_update(message).await
                        {
                            let _ = events.send(AdapterEvent::Message(inbound));
                        }
                        if let Some(query) = update.get("callback_query")
                            && let Some(action) = self.callback_action(query)
                        {
                            let _ = events.send(AdapterEvent::Action(action));
                        }
                    }
                }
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
                    "chat_id": chat_id_value(&message.conversation_id),
                    "text": chunk,
                    "disable_web_page_preview": true,
                });
                if index + 1 == total && !message.buttons.is_empty() {
                    let keyboard = message
                        .buttons
                        .iter()
                        .filter(|button| button.value.len() <= 64)
                        .map(|button| json!([{ "text": button.label, "callback_data": button.value }]))
                        .collect::<Vec<_>>();
                    if !keyboard.is_empty() {
                        body["reply_markup"] = json!({ "inline_keyboard": keyboard });
                    }
                }
                if index == 0
                    && let Some(reply_to) = &message.reply_to
                {
                    body["reply_to_message_id"] = json!(reply_to);
                }
                let response = self
                    .client
                    .post(self.api_url("sendMessage"))
                    .json(&body)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!(
                        "Telegram sendMessage returned {}",
                        response.status()
                    ));
                }
                let payload: Value = response
                    .json()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if payload.get("ok").and_then(Value::as_bool) != Some(true) {
                    let description = payload
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("Telegram API error");
                    return Err(redact_error(description));
                }
            }
            Ok(())
        })
    }

    fn send_typing<'a>(&'a self, conversation_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let _ = self
                .client
                .post(self.api_url("sendChatAction"))
                .json(&json!({
                    "chat_id": chat_id_value(conversation_id),
                    "action": "typing"
                }))
                .timeout(Duration::from_secs(10))
                .send()
                .await;
            Ok(())
        })
    }

    fn ack_action<'a>(
        &'a self,
        action_id: &'a str,
        text: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let _ = self
                .client
                .post(self.api_url("answerCallbackQuery"))
                .json(&json!({
                    "callback_query_id": action_id,
                    "text": text
                }))
                .timeout(Duration::from_secs(10))
                .send()
                .await;
            Ok(())
        })
    }
}
