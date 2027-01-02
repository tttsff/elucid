//! Messaging platform adapters for Elucid's phone gateway.
//!
//! Every adapter implements [`MessagingAdapter`]: an inbound event stream and
//! outbound reply/typing/approval actions. Credentials and policy stay in the
//! Engine; this crate only speaks to one platform at a time.

mod bridge;
mod discord;
mod http;
mod irc;
mod matrix;
mod mattermost;
mod ntfy;
mod rocket_chat;
mod slack;
mod telegram;
mod zulip;

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

pub use http::{attachment_from_bytes, read_limited, split_message, truncate_chars};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MessagingConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub platforms: BTreeMap<String, PlatformSettings>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

impl PlatformSettings {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.settings
            .get(key)
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub setup_url: &'static str,
    /// Platform authenticates the sender itself (a private topic or token),
    /// so chat-user pairing does not apply.
    pub trusted_inbound: bool,
    pub fields: Vec<FieldSpec>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub placeholder: &'static str,
    pub secret: bool,
    pub required: bool,
    pub help: &'static str,
}

fn field(
    key: &'static str,
    label: &'static str,
    placeholder: &'static str,
    secret: bool,
    required: bool,
    help: &'static str,
) -> FieldSpec {
    FieldSpec {
        key,
        label,
        placeholder,
        secret,
        required,
        help,
    }
}

const ALLOWED_HELP: &str =
    "Comma-separated user IDs. Leave empty to approve people with pairing codes in Elucid.";

pub fn platform_specs() -> Vec<PlatformSpec> {
    vec![
        PlatformSpec {
            id: "telegram",
            label: "Telegram",
            description: "Chat with your Elucid agent through a Telegram bot. Supports buttons for tool approvals and photo prompts.",
            setup_url: "https://t.me/BotFather",
            trusted_inbound: false,
            fields: vec![
                field(
                    "bot_token",
                    "Bot token",
                    "123456:ABC-DEF...",
                    true,
                    true,
                    "Create a bot with @BotFather and paste its token.",
                ),
                field(
                    "allowed_users",
                    "Allowed Telegram user IDs",
                    "123456789, 987654321",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
                field(
                    "api_base",
                    "API base URL",
                    "https://api.telegram.org",
                    false,
                    false,
                    "Only change this for a self-hosted Bot API server.",
                ),
            ],
        },
        PlatformSpec {
            id: "discord",
            label: "Discord",
            description: "Run the agent from Discord DMs or servers. Enable Message Content Intent on the bot.",
            setup_url: "https://discord.com/developers/applications",
            trusted_inbound: false,
            fields: vec![
                field(
                    "bot_token",
                    "Bot token",
                    "MTIz...",
                    true,
                    true,
                    "Bot → Reset Token in the Discord Developer Portal.",
                ),
                field(
                    "allowed_users",
                    "Allowed Discord user IDs",
                    "123456789012345678",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
                field(
                    "api_base",
                    "API base URL",
                    "https://discord.com/api/v10",
                    false,
                    false,
                    "Only change this for tests or a proxy.",
                ),
            ],
        },
        PlatformSpec {
            id: "slack",
            label: "Slack",
            description: "Use Slack Socket Mode so no public URL is needed. Add /approve or tap buttons to approve tools.",
            setup_url: "https://api.slack.com/apps",
            trusted_inbound: false,
            fields: vec![
                field(
                    "app_token",
                    "App-level token",
                    "xapp-1-...",
                    true,
                    true,
                    "Socket Mode app token with connections:write.",
                ),
                field(
                    "bot_token",
                    "Bot user OAuth token",
                    "xoxb-...",
                    true,
                    true,
                    "Bot token with chat:write, files:read and channels/history scopes.",
                ),
                field(
                    "allowed_users",
                    "Allowed Slack user IDs",
                    "U01234567",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
                field(
                    "api_base",
                    "API base URL",
                    "https://slack.com/api",
                    false,
                    false,
                    "Only change this for tests or a proxy.",
                ),
            ],
        },
        PlatformSpec {
            id: "matrix",
            label: "Matrix / Element",
            description: "End-to-end capable Matrix rooms, including Element on the phone, with long polling and image prompts.",
            setup_url: "https://matrix.org",
            trusted_inbound: false,
            fields: vec![
                field(
                    "homeserver",
                    "Homeserver URL",
                    "https://matrix.org",
                    false,
                    true,
                    "The client API base URL of your homeserver.",
                ),
                field(
                    "access_token",
                    "Access token",
                    "syt_...",
                    true,
                    true,
                    "Access token of the bot account.",
                ),
                field(
                    "user_id",
                    "Bot user ID",
                    "@elucid:matrix.org",
                    false,
                    false,
                    "Optional; detected with whoami when left blank.",
                ),
                field(
                    "rooms",
                    "Rooms",
                    "!abc:matrix.org, !def:matrix.org",
                    false,
                    false,
                    "Rooms to join and listen to. Leave empty to answer in rooms the bot has already joined.",
                ),
                field(
                    "allowed_users",
                    "Allowed Matrix user IDs",
                    "@you:matrix.org",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
            ],
        },
        PlatformSpec {
            id: "mattermost",
            label: "Mattermost",
            description: "Self-hosted team chat. Polls configured channels and replies as the bot user.",
            setup_url: "https://mattermost.com",
            trusted_inbound: false,
            fields: vec![
                field(
                    "server_url",
                    "Server URL",
                    "https://chat.example.com",
                    false,
                    true,
                    "Base URL of your Mattermost server.",
                ),
                field(
                    "access_token",
                    "Access token",
                    "bot token",
                    true,
                    true,
                    "Personal access token or bot token.",
                ),
                field(
                    "channel_ids",
                    "Channel IDs",
                    "channel-id-1, channel-id-2",
                    false,
                    true,
                    "Comma-separated channel IDs the bot should read.",
                ),
                field(
                    "allowed_users",
                    "Allowed user IDs",
                    "user-id",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
            ],
        },
        PlatformSpec {
            id: "rocketchat",
            label: "Rocket.Chat",
            description: "Self-hosted Rocket.Chat rooms with personal access token authentication.",
            setup_url: "https://rocket.chat",
            trusted_inbound: false,
            fields: vec![
                field(
                    "server_url",
                    "Server URL",
                    "https://chat.example.com",
                    false,
                    true,
                    "Base URL of your Rocket.Chat server.",
                ),
                field(
                    "user_id",
                    "User ID",
                    "abc123",
                    false,
                    true,
                    "Personal access token user ID.",
                ),
                field(
                    "auth_token",
                    "Auth token",
                    "personal access token",
                    true,
                    true,
                    "Personal access token for the bot user.",
                ),
                field(
                    "room_ids",
                    "Room IDs",
                    "room-id-1, room-id-2",
                    false,
                    true,
                    "Comma-separated room IDs to read and reply in.",
                ),
                field(
                    "allowed_users",
                    "Allowed user IDs or usernames",
                    "abc123, you",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
            ],
        },
        PlatformSpec {
            id: "zulip",
            label: "Zulip",
            description: "Zulip bot account answering direct messages and stream topics.",
            setup_url: "https://zulip.com/help/bots-and-integrations",
            trusted_inbound: false,
            fields: vec![
                field(
                    "site_url",
                    "Site URL",
                    "https://your-org.zulipchat.com",
                    false,
                    true,
                    "Base URL of your Zulip organization.",
                ),
                field(
                    "bot_email",
                    "Bot email",
                    "elucid-bot@example.com",
                    false,
                    true,
                    "Email address of the Zulip bot.",
                ),
                field(
                    "api_key",
                    "API key",
                    "bot api key",
                    true,
                    true,
                    "API key from the bot's settings.",
                ),
                field(
                    "allowed_users",
                    "Allowed user emails",
                    "you@example.com",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
            ],
        },
        PlatformSpec {
            id: "ntfy",
            label: "ntfy",
            description: "Push-chat from the ntfy mobile app. The topic acts as a shared secret; use a long random topic name.",
            setup_url: "https://ntfy.sh",
            trusted_inbound: true,
            fields: vec![
                field(
                    "server_url",
                    "Server URL",
                    "https://ntfy.sh",
                    false,
                    false,
                    "ntfy.sh or your self-hosted server.",
                ),
                field(
                    "topic",
                    "Topic",
                    "elucid-your-random-topic",
                    false,
                    true,
                    "Treat this like a password; anyone with the topic can chat with the agent.",
                ),
                field(
                    "token",
                    "Access token",
                    "tk_...",
                    true,
                    false,
                    "Optional Bearer token for protected topics.",
                ),
            ],
        },
        PlatformSpec {
            id: "irc",
            label: "IRC",
            description: "Plain TCP IRC connection for channels on classic IRC networks (no TLS).",
            setup_url: "https://libera.chat",
            trusted_inbound: false,
            fields: vec![
                field(
                    "server",
                    "Server",
                    "irc.libera.chat:6667",
                    false,
                    true,
                    "Host and port. This adapter uses plain TCP.",
                ),
                field(
                    "nick",
                    "Nickname",
                    "elucid-bot",
                    false,
                    true,
                    "Bot nickname.",
                ),
                field(
                    "channel",
                    "Channel",
                    "#elucid",
                    false,
                    true,
                    "Channel to join and answer in.",
                ),
                field(
                    "password",
                    "Server password",
                    "",
                    true,
                    false,
                    "Optional PASS password.",
                ),
                field(
                    "allowed_users",
                    "Allowed nicknames",
                    "yournick",
                    false,
                    false,
                    ALLOWED_HELP,
                ),
            ],
        },
        PlatformSpec {
            id: "bridge",
            label: "Bridge / Webhook (WhatsApp, Signal, iMessage …)",
            description: "Connect any external bridge or automation through a local token-protected HTTP endpoint. Use it for WhatsApp, Signal, iMessage, LINE or custom scripts.",
            setup_url: "",
            trusted_inbound: true,
            fields: vec![
                field(
                    "listen_port",
                    "Local port",
                    "3919",
                    false,
                    false,
                    "Listens on 127.0.0.1 with POST /v1/message and GET /v1/outbox.",
                ),
                field(
                    "token",
                    "Bridge token",
                    "long random token",
                    true,
                    true,
                    "Required as Bearer token on both inbound and outbox requests.",
                ),
                field(
                    "outbound_url",
                    "Outbound webhook URL",
                    "http://127.0.0.1:9000/elucid",
                    false,
                    false,
                    "Optional: replies are POSTed here instead of queued for polling.",
                ),
                field(
                    "allowed_users",
                    "Allowed sender IDs",
                    "phone:+46..., signal:+46...",
                    false,
                    false,
                    "Optional sender filter for messages sent through the bridge.",
                ),
            ],
        },
    ]
}

pub fn platform_spec(id: &str) -> Option<PlatformSpec> {
    platform_specs().into_iter().find(|spec| spec.id == id)
}

pub fn validate_platform_settings(id: &str, settings: &PlatformSettings) -> Result<(), String> {
    let spec = platform_spec(id).ok_or_else(|| format!("unknown messaging platform: {id}"))?;
    for field in spec.fields {
        if field.required && settings.get(field.key).is_none() {
            return Err(format!(
                "{} requires {} ({})",
                spec.label, field.label, field.key
            ));
        }
    }
    if id == "bridge" {
        let port = settings.get("listen_port").unwrap_or("3919");
        let parsed: u16 = port
            .parse()
            .map_err(|_| "bridge listen_port must be a number between 1 and 65535".to_owned())?;
        if parsed == 0 {
            return Err("bridge listen_port must be greater than zero".to_owned());
        }
    }
    Ok(())
}

pub fn build_adapter(
    id: &str,
    settings: &PlatformSettings,
) -> Result<Arc<dyn MessagingAdapter>, String> {
    validate_platform_settings(id, settings)?;
    Ok(match id {
        "telegram" => Arc::new(telegram::TelegramAdapter::new(settings)?),
        "discord" => Arc::new(discord::DiscordAdapter::new(settings)?),
        "slack" => Arc::new(slack::SlackAdapter::new(settings)?),
        "matrix" => Arc::new(matrix::MatrixAdapter::new(settings)?),
        "mattermost" => Arc::new(mattermost::MattermostAdapter::new(settings)?),
        "rocketchat" => Arc::new(rocket_chat::RocketChatAdapter::new(settings)?),
        "zulip" => Arc::new(zulip::ZulipAdapter::new(settings)?),
        "ntfy" => Arc::new(ntfy::NtfyAdapter::new(settings)?),
        "irc" => Arc::new(irc::IrcAdapter::new(settings)?),
        "bridge" => Arc::new(bridge::BridgeAdapter::new(settings)?),
        _ => return Err(format!("unknown messaging platform: {id}")),
    })
}

#[derive(Clone, Debug)]
pub struct InboundAttachment {
    pub name: String,
    pub mime: String,
    pub data_url: String,
}

#[derive(Clone, Debug)]
pub struct InboundMessage {
    pub platform: String,
    pub conversation_id: String,
    pub conversation_label: String,
    pub sender_id: String,
    pub sender_name: String,
    pub message_id: String,
    pub text: String,
    pub attachments: Vec<InboundAttachment>,
}

#[derive(Clone, Debug)]
pub struct InboundAction {
    pub platform: String,
    pub conversation_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub action_id: String,
    pub value: String,
}

#[derive(Clone, Debug)]
pub struct OutboundButton {
    /// Action value sent back by the platform (max 64 bytes for Telegram).
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct OutboundMessage {
    pub conversation_id: String,
    pub text: String,
    pub buttons: Vec<OutboundButton>,
    pub reply_to: Option<String>,
}

#[derive(Clone, Debug)]
pub enum AdapterEvent {
    Message(InboundMessage),
    Action(InboundAction),
    Connected(String),
    Disconnected(Option<String>),
    Log {
        level: &'static str,
        message: String,
    },
}

pub trait MessagingAdapter: Send + Sync {
    fn platform(&self) -> &'static str;

    /// Run until the platform connection fails permanently or the task is aborted.
    fn run(&self, events: UnboundedSender<AdapterEvent>) -> BoxFuture<'_, ()>;

    fn send(&self, message: OutboundMessage) -> BoxFuture<'_, Result<(), String>>;

    fn send_typing<'a>(&'a self, _conversation_id: &'a str) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    /// Acknowledge an inbound button press (Telegram callback query, Discord
    /// interaction, ...). Slack Socket Mode needs no per-action ACK.
    fn ack_action<'a>(
        &'a self,
        _action_id: &'a str,
        _text: &'a str,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

pub fn split_settings_csv(value: Option<&str>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
        .collect()
}

pub fn is_allowed_in_list(value: Option<&str>, sender_id: &str, sender_name: &str) -> bool {
    let items = split_settings_csv(value);
    items.iter().any(|item| {
        item == "*"
            || item == sender_id
            || (!sender_name.is_empty() && item.eq_ignore_ascii_case(sender_name))
    })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

pub fn redact_error(error: impl std::fmt::Display) -> String {
    truncate_chars(&error.to_string(), 500)
}
