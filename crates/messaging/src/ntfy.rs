use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message,
};
use futures_util::StreamExt;
use serde_json::Value;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_MESSAGE_CHARS: usize = 4000;

pub struct NtfyAdapter {
    client: reqwest::Client,
    server: String,
    topic: String,
    token: Option<String>,
}

impl NtfyAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let server = settings
            .get("server_url")
            .unwrap_or("https://ntfy.sh")
            .trim_end_matches('/')
            .to_owned();
        let topic = settings
            .get("topic")
            .ok_or_else(|| "ntfy requires a topic".to_owned())?
            .trim_matches('/')
            .to_owned();
        if topic.is_empty() || topic.contains('/') {
            return Err("ntfy topic must be a single path segment".to_owned());
        }
        Ok(Self {
            client: client()?,
            server,
            topic,
            token: settings.get("token").map(str::to_owned),
        })
    }

    fn auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(token) => builder.header("Authorization", format!("Bearer {token}")),
            None => builder,
        }
    }

    async fn download_attachment(
        &self,
        url: &str,
        name: &str,
        mime: &str,
    ) -> Option<crate::InboundAttachment> {
        let response = self
            .auth(self.client.get(url))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let (bytes, downloaded) = read_limited(response, crate::MAX_IMAGE_BYTES).await.ok()?;
        attachment_from_bytes(
            name,
            if downloaded.is_empty() {
                mime
            } else {
                &downloaded
            },
            &bytes,
        )
    }

    async fn run_inner(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let mut since = (crate::now_ms() / 1000).to_string();
        let mut connected = false;
        loop {
            if events.is_closed() {
                return Ok(());
            }
            let url = format!(
                "{}/{}/json?since={}",
                self.server,
                self.topic,
                url::form_urlencoded::byte_serialize(since.as_bytes()).collect::<String>()
            );
            let response = self
                .auth(self.client.get(url))
                .timeout(Duration::from_secs(3600))
                .send()
                .await
                .map_err(http_error)?;
            if !response.status().is_success() {
                return Err(format!("ntfy subscribe returned {}", response.status()));
            }
            if !connected {
                connected = true;
                let _ = events.send(AdapterEvent::Connected(format!(
                    "ntfy topic {}",
                    self.topic
                )));
            }
            let mut stream = response.bytes_stream();
            let mut buffer: Vec<u8> = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(http_error)?;
                buffer.extend_from_slice(&chunk);
                while let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
                    let line = String::from_utf8_lossy(&buffer[..position])
                        .trim()
                        .to_owned();
                    buffer.drain(..=position);
                    if line.is_empty() {
                        continue;
                    }
                    let Ok(event) = serde_json::from_str::<Value>(&line) else {
                        continue;
                    };
                    let kind = event.get("event").and_then(Value::as_str).unwrap_or("");
                    if kind != "message" {
                        continue;
                    }
                    if let Some(id) = event.get("id").and_then(Value::as_str) {
                        since = id.to_owned();
                    }
                    let text = event
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    let mut attachments = Vec::new();
                    if let Some(attachment) = event.get("attachment")
                        && let Some(url) = attachment.get("url").and_then(Value::as_str)
                    {
                        let name = attachment
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("ntfy-image");
                        let mime = attachment.get("type").and_then(Value::as_str).unwrap_or("");
                        if mime.starts_with("image/")
                            && let Some(downloaded) =
                                self.download_attachment(url, name, mime).await
                        {
                            attachments.push(downloaded);
                        }
                    }
                    if text.is_empty() && attachments.is_empty() {
                        continue;
                    }
                    let id = event
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let _ = events.send(AdapterEvent::Message(InboundMessage {
                        platform: "ntfy".to_owned(),
                        conversation_id: self.topic.clone(),
                        conversation_label: format!("ntfy {}", self.topic),
                        sender_id: "ntfy".to_owned(),
                        sender_name: event
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("ntfy")
                            .to_owned(),
                        message_id: id,
                        text,
                        attachments,
                    }));
                }
            }
            // Stream ended normally; reconnect from the last received id.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

impl MessagingAdapter for NtfyAdapter {
    fn platform(&self) -> &'static str {
        "ntfy"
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
                    .auth(self.client.post(format!("{}/{}", self.server, self.topic)))
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Title", "Elucid")
                    .body(chunk)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!("ntfy publish returned {}", response.status()));
                }
            }
            Ok(())
        })
    }
}
