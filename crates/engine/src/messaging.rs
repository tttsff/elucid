//! Phone & messaging gateway: persistent platform settings, pairing, chat to
//! agent session bindings, slash commands and approval bridging.

use crate::agent::{
    AgentApprovalDecision, AgentMode, AgentSendRequest, AgentSessionCreateRequest, AgentStreamEvent,
};
use crate::engine::Engine;
use crate::error::EngineError;
use engine_messaging::{
    AdapterEvent, FieldSpec, InboundAction, InboundMessage, MessagingAdapter, MessagingConfig,
    OutboundButton, OutboundMessage, PlatformSettings, build_adapter, is_allowed_in_list,
    platform_spec, platform_specs, split_message, truncate_chars, validate_platform_settings,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::{Mutex as AsyncMutex, mpsc::unbounded_channel};
use uuid::Uuid;

const CONFIG_FILE: &str = "messaging.json";
const STATE_FILE: &str = "messaging-state.json";
const MAX_LOGS: usize = 120;
const PAIRING_TTL_MS: i64 = 60 * 60 * 1000;
const PAIRING_RATE_LIMIT_MS: i64 = 10 * 60 * 1000;
const MAX_PENDING_PER_PLATFORM: usize = 3;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagingStatusView {
    pub enabled: bool,
    pub running: bool,
    pub platforms: Vec<MessagingPlatformView>,
    pub pairing: MessagingPairingView,
    pub logs: Vec<MessagingLogView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagingPlatformView {
    pub id: String,
    pub label: String,
    pub description: String,
    pub setup_url: String,
    pub trusted_inbound: bool,
    pub fields: Vec<FieldSpec>,
    pub enabled: bool,
    pub configured: bool,
    pub running: bool,
    pub state: String,
    pub detail: Option<String>,
    pub last_error: Option<String>,
    pub last_event_at_ms: Option<i64>,
    pub settings: BTreeMap<String, String>,
    pub secrets_saved: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagingPairingView {
    pub pending: Vec<PendingPairingView>,
    pub allowed: Vec<AllowedUserView>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPairingView {
    pub code: String,
    pub platform: String,
    pub platform_label: String,
    pub user_id: String,
    pub user_name: String,
    pub conversation_id: String,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowedUserView {
    pub platform: String,
    pub platform_label: String,
    pub user_id: String,
    pub user_name: String,
    pub approved_at_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagingLogView {
    pub at_ms: i64,
    pub platform: String,
    pub level: String,
    pub message: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessagingPlatformInput {
    pub enabled: bool,
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AllowedRecord {
    user_id: String,
    user_name: String,
    approved_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PendingRecord {
    code: String,
    platform: String,
    user_id: String,
    user_name: String,
    conversation_id: String,
    created_at_ms: i64,
    expires_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionBinding {
    pub session_id: String,
    pub project_root: String,
    pub profile_id: Option<String>,
    pub updated_at_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedState {
    #[serde(default)]
    allowed: BTreeMap<String, Vec<AllowedRecord>>,
    #[serde(default)]
    pending: Vec<PendingRecord>,
    #[serde(default)]
    bindings: BTreeMap<String, SessionBinding>,
    #[serde(default)]
    last_requests: BTreeMap<String, i64>,
}

#[derive(Clone, Debug, Default)]
struct PlatformRuntimeStatus {
    state: String,
    detail: Option<String>,
    last_error: Option<String>,
    last_event_at_ms: Option<i64>,
}

struct MessagingInner {
    config: MessagingConfig,
    state: PersistedState,
    running: bool,
    handles: HashMap<String, Vec<tokio::task::AbortHandle>>,
    adapters: HashMap<String, Arc<dyn MessagingAdapter>>,
    statuses: HashMap<String, PlatformRuntimeStatus>,
    logs: VecDeque<MessagingLogView>,
}

pub(crate) struct MessagingRuntime {
    data_dir: PathBuf,
    inner: StdMutex<MessagingInner>,
}

pub(crate) enum AuthResult {
    Allowed,
    Pending { code: String, created: bool },
    RateLimited,
}

pub(crate) struct PairingDecision {
    pub platform: String,
    pub user_id: String,
    pub user_name: String,
    pub approved: bool,
}

impl MessagingRuntime {
    pub(crate) fn new(data_dir: &Path) -> Self {
        let mut logs = VecDeque::new();
        let config = load_json::<MessagingConfig>(&data_dir.join(CONFIG_FILE), &mut logs, "config")
            .unwrap_or_default();
        let state = load_json::<PersistedState>(&data_dir.join(STATE_FILE), &mut logs, "state")
            .unwrap_or_default();
        Self {
            data_dir: data_dir.to_path_buf(),
            inner: StdMutex::new(MessagingInner {
                config,
                state,
                running: false,
                handles: HashMap::new(),
                adapters: HashMap::new(),
                statuses: HashMap::new(),
                logs,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MessagingInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save_config(&self, inner: &MessagingInner) {
        let path = self.data_dir.join(CONFIG_FILE);
        let _ = save_json(&path, &inner.config);
    }

    fn save_state(&self, inner: &MessagingInner) {
        let path = self.data_dir.join(STATE_FILE);
        let _ = save_json(&path, &inner.state);
    }

    fn log_locked(&self, inner: &mut MessagingInner, platform: &str, level: &str, message: &str) {
        inner.logs.push_back(MessagingLogView {
            at_ms: now_ms(),
            platform: platform.to_owned(),
            level: level.to_owned(),
            message: truncate_chars(message, 600),
        });
        while inner.logs.len() > MAX_LOGS {
            inner.logs.pop_front();
        }
    }

    pub(crate) fn log(&self, platform: &str, level: &str, message: &str) {
        let mut inner = self.lock();
        self.log_locked(&mut inner, platform, level, message);
    }

    pub(crate) fn is_running(&self) -> bool {
        self.lock().running
    }

    pub(crate) fn config_enabled(&self) -> bool {
        self.lock().config.enabled
    }

    pub(crate) fn snapshot(&self) -> MessagingStatusView {
        let inner = self.lock();
        let now = now_ms();
        let platforms =
            platform_specs()
                .into_iter()
                .map(|spec| {
                    let configured_settings = inner
                        .config
                        .platforms
                        .get(spec.id)
                        .cloned()
                        .unwrap_or_default();
                    let configured =
                        validate_platform_settings(spec.id, &configured_settings).is_ok();
                    let status = inner.statuses.get(spec.id).cloned().unwrap_or_else(|| {
                        PlatformRuntimeStatus {
                            state: "stopped".to_owned(),
                            ..PlatformRuntimeStatus::default()
                        }
                    });
                    let mut settings = BTreeMap::new();
                    let mut secrets_saved = BTreeMap::new();
                    for field in &spec.fields {
                        let value = configured_settings.get(field.key).unwrap_or("").to_owned();
                        if field.secret {
                            secrets_saved.insert(field.key.to_owned(), !value.is_empty());
                        } else if !value.is_empty() {
                            settings.insert(field.key.to_owned(), value);
                        }
                    }
                    let running = inner.handles.contains_key(spec.id);
                    MessagingPlatformView {
                        id: spec.id.to_owned(),
                        label: spec.label.to_owned(),
                        description: spec.description.to_owned(),
                        setup_url: spec.setup_url.to_owned(),
                        trusted_inbound: spec.trusted_inbound,
                        fields: spec.fields,
                        enabled: configured_settings.enabled,
                        configured,
                        running,
                        state: if inner.running
                            && !running
                            && configured_settings.enabled
                            && !configured
                        {
                            "error".to_owned()
                        } else {
                            status.state
                        },
                        detail: status.detail,
                        last_error: status.last_error,
                        last_event_at_ms: status.last_event_at_ms,
                        settings,
                        secrets_saved,
                    }
                })
                .collect();
        let pending = inner
            .state
            .pending
            .iter()
            .filter(|pending| pending.expires_at_ms > now)
            .map(|pending| PendingPairingView {
                code: pending.code.clone(),
                platform: pending.platform.clone(),
                platform_label: platform_label(&pending.platform),
                user_id: pending.user_id.clone(),
                user_name: pending.user_name.clone(),
                conversation_id: pending.conversation_id.clone(),
                created_at_ms: pending.created_at_ms,
                expires_at_ms: pending.expires_at_ms,
            })
            .collect();
        let allowed = inner
            .state
            .allowed
            .iter()
            .flat_map(|(platform, records)| {
                records.iter().map(move |record| AllowedUserView {
                    platform: platform.clone(),
                    platform_label: platform_label(platform),
                    user_id: record.user_id.clone(),
                    user_name: record.user_name.clone(),
                    approved_at_ms: record.approved_at_ms,
                })
            })
            .collect();
        MessagingStatusView {
            enabled: inner.config.enabled,
            running: inner.running,
            platforms,
            pairing: MessagingPairingView { pending, allowed },
            logs: inner.logs.iter().cloned().collect(),
        }
    }

    fn save_platform(&self, platform: &str, input: MessagingPlatformInput) -> Result<(), String> {
        let spec = platform_spec(platform)
            .ok_or_else(|| format!("unknown messaging platform: {platform}"))?;
        let mut inner = self.lock();
        let mut settings = inner
            .config
            .platforms
            .get(platform)
            .map(|existing| existing.settings.clone())
            .unwrap_or_default();
        for field in &spec.fields {
            let Some(value) = input.settings.get(field.key) else {
                continue;
            };
            let value = value.trim();
            if field.secret {
                if !value.is_empty() {
                    settings.insert(field.key.to_owned(), value.to_owned());
                }
            } else if value.is_empty() {
                settings.remove(field.key);
            } else {
                settings.insert(field.key.to_owned(), value.to_owned());
            }
        }
        let updated = PlatformSettings {
            enabled: input.enabled,
            settings,
        };
        if updated.enabled || !updated.settings.is_empty() {
            validate_platform_settings(platform, &updated)
                .map_err(|error| {
                    if updated.enabled {
                        error
                    } else {
                        // A disabled platform may still be partially filled in.
                        String::new()
                    }
                })
                .or_else(|error| if error.is_empty() { Ok(()) } else { Err(error) })?;
        }
        inner.config.platforms.insert(platform.to_owned(), updated);
        self.save_config(&inner);
        self.log_locked(
            &mut inner,
            platform,
            "info",
            if input.enabled {
                "Platform settings saved and enabled"
            } else {
                "Platform settings saved"
            },
        );
        Ok(())
    }

    fn set_enabled(&self, enabled: bool) {
        let mut inner = self.lock();
        inner.config.enabled = enabled;
        self.save_config(&inner);
        self.log_locked(
            &mut inner,
            "gateway",
            "info",
            if enabled {
                "Messaging gateway enabled"
            } else {
                "Messaging gateway disabled"
            },
        );
    }

    fn start_plan(&self) -> (bool, Vec<(String, PlatformSettings)>) {
        let inner = self.lock();
        if !inner.config.enabled {
            return (false, Vec::new());
        }
        let platforms = inner
            .config
            .platforms
            .iter()
            .filter(|(_, settings)| settings.enabled)
            .map(|(platform, settings)| (platform.clone(), settings.clone()))
            .collect();
        (true, platforms)
    }

    fn register_adapter(&self, platform: &str, adapter: Arc<dyn MessagingAdapter>) {
        self.lock().adapters.insert(platform.to_owned(), adapter);
    }

    fn adapter(&self, platform: &str) -> Option<Arc<dyn MessagingAdapter>> {
        self.lock().adapters.get(platform).cloned()
    }

    fn register_running(&self, platform: &str, handles: Vec<tokio::task::AbortHandle>) {
        let mut inner = self.lock();
        inner.handles.insert(platform.to_owned(), handles);
        inner.statuses.insert(
            platform.to_owned(),
            PlatformRuntimeStatus {
                state: "starting".to_owned(),
                ..PlatformRuntimeStatus::default()
            },
        );
    }

    fn begin_running(&self) {
        let mut inner = self.lock();
        inner.running = true;
        inner.handles.clear();
        inner.adapters.clear();
        inner.statuses.clear();
        let enabled_platforms = inner
            .config
            .platforms
            .iter()
            .filter(|(_, settings)| settings.enabled)
            .map(|(platform, _)| platform.clone())
            .collect::<Vec<_>>();
        for platform in enabled_platforms {
            inner.statuses.insert(
                platform,
                PlatformRuntimeStatus {
                    state: "starting".to_owned(),
                    ..PlatformRuntimeStatus::default()
                },
            );
        }
    }

    fn stop_all(&self) {
        let mut inner = self.lock();
        for (_, handles) in inner.handles.drain() {
            for handle in handles {
                handle.abort();
            }
        }
        inner.adapters.clear();
        inner.running = false;
        for status in inner.statuses.values_mut() {
            status.state = "stopped".to_owned();
            status.detail = None;
        }
    }

    pub(crate) fn set_status(
        &self,
        platform: &str,
        state: &str,
        detail: Option<String>,
        error: Option<String>,
    ) {
        let mut inner = self.lock();
        let status = inner.statuses.entry(platform.to_owned()).or_default();
        status.state = state.to_owned();
        if detail.is_some() {
            status.detail = detail;
        }
        if let Some(error) = error {
            status.last_error = Some(truncate_chars(&error, 500));
        } else if state == "connected" {
            status.last_error = None;
        }
    }

    pub(crate) fn mark_event(&self, platform: &str) {
        let mut inner = self.lock();
        let status = inner.statuses.entry(platform.to_owned()).or_default();
        status.last_event_at_ms = Some(now_ms());
    }

    pub(crate) fn authorize(
        &self,
        platform: &str,
        sender_id: &str,
        sender_name: &str,
        conversation_id: &str,
    ) -> AuthResult {
        let Some(spec) = platform_spec(platform) else {
            return AuthResult::RateLimited;
        };
        if spec.trusted_inbound {
            return AuthResult::Allowed;
        }
        let mut inner = self.lock();
        let configured = inner
            .config
            .platforms
            .get(platform)
            .cloned()
            .unwrap_or_default();
        if is_allowed_in_list(configured.get("allowed_users"), sender_id, sender_name) {
            return AuthResult::Allowed;
        }
        if inner
            .state
            .allowed
            .get(platform)
            .is_some_and(|records| records.iter().any(|record| record.user_id == sender_id))
        {
            return AuthResult::Allowed;
        }
        let now = now_ms();
        if let Some(existing) = inner
            .state
            .pending
            .iter()
            .find(|pending| pending.platform == platform && pending.user_id == sender_id)
            && existing.expires_at_ms > now
        {
            return AuthResult::Pending {
                code: existing.code.clone(),
                created: false,
            };
        }
        inner
            .state
            .pending
            .retain(|pending| pending.expires_at_ms > now);
        let request_key = format!("{platform}:{sender_id}");
        if inner
            .state
            .last_requests
            .get(&request_key)
            .is_some_and(|last| now - *last < PAIRING_RATE_LIMIT_MS)
        {
            return AuthResult::RateLimited;
        }
        if inner
            .state
            .pending
            .iter()
            .filter(|pending| pending.platform == platform)
            .count()
            >= MAX_PENDING_PER_PLATFORM
        {
            return AuthResult::RateLimited;
        }
        let code = pairing_code();
        inner.state.pending.push(PendingRecord {
            code: code.clone(),
            platform: platform.to_owned(),
            user_id: sender_id.to_owned(),
            user_name: sender_name.to_owned(),
            conversation_id: conversation_id.to_owned(),
            created_at_ms: now,
            expires_at_ms: now + PAIRING_TTL_MS,
        });
        inner.state.last_requests.insert(request_key, now);
        self.save_state(&inner);
        self.log_locked(
            &mut inner,
            platform,
            "info",
            &format!("Pairing requested by {sender_name} ({sender_id})"),
        );
        AuthResult::Pending {
            code,
            created: true,
        }
    }

    fn decide_pairing(&self, code: &str, approve: bool) -> Result<PairingDecision, String> {
        let mut inner = self.lock();
        let now = now_ms();
        let Some(index) = inner
            .state
            .pending
            .iter()
            .position(|pending| pending.code.eq_ignore_ascii_case(code.trim()))
        else {
            return Err("that pairing code is no longer pending".to_owned());
        };
        let pending = inner.state.pending.remove(index);
        if pending.expires_at_ms <= now {
            self.save_state(&inner);
            return Err("that pairing code has expired".to_owned());
        }
        if approve {
            let records = inner
                .state
                .allowed
                .entry(pending.platform.clone())
                .or_default();
            if !records
                .iter()
                .any(|record| record.user_id == pending.user_id)
            {
                records.push(AllowedRecord {
                    user_id: pending.user_id.clone(),
                    user_name: pending.user_name.clone(),
                    approved_at_ms: now,
                });
            }
        }
        self.save_state(&inner);
        self.log_locked(
            &mut inner,
            &pending.platform,
            "info",
            &format!(
                "{} pairing for {} ({})",
                if approve { "Approved" } else { "Declined" },
                pending.user_name,
                pending.user_id
            ),
        );
        Ok(PairingDecision {
            platform: pending.platform,
            user_id: pending.user_id,
            user_name: pending.user_name,
            approved: approve,
        })
    }

    fn revoke_user(&self, platform: &str, user_id: &str) -> Result<bool, String> {
        let mut inner = self.lock();
        let mut removed = false;
        if let Some(records) = inner.state.allowed.get_mut(platform) {
            let before = records.len();
            records.retain(|record| record.user_id != user_id);
            removed = records.len() != before;
        }
        if let Some(settings) = inner.config.platforms.get_mut(platform)
            && let Some(value) = settings.settings.get("allowed_users")
        {
            let remaining = value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty() && *item != user_id)
                .collect::<Vec<_>>()
                .join(", ");
            if remaining.is_empty() {
                settings.settings.remove("allowed_users");
            } else if remaining != value.as_str() {
                settings
                    .settings
                    .insert("allowed_users".to_owned(), remaining);
            }
            removed = true;
        }
        self.save_state(&inner);
        self.save_config(&inner);
        if removed {
            self.log_locked(
                &mut inner,
                platform,
                "info",
                &format!("Revoked pairing for {user_id}"),
            );
        }
        Ok(removed)
    }

    fn binding_key(platform: &str, conversation_id: &str) -> String {
        format!("{platform}:{conversation_id}")
    }

    pub(crate) fn binding(&self, platform: &str, conversation_id: &str) -> Option<SessionBinding> {
        self.lock()
            .state
            .bindings
            .get(&Self::binding_key(platform, conversation_id))
            .cloned()
    }

    pub(crate) fn set_binding(
        &self,
        platform: &str,
        conversation_id: &str,
        binding: SessionBinding,
    ) {
        let mut inner = self.lock();
        inner
            .state
            .bindings
            .insert(Self::binding_key(platform, conversation_id), binding);
        self.save_state(&inner);
    }

    pub(crate) fn clear_binding(&self, platform: &str, conversation_id: &str) {
        let mut inner = self.lock();
        inner
            .state
            .bindings
            .remove(&Self::binding_key(platform, conversation_id));
        self.save_state(&inner);
    }
}

fn platform_label(id: &str) -> String {
    platform_spec(id)
        .map(|spec| spec.label.to_owned())
        .unwrap_or_else(|| id.to_owned())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

fn pairing_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let bytes = Uuid::new_v4().into_bytes();
    bytes
        .iter()
        .take(8)
        .map(|byte| ALPHABET[(byte % ALPHABET.len() as u8) as usize] as char)
        .collect()
}

fn load_json<T: serde::de::DeserializeOwned>(
    path: &Path,
    logs: &mut VecDeque<MessagingLogView>,
    label: &str,
) -> Option<T> {
    let content = fs::read_to_string(path).ok()?;
    match serde_json::from_str::<T>(&content) {
        Ok(value) => Some(value),
        Err(error) => {
            logs.push_back(MessagingLogView {
                at_ms: now_ms(),
                platform: "gateway".to_owned(),
                level: "error".to_owned(),
                message: format!("Could not parse messaging {label} file: {error}"),
            });
            None
        }
    }
}

fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
    }
    file.write_all(&bytes).map_err(|error| error.to_string())
}

#[derive(Default)]
struct ActiveConversation {
    pending: HashMap<String, String>,
    queue: VecDeque<InboundMessage>,
}

#[derive(Default)]
struct PlatformState {
    active: StdMutex<HashMap<String, ActiveConversation>>,
}

struct PreparedSession {
    session_id: String,
    profile_id: Option<String>,
}

impl Engine {
    pub(crate) fn messaging_runtime(&self) -> Arc<MessagingRuntime> {
        Arc::clone(&self.inner.messaging)
    }

    pub fn messaging_status(&self) -> MessagingStatusView {
        self.messaging_runtime().snapshot()
    }

    pub fn messaging_decide_pairing(
        &self,
        code: &str,
        approve: bool,
    ) -> Result<MessagingStatusView, EngineError> {
        let decision = self
            .messaging_runtime()
            .decide_pairing(code, approve)
            .map_err(EngineError::Messaging)?;
        let _ = decision.approved;
        let _ = decision.platform;
        let _ = decision.user_id;
        let _ = decision.user_name;
        Ok(self.messaging_status())
    }

    pub fn messaging_revoke_user(
        &self,
        platform: &str,
        user_id: &str,
    ) -> Result<MessagingStatusView, EngineError> {
        self.messaging_runtime()
            .revoke_user(platform, user_id)
            .map_err(EngineError::Messaging)?;
        Ok(self.messaging_status())
    }

    pub async fn messaging_save_platform(
        &self,
        platform: &str,
        input: MessagingPlatformInput,
    ) -> Result<MessagingStatusView, EngineError> {
        self.messaging_runtime()
            .save_platform(platform, input)
            .map_err(EngineError::Messaging)?;
        if self.messaging_runtime().is_running() {
            self.messaging_restart().await?;
        }
        Ok(self.messaging_status())
    }

    pub async fn messaging_set_enabled(
        &self,
        enabled: bool,
    ) -> Result<MessagingStatusView, EngineError> {
        self.messaging_runtime().set_enabled(enabled);
        if enabled {
            self.messaging_restart().await?;
        } else {
            self.messaging_stop();
        }
        Ok(self.messaging_status())
    }

    pub async fn messaging_autostart(&self) {
        if self.messaging_runtime().config_enabled() {
            let _ = self.messaging_restart().await;
        }
    }

    pub fn messaging_stop(&self) {
        self.messaging_runtime().stop_all();
    }

    /// Send a proactive message to a chat on a running messaging platform.
    pub async fn messaging_send_text(
        &self,
        platform: &str,
        conversation_id: &str,
        text: &str,
    ) -> Result<(), EngineError> {
        let adapter = self
            .messaging_runtime()
            .adapter(platform)
            .ok_or_else(|| EngineError::Messaging(format!("{platform} is not connected")))?;
        let limit = platform_message_limit(platform).min(4000);
        let chunks = split_message(text, limit);
        if chunks.is_empty() {
            return Ok(());
        }
        for chunk in chunks {
            adapter
                .send(OutboundMessage {
                    conversation_id: conversation_id.to_owned(),
                    text: chunk,
                    buttons: Vec::new(),
                    reply_to: None,
                })
                .await
                .map_err(EngineError::Messaging)?;
        }
        Ok(())
    }

    pub async fn messaging_restart(&self) -> Result<MessagingStatusView, EngineError> {
        let runtime = self.messaging_runtime();
        runtime.stop_all();
        let (enabled, plan) = runtime.start_plan();
        if !enabled {
            return Ok(runtime.snapshot());
        }
        runtime.begin_running();
        for (platform, settings) in plan {
            match build_adapter(&platform, &settings) {
                Ok(adapter) => {
                    runtime.register_adapter(&platform, Arc::clone(&adapter));
                    let handles = self.spawn_platform(&platform, adapter);
                    runtime.register_running(&platform, handles);
                    runtime.log(&platform, "info", "Adapter starting");
                }
                Err(error) => {
                    runtime.log(&platform, "error", &error);
                    runtime.set_status(&platform, "error", None, Some(error));
                }
            }
        }
        Ok(runtime.snapshot())
    }

    fn spawn_platform(
        &self,
        platform: &str,
        adapter: Arc<dyn MessagingAdapter>,
    ) -> Vec<tokio::task::AbortHandle> {
        let engine = self.clone();
        let platform_name = platform.to_owned();
        let (events, receiver) = unbounded_channel();
        let run_adapter = Arc::clone(&adapter);
        let run_events = events.clone();
        let run_task = tokio::spawn(async move {
            run_adapter.run(run_events).await;
        });
        let run_abort = run_task.abort_handle();
        drop(events);
        let state = Arc::new(PlatformState::default());
        let controller = tokio::spawn(async move {
            platform_loop(engine, adapter, platform_name, receiver, state).await;
            run_abort.abort();
        });
        vec![controller.abort_handle(), run_task.abort_handle()]
    }

    async fn messaging_prepare_session(
        &self,
        platform: &str,
        conversation_id: &str,
    ) -> Result<PreparedSession, String> {
        let runtime = self.messaging_runtime();
        let binding = runtime.binding(platform, conversation_id);
        let active_root = self.active_project_root().await;
        if let Some(binding) = binding.clone() {
            let binding_root = PathBuf::from(&binding.project_root);
            let must_open = active_root.as_ref() != Some(&binding_root);
            if must_open {
                if !binding_root.is_dir() {
                    return Err(format!(
                        "The project linked to this chat no longer exists: {}",
                        binding_root.display()
                    ));
                }
                self.open_project(&binding_root)
                    .await
                    .map_err(|error| format!("Could not reopen project: {error}"))?;
            }
            let exists = self
                .agent_store()
                .agent_session(&binding.session_id)
                .map_err(|error| error.to_string())?
                .is_some();
            let root_now = self.active_project_root().await;
            if exists && root_now.as_ref() == Some(&binding_root) {
                return Ok(PreparedSession {
                    session_id: binding.session_id,
                    profile_id: binding.profile_id,
                });
            }
        }
        let Some(root) = self.active_project_root().await else {
            return Err(
                "No project is open in Elucid. Send `/open /path/to/project` to open one from your phone, or open a project on the computer first."
                    .to_owned(),
            );
        };
        let session = self
            .agent_create_session(AgentSessionCreateRequest {
                mode: AgentMode::Build,
            })
            .await
            .map_err(|error| error.to_string())?;
        let profile_id = binding.and_then(|binding| binding.profile_id);
        runtime.set_binding(
            platform,
            conversation_id,
            SessionBinding {
                session_id: session.id.clone(),
                project_root: root.to_string_lossy().into_owned(),
                profile_id: profile_id.clone(),
                updated_at_ms: now_ms(),
            },
        );
        Ok(PreparedSession {
            session_id: session.id,
            profile_id,
        })
    }

    fn messaging_update_profile(
        &self,
        platform: &str,
        conversation_id: &str,
        profile_id: Option<String>,
    ) {
        let runtime = self.messaging_runtime();
        if let Some(mut binding) = runtime.binding(platform, conversation_id) {
            binding.profile_id = profile_id;
            binding.updated_at_ms = now_ms();
            runtime.set_binding(platform, conversation_id, binding);
        }
    }
}

async fn platform_loop(
    engine: Engine,
    adapter: Arc<dyn MessagingAdapter>,
    platform: String,
    mut receiver: tokio::sync::mpsc::UnboundedReceiver<AdapterEvent>,
    state: Arc<PlatformState>,
) {
    while let Some(event) = receiver.recv().await {
        match event {
            AdapterEvent::Connected(detail) => {
                engine.messaging_runtime().set_status(
                    &platform,
                    "connected",
                    Some(detail.clone()),
                    None,
                );
                engine
                    .messaging_runtime()
                    .log(&platform, "info", &format!("Connected: {detail}"));
            }
            AdapterEvent::Disconnected(error) => match &error {
                Some(error) => {
                    engine.messaging_runtime().set_status(
                        &platform,
                        "error",
                        None,
                        Some(error.clone()),
                    );
                    engine.messaging_runtime().log(
                        &platform,
                        "error",
                        &format!("Connection lost: {error}"),
                    );
                }
                None => {
                    engine
                        .messaging_runtime()
                        .set_status(&platform, "starting", None, None);
                }
            },
            AdapterEvent::Log { level, message } => {
                engine.messaging_runtime().log(&platform, level, &message);
            }
            AdapterEvent::Message(message) => {
                engine.messaging_runtime().mark_event(&platform);
                handle_inbound(&engine, &adapter, &platform, &state, message).await;
            }
            AdapterEvent::Action(action) => {
                engine.messaging_runtime().mark_event(&platform);
                handle_action(&engine, &adapter, &platform, &state, action).await;
            }
        }
    }
}

async fn send_text(adapter: &Arc<dyn MessagingAdapter>, conversation_id: &str, text: &str) {
    let _ = adapter
        .send(OutboundMessage {
            conversation_id: conversation_id.to_owned(),
            text: text.to_owned(),
            buttons: Vec::new(),
            reply_to: None,
        })
        .await;
}

async fn send_with_buttons(
    adapter: &Arc<dyn MessagingAdapter>,
    conversation_id: &str,
    text: &str,
    buttons: Vec<OutboundButton>,
) {
    let _ = adapter
        .send(OutboundMessage {
            conversation_id: conversation_id.to_owned(),
            text: text.to_owned(),
            buttons,
            reply_to: None,
        })
        .await;
}

fn platform_message_limit(platform: &str) -> usize {
    match platform {
        "telegram" => 4096,
        "discord" => 2000,
        "slack" => 3900,
        "matrix" => 16000,
        "mattermost" => 16000,
        "rocketchat" => 4000,
        "zulip" => 10000,
        "ntfy" => 4000,
        "irc" => 400,
        "bridge" => 16000,
        _ => 4000,
    }
}

async fn handle_inbound(
    engine: &Engine,
    adapter: &Arc<dyn MessagingAdapter>,
    platform: &str,
    state: &Arc<PlatformState>,
    message: InboundMessage,
) {
    let runtime = engine.messaging_runtime();
    match runtime.authorize(
        platform,
        &message.sender_id,
        &message.sender_name,
        &message.conversation_id,
    ) {
        AuthResult::Allowed => {}
        AuthResult::Pending { code, created } => {
            runtime.log(
                platform,
                "info",
                &format!(
                    "{} from {} ({})",
                    if created {
                        "Pairing code issued"
                    } else {
                        "Pairing still pending"
                    },
                    message.sender_name,
                    message.sender_id
                ),
            );
            let text = format!(
                "🔒 This chat is not paired with Elucid yet.\n\nPairing code: `{code}`\n\nOpen Elucid → Phone & messaging and approve this code. It expires in one hour."
            );
            send_text(adapter, &message.conversation_id, &text).await;
            return;
        }
        AuthResult::RateLimited => {
            send_text(
                adapter,
                &message.conversation_id,
                "⏳ A pairing request is already pending or was requested recently. Approve it in Elucid → Phone & messaging, or try again in a few minutes.",
            )
            .await;
            return;
        }
    }
    let trimmed = message.text.trim();
    if trimmed.starts_with('/') {
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        let raw_command = parts.next().unwrap_or("");
        let args = parts.next().unwrap_or("").trim();
        let command = raw_command
            .to_lowercase()
            .split('@')
            .next()
            .unwrap_or("")
            .trim_start_matches('/')
            .to_owned();
        if let Err(error) =
            handle_command(engine, adapter, platform, state, &message, &command, args).await
        {
            runtime.log(
                platform,
                "error",
                &format!("Command {command} failed: {error}"),
            );
            send_text(adapter, &message.conversation_id, &format!("❌ {error}")).await;
        }
        return;
    }
    if trimmed.is_empty() && message.attachments.is_empty() {
        return;
    }
    let queued_position = {
        let mut active = state
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(conversation) = active.get_mut(&message.conversation_id) {
            conversation.queue.push_back(message.clone());
            Some(conversation.queue.len())
        } else {
            active.insert(
                message.conversation_id.clone(),
                ActiveConversation::default(),
            );
            None
        }
    };
    if let Some(position) = queued_position {
        send_text(
            adapter,
            &message.conversation_id,
            &format!("⏳ Still working on the previous message. Your message is queued (#{position}). Send /stop to interrupt."),
        )
        .await;
        return;
    }
    let engine = engine.clone();
    let adapter = Arc::clone(adapter);
    let platform = platform.to_owned();
    let state = Arc::clone(state);
    tokio::spawn(async move {
        run_turn_task(engine, adapter, platform, state, message).await;
    });
}

fn take_next_queued(state: &Arc<PlatformState>, conversation_id: &str) -> Option<InboundMessage> {
    let mut active = state
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut conversation = active.remove(conversation_id)?;
    let next = conversation.queue.pop_front();
    if next.is_some() {
        active.insert(conversation_id.to_owned(), conversation);
    }
    next
}

fn resolve_approval_code(code: &str) -> String {
    let cleaned = code.trim();
    if cleaned.len() >= 8 {
        cleaned[..8].to_ascii_uppercase()
    } else {
        cleaned.to_ascii_uppercase()
    }
}

async fn run_turn_task(
    engine: Engine,
    adapter: Arc<dyn MessagingAdapter>,
    platform: String,
    state: Arc<PlatformState>,
    mut message: InboundMessage,
) {
    loop {
        let conversation_id = message.conversation_id.clone();
        let result = run_turn_inner(&engine, &adapter, &platform, &state, &message).await;
        if let Err(error) = result {
            engine
                .messaging_runtime()
                .log(&platform, "error", &format!("Turn failed: {error}"));
            send_text(&adapter, &conversation_id, &format!("❌ {error}")).await;
        }
        match take_next_queued(&state, &conversation_id) {
            Some(next) => message = next,
            None => break,
        }
    }
}

async fn run_turn_inner(
    engine: &Engine,
    adapter: &Arc<dyn MessagingAdapter>,
    platform: &str,
    state: &Arc<PlatformState>,
    message: &InboundMessage,
) -> Result<(), String> {
    let prepared = engine
        .messaging_prepare_session(platform, &message.conversation_id)
        .await?;
    let typing_adapter = Arc::clone(adapter);
    let typing_conversation = message.conversation_id.clone();
    let typing_task = tokio::spawn(async move {
        loop {
            let _ = typing_adapter.send_typing(&typing_conversation).await;
            tokio::time::sleep(Duration::from_secs(4)).await;
        }
    });
    let typing_abort = typing_task.abort_handle();

    let prompt = {
        let text = message.text.trim();
        if text.is_empty() {
            "Look at the attached image and respond to it.".to_owned()
        } else {
            let limited = truncate_chars(text, 60_000);
            if message.attachments.is_empty() {
                limited
            } else {
                format!(
                    "{limited}\n\n[{} image attachment(s) included]",
                    message.attachments.len()
                )
            }
        }
    };
    let request = AgentSendRequest {
        session_id: prepared.session_id.clone(),
        prompt,
        profile_id: prepared.profile_id.clone(),
        consent_remote: true,
        skill_activations: Vec::new(),
        context_items: Vec::new(),
        images: message
            .attachments
            .iter()
            .map(|attachment| attachment.data_url.clone())
            .collect(),
    };
    let (event_tx, mut event_rx) = unbounded_channel::<AgentStreamEvent>();
    let send_engine = engine.clone();
    let send_task = tokio::spawn(async move { send_engine.agent_send(request, event_tx).await });

    let mut final_text: Option<String> = None;
    let mut sent_error = false;
    let mut stopped = false;
    let mut progress_count = 0usize;
    let conversation_id = message.conversation_id.clone();
    let limit = platform_message_limit(platform);
    while let Some(event) = event_rx.recv().await {
        match event {
            AgentStreamEvent::Delta { .. } | AgentStreamEvent::Usage { .. } => {}
            AgentStreamEvent::Message { message } => {
                if message.role != "assistant" {
                    continue;
                }
                if let Some(tool_call) = message.metadata.get("toolCall") {
                    let tool = tool_call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    if tool == "format_error" {
                        continue;
                    }
                    if progress_count < 10 {
                        progress_count += 1;
                        let summary = tool_call
                            .get("summary")
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let line = if summary.is_empty() {
                            format!("🔧 {tool}")
                        } else {
                            format!("🔧 {tool}: {summary}")
                        };
                        send_text(
                            adapter,
                            &conversation_id,
                            &truncate_chars(&line, limit.min(1200)),
                        )
                        .await;
                    }
                } else if !message.content.trim().is_empty() {
                    final_text = Some(message.content);
                }
            }
            AgentStreamEvent::ApprovalRequested {
                call_id,
                tool,
                summary,
                details,
                diff,
            } => {
                let _ = details;
                let code = pairing_code();
                {
                    let mut active = state
                        .active
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    let conversation = active.entry(conversation_id.clone()).or_default();
                    conversation.pending.insert(code.clone(), call_id);
                }
                let mut text = format!("🛡️ Approval needed for {tool}\n\n{summary}");
                if let Some(diff) = diff
                    && !diff.trim().is_empty()
                {
                    text.push_str("\n\n```diff\n");
                    text.push_str(&truncate_chars(diff.trim(), 1200));
                    text.push_str("\n```");
                }
                text.push_str(&format!(
                    "\n\nTap a button, or reply /approve {code} or /deny {code}."
                ));
                let buttons = vec![
                    OutboundButton {
                        value: format!("ap:{code}:y"),
                        label: "Approve".to_owned(),
                    },
                    OutboundButton {
                        value: format!("ap:{code}:n"),
                        label: "Deny".to_owned(),
                    },
                ];
                send_with_buttons(adapter, &conversation_id, &text, buttons).await;
            }
            AgentStreamEvent::Done { .. } => {}
            AgentStreamEvent::Cancelled { .. } => {
                stopped = true;
            }
            AgentStreamEvent::Error { message, .. } => {
                sent_error = true;
                send_text(adapter, &conversation_id, &format!("❌ {message}")).await;
            }
        }
    }
    let result = send_task.await;
    typing_abort.abort();
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            if !sent_error {
                sent_error = true;
                send_text(adapter, &conversation_id, &format!("❌ {error}")).await;
            }
        }
        Err(error) => {
            if !sent_error {
                sent_error = true;
                send_text(
                    adapter,
                    &conversation_id,
                    &format!("❌ Agent task failed: {error}"),
                )
                .await;
            }
        }
    }
    if stopped && !sent_error {
        send_text(adapter, &conversation_id, "🛑 Stopped.").await;
    }
    if let Some(text) = final_text {
        for chunk in split_message(&text, limit) {
            send_text(adapter, &conversation_id, &chunk).await;
        }
    } else if !sent_error && !stopped {
        send_text(
            adapter,
            &conversation_id,
            "The agent finished without a text reply. Check the session in Elucid for details.",
        )
        .await;
    }
    Ok(())
}

async fn handle_action(
    engine: &Engine,
    adapter: &Arc<dyn MessagingAdapter>,
    platform: &str,
    state: &Arc<PlatformState>,
    action: InboundAction,
) {
    let runtime = engine.messaging_runtime();
    match runtime.authorize(
        platform,
        &action.sender_id,
        &action.sender_name,
        &action.conversation_id,
    ) {
        AuthResult::Allowed => {}
        _ => {
            let _ = adapter
                .ack_action(&action.action_id, "This chat is not paired yet")
                .await;
            return;
        }
    }
    let Some(rest) = action.value.strip_prefix("ap:") else {
        let _ = adapter
            .ack_action(&action.action_id, "Unsupported action")
            .await;
        return;
    };
    let Some((code, decision_char)) = rest.split_once(':') else {
        let _ = adapter
            .ack_action(&action.action_id, "Invalid action")
            .await;
        return;
    };
    let call_id = {
        let mut active = state
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        active
            .get_mut(&action.conversation_id)
            .and_then(|conversation| conversation.pending.remove(&code.to_ascii_uppercase()))
    };
    let Some(call_id) = call_id else {
        let _ = adapter
            .ack_action(&action.action_id, "Already handled or expired")
            .await;
        return;
    };
    let decision = if decision_char == "y" {
        AgentApprovalDecision::Approve
    } else {
        AgentApprovalDecision::Deny
    };
    let approved = matches!(decision, AgentApprovalDecision::Approve);
    let _ = adapter
        .ack_action(
            &action.action_id,
            if approved { "Approved" } else { "Denied" },
        )
        .await;
    match engine.agent_approve(&call_id, decision) {
        Ok(()) => {
            runtime.log(
                platform,
                "info",
                if approved {
                    "Tool call approved from chat"
                } else {
                    "Tool call denied from chat"
                },
            );
            send_text(
                adapter,
                &action.conversation_id,
                if approved {
                    "✅ Approved — continuing."
                } else {
                    "❌ Denied."
                },
            )
            .await;
        }
        Err(_) => {
            send_text(
                adapter,
                &action.conversation_id,
                "That approval has already expired or was handled.",
            )
            .await;
        }
    }
}

fn command_help() -> String {
    "Elucid phone commands:\n\
/help — this list\n\
/whoami — your platform user and chat IDs\n\
/open [path] — show or open a project folder\n\
/new — start a fresh agent session in this chat\n\
/sessions — recent sessions for the open project\n\
/resume <id> — switch this chat to an existing session\n\
/status — project, session, model and queue status\n\
/model [name|id|model] — list or choose the AI provider\n\
/mode [ask|plan|build] — show or change the session mode\n\
/stop — interrupt the current turn\n\
/approve [code] — approve a pending tool call\n\
/deny [code] — deny a pending tool call\n\
/schedule <when> | <prompt> — run a read-only agent task on a schedule and send the result here (e.g. /schedule every weekday at 9 | Review open TODOs)\n\
/tasks — list scheduled agent tasks; /tasks cancel <id> removes one\n\
/reset — unlink this chat's session (next message starts a new one)"
        .to_owned()
}

async fn handle_command(
    engine: &Engine,
    adapter: &Arc<dyn MessagingAdapter>,
    platform: &str,
    state: &Arc<PlatformState>,
    message: &InboundMessage,
    command: &str,
    args: &str,
) -> Result<(), String> {
    let conversation = &message.conversation_id;
    let runtime = engine.messaging_runtime();
    match command {
        "help" | "start" => {
            send_text(adapter, conversation, &command_help()).await;
        }
        "whoami" => {
            let bound = runtime
                .binding(platform, conversation)
                .is_some_and(|binding| {
                    engine
                        .agent_store()
                        .agent_session(&binding.session_id)
                        .ok()
                        .flatten()
                        .is_some()
                });
            send_text(
                adapter,
                conversation,
                &format!(
                    "Platform: {platform}\nUser ID: {}\nName: {}\nChat ID: {}\nSession linked: {}",
                    message.sender_id,
                    message.sender_name,
                    conversation,
                    if bound { "yes" } else { "no" }
                ),
            )
            .await;
        }
        "open" => {
            if args.is_empty() {
                let current = engine
                    .active_project_root()
                    .await
                    .map(|root| root.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "No project is open.".to_owned());
                send_text(
                    adapter,
                    conversation,
                    &format!("Active project: {current}\nUse `/open /path/to/project` to open another folder."),
                )
                .await;
                return Ok(());
            }
            let expanded = if args == "~" {
                std::env::var("HOME").unwrap_or_else(|_| args.to_owned())
            } else if let Some(rest) = args.strip_prefix("~/") {
                PathBuf::from(std::env::var("HOME").unwrap_or_default())
                    .join(rest)
                    .to_string_lossy()
                    .into_owned()
            } else {
                args.trim_matches('`').to_owned()
            };
            let path = PathBuf::from(&expanded);
            let path = path
                .canonicalize()
                .map_err(|error| format!("Could not open {expanded}: {error}"))?;
            if !path.is_dir() {
                return Err(format!("{} is not a folder", path.display()));
            }
            let summary = engine
                .open_project(&path)
                .await
                .map_err(|error| error.to_string())?;
            runtime.clear_binding(platform, conversation);
            send_text(
                adapter,
                conversation,
                &format!(
                    "📂 Opened {} ({} indexed files).\nSend a message to start a new session, or /sessions to resume one.",
                    summary.root, summary.files
                ),
            )
            .await;
        }
        "new" => {
            if is_conversation_running(state, conversation) {
                send_text(
                    adapter,
                    conversation,
                    "A turn is still running. Send /stop first, then /new.",
                )
                .await;
                return Ok(());
            }
            let _ = engine.active_project_root().await.ok_or_else(|| {
                "No project is open. Send `/open /path/to/project` first.".to_owned()
            })?;
            let previous_profile = runtime
                .binding(platform, conversation)
                .and_then(|binding| binding.profile_id);
            let session = engine
                .agent_create_session(AgentSessionCreateRequest {
                    mode: AgentMode::Build,
                })
                .await
                .map_err(|error| error.to_string())?;
            let root = engine.active_project_root().await;
            runtime.set_binding(
                platform,
                conversation,
                SessionBinding {
                    session_id: session.id.clone(),
                    project_root: root
                        .map(|root| root.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    profile_id: previous_profile,
                    updated_at_ms: now_ms(),
                },
            );
            send_text(
                adapter,
                conversation,
                &format!(
                    "✨ New session started in build mode ({}). Send your first message.",
                    short_id(&session.id)
                ),
            )
            .await;
        }
        "sessions" => {
            let sessions = engine
                .agent_sessions()
                .await
                .map_err(|error| error.to_string())?;
            if sessions.is_empty() {
                send_text(
                    adapter,
                    conversation,
                    "No agent sessions in the open project yet. Send a message to create one.",
                )
                .await;
                return Ok(());
            }
            let current = runtime
                .binding(platform, conversation)
                .map(|binding| binding.session_id);
            let mut lines = vec!["Recent sessions (use `/resume <id>`):".to_owned()];
            for session in sessions.iter().take(10) {
                let marker = if current.as_deref() == Some(session.id.as_str()) {
                    "•"
                } else {
                    "◦"
                };
                lines.push(format!(
                    "{marker} {} — {} [{}]{}",
                    short_id(&session.id),
                    truncate_chars(&session.title, 48),
                    match session.mode {
                        AgentMode::Ask => "ask",
                        AgentMode::Plan => "plan",
                        AgentMode::Build => "build",
                    },
                    if session.running { " running" } else { "" }
                ));
            }
            send_text(adapter, conversation, &lines.join("\n")).await;
        }
        "resume" => {
            if is_conversation_running(state, conversation) {
                send_text(
                    adapter,
                    conversation,
                    "A turn is still running. Send /stop first.",
                )
                .await;
                return Ok(());
            }
            if args.is_empty() {
                send_text(
                    adapter,
                    conversation,
                    "Use `/resume <id>`. Send /sessions to list them.",
                )
                .await;
                return Ok(());
            }
            let _ = engine.active_project_root().await.ok_or_else(|| {
                "No project is open. Send `/open /path/to/project` first.".to_owned()
            })?;
            let prefix = args.trim().to_ascii_lowercase();
            let sessions = engine
                .agent_sessions()
                .await
                .map_err(|error| error.to_string())?;
            let matches = sessions
                .iter()
                .filter(|session| session.id.to_ascii_lowercase().starts_with(&prefix))
                .collect::<Vec<_>>();
            if matches.is_empty() {
                return Err(format!("No session starts with {prefix}."));
            }
            if matches.len() > 1 {
                return Err(format!(
                    "{} sessions start with {prefix}; use a longer id.",
                    matches.len()
                ));
            }
            let session = matches[0];
            let previous_profile = runtime
                .binding(platform, conversation)
                .and_then(|binding| binding.profile_id)
                .or_else(|| session.provider_id.clone());
            let root = engine.active_project_root().await;
            runtime.set_binding(
                platform,
                conversation,
                SessionBinding {
                    session_id: session.id.clone(),
                    project_root: root
                        .map(|root| root.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    profile_id: previous_profile,
                    updated_at_ms: now_ms(),
                },
            );
            send_text(
                adapter,
                conversation,
                &format!(
                    "🔗 Resumed {} — {}",
                    short_id(&session.id),
                    truncate_chars(&session.title, 60)
                ),
            )
            .await;
        }
        "stop" => {
            let target = runtime
                .binding(platform, conversation)
                .map(|binding| binding.session_id);
            if is_conversation_running(state, conversation) {
                if let Some(session_id) = target {
                    engine.agent_cancel_session(&session_id);
                }
                send_text(adapter, conversation, "🛑 Stopping the current turn.").await;
            } else {
                send_text(adapter, conversation, "Nothing is running in this chat.").await;
            }
        }
        "status" => {
            let root = engine
                .active_project_root()
                .await
                .map(|root| root.to_string_lossy().into_owned())
                .unwrap_or_else(|| "none".to_owned());
            let binding = runtime.binding(platform, conversation);
            let mut lines = vec![
                format!("📁 Project: {root}"),
                format!("🤖 Platform: {platform}"),
                format!(
                    "🚦 Gateway: {}",
                    if runtime.is_running() {
                        "running"
                    } else {
                        "stopped"
                    }
                ),
            ];
            if let Some(binding) = binding {
                match engine.agent_session(&binding.session_id).await {
                    Ok(detail) => {
                        let model = detail
                            .session
                            .model
                            .clone()
                            .or_else(|| {
                                detail.session.provider_id.as_ref().and_then(|id| {
                                    engine
                                        .ai_providers()
                                        .ok()?
                                        .into_iter()
                                        .find(|provider| provider.id == *id)
                                        .map(|provider| provider.model)
                                })
                            })
                            .unwrap_or_else(|| "default".to_owned());
                        lines.push(format!(
                            "🧵 Session: {} — {}",
                            short_id(&detail.session.id),
                            truncate_chars(&detail.session.title, 60)
                        ));
                        lines.push(format!(
                            "⚙️ Mode: {} · Permissions: {} · Model: {} · Running: {}",
                            match detail.session.mode {
                                AgentMode::Ask => "ask",
                                AgentMode::Plan => "plan",
                                AgentMode::Build => "build",
                            },
                            permission_label(detail.session.permission_mode),
                            model,
                            detail.session.running
                        ));
                        lines.push(format!("💬 Messages: {}", detail.messages.len()));
                    }
                    Err(_) => lines.push("🧵 Session: linked but not available".to_owned()),
                }
            } else {
                lines.push("🧵 Session: none yet (send a message to create one)".to_owned());
            }
            let (queued, pending) = {
                let active = state
                    .active
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                active
                    .get(conversation)
                    .map(|conversation| (conversation.queue.len(), conversation.pending.len()))
                    .unwrap_or((0, 0))
            };
            lines.push(format!(
                "⏳ Queued messages: {queued} · Pending approvals: {pending}"
            ));
            send_text(adapter, conversation, &lines.join("\n")).await;
        }
        "mode" => {
            let binding = runtime
                .binding(platform, conversation)
                .ok_or_else(|| "No session yet. Send a message or /new first.".to_owned())?;
            if args.is_empty() {
                let detail = engine
                    .agent_session(&binding.session_id)
                    .await
                    .map_err(|error| error.to_string())?;
                let current = match detail.session.mode {
                    AgentMode::Ask => "ask",
                    AgentMode::Plan => "plan",
                    AgentMode::Build => "build",
                };
                send_text(
                    adapter,
                    conversation,
                    &format!("Current mode: {current}. Use `/mode ask|plan|build`."),
                )
                .await;
                return Ok(());
            }
            if is_conversation_running(state, conversation) {
                return Err("A turn is still running. Send /stop first.".to_owned());
            }
            let mode = match args.trim().to_ascii_lowercase().as_str() {
                "ask" => AgentMode::Ask,
                "plan" => AgentMode::Plan,
                "build" => AgentMode::Build,
                other => return Err(format!("Unknown mode {other}; use ask, plan or build.")),
            };
            engine
                .agent_set_mode(&binding.session_id, mode)
                .await
                .map_err(|error| error.to_string())?;
            send_text(
                adapter,
                conversation,
                &format!("Mode set to {}.", args.trim().to_ascii_lowercase()),
            )
            .await;
        }
        "permissions" => {
            let binding = runtime
                .binding(platform, conversation)
                .ok_or_else(|| "No session yet. Send a message or /new first.".to_owned())?;
            if args.is_empty() {
                let detail = engine
                    .agent_session(&binding.session_id)
                    .await
                    .map_err(|error| error.to_string())?;
                send_text(
                    adapter,
                    conversation,
                    &format!(
                        "Permissions: {}. Use `/permissions supervised|edits|full` (edits auto-accepts file writes; full also skips command approvals).",
                        permission_label(detail.session.permission_mode)
                    ),
                )
                .await;
                return Ok(());
            }
            if is_conversation_running(state, conversation) {
                return Err("A turn is still running. Send /stop first.".to_owned());
            }
            let mode = crate::project_config::parse_permission_mode(args)
                .ok_or_else(|| "Use supervised, edits or full.".to_owned())?;
            let updated = engine
                .agent_set_permission_mode(&binding.session_id, mode)
                .await
                .map_err(|error| error.to_string())?;
            send_text(
                adapter,
                conversation,
                &format!(
                    "Permissions set to {}.{}",
                    permission_label(updated.permission_mode),
                    if matches!(
                        updated.permission_mode,
                        crate::agent::AgentPermissionMode::FullAccess
                    ) {
                        " ⚠️ Tools will run without approval in this session."
                    } else {
                        ""
                    }
                ),
            )
            .await;
        }
        "model" => {
            let providers = engine.ai_providers().map_err(|error| error.to_string())?;
            if providers.is_empty() {
                return Err("No AI providers are configured in Elucid yet.".to_owned());
            }
            let binding = runtime.binding(platform, conversation);
            let current_id = binding
                .as_ref()
                .and_then(|binding| binding.profile_id.clone())
                .or_else(|| {
                    providers
                        .iter()
                        .find(|provider| provider.is_default)
                        .map(|provider| provider.id.clone())
                });
            if args.is_empty() {
                let mut lines = vec!["AI providers (use `/model <id|name>`):".to_owned()];
                for provider in providers.iter().take(15) {
                    let marker = if current_id.as_deref() == Some(provider.id.as_str()) {
                        "•"
                    } else {
                        "◦"
                    };
                    lines.push(format!(
                        "{marker} {} — {} · {}{}{}",
                        &provider.id[..provider.id.len().min(8)],
                        provider.name,
                        provider.model,
                        if provider.local {
                            " · local"
                        } else {
                            " · cloud"
                        },
                        if provider.is_default {
                            " · default"
                        } else {
                            ""
                        }
                    ));
                }
                send_text(adapter, conversation, &lines.join("\n")).await;
                return Ok(());
            }
            if is_conversation_running(state, conversation) {
                return Err("A turn is still running. Send /stop first.".to_owned());
            }
            let query = args.trim().to_ascii_lowercase();
            let matches = providers
                .iter()
                .filter(|provider| {
                    provider.id.to_ascii_lowercase().starts_with(&query)
                        || provider.name.to_ascii_lowercase() == query
                        || provider.name.to_ascii_lowercase().contains(&query)
                        || provider.model.to_ascii_lowercase().contains(&query)
                })
                .collect::<Vec<_>>();
            if matches.is_empty() {
                return Err(format!(
                    "No provider matches {}. Send /model to list them.",
                    args.trim()
                ));
            }
            if matches.len() > 1 {
                let names = matches
                    .iter()
                    .take(6)
                    .map(|provider| format!("{} ({})", provider.name, short_id(&provider.id)))
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(format!(
                    "More than one provider matches: {names}. Use an id."
                ));
            }
            let provider = matches[0];
            if binding.is_some() {
                engine.messaging_update_profile(platform, conversation, Some(provider.id.clone()));
            } else {
                let Some(root) = engine.active_project_root().await else {
                    return Err(
                        "No project is open. Send `/open /path/to/project` first.".to_owned()
                    );
                };
                let session = engine
                    .agent_create_session(AgentSessionCreateRequest {
                        mode: AgentMode::Build,
                    })
                    .await
                    .map_err(|error| error.to_string())?;
                runtime.set_binding(
                    platform,
                    conversation,
                    SessionBinding {
                        session_id: session.id,
                        project_root: root.to_string_lossy().into_owned(),
                        profile_id: Some(provider.id.clone()),
                        updated_at_ms: now_ms(),
                    },
                );
            }
            send_text(
                adapter,
                conversation,
                &format!(
                    "🧠 Model set to {} — {} ({})",
                    provider.name,
                    provider.model,
                    if provider.local { "local" } else { "cloud" }
                ),
            )
            .await;
        }
        "approve" | "deny" => {
            let approve = command == "approve";
            let code = if args.is_empty() {
                let (single, codes) = {
                    let active = state
                        .active
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    match active.get(conversation) {
                        Some(conversation_state) if conversation_state.pending.len() == 1 => (
                            conversation_state.pending.keys().next().cloned(),
                            String::new(),
                        ),
                        Some(conversation_state) => (
                            None,
                            conversation_state
                                .pending
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                        None => (None, String::new()),
                    }
                };
                if let Some(code) = single {
                    code
                } else if codes.is_empty() {
                    send_text(adapter, conversation, "There are no pending approvals.").await;
                    return Ok(());
                } else {
                    send_text(
                        adapter,
                        conversation,
                        &format!(
                            "More than one approval is pending. Use `/{} <code>`: {codes}",
                            command
                        ),
                    )
                    .await;
                    return Ok(());
                }
            } else {
                resolve_approval_code(args)
            };
            let call_id = {
                let mut active = state
                    .active
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                active
                    .get_mut(conversation)
                    .and_then(|conversation| conversation.pending.remove(&code))
            };
            let Some(call_id) = call_id else {
                send_text(
                    adapter,
                    conversation,
                    &format!("No pending approval matches code {code}."),
                )
                .await;
                return Ok(());
            };
            let decision = if approve {
                AgentApprovalDecision::Approve
            } else {
                AgentApprovalDecision::Deny
            };
            match engine.agent_approve(&call_id, decision) {
                Ok(()) => {
                    send_text(
                        adapter,
                        conversation,
                        if approve {
                            "✅ Approved — continuing."
                        } else {
                            "❌ Denied."
                        },
                    )
                    .await;
                }
                Err(_) => {
                    send_text(
                        adapter,
                        conversation,
                        "That approval has already expired or was handled.",
                    )
                    .await;
                }
            }
        }
        "schedule" => {
            let Some(root) = engine.active_project_root().await else {
                send_text(
                    adapter,
                    conversation,
                    "Open a project first with /open /path/to/project, then schedule the task.",
                )
                .await;
                return Ok(());
            };
            let Some((when, prompt)) = args.split_once('|') else {
                send_text(
                    adapter,
                    conversation,
                    "Usage: /schedule <when> | <what the agent should do>\nExample: /schedule every weekday at 9 | Review open TODOs and recent changes\nSchedules: in 30 minutes · at 15:30 · every day at 09:00 · every weekday at 9 · every monday at 9",
                )
                .await;
                return Ok(());
            };
            let when = when.trim();
            let prompt = prompt.trim();
            if when.is_empty() || prompt.is_empty() {
                send_text(
                    adapter,
                    conversation,
                    "Use both parts: /schedule every weekday at 9 | Review open TODOs",
                )
                .await;
                return Ok(());
            }
            let profile_id = runtime
                .binding(platform, conversation)
                .and_then(|binding| binding.profile_id);
            match engine.add_agent_task(
                crate::agent_tasks::AgentTaskInput {
                    title: String::new(),
                    prompt: prompt.to_owned(),
                    when: when.to_owned(),
                    profile_id,
                    consent_remote: true,
                    deliver_to: Some(crate::agent_tasks::AgentTaskDelivery {
                        platform: platform.to_owned(),
                        conversation_id: conversation.clone(),
                    }),
                },
                &root,
            ) {
                Ok(task) => {
                    send_text(
                        adapter,
                        conversation,
                        &format!(
                            "⏰ Scheduled \"{}\" — {}.\nI will run it read-only and send the result back to this chat.",
                            task.title, task.when
                        ),
                    )
                    .await;
                }
                Err(error) => {
                    send_text(adapter, conversation, &format!("❌ {error}")).await;
                }
            }
        }
        "tasks" => {
            let tasks = engine
                .list_agent_tasks()
                .map_err(|error| error.to_string())?;
            let trimmed = args.trim();
            if let Some(id) = trimmed
                .strip_prefix("cancel ")
                .or_else(|| trimmed.strip_prefix("remove "))
            {
                let id = id.trim();
                let Some(task) = tasks
                    .iter()
                    .find(|task| task.id == id || task.id.starts_with(id))
                else {
                    send_text(adapter, conversation, "No scheduled task has that id.").await;
                    return Ok(());
                };
                engine
                    .remove_agent_task(&task.id)
                    .map_err(|error| error.to_string())?;
                send_text(
                    adapter,
                    conversation,
                    &format!(
                        "🗑️ Removed scheduled task \"{}\" ({}).",
                        task.title, task.when
                    ),
                )
                .await;
            } else if !trimmed.is_empty() {
                send_text(
                    adapter,
                    conversation,
                    "Usage: /tasks (list) or /tasks cancel <id>",
                )
                .await;
            } else if tasks.is_empty() {
                send_text(
                    adapter,
                    conversation,
                    "No scheduled agent tasks yet. Create one with /schedule every weekday at 9 | Review open TODOs",
                )
                .await;
            } else {
                let lines = tasks
                    .iter()
                    .take(15)
                    .map(|task| {
                        let delivery = if task.deliver_to.is_some() {
                            "sends result here"
                        } else {
                            "desktop notification"
                        };
                        format!(
                            "• {} — {}\n  {} · id {} · last: {}",
                            task.title,
                            task.when,
                            delivery,
                            short_id(&task.id),
                            task.last_status.as_deref().unwrap_or("never run")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                send_text(
                    adapter,
                    conversation,
                    &truncate_chars(
                        &format!("Scheduled agent tasks ({}):\n{lines}", tasks.len()),
                        platform_message_limit(platform),
                    ),
                )
                .await;
            }
        }
        "reset" => {
            runtime.clear_binding(platform, conversation);
            send_text(
                adapter,
                conversation,
                "🔄 Session unlinked. Your next message starts a new session; the old history stays in Elucid.",
            )
            .await;
        }
        other => {
            send_text(
                adapter,
                conversation,
                &format!("Unknown command /{other}. Send /help for the command list."),
            )
            .await;
        }
    }
    Ok(())
}

fn is_conversation_running(state: &Arc<PlatformState>, conversation_id: &str) -> bool {
    state
        .active
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .contains_key(conversation_id)
}

fn short_id(id: &str) -> &str {
    &id[..id.len().min(8)]
}

fn permission_label(mode: crate::agent::AgentPermissionMode) -> &'static str {
    match mode {
        crate::agent::AgentPermissionMode::Supervised => "supervised",
        crate::agent::AgentPermissionMode::AutoAcceptEdits => "auto-accept edits",
        crate::agent::AgentPermissionMode::FullAccess => "full access",
    }
}

// Keep the async mutex import meaningful for future per-conversation locks.
#[allow(dead_code)]
type _Unused = AsyncMutex<()>;
