use crate::http::{client, http_error};
use crate::{
    AdapterEvent, BoxFuture, InboundMessage, MessagingAdapter, OutboundMessage, PlatformSettings,
    redact_error, split_message,
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;
use url::Url;

const MAX_MESSAGE_CHARS: usize = 10000;

pub struct ZulipAdapter {
    client: reqwest::Client,
    site: String,
    email: String,
    api_key: String,
}

impl ZulipAdapter {
    pub fn new(settings: &PlatformSettings) -> Result<Self, String> {
        let site = settings
            .get("site_url")
            .ok_or_else(|| "Zulip requires a site URL".to_owned())?
            .trim_end_matches('/')
            .to_owned();
        Url::parse(&site).map_err(|error| format!("invalid Zulip site URL: {error}"))?;
        let email = settings
            .get("bot_email")
            .ok_or_else(|| "Zulip requires a bot email".to_owned())?
            .to_owned();
        let api_key = settings
            .get("api_key")
            .ok_or_else(|| "Zulip requires an API key".to_owned())?
            .to_owned();
        Ok(Self {
            client: client()?,
            site,
            email,
            api_key,
        })
    }

    fn auth(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder.basic_auth(&self.email, Some(&self.api_key))
    }

    async fn get_json(&self, url: String) -> Result<Value, String> {
        let response = self
            .auth(self.client.get(url))
            .timeout(Duration::from_secs(25))
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(format!("Zulip returned {}", response.status()));
        }
        let body: Value = response.json().await.map_err(http_error)?;
        if body.get("result").and_then(Value::as_str) != Some("success") {
            let message = body
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(format!("Zulip error: {message}"));
        }
        Ok(body)
    }

    async fn messages(&self, anchor: &str, before: u32, after: u32) -> Result<Vec<Value>, String> {
        let mut url = Url::parse(&format!("{}/api/v1/messages", self.site))
            .map_err(|error| error.to_string())?;
        url.query_pairs_mut()
            .append_pair("anchor", anchor)
            .append_pair("num_before", &before.to_string())
            .append_pair("num_after", &after.to_string());
        let body = self.get_json(url.to_string()).await?;
        Ok(body
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    async fn self_info(&self) -> (Option<i64>, Option<String>) {
        let response = self
            .auth(self.client.get(format!("{}/api/v1/users/me", self.site)))
            .timeout(Duration::from_secs(15))
            .send()
            .await;
        let Ok(response) = response else {
            return (None, None);
        };
        let Ok(body) = response.json::<Value>().await else {
            return (None, None);
        };
        (
            body.get("user_id").and_then(Value::as_i64),
            body.get("full_name")
                .and_then(Value::as_str)
                .map(str::to_owned),
        )
    }

    async fn run_inner(&self, events: &UnboundedSender<AdapterEvent>) -> Result<(), String> {
        let (self_user_id, self_name) = self.self_info().await;
        let newest = self.messages("newest", 1, 0).await?;
        let mut last_id = newest
            .iter()
            .filter_map(|message| message.get("id").and_then(Value::as_i64))
            .max()
            .unwrap_or(0);
        let _ = events.send(AdapterEvent::Connected("Zulip bot polling".to_owned()));
        loop {
            if events.is_closed() {
                return Ok(());
            }
            let mut batch = self.messages(&last_id.to_string(), 0, 50).await?;
            batch.sort_by_key(|message| message.get("id").and_then(Value::as_i64).unwrap_or(0));
            for message in batch {
                let id = message.get("id").and_then(Value::as_i64).unwrap_or(0);
                if id <= last_id {
                    continue;
                }
                last_id = id;
                let sender_id = message
                    .get("sender_id")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if self_user_id == Some(sender_id) {
                    continue;
                }
                let kind = message.get("type").and_then(Value::as_str).unwrap_or("");
                let raw_content = message.get("content").and_then(Value::as_str).unwrap_or("");
                let (conversation_id, label) = if kind == "private" {
                    (format!("dm:{sender_id}"), format!("Zulip DM {sender_id}"))
                } else if kind == "stream" {
                    let mentioned =
                        message
                            .get("flags")
                            .and_then(Value::as_array)
                            .is_some_and(|flags| {
                                flags.iter().any(|flag| flag.as_str() == Some("mentioned"))
                            })
                            || raw_content.contains(&self.email)
                            || self_name.as_deref().is_some_and(|name| {
                                raw_content.contains(&format!("@**{name}**"))
                                    || raw_content.contains(&format!("@**{name}|"))
                            });
                    if !mentioned {
                        continue;
                    }
                    let stream_id = message
                        .get("stream_id")
                        .and_then(Value::as_i64)
                        .unwrap_or(0);
                    let subject = message.get("subject").and_then(Value::as_str).unwrap_or("");
                    (
                        format!("stream:{stream_id}:{subject}"),
                        format!("Zulip stream {stream_id} / {subject}"),
                    )
                } else {
                    continue;
                };
                let text = strip_html(raw_content);
                if text.is_empty() {
                    continue;
                }
                let sender_name = message
                    .get("sender_full_name")
                    .and_then(Value::as_str)
                    .unwrap_or("Zulip user")
                    .to_owned();
                let sender_id = message
                    .get("sender_email")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| sender_id.to_string());
                let _ = events.send(AdapterEvent::Message(InboundMessage {
                    platform: "zulip".to_owned(),
                    conversation_id,
                    conversation_label: label,
                    sender_id,
                    sender_name,
                    message_id: id.to_string(),
                    text,
                    attachments: Vec::new(),
                }));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }
}

pub fn strip_html(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            '&' if !in_tag => {
                let mut entity = String::new();
                while let Some(next) = chars.peek().copied() {
                    if next == ';' || entity.len() > 8 {
                        break;
                    }
                    entity.push(next);
                    chars.next();
                }
                if chars.peek() == Some(&';') {
                    chars.next();
                }
                match entity.as_str() {
                    "amp" => out.push('&'),
                    "lt" => out.push('<'),
                    "gt" => out.push('>'),
                    "quot" => out.push('"'),
                    "#39" | "apos" => out.push('\''),
                    "nbsp" => out.push(' '),
                    _ => {
                        out.push('&');
                        out.push_str(&entity);
                        out.push(';');
                    }
                }
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn form_encode(pairs: &[(&str, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        serializer.append_pair(key, value);
    }
    serializer.finish()
}

impl MessagingAdapter for ZulipAdapter {
    fn platform(&self) -> &'static str {
        "zulip"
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
                let pairs = if let Some(rest) = message.conversation_id.strip_prefix("dm:") {
                    vec![
                        ("type", "direct".to_owned()),
                        ("to", json!([rest]).to_string()),
                        ("content", chunk),
                    ]
                } else if let Some(rest) = message.conversation_id.strip_prefix("stream:") {
                    let mut parts = rest.splitn(2, ':');
                    let stream_id = parts.next().unwrap_or("");
                    let topic = parts.next().unwrap_or("Elucid");
                    vec![
                        ("type", "stream".to_owned()),
                        ("to", stream_id.to_owned()),
                        ("topic", topic.to_owned()),
                        ("content", chunk),
                    ]
                } else {
                    return Err("invalid Zulip conversation id".to_owned());
                };
                let encoded = form_encode(&pairs);
                let response = self
                    .auth(self.client.post(format!("{}/api/v1/messages", self.site)))
                    .header("Content-Type", "application/x-www-form-urlencoded")
                    .body(encoded)
                    .timeout(Duration::from_secs(30))
                    .send()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if !response.status().is_success() {
                    return Err(format!("Zulip send returned {}", response.status()));
                }
                let body: Value = response
                    .json()
                    .await
                    .map_err(|error| redact_error(http_error(error)))?;
                if body.get("result").and_then(Value::as_str) != Some("success") {
                    let error = body
                        .get("msg")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown error");
                    return Err(redact_error(format!("Zulip send failed: {error}")));
                }
            }
            Ok(())
        })
    }
}
