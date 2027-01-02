use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message, split_settings_csv,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

const MAX_MESSAGE_CHARS: usize = 16000;

pub struct MattermostAdapter {
    client: reqwest::Client,
    base: String,
    token: String,
    channels: Vec<String>,
}

impl MattermostAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let base = settings
            .get("server_url")
            .ok_or_else(|| "Mattermost requires a server URL".to_owned())?
            .trim_end_matches('/')
            .to_owned();
        let token = settings
            .get("access_token")
            .ok_or_else(|| "Mattermost requires an access token".to_owned())?
            .to_owned();
        let channels = split_settings_csv(settings.get("channel_ids"));
        if channels.is_empty() {
            return Err("Mattermost requires at least one channel ID".to_owned());
        }
        Ok(Self {
            client: client()?,
            base,
            token,
            channels,
        })
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.token))
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!("Mattermost returned {}", response.status()));
        }
        response.json().await.map_err(http_error)
    }

    async fn download_file(&self, file_id: &str) -> Option<crate::InboundAttachment> {
        let response = self
            .client
            .get(format!("{}/api/v4/files/{file_id}", self.base))
            .header("Authorization", format!("Bearer {}", self.token))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let (bytes, mime) = read_limited(response, crate::MAX_IMAGE_BYTES).await.ok()?;
        attachment_from_bytes("mattermost-image", &mime, &bytes)
    }

    async fn poll_channel(
        &self,
        channel_id: &str,
        self_user_id: &str,
        initialized: &mut bool,
        last_ms: &mut i64,
        seen: &mut VecDeque<String>,
        events: &UnboundedSender<AdapterEvent>,
    ) -> Result<(), String> {
        let since = if *initialized { *last_ms } else { 0 };
        let body = self
            .get_json(&format!(
                "/api/v4/channels/{channel_id}/posts?since={since}&page=0&per_page=60"
            ))
            .await?;
        let mut posts = Vec::new();
        if let Some(order) = body.get("order").and_then(Value::as_array) {
            let map = body.get("posts").and_then(Value::as_object);
            for id in order.iter().rev() {
                if let Some(id) = id.as_str()
                    && let Some(post) = map.and_then(|map| map.get(id)).cloned()
                {
                    posts.push(post);
                }
            }
        }
        if !*initialized {
            *initialized = true;
            for post in &posts {
                if let Some(id) = post.get("id").and_then(Value::as_str) {
                    seen.push_back(id.to_owned());
                }
                if let Some(created) = post.get("create_at").and_then(Value::as_i64) {
                    *last_ms = (*last_ms).max(created);
                }
            }
            return Ok(());
        }
        for post in posts {
            let id = post
                .get("id")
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
            if let Some(created) = post.get("create_at").and_then(Value::as_i64) {
                *last_ms = (*last_ms).max(created);
            }
            let user_id = post.get("user_id").and_then(Value::as_str).unwrap_or("");
            if user_id == self_user_id
                || post
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|kind| kind != "default")
            {
                continue;
            }
            let text = post
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            let mut attachments = Vec::new();
            if let Some(file_ids) = post.get("file_ids").and_then(Value::as_array) {
                for file_id in file_ids.iter().take(4).filter_map(Value::as_str) {
                    if let Some(attachment) = self.download_file(file_id).await {
                        attachments.push(attachment);
                    }
                }
            }
            if text.is_empty() && attachments.is_empty() {
                continue;
            }
            let _ = events.send(AdapterEvent::Message(InboundMessage {
                platform: "mattermost".to_owned(),
                conversation_id: channel_id.to_owned(),
                conversation_label: format!("Mattermost {channel_id}"),
                sender_id: user_id.to_owned(),
                sender_name: user_id.to_owned(),
                message_id: id,
                text,
                attachments,
            }));
        }
        Ok(())
    }

    async fn run_inner(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let me = self.get_json("/api/v4/users/me").await?;
        let self_user_id = me
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "Mattermost /users/me returned no id".to_owned())?
            .to_owned();
        let mut initialized: HashMap<String, bool> = HashMap::new();
        let mut last_ms: HashMap<String, i64> = HashMap::new();
        let mut seen: HashMap<String, VecDeque<String>> = HashMap::new();
        let mut connected = false;
        loop {
            if events.is_closed() {
                return Ok(());
            }
            let mut had_error = None;
            for channel in &self.channels {
                let init = initialized.entry(channel.clone()).or_insert(false);
                let last = last_ms.entry(channel.clone()).or_insert(0);
                let recent = seen.entry(channel.clone()).or_default();
                if let Err(error) = self
                    .poll_channel(channel, &self_user_id, init, last, recent, events)
                    .await
                {
                    had_error = Some(error);
                    break;
                }
            }
            if let Some(error) = had_error {
                return Err(error);
            }
            if !connected {
                connected = true;
                let username = me.get("username").and_then(Value::as_str).unwrap_or("bot");
                let _ = events.send(AdapterEvent::Connected(format!("Mattermost @{username}")));
            }
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    }
}

impl MessagingAdapter for MattermostAdapter {
    fn platform(&self) -> &'static str {
        "mattermost"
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
                    .client
                    .post(format!("{}/api/v4/posts", self.base))
                    .header("Authorization", format!("Bearer {}", self.token))
                    .json(&json!({ "channel_id": message.conversation_id, "message": chunk }))
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!("Mattermost post returned {}", response.status()));
                }
            }
            Ok(())
        })
    }
}
