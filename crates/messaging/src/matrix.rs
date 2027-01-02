use crate::http::{attachment_from_bytes, client, http_error, read_limited};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message, split_settings_csv,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use url::Url;

const MAX_MESSAGE_CHARS: usize = 16000;

pub struct MatrixAdapter {
    client: reqwest::Client,
    homeserver: String,
    access_token: String,
    user_id: std::sync::Mutex<Option<String>>,
    rooms: Vec<String>,
}

impl MatrixAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let homeserver = settings
            .get("homeserver")
            .ok_or_else(|| "Matrix requires a homeserver URL".to_owned())?
            .trim_end_matches('/')
            .to_owned();
        Url::parse(&homeserver)
            .map_err(|error| format!("invalid Matrix homeserver URL: {error}"))?;
        let access_token = settings
            .get("access_token")
            .ok_or_else(|| "Matrix requires an access token".to_owned())?
            .to_owned();
        let rooms = split_settings_csv(settings.get("rooms"));
        Ok(Self {
            client: client()?,
            homeserver,
            access_token,
            user_id: std::sync::Mutex::new(settings.get("user_id").map(str::to_owned)),
            rooms,
        })
    }

    fn endpoint(&self, segments: &[&str]) -> Result<Url, String> {
        let mut url = Url::parse(&self.homeserver).map_err(|error| error.to_string())?;
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|_| "Matrix homeserver URL cannot be a base".to_owned())?;
            path.pop_if_empty();
            for segment in segments {
                path.push(segment);
            }
        }
        Ok(url)
    }

    async fn request_json(
        &self,
        method: reqwest::Method,
        url: Url,
        body: Option<Value>,
    ) -> Result<Value, String> {
        let mut builder = self
            .client
            .request(method, url)
            .header("Authorization", format!("Bearer {}", self.access_token))
            .timeout(Duration::from_secs(40));
        if let Some(body) = body {
            builder = builder.json(&body);
        }
        let response = builder.send().await.map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!("Matrix returned {}", response.status()));
        }
        response.json().await.map_err(http_error)
    }

    async fn whoami(&self) -> Option<String> {
        let url = self
            .endpoint(&["_matrix", "client", "v3", "account", "whoami"])
            .ok()?;
        let response = self
            .client
            .get(url)
            .header("Authorization", format!("Bearer {}", self.access_token))
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .ok()?;
        let body: Value = response.json().await.ok()?;
        body.get("user_id")
            .and_then(Value::as_str)
            .map(str::to_owned)
    }

    async fn join_rooms(&self) -> Result<(), String> {
        for room in &self.rooms {
            let url = self.endpoint(&["_matrix", "client", "v3", "rooms", room, "join"])?;
            match self
                .request_json(reqwest::Method::POST, url, Some(json!({})))
                .await
            {
                Ok(_) => {}
                Err(error) => {
                    let _ = error;
                    // Already joined is normal; a hard failure surfaces on the next sync.
                }
            }
        }
        Ok(())
    }

    async fn download_mxc(&self, mxc: &str) -> Option<crate::InboundAttachment> {
        let rest = mxc.strip_prefix("mxc://")?;
        let (server, media_id) = rest.split_once('/')?;
        let common: &[&str] = &[
            "_matrix", "client", "v1", "media", "download", server, media_id,
        ];
        let legacy: &[&str] = &["_matrix", "media", "v3", "download", server, media_id];
        for segments in [common, legacy] {
            let Ok(mut url) = self.endpoint(segments) else {
                continue;
            };
            if segments[1] == "media" {
                url.query_pairs_mut().append_pair("allow_redirects", "true");
            }
            let Ok(response) = self
                .client
                .get(url)
                .header("Authorization", format!("Bearer {}", self.access_token))
                .timeout(Duration::from_secs(30))
                .send()
                .await
            else {
                continue;
            };
            if !response.status().is_success() {
                continue;
            }
            if let Ok((bytes, mime)) = read_limited(response, crate::MAX_IMAGE_BYTES).await
                && let Some(attachment) = attachment_from_bytes("matrix-image", &mime, &bytes)
            {
                return Some(attachment);
            }
        }
        None
    }

    async fn handle_sync(
        &self,
        body: &Value,
        self_user_id: Option<&str>,
        initial: bool,
        events: &UnboundedSender<AdapterEvent>,
    ) {
        if initial {
            return;
        }
        let Some(rooms) = body.pointer("/rooms/join").and_then(Value::as_object) else {
            return;
        };
        for (room_id, room) in rooms {
            if !self.rooms.is_empty() && !self.rooms.contains(room_id) {
                continue;
            }
            let Some(timeline) = room.pointer("/timeline/events").and_then(Value::as_array) else {
                continue;
            };
            for event in timeline {
                if event.get("type").and_then(Value::as_str) != Some("m.room.message") {
                    continue;
                }
                let sender = event.get("sender").and_then(Value::as_str).unwrap_or("");
                if self_user_id == Some(sender) {
                    continue;
                }
                let content = event.get("content").cloned().unwrap_or(Value::Null);
                let msgtype = content
                    .get("msgtype")
                    .and_then(Value::as_str)
                    .unwrap_or("m.text");
                if !matches!(msgtype, "m.text" | "m.notice" | "m.image") {
                    continue;
                }
                let mut text = content
                    .get("body")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let mut attachments = Vec::new();
                if msgtype == "m.image"
                    && let Some(mxc) = content.get("url").and_then(Value::as_str)
                    && let Some(attachment) = self.download_mxc(mxc).await
                {
                    attachments.push(attachment);
                    text.clear();
                }
                if text.is_empty() && attachments.is_empty() {
                    continue;
                }
                let event_id = event
                    .get("event_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let _ = events.send(AdapterEvent::Message(InboundMessage {
                    platform: "matrix".to_owned(),
                    conversation_id: room_id.clone(),
                    conversation_label: format!("Matrix {room_id}"),
                    sender_id: sender.to_owned(),
                    sender_name: sender.to_owned(),
                    message_id: event_id,
                    text,
                    attachments,
                }));
            }
        }
    }

    async fn run_inner(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let _ = self.join_rooms().await;
        let self_user_id =
            if let Some(user_id) = self.user_id.lock().ok().and_then(|guard| guard.clone()) {
                Some(user_id)
            } else {
                let detected = self.whoami().await;
                if let Ok(mut guard) = self.user_id.lock() {
                    *guard = detected.clone();
                }
                detected
            };
        let mut since: Option<String> = None;
        let mut first = true;
        let mut connected = false;
        loop {
            if events.is_closed() {
                return Ok(());
            }
            let mut url = self.endpoint(&["_matrix", "client", "v3", "sync"])?;
            {
                let mut query = url.query_pairs_mut();
                if let Some(since) = &since {
                    query.append_pair("since", since);
                    query.append_pair("timeout", "25000");
                } else {
                    query.append_pair("timeout", "0");
                }
            }
            let response = self
                .client
                .get(url)
                .header("Authorization", format!("Bearer {}", self.access_token))
                .timeout(Duration::from_secs(40))
                .send()
                .await
                .map_err(http_error)?;
            if !response.status().is_success() {
                return Err(format!("Matrix sync returned {}", response.status()));
            }
            let body: Value = response.json().await.map_err(http_error)?;
            if let Some(next) = body.get("next_batch").and_then(Value::as_str) {
                since = Some(next.to_owned());
            }
            if !connected {
                connected = true;
                let label = self_user_id
                    .as_deref()
                    .map(|id| format!("Matrix {id}"))
                    .unwrap_or_else(|| "Matrix sync".to_owned());
                let _ = events.send(AdapterEvent::Connected(label));
            }
            self.handle_sync(&body, self_user_id.as_deref(), first, events)
                .await;
            first = false;
        }
    }
}

impl MessagingAdapter for MatrixAdapter {
    fn platform(&self) -> &'static str {
        "matrix"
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
            let chunks = split_message(&message.text, MAX_MESSAGE_CHARS);
            for chunk in chunks {
                let txn = uuid::Uuid::new_v4().simple().to_string();
                let url = self.endpoint(&[
                    "_matrix",
                    "client",
                    "v3",
                    "rooms",
                    &message.conversation_id,
                    "send",
                    "m.room.message",
                    &txn,
                ])?;
                self.request_json(
                    reqwest::Method::PUT,
                    url,
                    Some(json!({ "msgtype": "m.text", "body": chunk })),
                )
                .await?;
            }
            Ok(())
        })
    }

    fn send_typing<'a>(&'a self, conversation_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let user_id = self.user_id.lock().ok().and_then(|guard| guard.clone());
            let Some(user_id) = user_id else {
                return Ok(());
            };
            let Ok(url) = self.endpoint(&[
                "_matrix",
                "client",
                "v3",
                "rooms",
                conversation_id,
                "typing",
                &user_id,
            ]) else {
                return Ok(());
            };
            let _ = self
                .client
                .put(url)
                .header("Authorization", format!("Bearer {}", self.access_token))
                .json(&json!({ "typing": true, "timeout": 8000 }))
                .timeout(Duration::from_secs(10))
                .send()
                .await;
            Ok(())
        })
    }
}
