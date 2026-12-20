//! Local data retention, pinning, diagnostics and evidence deletion.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_domain::ActionId;
use serde::{Deserialize, Serialize};

const DAYS_KEY: &str = "retention.days";
const MAX_BYTES_KEY: &str = "retention.max_bytes";
const DEFAULT_DAYS: u32 = 30;
const DEFAULT_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_DAYS: u32 = 3650;
const MIN_MAX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MAX_BYTES: u64 = 4 * 1024 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetentionPolicy {
    pub days: u32,
    pub max_bytes: u64,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            days: DEFAULT_DAYS,
            max_bytes: DEFAULT_MAX_BYTES,
        }
    }
}

impl RetentionPolicy {
    fn validate(&self) -> Result<(), EngineError> {
        if self.days == 0 || self.days > MAX_DAYS {
            return Err(EngineError::InvalidRetention(format!(
                "days must be between 1 and {MAX_DAYS}"
            )));
        }
        if self.max_bytes < MIN_MAX_BYTES || self.max_bytes > MAX_MAX_BYTES {
            return Err(EngineError::InvalidRetention(format!(
                "max bytes must be between {MIN_MAX_BYTES} and {MAX_MAX_BYTES}"
            )));
        }
        Ok(())
    }
}

impl Engine {
    pub fn retention_policy(&self) -> Result<RetentionPolicy, EngineError> {
        let store = self.retention_store();
        let days = store
            .app_setting(DAYS_KEY)?
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(DEFAULT_DAYS);
        let max_bytes = store
            .app_setting(MAX_BYTES_KEY)?
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(DEFAULT_MAX_BYTES);
        let policy = RetentionPolicy { days, max_bytes };
        policy.validate()?;
        Ok(policy)
    }

    pub fn set_retention_policy(
        &self,
        policy: RetentionPolicy,
    ) -> Result<RetentionPolicy, EngineError> {
        policy.validate()?;
        let store = self.retention_store();
        store.set_app_setting(DAYS_KEY, &policy.days.to_string())?;
        store.set_app_setting(MAX_BYTES_KEY, &policy.max_bytes.to_string())?;
        Ok(policy)
    }

    pub fn evidence_usage(&self) -> Result<engine_store::StoreEvidenceUsage, EngineError> {
        Ok(self.retention_store().evidence_usage()?)
    }

    pub fn prune_evidence(&self) -> Result<engine_store::StorePruneReport, EngineError> {
        if self.agent_runtime().active_session().is_some() {
            return Err(EngineError::Agent(
                "stop the active agent turn before pruning or deleting local history".to_owned(),
            ));
        }
        let policy = self.retention_policy()?;
        let cutoff = now_ms().saturating_sub(i64::from(policy.days) * 86_400_000);
        Ok(self
            .retention_store()
            .prune_evidence(cutoff, policy.max_bytes)?)
    }

    pub fn delete_all_evidence(&self, include_pinned: bool) -> Result<(), EngineError> {
        if self.agent_runtime().active_session().is_some() {
            return Err(EngineError::Agent(
                "stop the active agent turn before pruning or deleting local history".to_owned(),
            ));
        }
        Ok(self.retention_store().delete_evidence(include_pinned)?)
    }

    pub fn pin_action(&self, action_id: &ActionId, pinned: bool) -> Result<bool, EngineError> {
        Ok(self
            .retention_store()
            .set_action_pinned(action_id, pinned)?)
    }

    pub async fn diagnostics(&self) -> Result<serde_json::Value, EngineError> {
        let (project, session_active) = self.retention_context().await;
        let index = self.index_status();
        let providers = self.ai_providers()?;
        let providers = providers
            .into_iter()
            .map(|provider| {
                serde_json::json!({
                    "name": provider.name,
                    "kind": provider.kind,
                    "model": provider.model,
                    "baseUrl": provider.base_url,
                    "local": provider.local,
                    "hasKey": provider.has_key,
                    "keyPersisted": provider.key_persisted,
                    "default": provider.is_default,
                })
            })
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "appVersion": env!("CARGO_PKG_VERSION"),
            "platform": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "dataDir": self.retention_data_dir().display().to_string(),
            "schemaVersion": engine_store::SCHEMA_VERSION,
            "project": project,
            "sessionActive": session_active,
            "providers": providers,
            "retention": self.retention_policy()?,
            "usage": self.evidence_usage()?,
            "index": {
                "state": format!("{:?}", index.state),
                "files": index.files,
                "ucmNodes": index.ucm_nodes,
                "ucmEdges": index.ucm_edges,
            },
            "notes": [
                "Exported locally by Engine. Contains no API keys, session tokens, captured values, source content or evidence payloads.",
                "The project path and provider endpoints are included for support."
            ],
        }))
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
