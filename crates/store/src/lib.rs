use engine_code::{ProjectFileInfo, ProjectFiles, ScanError};
use engine_domain::ids::IdError;
use engine_domain::{
    Action, ActionId, ActionKind, ActionProvenance, ActionStatus, AdapterProvenance, Frame,
    Payload, RAW_EVIDENCE_MAX_BYTES, RawEvidence, RedactionState, SessionId, SourceRef,
    SourceResolution, SpanId, Stage, Step, StepKind, StepLink, StepStatus, TraceId, ValueRef,
};
use engine_languages::ProviderInfo;
use engine_languages::lsp::LspServerSetting;
use engine_search::SearchChunk;
use engine_ucm::{UcmEdge, UcmGraph, UcmNode};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

mod agent_memory;
mod agent_usage;
mod run;
mod search;
mod session_search;
mod skills_store;
pub use agent_memory::{
    AGENT_PROFILE_MAX_CHARS, AgentDataUsage, AgentDeleteCounts, AgentProfileRecord,
    AgentSweepReport, MEMORY_ARCHIVE_GLOBAL_BYTES, MEMORY_ARCHIVE_GLOBAL_ENTRIES,
    MEMORY_ARCHIVE_PROJECT_BYTES, MEMORY_ARCHIVE_PROJECT_ENTRIES, MEMORY_ARCHIVE_TOTAL_BYTES,
    MEMORY_ARCHIVE_TOTAL_ENTRIES, MEMORY_CONTENT_MAX_CHARS, MEMORY_IMPORT_BATCH_TTL_MS,
    MEMORY_IMPORT_LIVE_BATCH_MAX, MEMORY_PENDING_MAX, MEMORY_PINNED_GLOBAL_MAX_CHARS,
    MEMORY_PINNED_PROJECT_MAX_CHARS, MEMORY_SEARCH_LIMIT_MAX, MEMORY_SEARCH_QUERY_MAX_CHARS,
    MEMORY_TAG_MAX_CHARS, MEMORY_TAGS_MAX, MEMORY_TITLE_MAX_CHARS, MemoryArchiveUsage,
    MemoryCategory, MemoryEntryRecord, MemoryImportApplyReport, MemoryImportBatchItemRecord,
    MemoryImportBatchRecord, MemoryImportBatchStatus, MemoryImportUndoConflict,
    MemoryImportUndoConflictKind, MemoryImportUndoOutcome, MemoryOrigin, MemoryProposalAction,
    MemoryProposalRecord, MemoryScope, MemoryScopeUsage, MemoryTarget, MemoryTargetClearReport,
    memory_content_hash, profile_content_hash,
};
pub use agent_usage::{AgentUsageRecord, AgentUsageSummary};
pub use run::RunSessionRecord;
pub use search::{LexicalHit, SearchCoverage};
pub use session_search::{
    AgentMessageSearchHit, AgentSessionMessagePage, AgentSessionMessageRecord,
    SESSION_MESSAGE_PAGE_MAX,
};
pub use skills_store::{
    SkillPreferenceRecord, SkillRootRecord, SkillRootRemoval, SkillRootScope, SkillScope,
};

const ACTION_COLUMNS: &str = "id, session_id, kind, label, trigger_text, root_trace_ids, started_at_ms, ended_at_ms, duration_ms, status, source_refs, root_provenance";
const STEP_COLUMNS: &str = "trace_id, span_id, action_id, parent_span_id, kind, stage, name, service, status, error, started_at_ms, duration_ms, attributes, source, source_resolution, call_site, frames, links, language, process_id, adapter, raw_evidence, value_refs";
const MIGRATIONS: &[(i64, &str)] = &[
    (1, include_str!("migrations/0001_initial.sql")),
    (2, include_str!("migrations/0002_project_index.sql")),
    (3, include_str!("migrations/0003_project_index_meta.sql")),
    (4, include_str!("migrations/0004_language_servers.sql")),
    (5, include_str!("migrations/0005_search.sql")),
    (6, include_str!("migrations/0006_run_plans.sql")),
    (7, include_str!("migrations/0007_run_sessions.sql")),
    (8, include_str!("migrations/0008_evidence.sql")),
    (9, include_str!("migrations/0009_ai.sql")),
    (10, include_str!("migrations/0010_retention.sql")),
    (11, include_str!("migrations/0011_action_project.sql")),
    (12, include_str!("migrations/0012_agent.sql")),
    (13, include_str!("migrations/0013_agent_skills_memory.sql")),
    (14, include_str!("migrations/0014_lsp_project.sql")),
    (15, include_str!("migrations/0015_agent_usage.sql")),
    (16, include_str!("migrations/0016_agent_workspaces.sql")),
];

/// Highest schema migration known to this build.
pub const SCHEMA_VERSION: i64 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspProjectServerSetting {
    pub project_root: String,
    pub server_id: String,
    pub enabled: bool,
    pub command: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LspTrustDecision {
    Granted,
    Declined,
}

impl LspTrustDecision {
    fn as_str(self) -> &'static str {
        match self {
            Self::Granted => "granted",
            Self::Declined => "declined",
        }
    }

    fn from_str(value: &str) -> Option<Self> {
        match value {
            "granted" => Some(Self::Granted),
            "declined" => Some(Self::Declined),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LspProjectTrust {
    pub project_root: String,
    pub server_id: String,
    pub decision: LspTrustDecision,
    pub command_fingerprint: String,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("id error: {0}")]
    Id(#[from] IdError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("stored value conversion failed: {0}")]
    Conversion(String),
    #[error("store lock poisoned")]
    Poisoned,
    #[error("action not found: {0}")]
    ActionNotFound(String),
    #[error("step not found: {0}")]
    StepNotFound(String),
    #[error("project not found: {0}")]
    ProjectNotFound(String),
    #[error("stored project index failed integrity validation: {0}")]
    CorruptIndex(String),
    #[error("AI provider not found: {0}")]
    AiProviderNotFound(String),
    #[error("invalid agent data: {0}")]
    InvalidAgentData(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub root: String,
    pub name: String,
    pub include_excluded: bool,
    pub user_excluded: Vec<String>,
    pub indexed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProviderRecord {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub model: String,
    pub timeout_ms: u64,
    pub context_tokens: u32,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSessionRecord {
    pub id: String,
    pub project_root: String,
    pub title: String,
    pub mode: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentWorkspaceRecord {
    pub session_id: String,
    pub project_root: String,
    pub workspace_root: String,
    pub branch: String,
    pub port: u16,
    pub base_oid: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMessageRecord {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub metadata: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentFileChangeRecord {
    pub id: String,
    pub session_id: String,
    pub tool_call_id: String,
    pub path: String,
    pub action: String,
    pub before_hash: Option<String>,
    pub after_hash: Option<String>,
    pub before_content: Option<String>,
    pub after_content: Option<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreEvidenceUsage {
    pub actions: u64,
    pub steps: u64,
    pub payloads: u64,
    pub payload_bytes: u64,
    pub answers: u64,
    pub agent_sessions: u64,
    pub agent_messages: u64,
    pub agent_file_changes: u64,
    pub agent_bytes: u64,
    pub evidence_bytes: u64,
    pub database_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorePruneReport {
    pub actions: u64,
    pub steps: u64,
    pub payloads: u64,
    pub answers: u64,
    pub agent_sessions: u64,
    pub sessions: u64,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiAnswerRecord {
    pub id: String,
    pub target_kind: String,
    pub target_id: Option<String>,
    pub question: String,
    pub answer: String,
    pub provider_id: String,
    pub provider_name: String,
    pub model: String,
    pub citations: Vec<String>,
    pub sources: Value,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProjectIndex {
    pub project: ProjectRecord,
    pub index: ProjectFiles,
}

pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    pub fn open(data_dir: &Path) -> Result<Self, StoreError> {
        std::fs::create_dir_all(data_dir)?;
        let db_path = data_dir.join("engine.db");
        let mut conn = Connection::open(db_path)?;

        // Set the busy timeout before switching journal mode: a concurrent writer can
        // otherwise fail journal_mode with SQLITE_BUSY before the timeout applies. The
        // 30 s budget lets a second connection (or the daemon) wait out an indexing
        // batch on a loaded machine instead of failing with "database is locked".
        conn.execute_batch("PRAGMA busy_timeout = 30000; PRAGMA foreign_keys = ON;")?;
        conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY NOT NULL,
                applied_at_ms INTEGER NOT NULL
            );",
        )?;

        let mut pending = Vec::new();
        for &(version, sql) in MIGRATIONS {
            let applied: i64 = conn.query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = ?1",
                params![version],
                |row| row.get(0),
            )?;
            if applied == 0 {
                pending.push((version, sql));
            }
        }
        if !pending.is_empty() {
            let applied_count: i64 =
                conn.query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                    row.get(0)
                })?;
            if applied_count > 0 {
                // Back up from the highest applied migration below the first
                // pending one. Normally this is simply the current maximum;
                // using the contiguous baseline keeps legacy/gap tests and
                // diagnostics honest when a newer migration is already present.
                let first_pending = pending.first().map(|(version, _)| *version).unwrap_or(0);
                let current_version: i64 = conn.query_row(
                    "SELECT COALESCE(MAX(version), 0) FROM schema_migrations WHERE version < ?1",
                    params![first_pending],
                    |row| row.get(0),
                )?;
                let target_version = pending
                    .last()
                    .map(|(version, _)| *version)
                    .unwrap_or(current_version);
                let backup_path = next_backup_path(data_dir, current_version, target_version);
                conn.backup(
                    rusqlite::MAIN_DB,
                    &backup_path,
                    None::<fn(rusqlite::backup::Progress)>,
                )?;
            }
            for (version, sql) in pending {
                let tx =
                    conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                tx.execute_batch(sql)?;
                tx.execute(
                    "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?1, ?2)",
                    params![version, now_ms()],
                )?;
                tx.commit()?;
            }
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn ensure_project(&self, root: &Path, name: &str) -> Result<ProjectRecord, StoreError> {
        let root_text = path_text(root);
        let now = now_ms();
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO projects (root, name, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(root) DO UPDATE SET
                name = excluded.name,
                updated_at_ms = excluded.updated_at_ms",
            params![root_text, name, now, now],
        )?;
        query_project(&conn, &root_text)?.ok_or_else(|| StoreError::ProjectNotFound(root_text))
    }

    pub fn project(&self, root: &Path) -> Result<Option<ProjectRecord>, StoreError> {
        let root_text = path_text(root);
        let conn = self.lock()?;
        query_project(&conn, &root_text)
    }

    pub fn set_include_excluded(
        &self,
        root: &Path,
        include_excluded: bool,
    ) -> Result<(), StoreError> {
        let root_text = path_text(root);
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE projects SET include_excluded = ?1, updated_at_ms = ?2 WHERE root = ?3",
            params![include_excluded, now_ms(), root_text],
        )?;
        if updated == 0 {
            return Err(StoreError::ProjectNotFound(root_text));
        }
        Ok(())
    }

    pub fn app_setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare("SELECT value FROM app_settings WHERE key = ?1")?;
        let mut rows = statement.query(params![key])?;
        Ok(rows
            .next()?
            .map(|row| row.get::<_, String>(0))
            .transpose()?)
    }

    pub fn set_app_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn set_action_pinned(
        &self,
        action_id: &ActionId,
        pinned: bool,
    ) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE actions SET pinned = ?2 WHERE id = ?1",
            params![&action_id.0, i64::from(pinned)],
        )? > 0)
    }

    pub fn evidence_usage(&self) -> Result<StoreEvidenceUsage, StoreError> {
        let conn = self.lock()?;
        evidence_usage(&conn)
    }

    pub fn prune_evidence(
        &self,
        cutoff_ms: i64,
        max_bytes: u64,
    ) -> Result<StorePruneReport, StoreError> {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let before = evidence_usage(&tx)?;
        let sessions_before: i64 =
            tx.query_row("SELECT COUNT(*) FROM run_sessions", [], |row| row.get(0))?;
        let agent_sessions_before: i64 =
            tx.query_row("SELECT COUNT(*) FROM agent_sessions", [], |row| row.get(0))?;
        tx.execute(
            "DELETE FROM actions WHERE pinned = 0 AND started_at_ms < ?1",
            params![cutoff_ms],
        )?;
        tx.execute(
            "DELETE FROM steps WHERE action_id IS NULL AND started_at_ms < ?1",
            params![cutoff_ms],
        )?;
        tx.execute(
            "DELETE FROM ai_answers WHERE created_at_ms < ?1",
            params![cutoff_ms],
        )?;
        tx.execute(
            "DELETE FROM run_sessions WHERE pinned = 0 AND started_at_ms < ?1",
            params![cutoff_ms],
        )?;
        tx.execute(
            "DELETE FROM agent_sessions WHERE updated_at_ms < ?1",
            params![cutoff_ms],
        )?;
        loop {
            let current = evidence_usage(&tx)?;
            if current.evidence_bytes <= max_bytes {
                break;
            }
            let removed = tx.execute(
                "DELETE FROM actions WHERE id IN (
                    SELECT id FROM actions WHERE pinned = 0
                    ORDER BY started_at_ms ASC, id ASC LIMIT 25
                 )",
                [],
            )?;
            if removed == 0 {
                break;
            }
        }
        loop {
            let current = evidence_usage(&tx)?;
            if current.evidence_bytes <= max_bytes {
                break;
            }
            let removed = tx.execute(
                "DELETE FROM ai_answers WHERE id IN (
                    SELECT id FROM ai_answers ORDER BY created_at_ms ASC, id ASC LIMIT 25
                )",
                [],
            )?;
            if removed == 0 {
                break;
            }
        }
        loop {
            let current = evidence_usage(&tx)?;
            if current.evidence_bytes <= max_bytes {
                break;
            }
            let removed = tx.execute(
                "DELETE FROM agent_sessions WHERE id IN (
                    SELECT id FROM agent_sessions
                    ORDER BY updated_at_ms ASC, id ASC LIMIT 25
                 )",
                [],
            )?;
            if removed == 0 {
                break;
            }
        }
        let mut referenced = std::collections::BTreeSet::new();
        let mut references_complete = true;
        {
            let mut statement = tx.prepare("SELECT value_refs FROM steps")?;
            let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
            for row in rows {
                match serde_json::from_str::<Vec<ValueRef>>(&row?) {
                    Ok(values) => {
                        for value in values {
                            referenced.insert(value.hash);
                        }
                    }
                    Err(_) => {
                        // An unreadable reference list must never make a payload look orphaned.
                        references_complete = false;
                    }
                }
            }
        }
        if references_complete {
            let mut payloads = Vec::new();
            {
                let mut statement = tx.prepare("SELECT hash FROM payloads")?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                for row in rows {
                    payloads.push(row?);
                }
            }
            for hash in payloads {
                if !referenced.contains(&hash) {
                    tx.execute("DELETE FROM payloads WHERE hash = ?1", params![&hash])?;
                }
            }
        }
        let after = evidence_usage(&tx)?;
        let sessions_after: i64 =
            tx.query_row("SELECT COUNT(*) FROM run_sessions", [], |row| row.get(0))?;
        let agent_sessions_after: i64 =
            tx.query_row("SELECT COUNT(*) FROM agent_sessions", [], |row| row.get(0))?;
        tx.commit()?;
        Ok(StorePruneReport {
            actions: before.actions.saturating_sub(after.actions),
            steps: before.steps.saturating_sub(after.steps),
            payloads: before.payloads.saturating_sub(after.payloads),
            answers: before.answers.saturating_sub(after.answers),
            agent_sessions: agent_sessions_before
                .saturating_sub(agent_sessions_after)
                .max(0) as u64,
            sessions: sessions_before.saturating_sub(sessions_after).max(0) as u64,
            freed_bytes: before.evidence_bytes.saturating_sub(after.evidence_bytes),
        })
    }

    pub fn delete_evidence(&self, include_pinned: bool) -> Result<(), StoreError> {
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        if include_pinned {
            tx.execute("DELETE FROM actions", [])?;
            tx.execute("DELETE FROM steps WHERE action_id IS NULL", [])?;
            tx.execute("DELETE FROM payloads", [])?;
            tx.execute("DELETE FROM run_sessions", [])?;
        } else {
            tx.execute("DELETE FROM actions WHERE pinned = 0", [])?;
            tx.execute("DELETE FROM steps WHERE action_id IS NULL", [])?;
            tx.execute("DELETE FROM run_sessions WHERE pinned = 0", [])?;
            let mut referenced = std::collections::BTreeSet::new();
            {
                let mut statement = tx.prepare("SELECT value_refs FROM steps")?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                for row in rows {
                    if let Ok(values) = serde_json::from_str::<Vec<ValueRef>>(&row?) {
                        for value in values {
                            referenced.insert(value.hash);
                        }
                    }
                }
            }
            let mut payloads = Vec::new();
            {
                let mut statement = tx.prepare("SELECT hash FROM payloads")?;
                let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
                for row in rows {
                    payloads.push(row?);
                }
            }
            for hash in payloads {
                if !referenced.contains(&hash) {
                    tx.execute("DELETE FROM payloads WHERE hash = ?1", params![&hash])?;
                }
            }
        }
        tx.execute("DELETE FROM ai_answers", [])?;
        tx.execute("DELETE FROM agent_file_changes", [])?;
        tx.execute("DELETE FROM agent_messages", [])?;
        tx.execute("DELETE FROM agent_sessions", [])?;
        tx.commit()?;
        Ok(())
    }

    pub fn ai_providers(&self) -> Result<Vec<AiProviderRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, name, kind, base_url, model, timeout_ms, context_tokens, is_default
             FROM ai_providers ORDER BY is_default DESC, name COLLATE NOCASE, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(AiProviderRecord {
                id: row.get(0)?,
                name: row.get(1)?,
                kind: row.get(2)?,
                base_url: row.get(3)?,
                model: row.get(4)?,
                timeout_ms: row.get::<_, i64>(5)?.max(0) as u64,
                context_tokens: row.get::<_, i64>(6)?.max(0) as u32,
                is_default: row.get::<_, i64>(7)? != 0,
            })
        })?;
        let mut providers = Vec::new();
        for row in rows {
            providers.push(row?);
        }
        Ok(providers)
    }

    pub fn upsert_ai_provider(&self, provider: &AiProviderRecord) -> Result<(), StoreError> {
        let now = now_ms();
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        if provider.is_default {
            tx.execute("UPDATE ai_providers SET is_default = 0", [])?;
        }
        tx.execute(
            "INSERT INTO ai_providers
                (id, name, kind, base_url, model, timeout_ms, context_tokens, is_default,
                 created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name, kind = excluded.kind, base_url = excluded.base_url,
                model = excluded.model, timeout_ms = excluded.timeout_ms,
                context_tokens = excluded.context_tokens, is_default = excluded.is_default,
                updated_at_ms = excluded.updated_at_ms",
            params![
                &provider.id,
                &provider.name,
                &provider.kind,
                &provider.base_url,
                &provider.model,
                i64::try_from(provider.timeout_ms).unwrap_or(i64::MAX),
                i64::from(provider.context_tokens),
                i64::from(provider.is_default),
                now,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_default_ai_provider(&self, id: &str) -> Result<(), StoreError> {
        let now = now_ms();
        let conn = self.lock()?;
        let tx = conn.unchecked_transaction()?;
        let exists: i64 = tx.query_row(
            "SELECT COUNT(*) FROM ai_providers WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            return Err(StoreError::AiProviderNotFound(id.to_owned()));
        }
        tx.execute("UPDATE ai_providers SET is_default = 0", [])?;
        tx.execute(
            "UPDATE ai_providers SET is_default = 1, updated_at_ms = ?2 WHERE id = ?1",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_ai_provider(&self, id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM ai_providers WHERE id = ?1", params![id])? > 0)
    }

    pub fn insert_ai_answer(&self, answer: &AiAnswerRecord) -> Result<(), StoreError> {
        let citations = serde_json::to_string(&answer.citations)?;
        let sources = serde_json::to_string(&answer.sources)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO ai_answers
                (id, target_kind, target_id, question, answer, provider_id, provider_name,
                 model, citations, sources, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                &answer.id,
                &answer.target_kind,
                &answer.target_id,
                &answer.question,
                &answer.answer,
                &answer.provider_id,
                &answer.provider_name,
                &answer.model,
                &citations,
                &sources,
                answer.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn ai_answers(&self, limit: usize) -> Result<Vec<AiAnswerRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, target_kind, target_id, question, answer, provider_id, provider_name,
                    model, citations, sources, created_at_ms
             FROM ai_answers ORDER BY created_at_ms DESC, id DESC LIMIT ?1",
        )?;
        let rows =
            statement.query_map(params![i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, i64>(10)?,
                ))
            })?;
        let mut answers = Vec::new();
        for row in rows {
            let (
                id,
                target_kind,
                target_id,
                question,
                answer,
                provider_id,
                provider_name,
                model,
                citations,
                sources,
                created_at_ms,
            ) = row?;
            answers.push(AiAnswerRecord {
                id,
                target_kind,
                target_id,
                question,
                answer,
                provider_id,
                provider_name,
                model,
                citations: serde_json::from_str(&citations).unwrap_or_default(),
                sources: serde_json::from_str(&sources).unwrap_or(Value::Null),
                created_at_ms,
            });
        }
        Ok(answers)
    }

    pub fn delete_ai_answer(&self, id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM ai_answers WHERE id = ?1", params![id])? > 0)
    }

    pub fn clear_ai_history(&self) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute("DELETE FROM ai_answers", params![])?)
    }

    pub fn insert_agent_session(&self, session: &AgentSessionRecord) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_sessions
                (id, project_root, title, mode, provider_id, model, created_at_ms, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                &session.id,
                &session.project_root,
                &session.title,
                &session.mode,
                session.provider_id.as_deref(),
                session.model.as_deref(),
                session.created_at_ms,
                session.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn agent_sessions_for_project(
        &self,
        project_root: &Path,
        limit: usize,
    ) -> Result<Vec<AgentSessionRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, project_root, title, mode, provider_id, model, created_at_ms, updated_at_ms
             FROM agent_sessions
             WHERE project_root = ?1
             ORDER BY updated_at_ms DESC, rowid DESC
             LIMIT ?2",
        )?;
        let root = path_text(project_root);
        let rows = statement.query_map(
            params![root, i64::try_from(limit).unwrap_or(i64::MAX)],
            row_to_agent_session,
        )?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row?);
        }
        Ok(sessions)
    }

    pub fn agent_session(&self, id: &str) -> Result<Option<AgentSessionRecord>, StoreError> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT id, project_root, title, mode, provider_id, model, created_at_ms, updated_at_ms
                 FROM agent_sessions WHERE id = ?1",
                params![id],
                row_to_agent_session,
            )
            .optional()?)
    }

    pub fn set_agent_session_mode(
        &self,
        id: &str,
        mode: &str,
        updated_at_ms: i64,
    ) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE agent_sessions SET mode = ?1, updated_at_ms = ?2 WHERE id = ?3",
            params![mode, updated_at_ms, id],
        )? > 0)
    }

    pub fn set_agent_session_provider(
        &self,
        id: &str,
        provider_id: Option<&str>,
        model: Option<&str>,
        updated_at_ms: i64,
    ) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE agent_sessions SET provider_id = ?1, model = ?2, updated_at_ms = ?3
             WHERE id = ?4",
            params![provider_id, model, updated_at_ms, id],
        )? > 0)
    }

    pub fn rename_agent_session(
        &self,
        id: &str,
        title: &str,
        updated_at_ms: i64,
    ) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE agent_sessions SET title = ?1, updated_at_ms = ?2 WHERE id = ?3",
            params![title, updated_at_ms, id],
        )? > 0)
    }

    pub fn touch_agent_session(&self, id: &str, updated_at_ms: i64) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE agent_sessions SET updated_at_ms = ?1 WHERE id = ?2",
            params![updated_at_ms, id],
        )? > 0)
    }

    pub fn insert_agent_workspace(
        &self,
        workspace: &AgentWorkspaceRecord,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_workspaces
                (session_id, project_root, workspace_root, branch, port, base_oid, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                &workspace.session_id,
                &workspace.project_root,
                &workspace.workspace_root,
                &workspace.branch,
                i64::from(workspace.port),
                &workspace.base_oid,
                workspace.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn agent_workspace(
        &self,
        session_id: &str,
    ) -> Result<Option<AgentWorkspaceRecord>, StoreError> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT session_id, project_root, workspace_root, branch, port, base_oid, created_at_ms
                 FROM agent_workspaces WHERE session_id = ?1",
                params![session_id],
                |row| {
                    let port: i64 = row.get(4)?;
                    Ok(AgentWorkspaceRecord {
                        session_id: row.get(0)?,
                        project_root: row.get(1)?,
                        workspace_root: row.get(2)?,
                        branch: row.get(3)?,
                        port: u16::try_from(port).unwrap_or(0),
                        base_oid: row.get(5)?,
                        created_at_ms: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn agent_workspace_for_root(
        &self,
        workspace_root: &Path,
    ) -> Result<Option<AgentWorkspaceRecord>, StoreError> {
        let conn = self.lock()?;
        let root = path_text(workspace_root);
        Ok(conn
            .query_row(
                "SELECT session_id, project_root, workspace_root, branch, port, base_oid, created_at_ms
                 FROM agent_workspaces WHERE workspace_root = ?1",
                params![root],
                |row| {
                    let port: i64 = row.get(4)?;
                    Ok(AgentWorkspaceRecord {
                        session_id: row.get(0)?,
                        project_root: row.get(1)?,
                        workspace_root: row.get(2)?,
                        branch: row.get(3)?,
                        port: u16::try_from(port).unwrap_or(0),
                        base_oid: row.get(5)?,
                        created_at_ms: row.get(6)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn agent_workspaces_for_project(
        &self,
        project_root: &Path,
    ) -> Result<Vec<AgentWorkspaceRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT session_id, project_root, workspace_root, branch, port, base_oid, created_at_ms
             FROM agent_workspaces WHERE project_root = ?1",
        )?;
        let root = path_text(project_root);
        let rows = statement.query_map(params![root], |row| {
            let port: i64 = row.get(4)?;
            Ok(AgentWorkspaceRecord {
                session_id: row.get(0)?,
                project_root: row.get(1)?,
                workspace_root: row.get(2)?,
                branch: row.get(3)?,
                port: u16::try_from(port).unwrap_or(0),
                base_oid: row.get(5)?,
                created_at_ms: row.get(6)?,
            })
        })?;
        let mut workspaces = Vec::new();
        for row in rows {
            workspaces.push(row?);
        }
        Ok(workspaces)
    }

    pub fn delete_agent_workspace(&self, session_id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "DELETE FROM agent_workspaces WHERE session_id = ?1",
            params![session_id],
        )? > 0)
    }

    pub fn delete_agent_session(&self, id: &str) -> Result<bool, StoreError> {
        let mut conn = self.lock()?;
        let transaction =
            conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        transaction.execute(
            "DELETE FROM agent_file_changes WHERE session_id = ?1",
            params![id],
        )?;
        transaction.execute(
            "DELETE FROM agent_messages WHERE session_id = ?1",
            params![id],
        )?;
        let deleted =
            transaction.execute("DELETE FROM agent_sessions WHERE id = ?1", params![id])?;
        transaction.commit()?;
        Ok(deleted > 0)
    }

    pub fn insert_agent_message(&self, message: &AgentMessageRecord) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_messages (id, session_id, role, content, metadata, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &message.id,
                &message.session_id,
                &message.role,
                &message.content,
                message.metadata.as_deref(),
                message.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn agent_messages(&self, session_id: &str) -> Result<Vec<AgentMessageRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, session_id, role, content, metadata, created_at_ms
             FROM agent_messages WHERE session_id = ?1
             ORDER BY created_at_ms ASC, rowid ASC",
        )?;
        let rows = statement.query_map(params![session_id], |row| {
            Ok(AgentMessageRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                role: row.get(2)?,
                content: row.get(3)?,
                metadata: row.get(4)?,
                created_at_ms: row.get(5)?,
            })
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?);
        }
        Ok(messages)
    }

    pub fn insert_agent_file_change(
        &self,
        change: &AgentFileChangeRecord,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_file_changes
                (id, session_id, tool_call_id, path, action, before_hash, after_hash,
                 before_content, after_content, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                &change.id,
                &change.session_id,
                &change.tool_call_id,
                &change.path,
                &change.action,
                change.before_hash.as_deref(),
                change.after_hash.as_deref(),
                change.before_content.as_deref(),
                change.after_content.as_deref(),
                change.created_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn agent_file_change(&self, id: &str) -> Result<Option<AgentFileChangeRecord>, StoreError> {
        let conn = self.lock()?;
        Ok(conn
            .query_row(
                "SELECT id, session_id, tool_call_id, path, action, before_hash, after_hash,
                        before_content, after_content, created_at_ms
                 FROM agent_file_changes WHERE id = ?1",
                params![id],
                |row| {
                    Ok(AgentFileChangeRecord {
                        id: row.get(0)?,
                        session_id: row.get(1)?,
                        tool_call_id: row.get(2)?,
                        path: row.get(3)?,
                        action: row.get(4)?,
                        before_hash: row.get(5)?,
                        after_hash: row.get(6)?,
                        before_content: row.get(7)?,
                        after_content: row.get(8)?,
                        created_at_ms: row.get(9)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn agent_file_changes(
        &self,
        session_id: &str,
    ) -> Result<Vec<AgentFileChangeRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, session_id, tool_call_id, path, action, before_hash, after_hash,
                    before_content, after_content, created_at_ms
             FROM agent_file_changes WHERE session_id = ?1
             ORDER BY created_at_ms ASC, rowid ASC",
        )?;
        let rows = statement.query_map(params![session_id], |row| {
            Ok(AgentFileChangeRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                tool_call_id: row.get(2)?,
                path: row.get(3)?,
                action: row.get(4)?,
                before_hash: row.get(5)?,
                after_hash: row.get(6)?,
                before_content: row.get(7)?,
                after_content: row.get(8)?,
                created_at_ms: row.get(9)?,
            })
        })?;
        let mut changes = Vec::new();
        for row in rows {
            changes.push(row?);
        }
        Ok(changes)
    }

    pub fn agent_file_changes_all(&self) -> Result<Vec<AgentFileChangeRecord>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT id, session_id, tool_call_id, path, action, before_hash, after_hash,
                    before_content, after_content, created_at_ms
             FROM agent_file_changes
             ORDER BY created_at_ms ASC, rowid ASC",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(AgentFileChangeRecord {
                id: row.get(0)?,
                session_id: row.get(1)?,
                tool_call_id: row.get(2)?,
                path: row.get(3)?,
                action: row.get(4)?,
                before_hash: row.get(5)?,
                after_hash: row.get(6)?,
                before_content: row.get(7)?,
                after_content: row.get(8)?,
                created_at_ms: row.get(9)?,
            })
        })?;
        let mut changes = Vec::new();
        for row in rows {
            changes.push(row?);
        }
        Ok(changes)
    }

    pub fn clear_agent_file_change_content(&self) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        Ok(conn.execute(
            "UPDATE agent_file_changes
             SET before_content = NULL, after_content = NULL
             WHERE before_content IS NOT NULL OR after_content IS NOT NULL",
            [],
        )?)
    }

    pub fn lsp_server_settings(&self) -> Result<Vec<LspServerSetting>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT server_id, enabled, command
             FROM language_servers ORDER BY server_id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(LspServerSetting {
                server_id: row.get(0)?,
                enabled: row.get::<_, i64>(1)? != 0,
                command: row.get(2)?,
            })
        })?;
        let mut settings = Vec::new();
        for row in rows {
            settings.push(row?);
        }
        Ok(settings)
    }

    pub fn set_lsp_server_setting(&self, setting: &LspServerSetting) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO language_servers (server_id, enabled, command, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(server_id) DO UPDATE SET
                enabled = excluded.enabled,
                command = excluded.command,
                updated_at_ms = excluded.updated_at_ms",
            params![
                &setting.server_id,
                if setting.enabled { 1_i64 } else { 0_i64 },
                setting.command.as_deref(),
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn lsp_project_server_settings(
        &self,
        root: &Path,
    ) -> Result<Vec<LspProjectServerSetting>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT server_id, enabled, command
             FROM lsp_project_servers WHERE project_root = ?1 ORDER BY server_id",
        )?;
        let rows = statement.query_map(params![path_text(root)], |row| {
            Ok(LspProjectServerSetting {
                project_root: path_text(root),
                server_id: row.get(0)?,
                enabled: row.get::<_, i64>(1)? != 0,
                command: row.get(2)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn set_lsp_project_server_setting(
        &self,
        setting: &LspProjectServerSetting,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO lsp_project_servers
                (project_root, server_id, enabled, command, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(project_root, server_id) DO UPDATE SET
                enabled = excluded.enabled,
                command = excluded.command,
                updated_at_ms = excluded.updated_at_ms",
            params![
                &setting.project_root,
                &setting.server_id,
                if setting.enabled { 1_i64 } else { 0_i64 },
                setting.command.as_deref(),
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn lsp_project_trust(
        &self,
        root: &Path,
        server_id: &str,
    ) -> Result<Option<LspProjectTrust>, StoreError> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT decision, command_fingerprint
             FROM lsp_project_trust WHERE project_root = ?1 AND server_id = ?2",
            params![path_text(root), server_id],
            |row| {
                let decision: String = row.get(0)?;
                Ok(LspProjectTrust {
                    project_root: path_text(root),
                    server_id: server_id.to_owned(),
                    decision: LspTrustDecision::from_str(&decision).ok_or_else(|| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Text,
                            Box::new(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                "unknown LSP trust decision",
                            )),
                        )
                    })?,
                    command_fingerprint: row.get(1)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)
    }

    pub fn set_lsp_project_trust(
        &self,
        root: &Path,
        server_id: &str,
        decision: LspTrustDecision,
        command_fingerprint: &str,
    ) -> Result<(), StoreError> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO lsp_project_trust
                (project_root, server_id, decision, command_fingerprint, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(project_root, server_id) DO UPDATE SET
                decision = excluded.decision,
                command_fingerprint = excluded.command_fingerprint,
                updated_at_ms = excluded.updated_at_ms",
            params![
                path_text(root),
                server_id,
                decision.as_str(),
                command_fingerprint,
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn set_user_excluded(
        &self,
        root: &Path,
        user_excluded: &[String],
    ) -> Result<(), StoreError> {
        let root_text = path_text(root);
        let encoded = serde_json::to_string(user_excluded)?;
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE projects SET user_excluded = ?1, updated_at_ms = ?2 WHERE root = ?3",
            params![encoded, now_ms(), root_text],
        )?;
        if updated == 0 {
            return Err(StoreError::ProjectNotFound(root_text));
        }
        Ok(())
    }

    pub fn save_project_index(
        &self,
        index: &ProjectFiles,
        indexed_at_ms: i64,
    ) -> Result<(), StoreError> {
        self.save_project_index_internal(index, None, indexed_at_ms)
    }

    pub fn save_project_index_with_search(
        &self,
        index: &ProjectFiles,
        chunks: &[SearchChunk],
        indexed_at_ms: i64,
    ) -> Result<(), StoreError> {
        self.save_project_index_internal(index, Some(chunks), indexed_at_ms)
    }

    fn save_project_index_internal(
        &self,
        index: &ProjectFiles,
        chunks: Option<&[SearchChunk]>,
        indexed_at_ms: i64,
    ) -> Result<(), StoreError> {
        let project_root = path_text(&index.root);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let updated = tx.execute(
            "UPDATE projects SET indexed_at_ms = ?1, updated_at_ms = ?2 WHERE root = ?3",
            params![indexed_at_ms, now_ms(), &project_root],
        )?;
        if updated == 0 {
            return Err(StoreError::ProjectNotFound(project_root));
        }
        for table in [
            "project_index_files",
            "project_index_nodes",
            "project_index_edges",
            "project_index_providers",
            "project_index_errors",
            "project_index_meta",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE project_root = ?1"),
                params![&project_root],
            )?;
        }
        {
            let mut statement = tx.prepare(
                "INSERT INTO project_index_files (project_root, path, payload)
                 VALUES (?1, ?2, ?3)",
            )?;
            for file in &index.files {
                statement.execute(params![
                    &project_root,
                    &file.relative_path,
                    serde_json::to_string(file)?
                ])?;
            }
        }
        {
            let mut statement = tx.prepare(
                "INSERT INTO project_index_nodes (project_root, id, payload)
                 VALUES (?1, ?2, ?3)",
            )?;
            for node in &index.ucm.nodes {
                statement.execute(params![
                    &project_root,
                    &node.id.0,
                    serde_json::to_string(node)?
                ])?;
            }
        }
        {
            let mut statement = tx.prepare(
                "INSERT INTO project_index_edges (project_root, from_id, to_id, kind, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for edge in &index.ucm.edges {
                statement.execute(params![
                    &project_root,
                    &edge.from.0,
                    &edge.to.0,
                    enum_text(&edge.kind)?,
                    serde_json::to_string(edge)?
                ])?;
            }
        }
        {
            let mut statement = tx.prepare(
                "INSERT INTO project_index_providers (project_root, id, payload)
                 VALUES (?1, ?2, ?3)",
            )?;
            for provider in &index.providers {
                statement.execute(params![
                    &project_root,
                    &provider.id,
                    serde_json::to_string(provider)?
                ])?;
            }
        }
        {
            let mut statement = tx.prepare(
                "INSERT INTO project_index_errors (project_root, ordinal, payload)
                 VALUES (?1, ?2, ?3)",
            )?;
            for (ordinal, error) in index.errors.iter().enumerate() {
                let ordinal = i64::try_from(ordinal).map_err(|_| {
                    StoreError::Conversion("project scan error ordinal exceeds i64".to_owned())
                })?;
                statement.execute(params![
                    &project_root,
                    ordinal,
                    serde_json::to_string(error)?
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO project_index_meta (
                project_root, files_count, nodes_count, edges_count,
                providers_count, errors_count
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                &project_root,
                count_i64(index.files.len(), "files")?,
                count_i64(index.ucm.nodes.len(), "nodes")?,
                count_i64(index.ucm.edges.len(), "edges")?,
                count_i64(index.providers.len(), "providers")?,
                count_i64(index.errors.len(), "errors")?,
            ],
        )?;
        if let Some(chunks) = chunks {
            search::replace_search_chunks(&tx, &project_root, chunks)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_project_index(
        &self,
        root: &Path,
    ) -> Result<Option<StoredProjectIndex>, StoreError> {
        let root_text = path_text(root);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(project) = query_project(&tx, &root_text)? else {
            return Ok(None);
        };
        if project.indexed_at_ms.is_none() {
            return Ok(None);
        }
        let meta = query_index_meta(&tx, &root_text)?.ok_or_else(|| {
            StoreError::CorruptIndex("snapshot metadata row is missing".to_owned())
        })?;
        let files: Vec<ProjectFileInfo> = load_payloads(
            &tx,
            "SELECT payload FROM project_index_files
             WHERE project_root = ?1 ORDER BY path",
            &root_text,
        )?;
        let nodes: Vec<UcmNode> = load_payloads(
            &tx,
            "SELECT payload FROM project_index_nodes
             WHERE project_root = ?1 ORDER BY rowid",
            &root_text,
        )?;
        let edges: Vec<UcmEdge> = load_payloads(
            &tx,
            "SELECT payload FROM project_index_edges
             WHERE project_root = ?1 ORDER BY rowid",
            &root_text,
        )?;
        let providers: Vec<ProviderInfo> = load_payloads(
            &tx,
            "SELECT payload FROM project_index_providers
             WHERE project_root = ?1 ORDER BY rowid",
            &root_text,
        )?;
        let errors: Vec<ScanError> = load_payloads(
            &tx,
            "SELECT payload FROM project_index_errors
             WHERE project_root = ?1 ORDER BY ordinal",
            &root_text,
        )?;
        validate_index_counts(&meta, &files, &nodes, &edges, &providers, &errors)?;
        validate_index_references(&files, &nodes, &edges)?;
        tx.commit()?;
        let index = ProjectFiles {
            root: PathBuf::from(&project.root),
            files,
            ucm: UcmGraph { nodes, edges },
            providers,
            errors,
        };
        Ok(Some(StoredProjectIndex { project, index }))
    }

    pub fn delete_project_index(&self, root: &Path) -> Result<(), StoreError> {
        let root_text = path_text(root);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let updated = tx.execute(
            "UPDATE projects SET indexed_at_ms = NULL, updated_at_ms = ?1 WHERE root = ?2",
            params![now_ms(), &root_text],
        )?;
        if updated == 0 {
            return Err(StoreError::ProjectNotFound(root_text));
        }
        for table in [
            "project_index_files",
            "project_index_nodes",
            "project_index_edges",
            "project_index_providers",
            "project_index_errors",
            "project_index_meta",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE project_root = ?1"),
                params![&root_text],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn insert_action(&self, action: &Action) -> Result<(), StoreError> {
        self.insert_action_with_project(action, None)
    }

    /// Insert an Action whose project root is known explicitly. Test-run
    /// Actions have a synthetic session id and no `run_sessions` row; the
    /// project root is stored with the same normalization as
    /// [`Store::list_actions_for_project`]. This shares all insertion logic
    /// with [`Store::insert_action`] and never writes the session table.
    pub fn insert_action_for_project(
        &self,
        action: &Action,
        project_root: &Path,
    ) -> Result<(), StoreError> {
        self.insert_action_with_project(action, Some(project_root))
    }

    fn insert_action_with_project(
        &self,
        action: &Action,
        project_root_override: Option<&Path>,
    ) -> Result<(), StoreError> {
        let kind = enum_text(&action.kind)?;
        let status = enum_text(&action.status)?;
        let root_trace_ids = serde_json::to_string(&action.root_trace_ids)?;
        let source_refs = serde_json::to_string(&action.source_refs)?;
        let root_provenance = serde_json::to_string(&action.root_provenance)?;
        let duration_ms = action
            .duration_ms
            .map(|value| {
                i64::try_from(value).map_err(|_| {
                    StoreError::Conversion(format!("action duration {value} exceeds i64"))
                })
            })
            .transpose()?;

        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        // The session row normally exists before any Action arrives. Resolve the
        // project at write time so later session pruning cannot detach evidence
        // from its project; the migration backfills older rows.
        let project_root: Option<String> = match project_root_override {
            Some(root) => Some(action_project_text(root)),
            None => tx
                .query_row(
                    "SELECT project_root FROM run_sessions WHERE session_id = ?1",
                    params![&action.session_id.0],
                    |row| row.get(0),
                )
                .optional()?
                .map(|root: String| action_project_text(Path::new(&root))),
        };
        tx.execute(
            "INSERT INTO actions (
                id, session_id, kind, label, trigger_text, root_trace_ids, started_at_ms,
                ended_at_ms, duration_ms, status, source_refs, root_provenance, project_root
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                &action.id.0,
                &action.session_id.0,
                &kind,
                &action.label,
                &action.trigger,
                &root_trace_ids,
                &action.started_at_ms,
                &action.ended_at_ms,
                &duration_ms,
                &status,
                &source_refs,
                &root_provenance,
                &project_root,
            ],
        )?;
        for trace_id in &action.root_trace_ids {
            tx.execute(
                "INSERT INTO action_traces (action_id, trace_id) VALUES (?1, ?2)",
                params![&action.id.0, &trace_id.0],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn end_action(
        &self,
        action_id: &ActionId,
        ended_at_ms: i64,
        status: ActionStatus,
    ) -> Result<(), StoreError> {
        let status = enum_text(&status)?;
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE actions
             SET ended_at_ms = ?1,
                 duration_ms = CASE
                     WHEN ?1 > started_at_ms THEN ?1 - started_at_ms
                     ELSE 0
                 END,
                 status = ?2
             WHERE id = ?3",
            params![ended_at_ms, status, &action_id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::ActionNotFound(action_id.0.clone()));
        }
        Ok(())
    }

    pub fn find_action_by_trace(&self, trace_id: &TraceId) -> Result<Option<ActionId>, StoreError> {
        let conn = self.lock()?;
        let mut statement =
            conn.prepare("SELECT action_id FROM action_traces WHERE trace_id = ?1")?;
        let mut rows = statement.query(params![&trace_id.0])?;
        match rows.next()? {
            Some(row) => {
                let action_id: String = row.get(0)?;
                Ok(Some(ActionId::parse(&action_id)?))
            }
            None => Ok(None),
        }
    }

    pub fn find_step(
        &self,
        trace_id: &TraceId,
        span_id: &SpanId,
    ) -> Result<Option<Step>, StoreError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {STEP_COLUMNS} FROM steps WHERE trace_id = ?1 AND span_id = ?2");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&trace_id.0, &span_id.0])?;
        match rows.next()? {
            Some(row) => Ok(Some(step_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn find_action_by_span(&self, span_id: &SpanId) -> Result<Option<ActionId>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT action_id FROM steps WHERE span_id = ?1 AND action_id IS NOT NULL LIMIT 1",
        )?;
        let mut rows = statement.query(params![&span_id.0])?;
        match rows.next()? {
            Some(row) => {
                let action_id: String = row.get(0)?;
                Ok(Some(ActionId::parse(&action_id)?))
            }
            None => Ok(None),
        }
    }

    pub fn merge_action_ui(
        &self,
        action_id: &ActionId,
        label: &str,
        trigger: Option<&str>,
        started_at_ms: i64,
        source_refs: &[SourceRef],
        root_provenance: &ActionProvenance,
    ) -> Result<(), StoreError> {
        let kind = enum_text(&ActionKind::Ui)?;
        let status = enum_text(&ActionStatus::Running)?;
        let source_refs = serde_json::to_string(source_refs)?;
        let root_provenance = serde_json::to_string(root_provenance)?;
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE actions SET
                kind = ?1, label = ?2, trigger_text = ?3,
                started_at_ms = MIN(started_at_ms, ?4),
                ended_at_ms = CASE WHEN status = ?5 THEN NULL ELSE ended_at_ms END,
                duration_ms = CASE WHEN status = ?5 THEN NULL ELSE duration_ms END,
                status = CASE WHEN status = ?5 THEN ?5 ELSE status END,
                source_refs = ?6, root_provenance = ?7
             WHERE id = ?8",
            params![
                &kind,
                label,
                trigger,
                started_at_ms,
                &status,
                &source_refs,
                &root_provenance,
                &action_id.0,
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::ActionNotFound(action_id.0.clone()));
        }
        Ok(())
    }

    pub fn add_action_trace(
        &self,
        action_id: &ActionId,
        trace_id: &TraceId,
    ) -> Result<bool, StoreError> {
        let mut action = self
            .get_action(action_id)?
            .ok_or_else(|| StoreError::ActionNotFound(action_id.0.clone()))?;
        if action
            .root_trace_ids
            .iter()
            .any(|existing| existing == trace_id)
        {
            return Ok(false);
        }
        action.root_trace_ids.push(trace_id.clone());
        let root_trace_ids = serde_json::to_string(&action.root_trace_ids)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let conflict: i64 = tx.query_row(
            "SELECT COUNT(*) FROM action_traces WHERE trace_id = ?1 AND action_id <> ?2",
            params![&trace_id.0, &action_id.0],
            |row| row.get(0),
        )?;
        if conflict > 0 {
            return Err(StoreError::Conversion(format!(
                "trace {} already belongs to another action",
                trace_id.0
            )));
        }
        tx.execute(
            "UPDATE actions SET root_trace_ids = ?1 WHERE id = ?2",
            params![&root_trace_ids, &action_id.0],
        )?;
        tx.execute(
            "INSERT INTO action_traces (action_id, trace_id) VALUES (?1, ?2)",
            params![&action_id.0, &trace_id.0],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn trace_has_backend_step(&self, trace_id: &TraceId) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM steps WHERE trace_id = ?1 AND kind IN (
                'http_server', 'method', 'db_query', 'cache', 'queue_publish', 'queue_consume',
                'cloud_call', 'process', 'log', 'error', 'other'
            )",
            params![&trace_id.0],
            |row| row.get(0),
        )?;
        Ok(count > 0)
    }

    pub fn steps_for_session_kind(
        &self,
        session_id: &SessionId,
        kind: StepKind,
    ) -> Result<Vec<Step>, StoreError> {
        let kind = enum_text(&kind)?;
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM steps
             WHERE action_id IN (SELECT id FROM actions WHERE session_id = ?1) AND kind = ?2
             ORDER BY started_at_ms ASC, span_id ASC"
        );
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&session_id.0, &kind])?;
        let mut steps = Vec::new();
        while let Some(row) = rows.next()? {
            steps.push(step_from_row(row)?);
        }
        Ok(steps)
    }

    pub fn insert_step(&self, step: &Step) -> Result<(), StoreError> {
        let kind = enum_text(&step.kind)?;
        let stage = enum_text(&step.stage)?;
        let status = enum_text(&step.status)?;
        let source_resolution = enum_text(&step.source_resolution)?;
        let attributes = serde_json::to_string(&step.attributes)?;
        let source = serde_json::to_string(&step.source)?;
        let call_site = serde_json::to_string(&step.call_site)?;
        let frames = serde_json::to_string(&step.frames)?;
        let links = serde_json::to_string(&step.links)?;
        let adapter = serde_json::to_string(&step.adapter)?;
        let raw_evidence = match &step.raw_evidence {
            Some(raw) => {
                if raw.serialized_len() > RAW_EVIDENCE_MAX_BYTES {
                    return Err(StoreError::Conversion(format!(
                        "raw evidence for {}/{} exceeds {RAW_EVIDENCE_MAX_BYTES} bytes",
                        step.trace_id.0, step.id.0
                    )));
                }
                Some(serde_json::to_string(raw)?)
            }
            None => None,
        };
        let values = serde_json::to_string(&step.values)?;
        let duration_ms = i64::try_from(step.duration_ms).map_err(|_| {
            StoreError::Conversion(format!("step duration {} exceeds i64", step.duration_ms))
        })?;
        let action_id = step.action_id.as_ref().map(|id| id.0.clone());
        let parent_id = step.parent_id.as_ref().map(|id| id.0.clone());

        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO steps (
                trace_id, span_id, action_id, parent_span_id, kind, stage, name, service,
                status, error, started_at_ms, duration_ms, attributes, source, source_resolution,
                call_site, frames, links, language, process_id, adapter, raw_evidence, value_refs
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21, ?22, ?23)
            ON CONFLICT(trace_id, span_id) DO UPDATE SET
                action_id = COALESCE(steps.action_id, excluded.action_id),
                links = CASE WHEN excluded.links = '[]' THEN steps.links ELSE excluded.links END,
                language = COALESCE(excluded.language, steps.language),
                process_id = COALESCE(excluded.process_id, steps.process_id),
                adapter = COALESCE(excluded.adapter, steps.adapter),
                raw_evidence = COALESCE(excluded.raw_evidence, steps.raw_evidence),
                value_refs = CASE WHEN excluded.value_refs = '[]' THEN steps.value_refs ELSE excluded.value_refs END",
            params![
                &step.trace_id.0,
                &step.id.0,
                &action_id,
                &parent_id,
                &kind,
                &stage,
                &step.name,
                &step.service,
                &status,
                &step.error,
                &step.started_at_ms,
                &duration_ms,
                &attributes,
                &source,
                &source_resolution,
                &call_site,
                &frames,
                &links,
                &step.language,
                &step.process_id,
                &adapter,
                &raw_evidence,
                &values,
            ],
        )?;
        Ok(())
    }

    pub fn insert_payload(&self, payload: &Payload) -> Result<(), StoreError> {
        let digest = sha256_hex(&payload.content);
        if digest != payload.hash {
            return Err(StoreError::Conversion(format!(
                "payload hash {} does not match content hash {digest}",
                payload.hash
            )));
        }
        let truncated = i64::from(payload.truncated);
        let redaction = enum_text(&payload.redaction)?;
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO payloads (hash, media_type, content, truncated, redaction)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(hash) DO NOTHING",
            params![
                &payload.hash,
                &payload.media_type,
                &payload.content,
                &truncated,
                &redaction,
            ],
        )?;
        Ok(())
    }

    pub fn load_payload(&self, hash: &str) -> Result<Option<Payload>, StoreError> {
        let conn = self.lock()?;
        let mut statement = conn.prepare(
            "SELECT hash, media_type, content, truncated, redaction FROM payloads WHERE hash = ?1",
        )?;
        let mut rows = statement.query(params![hash])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        let media_type: Option<String> = row.get(1)?;
        let content: Vec<u8> = row.get(2)?;
        let truncated = row.get::<_, i64>(3)? != 0;
        let redaction: RedactionState = enum_from_text(&row.get::<_, String>(4)?)?;
        Ok(Some(Payload {
            hash: row.get(0)?,
            media_type,
            content,
            truncated,
            redaction,
        }))
    }

    pub fn attach_steps_by_trace(
        &self,
        trace_id: &TraceId,
        action_id: &ActionId,
    ) -> Result<usize, StoreError> {
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE steps SET action_id = ?1 WHERE trace_id = ?2 AND action_id IS NULL",
            params![&action_id.0, &trace_id.0],
        )?;
        Ok(changed)
    }

    pub fn update_step_end(
        &self,
        trace_id: &TraceId,
        span_id: &SpanId,
        ended_at_ms: i64,
        status: StepStatus,
    ) -> Result<(), StoreError> {
        let status = enum_text(&status)?;
        let conn = self.lock()?;
        let changed = conn.execute(
            "UPDATE steps
             SET duration_ms = CASE
                     WHEN ?1 > started_at_ms THEN ?1 - started_at_ms
                     ELSE 0
                 END,
                 status = ?2
             WHERE trace_id = ?3 AND span_id = ?4",
            params![ended_at_ms, status, &trace_id.0, &span_id.0],
        )?;
        if changed == 0 {
            return Err(StoreError::StepNotFound(format!("{trace_id}/{span_id}")));
        }
        Ok(())
    }

    pub fn list_actions(&self) -> Result<Vec<Action>, StoreError> {
        let conn = self.lock()?;
        let sql =
            format!("SELECT {ACTION_COLUMNS} FROM actions ORDER BY started_at_ms DESC, id DESC");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query([])?;
        let mut actions = Vec::new();
        while let Some(row) = rows.next()? {
            actions.push(action_from_row(row)?);
        }
        Ok(actions)
    }

    /// Actions captured while the given project root was active. The project
    /// root is frozen onto each action when it is written, so this remains
    /// correct even after run-session history is pruned.
    pub fn list_actions_for_project(&self, project_root: &Path) -> Result<Vec<Action>, StoreError> {
        let root = action_project_text(project_root);
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {ACTION_COLUMNS} FROM actions WHERE project_root = ?1 ORDER BY started_at_ms DESC, id DESC"
        );
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![root])?;
        let mut actions = Vec::new();
        while let Some(row) = rows.next()? {
            actions.push(action_from_row(row)?);
        }
        Ok(actions)
    }

    pub fn get_action(&self, action_id: &ActionId) -> Result<Option<Action>, StoreError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {ACTION_COLUMNS} FROM actions WHERE id = ?1");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&action_id.0])?;
        match rows.next()? {
            Some(row) => Ok(Some(action_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn steps_for_action(&self, action_id: &ActionId) -> Result<Vec<Step>, StoreError> {
        let conn = self.lock()?;
        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM steps
             WHERE action_id = ?1
             ORDER BY started_at_ms ASC, span_id ASC"
        );
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![&action_id.0])?;
        let mut steps = Vec::new();
        while let Some(row) = rows.next()? {
            steps.push(step_from_row(row)?);
        }
        Ok(steps)
    }

    fn lock(&self) -> Result<MutexGuard<'_, Connection>, StoreError> {
        self.conn.lock().map_err(|_| StoreError::Poisoned)
    }
}

fn enum_text<T: Serialize>(value: &T) -> Result<String, StoreError> {
    match serde_json::to_value(value)? {
        Value::String(text) => Ok(text),
        other => Err(StoreError::Conversion(format!(
            "expected an enum string, got {other}"
        ))),
    }
}

fn enum_from_text<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_value(Value::String(text.to_owned()))?)
}

fn optional_duration(value: Option<i64>) -> Result<Option<u64>, StoreError> {
    value
        .map(|seconds| {
            u64::try_from(seconds)
                .map_err(|_| StoreError::Conversion(format!("negative duration: {seconds}")))
        })
        .transpose()
}

fn action_from_row(row: &Row<'_>) -> Result<Action, StoreError> {
    let id: String = row.get(0)?;
    let session_id: String = row.get(1)?;
    let kind: ActionKind = enum_from_text(&row.get::<_, String>(2)?)?;
    let label: String = row.get(3)?;
    let trigger: Option<String> = row.get(4)?;
    let root_trace_ids: Vec<TraceId> = serde_json::from_str(&row.get::<_, String>(5)?)?;
    let started_at_ms: i64 = row.get(6)?;
    let ended_at_ms: Option<i64> = row.get(7)?;
    let duration_ms = optional_duration(row.get(8)?)?;
    let status: ActionStatus = enum_from_text(&row.get::<_, String>(9)?)?;
    let source_refs: Vec<SourceRef> = serde_json::from_str(&row.get::<_, String>(10)?)?;
    let root_provenance: Option<ActionProvenance> = serde_json::from_str(
        &row.get::<_, Option<String>>(11)?
            .unwrap_or_else(|| "null".to_owned()),
    )?;

    Ok(Action {
        id: ActionId::parse(&id)?,
        session_id: SessionId::parse(&session_id)?,
        kind,
        label,
        trigger,
        root_trace_ids,
        started_at_ms,
        ended_at_ms,
        duration_ms,
        status,
        source_refs,
        root_provenance,
    })
}

fn step_from_row(row: &Row<'_>) -> Result<Step, StoreError> {
    let trace_id: TraceId = TraceId::parse(&row.get::<_, String>(0)?)?;
    let id: SpanId = SpanId::parse(&row.get::<_, String>(1)?)?;
    let action_id = row
        .get::<_, Option<String>>(2)?
        .as_deref()
        .map(ActionId::parse)
        .transpose()?;
    let parent_id = row
        .get::<_, Option<String>>(3)?
        .as_deref()
        .map(SpanId::parse)
        .transpose()?;
    let kind: StepKind = enum_from_text(&row.get::<_, String>(4)?)?;
    let stage: Stage = enum_from_text(&row.get::<_, String>(5)?)?;
    let name: String = row.get(6)?;
    let service: Option<String> = row.get(7)?;
    let status: StepStatus = enum_from_text(&row.get::<_, String>(8)?)?;
    let error: Option<String> = row.get(9)?;
    let started_at_ms: i64 = row.get(10)?;
    let duration_ms = u64::try_from(row.get::<_, i64>(11)?)
        .map_err(|_| StoreError::Conversion("negative step duration".to_owned()))?;
    let attributes: Value = serde_json::from_str(&row.get::<_, String>(12)?)?;
    let source: Option<SourceRef> = serde_json::from_str(&row.get::<_, String>(13)?)?;
    let source_resolution: SourceResolution = enum_from_text(&row.get::<_, String>(14)?)?;
    let call_site: Option<SourceRef> = serde_json::from_str(&row.get::<_, String>(15)?)?;
    let frames: Vec<Frame> = serde_json::from_str(&row.get::<_, String>(16)?)?;
    let links: Vec<StepLink> = serde_json::from_str(&row.get::<_, String>(17)?)?;
    let language: Option<String> = row.get(18)?;
    let process_id: Option<String> = row.get(19)?;
    let adapter: Option<AdapterProvenance> = serde_json::from_str(
        &row.get::<_, Option<String>>(20)?
            .unwrap_or_else(|| "null".to_owned()),
    )?;
    let raw_evidence: Option<RawEvidence> = row
        .get::<_, Option<String>>(21)?
        .map(|text| serde_json::from_str(&text))
        .transpose()?;
    let values: Vec<ValueRef> = serde_json::from_str(&row.get::<_, String>(22)?)?;

    Ok(Step {
        id,
        trace_id,
        action_id,
        parent_id,
        kind,
        stage,
        name,
        service,
        status,
        error,
        started_at_ms,
        duration_ms,
        attributes,
        source,
        source_resolution,
        call_site,
        frames,
        links,
        language,
        process_id,
        adapter,
        raw_evidence,
        values,
    })
}

fn evidence_usage(conn: &Connection) -> Result<StoreEvidenceUsage, StoreError> {
    let count = |sql: &str| -> Result<u64, StoreError> {
        Ok(conn.query_row(sql, [], |row| row.get::<_, i64>(0))?.max(0) as u64)
    };
    let actions = count("SELECT COUNT(*) FROM actions")?;
    let steps = count("SELECT COUNT(*) FROM steps")?;
    let payloads = count("SELECT COUNT(*) FROM payloads")?;
    let answers = count("SELECT COUNT(*) FROM ai_answers")?;
    let agent_sessions = count("SELECT COUNT(*) FROM agent_sessions")?;
    let agent_messages = count("SELECT COUNT(*) FROM agent_messages")?;
    let agent_file_changes = count("SELECT COUNT(*) FROM agent_file_changes")?;
    let agent_bytes = count(
        "SELECT
            (SELECT COALESCE(SUM(
                LENGTH(title) + LENGTH(mode) + COALESCE(LENGTH(provider_id), 0)
                + COALESCE(LENGTH(model), 0)
            ), 0) FROM agent_sessions)
          + (SELECT COALESCE(SUM(
                LENGTH(content) + COALESCE(LENGTH(metadata), 0)
            ), 0) FROM agent_messages)
          + (SELECT COALESCE(SUM(
                COALESCE(LENGTH(before_hash), 0) + COALESCE(LENGTH(after_hash), 0)
                + COALESCE(LENGTH(before_content), 0) + COALESCE(LENGTH(after_content), 0)
                + LENGTH(path) + LENGTH(action) + LENGTH(tool_call_id)
            ), 0) FROM agent_file_changes)",
    )?;
    let payload_bytes = count("SELECT COALESCE(SUM(LENGTH(content)), 0) FROM payloads")?;
    let step_bytes = count(
        "SELECT COALESCE(SUM(LENGTH(attributes) + LENGTH(source) + LENGTH(frames)
            + LENGTH(links) + COALESCE(LENGTH(raw_evidence), 0) + LENGTH(value_refs)
            + LENGTH(name) + COALESCE(LENGTH(error), 0) + COALESCE(LENGTH(service), 0)), 0)
         FROM steps",
    )?;
    let action_bytes = count(
        "SELECT COALESCE(SUM(LENGTH(label) + COALESCE(LENGTH(trigger_text), 0)
            + LENGTH(source_refs) + LENGTH(root_trace_ids)
            + COALESCE(LENGTH(root_provenance), 0)), 0) FROM actions",
    )?;
    let answer_bytes = count(
        "SELECT COALESCE(SUM(LENGTH(question) + LENGTH(answer) + LENGTH(citations)
            + LENGTH(sources)), 0) FROM ai_answers",
    )?;
    let page_count = conn.query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))?;
    let page_size = conn.query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0))?;
    Ok(StoreEvidenceUsage {
        actions,
        steps,
        payloads,
        payload_bytes,
        answers,
        agent_sessions,
        agent_messages,
        agent_file_changes,
        agent_bytes,
        evidence_bytes: payload_bytes + step_bytes + action_bytes + answer_bytes + agent_bytes,
        database_bytes: (page_count.max(0) as u64).saturating_mul(page_size.max(0) as u64),
    })
}

struct IndexMeta {
    files_count: i64,
    nodes_count: i64,
    edges_count: i64,
    providers_count: i64,
    errors_count: i64,
}

fn query_index_meta(conn: &Connection, root: &str) -> Result<Option<IndexMeta>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT files_count, nodes_count, edges_count, providers_count, errors_count
         FROM project_index_meta WHERE project_root = ?1",
    )?;
    let mut rows = statement.query(params![root])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    Ok(Some(IndexMeta {
        files_count: row.get(0)?,
        nodes_count: row.get(1)?,
        edges_count: row.get(2)?,
        providers_count: row.get(3)?,
        errors_count: row.get(4)?,
    }))
}

fn count_i64(value: usize, label: &str) -> Result<i64, StoreError> {
    i64::try_from(value)
        .map_err(|_| StoreError::Conversion(format!("index {label} count exceeds i64")))
}

fn validate_index_counts(
    meta: &IndexMeta,
    files: &[ProjectFileInfo],
    nodes: &[UcmNode],
    edges: &[UcmEdge],
    providers: &[ProviderInfo],
    errors: &[ScanError],
) -> Result<(), StoreError> {
    for (label, expected, actual) in [
        ("files", meta.files_count, files.len()),
        ("nodes", meta.nodes_count, nodes.len()),
        ("edges", meta.edges_count, edges.len()),
        ("providers", meta.providers_count, providers.len()),
        ("errors", meta.errors_count, errors.len()),
    ] {
        let actual = count_i64(actual, label)?;
        if expected != actual {
            return Err(StoreError::CorruptIndex(format!(
                "{label} count is {actual}, expected {expected}"
            )));
        }
    }
    Ok(())
}

fn validate_index_references(
    files: &[ProjectFileInfo],
    nodes: &[UcmNode],
    edges: &[UcmEdge],
) -> Result<(), StoreError> {
    let file_paths: std::collections::BTreeSet<&str> = files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect();
    let node_ids: std::collections::BTreeSet<&str> =
        nodes.iter().map(|node| node.id.0.as_str()).collect();
    for node in nodes {
        if !file_paths.contains(node.file.as_str()) {
            return Err(StoreError::CorruptIndex(format!(
                "node {} references missing file {}",
                node.id.0, node.file
            )));
        }
    }
    for edge in edges {
        if !node_ids.contains(edge.from.0.as_str()) || !node_ids.contains(edge.to.0.as_str()) {
            return Err(StoreError::CorruptIndex(format!(
                "edge {} -> {} references a missing node",
                edge.from.0, edge.to.0
            )));
        }
    }
    Ok(())
}

fn sha256_hex(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn next_backup_path(data_dir: &Path, from_version: i64, to_version: i64) -> PathBuf {
    let base = data_dir.join(format!(
        "engine.db.pre-migration-v{from_version}-to-v{to_version}-{}",
        now_ms()
    ));
    let base = base.to_string_lossy();
    let mut candidate = PathBuf::from(format!("{base}.bak"));
    let mut suffix = 0_u32;
    while candidate.exists() {
        suffix += 1;
        candidate = PathBuf::from(format!("{base}-{suffix}.bak"));
    }
    candidate
}

fn row_to_agent_session(row: &Row<'_>) -> rusqlite::Result<AgentSessionRecord> {
    Ok(AgentSessionRecord {
        id: row.get(0)?,
        project_root: row.get(1)?,
        title: row.get(2)?,
        mode: row.get(3)?,
        provider_id: row.get(4)?,
        model: row.get(5)?,
        created_at_ms: row.get(6)?,
        updated_at_ms: row.get(7)?,
    })
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Project-root normalization shared by explicit test Actions and their
/// project listing. Existing paths are canonicalized; virtual/test roots that
/// do not exist fall back to their literal text.
fn action_project_text(path: &Path) -> String {
    path.canonicalize()
        .map(|root| path_text(&root))
        .unwrap_or_else(|_| path_text(path))
}

fn load_payloads<T: DeserializeOwned>(
    conn: &Connection,
    sql: &str,
    root: &str,
) -> Result<Vec<T>, StoreError> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params![root], |row| row.get::<_, String>(0))?;
    let mut values = Vec::new();
    for row in rows {
        let payload = row?;
        values.push(serde_json::from_str(&payload)?);
    }
    Ok(values)
}

fn query_project(conn: &Connection, root: &str) -> Result<Option<ProjectRecord>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT root, name, include_excluded, user_excluded, indexed_at_ms
         FROM projects WHERE root = ?1",
    )?;
    let mut rows = statement.query(params![root])?;
    let Some(row) = rows.next()? else {
        return Ok(None);
    };
    let user_excluded: Vec<String> = serde_json::from_str(&row.get::<_, String>(3)?)?;
    Ok(Some(ProjectRecord {
        root: row.get(0)?,
        name: row.get(1)?,
        include_excluded: row.get::<_, i64>(2)? != 0,
        user_excluded,
        indexed_at_ms: row.get(4)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::{
        AgentFileChangeRecord, AgentMessageRecord, AgentSessionRecord, AiAnswerRecord,
        AiProviderRecord, LspProjectServerSetting, LspProjectTrust, LspTrustDecision, MIGRATIONS,
        SCHEMA_VERSION, Store, StoreError, path_text, sha256_hex,
    };
    use engine_code::{ScanError, ScanPolicy, scan_project};
    use engine_domain::{
        Action, ActionId, ActionKind, ActionProvenance, ActionSource, ActionStatus,
        AdapterProvenance, Frame, LinkProvenance, Payload, RAW_EVIDENCE_MAX_BYTES, RawEvidence,
        RedactionState, SessionId, SourceRef, SourceResolution, SpanId, Stage, Step, StepKind,
        StepLink, StepStatus, TraceId, ValueRef,
    };
    use engine_languages::lsp::LspServerSetting;
    use rusqlite::{Connection, params};
    use std::fs;
    use std::path::Path;
    use tempfile::tempdir;

    fn action_id(value: &str) -> ActionId {
        ActionId::parse(value).unwrap()
    }

    fn trace_id(fill: char) -> TraceId {
        TraceId::parse(&fill.to_string().repeat(32)).unwrap()
    }

    fn span_id(value: &str) -> SpanId {
        SpanId::parse(value).unwrap()
    }

    fn sample_source() -> SourceRef {
        SourceRef {
            path: "web/src/App.tsx".into(),
            start_line: 14,
            start_column: 5,
            end_line: None,
            end_column: None,
            symbol: Some("loadOrder".into()),
            language: Some("tsx".into()),
            resolution: SourceResolution::Direct,
            resolved_by: Some("test".into()),
            file_hash: Some("abc123".into()),
            ucm_node_id: None,
        }
    }

    fn sample_action(
        action_id: ActionId,
        started_at_ms: i64,
        root_trace_ids: Vec<TraceId>,
    ) -> Action {
        Action {
            id: action_id,
            session_id: SessionId::parse("01ARZ3NDEKTSV4RRFFQ69G5FAX").unwrap(),
            kind: ActionKind::Ui,
            label: "Click \"Load order\"".into(),
            trigger: Some("button#load-order".into()),
            root_trace_ids,
            started_at_ms,
            ended_at_ms: None,
            duration_ms: None,
            status: ActionStatus::Running,
            source_refs: vec![sample_source()],
            root_provenance: None,
        }
    }

    fn sample_step(
        trace_id: TraceId,
        action_id: Option<ActionId>,
        span_id: SpanId,
        started_at_ms: i64,
    ) -> Step {
        Step {
            id: span_id,
            trace_id,
            action_id,
            parent_id: None,
            kind: StepKind::HttpServer,
            stage: Stage::Backend,
            name: "GET /api/orders/1".into(),
            service: Some("fixture-web-sql".into()),
            status: StepStatus::Unset,
            error: None,
            started_at_ms,
            duration_ms: 0,
            attributes: serde_json::json!({"http.request.method": "GET"}),
            source: Some(sample_source()),
            source_resolution: SourceResolution::Direct,
            call_site: Some(sample_source()),
            frames: vec![Frame {
                function: Some("loadOrder".into()),
                file: "web/src/App.tsx".into(),
                line: 14,
                column: 5,
                module: None,
                is_application: true,
            }],
            links: Vec::new(),
            language: None,
            process_id: None,
            adapter: None,
            raw_evidence: None,
            values: Vec::new(),
        }
    }

    #[test]
    fn ensure_project_preserves_settings_when_it_is_called_again() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let root = dir.path().join("project");

        let created = store.ensure_project(&root, "first").unwrap();
        assert_eq!(created.root, root.to_string_lossy());
        assert!(!created.include_excluded);
        assert!(created.user_excluded.is_empty());
        assert_eq!(created.indexed_at_ms, None);

        store.set_include_excluded(&root, true).unwrap();
        store
            .set_user_excluded(&root, &["generated".to_owned(), "vendor".to_owned()])
            .unwrap();
        let reopened = store.ensure_project(&root, "renamed").unwrap();
        assert_eq!(reopened.name, "renamed");
        assert!(reopened.include_excluded);
        assert_eq!(
            reopened.user_excluded,
            vec!["generated".to_owned(), "vendor".to_owned()]
        );
        assert_eq!(store.project(&root).unwrap(), Some(reopened));
        assert_eq!(store.project(&dir.path().join("unknown")).unwrap(), None);
    }

    fn write(root: &Path, relative: &str, bytes: &[u8]) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, bytes).unwrap();
    }

    fn scanned_fixture(root: &Path) -> engine_code::ProjectFiles {
        write(
            root,
            "web/src/app.ts",
            b"export function App() { return helper(); }\nexport function helper() {}\n",
        );
        write(root, "config/app.yaml", b"key: value\n");
        write(
            root,
            "node_modules/pkg/index.js",
            b"export function ignored() {}\n",
        );
        write(root, "blob.bin", &[0_u8, 1, 2, 3]);
        let mut index = scan_project(root, &ScanPolicy::default()).unwrap();

        index.ucm.nodes[0]
            .attributes
            .insert("test.marker".to_owned(), serde_json::json!(true));
        let mut conflict = index.ucm.nodes[0].clone();
        conflict.origin = engine_ucm::UcmOrigin::Text;
        conflict.confidence = engine_ucm::UcmConfidence::Heuristic;
        index.ucm.insert_node(conflict);
        index.errors.push(ScanError {
            path: Some("src/ghost.ts".to_owned()),
            message: "synthetic walk failure".to_owned(),
        });
        index
    }

    #[test]
    fn project_index_round_trips_after_store_reopen() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let data = dir.path().join("data");
        let index = scanned_fixture(&repo);
        let root = index.root.clone();
        assert!(index.files.len() >= 4, "fixture should account for files");
        let indexed_at = 1_700_000_000_000_i64;

        {
            let store = Store::open(&data).unwrap();
            store.ensure_project(&root, "fixture").unwrap();
            store.set_include_excluded(&root, true).unwrap();
            store
                .set_user_excluded(&root, &["generated".to_owned()])
                .unwrap();
            store.save_project_index(&index, indexed_at).unwrap();
        }

        let store = Store::open(&data).unwrap();
        let loaded = store
            .load_project_index(&root)
            .unwrap()
            .expect("committed index");
        assert_eq!(loaded.index, index);
        assert_eq!(loaded.project.indexed_at_ms, Some(indexed_at));
        assert!(loaded.project.include_excluded);
        assert_eq!(loaded.project.user_excluded, vec!["generated".to_owned()]);

        let ensured = store.ensure_project(&root, "renamed").unwrap();
        assert_eq!(ensured.name, "renamed");
        assert_eq!(ensured.indexed_at_ms, Some(indexed_at));
        assert!(ensured.include_excluded);
    }

    #[test]
    fn saving_a_new_snapshot_replaces_old_rows_and_keeps_project_settings() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let data = dir.path().join("data");
        let first = scanned_fixture(&repo);
        let root = first.root.clone();

        let store = Store::open(&data).unwrap();
        store.ensure_project(&root, "fixture").unwrap();
        store.set_include_excluded(&root, true).unwrap();
        store.save_project_index(&first, 100).unwrap();

        fs::remove_file(repo.join("web/src/app.ts")).unwrap();
        let second = scan_project(&repo, &ScanPolicy::default()).unwrap();
        store.save_project_index(&second, 200).unwrap();

        let loaded = store
            .load_project_index(&root)
            .unwrap()
            .expect("replacement should remain loadable");
        assert_eq!(loaded.index, second);
        assert_eq!(loaded.project.indexed_at_ms, Some(200));
        assert!(loaded.project.include_excluded);
        assert!(
            loaded
                .index
                .files
                .iter()
                .all(|file| file.relative_path != "web/src/app.ts")
        );
    }

    #[test]
    fn deleting_an_index_preserves_project_settings_and_allows_rebuild() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let data = dir.path().join("data");
        let index = scanned_fixture(&repo);
        let root = index.root.clone();
        let store = Store::open(&data).unwrap();
        store.ensure_project(&root, "fixture").unwrap();
        store
            .set_user_excluded(&root, &["generated".to_owned()])
            .unwrap();
        store.save_project_index(&index, 100).unwrap();

        store.delete_project_index(&root).unwrap();
        assert_eq!(store.load_project_index(&root).unwrap(), None);
        let project = store.project(&root).unwrap().expect("project remains");
        assert_eq!(project.indexed_at_ms, None);
        assert_eq!(project.user_excluded, vec!["generated".to_owned()]);

        store.save_project_index(&index, 200).unwrap();
        let loaded = store
            .load_project_index(&root)
            .unwrap()
            .expect("index can be rebuilt");
        assert_eq!(loaded.index, index);
        assert_eq!(loaded.project.indexed_at_ms, Some(200));
    }

    #[test]
    fn saving_without_a_project_is_an_error() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let index = scanned_fixture(&repo);
        let store = Store::open(&dir.path().join("data")).unwrap();
        assert!(matches!(
            store.save_project_index(&index, 100),
            Err(super::StoreError::ProjectNotFound(_))
        ));
    }

    #[test]
    fn language_server_settings_round_trip_and_update() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let python = LspServerSetting {
            server_id: "python".into(),
            enabled: false,
            command: None,
        };
        let typescript = LspServerSetting {
            server_id: "typescript".into(),
            enabled: true,
            command: Some("typescript-language-server --stdio".into()),
        };
        {
            let store = Store::open(&data).unwrap();
            assert!(store.lsp_server_settings().unwrap().is_empty());
            store.set_lsp_server_setting(&typescript).unwrap();
            store.set_lsp_server_setting(&python).unwrap();
        }

        let store = Store::open(&data).unwrap();
        assert_eq!(
            store.lsp_server_settings().unwrap(),
            vec![python.clone(), typescript.clone()]
        );
        let updated = LspServerSetting {
            server_id: "typescript".into(),
            enabled: false,
            command: None,
        };
        store.set_lsp_server_setting(&updated).unwrap();
        drop(store);

        let store = Store::open(&data).unwrap();
        assert_eq!(store.lsp_server_settings().unwrap(), vec![python, updated]);
    }

    #[test]
    fn lsp_project_settings_and_trust_round_trip() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let store = Store::open(&data).unwrap();
        store.ensure_project(&root, "project").unwrap();
        let setting = LspProjectServerSetting {
            project_root: path_text(&root),
            server_id: "typescript".into(),
            enabled: true,
            command: Some("typescript-language-server --stdio".into()),
        };
        store.set_lsp_project_server_setting(&setting).unwrap();
        store
            .set_lsp_project_trust(
                &root,
                "typescript",
                LspTrustDecision::Granted,
                "fingerprint-1",
            )
            .unwrap();
        assert_eq!(
            store.lsp_project_server_settings(&root).unwrap(),
            vec![setting]
        );
        assert_eq!(
            store.lsp_project_trust(&root, "typescript").unwrap(),
            Some(LspProjectTrust {
                project_root: path_text(&root),
                server_id: "typescript".into(),
                decision: LspTrustDecision::Granted,
                command_fingerprint: "fingerprint-1".into(),
            })
        );
        drop(store);
        let store = Store::open(&data).unwrap();
        assert_eq!(SCHEMA_VERSION, 16);
        assert!(
            store
                .lsp_project_trust(&root, "typescript")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn store_applies_migrations_to_an_existing_v1_database() {
        let dir = tempdir().unwrap();
        let database = dir.path().join("engine.db");
        {
            let conn = Connection::open(&database).unwrap();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (
                    version INTEGER PRIMARY KEY NOT NULL,
                    applied_at_ms INTEGER NOT NULL
                );",
            )
            .unwrap();
            conn.execute_batch(include_str!("migrations/0001_initial.sql"))
                .unwrap();
            conn.execute(
                "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (1, 0)",
                params![],
            )
            .unwrap();
        }

        let _store = Store::open(dir.path()).unwrap();
        let conn = Connection::open(&database).unwrap();
        let version_two: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 2",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let version_three: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 3",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let projects: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'projects'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let meta: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'project_index_meta'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let version_four: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 4",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let version_five: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 5",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let search_chunks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'search_chunks'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let search_fts: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'search_chunks_fts'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let language_servers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'language_servers'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version_two, 1);
        assert_eq!(version_three, 1);
        assert_eq!(version_four, 1);
        assert_eq!(version_five, 1);
        assert_eq!(search_chunks, 1);
        assert_eq!(search_fts, 1);
        assert_eq!(projects, 1);
        assert_eq!(meta, 1);
        assert_eq!(language_servers, 1);
    }

    #[test]
    fn index_load_rejects_snapshot_rows_that_disappeared() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let data = dir.path().join("data");
        let index = scanned_fixture(&repo);
        let root = index.root.clone();
        {
            let store = Store::open(&data).unwrap();
            store.ensure_project(&root, "fixture").unwrap();
            store.save_project_index(&index, 100).unwrap();
        }
        {
            let conn = Connection::open(data.join("engine.db")).unwrap();
            conn.execute(
                "DELETE FROM project_index_nodes WHERE project_root = ?1",
                params![root.to_string_lossy()],
            )
            .unwrap();
        }

        let store = Store::open(&data).unwrap();
        let error = store.load_project_index(&root).unwrap_err();
        assert!(
            matches!(error, StoreError::CorruptIndex(_)),
            "unexpected load result: {error:?}"
        );
    }

    #[test]
    fn migration_three_backfills_metadata_for_an_existing_snapshot() {
        let dir = tempdir().unwrap();
        let repo = dir.path().join("repo");
        let data = dir.path().join("data");
        let index = scanned_fixture(&repo);
        let root = index.root.clone();
        {
            let store = Store::open(&data).unwrap();
            store.ensure_project(&root, "fixture").unwrap();
            store.save_project_index(&index, 100).unwrap();
        }
        {
            let conn = Connection::open(data.join("engine.db")).unwrap();
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS search_chunks_ai;
                 DROP TRIGGER IF EXISTS search_chunks_ad;
                 DROP TRIGGER IF EXISTS search_chunks_au;
                 DROP TABLE search_chunks_fts;
                 DROP TABLE search_chunks;
                 DROP TABLE search_vectors;
                 DROP TABLE search_settings;
                 DROP TABLE project_index_meta;
                 DROP TABLE language_servers;
                 DROP TABLE IF EXISTS run_plans;
                 DROP TABLE IF EXISTS run_sessions;
                 DELETE FROM schema_migrations WHERE version IN (3, 4, 5, 6, 7);",
            )
            .unwrap();
        }

        let store = Store::open(&data).unwrap();
        let loaded = store
            .load_project_index(&root)
            .unwrap()
            .expect("migration should rebuild metadata for the stored snapshot");
        assert_eq!(loaded.index, index);
        let conn = Connection::open(data.join("engine.db")).unwrap();
        let files_count: i64 = conn
            .query_row(
                "SELECT files_count FROM project_index_meta WHERE project_root = ?1",
                params![root.to_string_lossy()],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(files_count, i64::try_from(index.files.len()).unwrap());
        let version_three: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 3",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version_three, 1);
    }

    #[test]
    fn pending_migrations_back_up_existing_data_before_applying() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace_id('a')],
        );
        {
            let store = Store::open(&data).unwrap();
            store.insert_action(&action).unwrap();
        }
        {
            let conn = Connection::open(data.join("engine.db")).unwrap();
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS search_chunks_ai;
                 DROP TRIGGER IF EXISTS search_chunks_ad;
                 DROP TRIGGER IF EXISTS search_chunks_au;
                 DROP TABLE search_chunks_fts;
                 DROP TABLE search_chunks;
                 DROP TABLE search_vectors;
                 DROP TABLE search_settings;
                 DROP TABLE project_index_meta;
                 DROP TABLE language_servers;
                 DROP TABLE IF EXISTS run_plans;
                 DROP TABLE IF EXISTS run_sessions;
                 DELETE FROM schema_migrations WHERE version IN (3, 4, 5, 6, 7);",
            )
            .unwrap();
        }

        let store = Store::open(&data).unwrap();
        assert_eq!(store.get_action(&action.id).unwrap(), Some(action));

        let backups: Vec<_> = fs::read_dir(&data)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name().is_some_and(|name| {
                    name.to_string_lossy()
                        .starts_with("engine.db.pre-migration-")
                })
            })
            .collect();
        assert_eq!(backups.len(), 1, "expected one pre-migration backup");
        let backup = Connection::open(&backups[0]).unwrap();
        let actions: i64 = backup
            .query_row("SELECT COUNT(*) FROM actions", [], |row| row.get(0))
            .unwrap();
        let version_four: i64 = backup
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 4",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(actions, 1);
        assert_eq!(version_four, 0);
    }

    #[test]
    fn correlation_helpers_merge_ui_add_traces_and_lookup_steps() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('d');
        let mut action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAZ"),
            1_000,
            vec![trace.clone()],
        );
        action.kind = ActionKind::InboundRequest;
        action.status = ActionStatus::Completed;
        action.ended_at_ms = Some(1_100);
        action.duration_ms = Some(100);
        action.root_provenance = Some(ActionProvenance {
            source: ActionSource::Otlp,
            adapter: None,
        });
        store.insert_action(&action).unwrap();
        let step = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("7777777777777777"),
            1_010,
        );
        store.insert_step(&step).unwrap();

        assert_eq!(
            store
                .find_action_by_span(&span_id("7777777777777777"))
                .unwrap(),
            Some(action.id.clone())
        );
        assert!(store.trace_has_backend_step(&trace).unwrap());
        let servers = store
            .steps_for_session_kind(&action.session_id, StepKind::HttpServer)
            .unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0].id, step.id);

        let second_trace = trace_id('e');
        assert!(store.add_action_trace(&action.id, &second_trace).unwrap());
        assert!(!store.add_action_trace(&action.id, &second_trace).unwrap());
        assert_eq!(
            store.find_action_by_trace(&second_trace).unwrap(),
            Some(action.id.clone())
        );
        store
            .merge_action_ui(
                &action.id,
                "Click",
                Some("button"),
                900,
                &[],
                &ActionProvenance {
                    source: ActionSource::Browser,
                    adapter: None,
                },
            )
            .unwrap();
        let merged = store.get_action(&action.id).unwrap().unwrap();
        assert_eq!(merged.kind, ActionKind::Ui);
        assert_eq!(merged.label, "Click");
        assert_eq!(merged.status, ActionStatus::Completed);
        assert!(merged.ended_at_ms.is_some());
        assert!(merged.duration_ms.is_some());
        assert_eq!(merged.started_at_ms, 900);
        assert_eq!(
            merged.root_provenance.as_ref().unwrap().source,
            ActionSource::Browser
        );
        assert_eq!(merged.root_trace_ids, vec![trace, second_trace]);
    }

    #[test]
    fn insert_action_persists_and_lists_newest_first() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();

        let older = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace_id('a')],
        );
        let newer = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
            2_000,
            vec![trace_id('b')],
        );
        store.insert_action(&older).unwrap();
        store.insert_action(&newer).unwrap();

        assert_eq!(
            store.list_actions().unwrap(),
            vec![newer.clone(), older.clone()]
        );
        assert_eq!(store.get_action(&older.id).unwrap(), Some(older));
    }

    #[test]
    fn find_action_by_trace_uses_action_traces() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace_a = trace_id('a');
        let trace_b = trace_id('b');
        let trace_c = trace_id('c');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace_a.clone(), trace_b.clone()],
        );
        store.insert_action(&action).unwrap();

        assert_eq!(
            store.find_action_by_trace(&trace_a).unwrap(),
            Some(action.id.clone())
        );
        assert_eq!(
            store.find_action_by_trace(&trace_b).unwrap(),
            Some(action.id.clone())
        );
        assert_eq!(store.find_action_by_trace(&trace_c).unwrap(), None);
    }

    #[test]
    fn steps_can_precede_action_and_attach_later() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let step = sample_step(trace.clone(), None, span_id("1111111111111111"), 1_000);
        store.insert_step(&step).unwrap();

        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            900,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();

        assert_eq!(store.attach_steps_by_trace(&trace, &action.id).unwrap(), 1);
        assert_eq!(store.attach_steps_by_trace(&trace, &action.id).unwrap(), 0);

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].id, span_id("1111111111111111"));
        assert_eq!(steps[0].action_id, Some(action.id));
    }

    #[test]
    fn migration_eight_preserves_v7_actions_and_steps_and_creates_payloads() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let database = data.join("engine.db");
        let action_id = action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV");
        let trace = trace_id('a');
        let span = span_id("1111111111111111");
        {
            let conn = Connection::open(&database).unwrap();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (
                    version INTEGER PRIMARY KEY NOT NULL,
                    applied_at_ms INTEGER NOT NULL
                );",
            )
            .unwrap();
            for &(version, sql) in MIGRATIONS.iter().filter(|(version, _)| *version <= 7) {
                conn.execute_batch(sql).unwrap();
                conn.execute(
                    "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?1, 0)",
                    params![version],
                )
                .unwrap();
            }
            conn.execute(
                "INSERT INTO actions (id, session_id, kind, label, trigger_text, root_trace_ids,
                    started_at_ms, ended_at_ms, duration_ms, status, source_refs)
                 VALUES (?1, ?2, 'ui', 'legacy action', NULL, ?3, 1000, NULL, NULL, 'completed', '[]')",
                params![
                    &action_id.0,
                    "01ARZ3NDEKTSV4RRFFQ69G5FAX",
                    format!("[\"{}\"]", trace.0),
                ],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO steps (trace_id, span_id, action_id, parent_span_id, kind, stage, name,
                    service, status, error, started_at_ms, duration_ms, attributes, source,
                    source_resolution, call_site, frames)
                 VALUES (?1, ?2, ?3, NULL, 'http_server', 'backend', 'legacy step', 'svc', 'unset',
                    NULL, 1100, 0, '{}', 'null', 'unknown', 'null', '[]')",
                params![&trace.0, &span.0, &action_id.0],
            )
            .unwrap();
        }

        let store = Store::open(&data).unwrap();
        let action = store
            .get_action(&action_id)
            .unwrap()
            .expect("legacy action survives migration");
        assert_eq!(action.label, "legacy action");
        assert_eq!(action.root_provenance, None);
        let steps = store.steps_for_action(&action_id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].name, "legacy step");
        assert!(steps[0].links.is_empty());
        assert_eq!(steps[0].language, None);
        assert_eq!(steps[0].process_id, None);
        assert_eq!(steps[0].adapter, None);
        assert_eq!(steps[0].raw_evidence, None);
        assert!(steps[0].values.is_empty());
        let payload = Payload {
            hash: sha256_hex(b"legacy payload"),
            media_type: Some("text/plain".to_owned()),
            content: b"legacy payload".to_vec(),
            truncated: false,
            redaction: RedactionState::Clean,
        };
        store.insert_payload(&payload).unwrap();
        assert_eq!(store.load_payload(&payload.hash).unwrap(), Some(payload));

        let conn = Connection::open(&database).unwrap();
        let version_eight: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 8",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let payload_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'payloads'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version_eight, 1);
        assert_eq!(payload_table, 1);
        let backup = fs::read_dir(&data)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("engine.db.pre-migration-v7-to-")
            })
            .count();
        assert_eq!(
            backup, 1,
            "migration must back up a v7 database before upgrading"
        );
    }

    #[test]
    fn insert_step_round_trips_evidence_fields_and_action_provenance() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('b');
        let action = Action {
            root_provenance: Some(ActionProvenance {
                source: ActionSource::Otlp,
                adapter: Some(AdapterProvenance {
                    adapter_id: "jvm".to_owned(),
                    version: "0.1.0".to_owned(),
                    agent_id: Some("engine-jvm".to_owned()),
                    agent_version: Some("0.1.0".to_owned()),
                }),
            }),
            ..sample_action(
                action_id("01ARZ3NDEKTSV4RRFFQ69G5FAW"),
                1_000,
                vec![trace.clone()],
            )
        };
        store.insert_action(&action).unwrap();
        let stored_action = store.get_action(&action.id).unwrap().unwrap();
        assert_eq!(stored_action, action);

        let payload_bytes = b"order id 42".to_vec();
        let value_ref = ValueRef {
            hash: sha256_hex(&payload_bytes),
            media_type: Some("text/plain".to_owned()),
            size: payload_bytes.len() as u64,
            truncated: false,
            redaction: RedactionState::Redacted,
            label: None,
            binary: false,
        };
        let mut step = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("2222222222222222"),
            1_100,
        );
        step.links = vec![StepLink {
            trace_id: trace.clone(),
            span_id: span_id("2222222222222222"),
            provenance: LinkProvenance::Inferred,
            reason: Some("unique method/path/time match".to_owned()),
            confidence: Some(0.75),
        }];
        step.language = Some("java".to_owned());
        step.process_id = Some("4242".to_owned());
        step.adapter = Some(AdapterProvenance {
            adapter_id: "jvm".to_owned(),
            version: "0.1.0".to_owned(),
            agent_id: Some("engine-jvm".to_owned()),
            agent_version: Some("0.1.0".to_owned()),
        });
        step.raw_evidence = Some(RawEvidence::bounded(
            "otlp",
            1_100,
            serde_json::json!({"name": "GET /api/orders/1", "kind": "http_server"}),
        ));
        step.values = vec![value_ref];
        store.insert_step(&step).unwrap();

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps, vec![step]);
    }

    #[test]
    fn payloads_are_content_addressed_and_reject_wrong_hashes() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let content = b"response body".to_vec();
        let payload = Payload {
            hash: sha256_hex(&content),
            media_type: Some("application/json".to_owned()),
            content: content.clone(),
            truncated: false,
            redaction: RedactionState::Clean,
        };
        store.insert_payload(&payload).unwrap();
        store.insert_payload(&payload).unwrap();
        let conn = Connection::open(dir.path().join("engine.db")).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM payloads", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(store.load_payload(&payload.hash).unwrap(), Some(payload));

        let bad = Payload {
            hash: sha256_hex(b"different content"),
            media_type: None,
            content,
            truncated: true,
            redaction: RedactionState::Partial,
        };
        let error = store.insert_payload(&bad).unwrap_err();
        assert!(
            error.to_string().contains("does not match content hash"),
            "{error}"
        );
        assert_eq!(store.load_payload("missing").unwrap(), None);
    }

    #[test]
    fn raw_evidence_is_bounded_on_insert() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('c');
        let oversized = RawEvidence {
            source: "otlp".to_owned(),
            received_at_ms: 1,
            payload: serde_json::json!({"text": "x".repeat(RAW_EVIDENCE_MAX_BYTES * 2)}),
            truncated: false,
        };
        let mut step = sample_step(trace.clone(), None, span_id("3333333333333333"), 1_000);
        step.raw_evidence = Some(oversized);
        let error = store.insert_step(&step).unwrap_err();
        assert!(error.to_string().contains("raw evidence"), "{error}");

        step.raw_evidence = Some(RawEvidence::bounded(
            "otlp",
            1_000,
            serde_json::json!({"text": "x".repeat(RAW_EVIDENCE_MAX_BYTES * 2)}),
        ));
        store.insert_step(&step).unwrap();
        let loaded = store
            .steps_for_action(&ActionId::parse("01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap())
            .unwrap();
        assert!(
            loaded.is_empty(),
            "unattached step is not part of an action"
        );
        let conn = Connection::open(dir.path().join("engine.db")).unwrap();
        let raw: String = conn
            .query_row(
                "SELECT raw_evidence FROM steps WHERE trace_id = ?1 AND span_id = ?2",
                params![&trace.0, "3333333333333333"],
                |row| row.get(0),
            )
            .unwrap();
        let raw: RawEvidence = serde_json::from_str(&raw).unwrap();
        assert!(raw.truncated);
        assert!(raw.serialized_len() <= RAW_EVIDENCE_MAX_BYTES);
    }

    #[test]
    fn insert_step_is_idempotent_and_preserves_pending_attachment() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            900,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();

        let pending = sample_step(trace.clone(), None, span_id("1111111111111111"), 1_000);
        store.insert_step(&pending).unwrap();
        store.insert_step(&pending).unwrap();
        assert!(store.steps_for_action(&action.id).unwrap().is_empty());

        let attached = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_000,
        );
        store.insert_step(&attached).unwrap();
        store.insert_step(&pending).unwrap();

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].action_id, Some(action.id));
    }

    #[test]
    fn end_action_and_update_step_end_set_duration_and_status() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace.clone()],
        );
        store.insert_action(&action).unwrap();
        store
            .end_action(&action.id, 1_250, ActionStatus::Completed)
            .unwrap();
        let ended = store.get_action(&action.id).unwrap().unwrap();
        assert_eq!(ended.ended_at_ms, Some(1_250));
        assert_eq!(ended.duration_ms, Some(250));
        assert_eq!(ended.status, ActionStatus::Completed);

        let step = sample_step(
            trace.clone(),
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_100,
        );
        store.insert_step(&step).unwrap();
        store
            .update_step_end(
                &trace,
                &span_id("1111111111111111"),
                1_150,
                StepStatus::Error,
            )
            .unwrap();

        let steps = store.steps_for_action(&action.id).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].duration_ms, 50);
        assert_eq!(steps[0].status, StepStatus::Error);
    }

    #[test]
    fn store_survives_reopen() {
        let dir = tempdir().unwrap();
        let trace = trace_id('a');
        let action = sample_action(
            action_id("01ARZ3NDEKTSV4RRFFQ69G5FAV"),
            1_000,
            vec![trace.clone()],
        );
        let step = sample_step(
            trace,
            Some(action.id.clone()),
            span_id("1111111111111111"),
            1_100,
        );

        {
            let store = Store::open(dir.path()).unwrap();
            store.insert_action(&action).unwrap();
            store.insert_step(&step).unwrap();
        }

        let store = Store::open(dir.path()).unwrap();
        assert_eq!(store.get_action(&action.id).unwrap(), Some(action));
        assert_eq!(
            store
                .steps_for_action(&step.action_id.clone().unwrap())
                .unwrap(),
            vec![step]
        );
    }
    #[test]
    fn ai_providers_and_answers_round_trip_without_keys() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let first = AiProviderRecord {
            id: "local".to_owned(),
            name: "Local model".to_owned(),
            kind: "open_ai_compatible".to_owned(),
            base_url: "http://127.0.0.1:11434/v1".to_owned(),
            model: "qwen".to_owned(),
            timeout_ms: 30_000,
            context_tokens: 32_000,
            is_default: true,
        };
        let second = AiProviderRecord {
            id: "remote".to_owned(),
            name: "Remote".to_owned(),
            kind: "anthropic".to_owned(),
            base_url: "https://api.anthropic.com".to_owned(),
            model: "claude".to_owned(),
            timeout_ms: 60_000,
            context_tokens: 32_000,
            is_default: false,
        };
        store.upsert_ai_provider(&first).unwrap();
        store.upsert_ai_provider(&second).unwrap();
        assert_eq!(
            store.ai_providers().unwrap(),
            vec![first.clone(), second.clone()]
        );
        store.set_default_ai_provider("remote").unwrap();
        let providers = store.ai_providers().unwrap();
        assert!(
            providers
                .iter()
                .find(|provider| provider.id == "local")
                .is_some_and(|provider| !provider.is_default)
        );
        assert!(
            providers
                .iter()
                .find(|provider| provider.id == "remote")
                .is_some_and(|provider| provider.is_default)
        );
        let answer = AiAnswerRecord {
            id: "answer-1".to_owned(),
            target_kind: "action".to_owned(),
            target_id: Some("action-1".to_owned()),
            question: "Why?".to_owned(),
            answer: "Because [S1].".to_owned(),
            provider_id: "remote".to_owned(),
            provider_name: "Remote".to_owned(),
            model: "claude".to_owned(),
            citations: vec!["S1".to_owned()],
            sources: serde_json::json!([{"id": "S1", "path": "src/lib.rs"}]),
            created_at_ms: 5,
        };
        store.insert_ai_answer(&answer).unwrap();
        assert_eq!(store.ai_answers(10).unwrap(), vec![answer.clone()]);
        assert!(store.delete_ai_answer("answer-1").unwrap());
        assert!(store.ai_answers(10).unwrap().is_empty());
        store.insert_ai_answer(&answer).unwrap();
        assert_eq!(store.clear_ai_history().unwrap(), 1);
        assert!(store.delete_ai_provider("local").unwrap());
        assert!(!store.delete_ai_provider("missing").unwrap());
        let conn = Connection::open(dir.path().join("engine.db")).unwrap();
        let key_columns: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('ai_providers') WHERE name IN ('api_key', 'key', 'token', 'auth_token', 'secret')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(key_columns, 0);
    }
    #[test]
    fn retention_prunes_old_unpinned_evidence_and_keeps_pinned_payloads() {
        let dir = tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let old_id = action_id("01ARZ3NDEKTSV4RRFFQ69G5FA1");
        let pinned_id = action_id("01ARZ3NDEKTSV4RRFFQ69G5FA2");
        let recent_id = action_id("01ARZ3NDEKTSV4RRFFQ69G5FA3");
        let old_trace = trace_id('a');
        let pinned_trace = trace_id('b');
        let recent_trace = trace_id('c');
        let old_action = sample_action(old_id.clone(), 1_000, vec![old_trace.clone()]);
        let pinned_action = sample_action(pinned_id.clone(), 1_000, vec![pinned_trace.clone()]);
        let recent_action = sample_action(recent_id.clone(), 10_000, vec![recent_trace.clone()]);
        store.insert_action(&old_action).unwrap();
        store.insert_action(&pinned_action).unwrap();
        store.insert_action(&recent_action).unwrap();
        store.set_action_pinned(&pinned_id, true).unwrap();
        assert!(
            !store
                .set_action_pinned(&action_id("01ARZ3NDEKTSV4RRFFQ69G5FA9"), false)
                .unwrap()
        );

        let old_payload = Payload {
            hash: sha256_hex(b"old payload"),
            media_type: Some("text/plain".to_owned()),
            content: b"old payload".to_vec(),
            truncated: false,
            redaction: RedactionState::Clean,
        };
        let pinned_payload = Payload {
            hash: sha256_hex(b"pinned payload"),
            media_type: Some("text/plain".to_owned()),
            content: b"pinned payload".to_vec(),
            truncated: false,
            redaction: RedactionState::Clean,
        };
        store.insert_payload(&old_payload).unwrap();
        store.insert_payload(&pinned_payload).unwrap();
        let value_ref = |hash: &str| ValueRef {
            hash: hash.to_owned(),
            media_type: Some("text/plain".to_owned()),
            size: 3,
            truncated: false,
            redaction: RedactionState::Clean,
            label: None,
            binary: false,
        };
        let mut old_step = sample_step(
            old_trace,
            Some(old_id.clone()),
            SpanId::parse("1111111111111111").unwrap(),
            1_000,
        );
        old_step.values.push(value_ref(&old_payload.hash));
        let mut pinned_step = sample_step(
            pinned_trace,
            Some(pinned_id.clone()),
            SpanId::parse("2222222222222222").unwrap(),
            1_000,
        );
        pinned_step.values.push(value_ref(&pinned_payload.hash));
        let recent_step = sample_step(
            recent_trace,
            Some(recent_id.clone()),
            SpanId::parse("3333333333333333").unwrap(),
            10_000,
        );
        store.insert_step(&old_step).unwrap();
        store.insert_step(&pinned_step).unwrap();
        store.insert_step(&recent_step).unwrap();
        let usage = store.evidence_usage().unwrap();
        assert_eq!((usage.actions, usage.steps, usage.payloads), (3, 3, 2));

        store.set_app_setting("retention.days", "30").unwrap();
        assert_eq!(
            store.app_setting("retention.days").unwrap(),
            Some("30".to_owned())
        );
        let report = store.prune_evidence(5_000, u64::MAX).unwrap();
        assert_eq!(report.actions, 1);
        assert_eq!(report.steps, 1);
        assert_eq!(report.payloads, 1);
        let usage = store.evidence_usage().unwrap();
        assert_eq!((usage.actions, usage.steps, usage.payloads), (2, 2, 1));
        assert!(store.load_payload(&pinned_payload.hash).unwrap().is_some());
        assert!(store.load_payload(&old_payload.hash).unwrap().is_none());
        assert!(store.get_action(&old_id).unwrap().is_none());
        assert!(store.get_action(&pinned_id).unwrap().is_some());
        assert!(store.get_action(&recent_id).unwrap().is_some());

        // A tiny byte cap removes the oldest remaining unpinned action but
        // never the pinned one.
        let report = store.prune_evidence(0, 1).unwrap();
        assert!(report.actions >= 1);
        assert!(store.get_action(&pinned_id).unwrap().is_some());
        // Explicit deletion keeps pinned actions unless include_pinned is set.
        store.delete_evidence(false).unwrap();
        assert!(store.get_action(&pinned_id).unwrap().is_some());
        assert_eq!(store.evidence_usage().unwrap().actions, 1);
        store.delete_evidence(true).unwrap();
        let usage = store.evidence_usage().unwrap();
        assert_eq!(
            (usage.actions, usage.steps, usage.payloads, usage.answers),
            (0, 0, 0, 0)
        );
    }

    #[test]
    fn agent_sessions_messages_and_changes_round_trip() {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("data")).unwrap();
        let project_a = Path::new("/tmp/project-a");
        let project_b = Path::new("/tmp/project-b");
        let first = AgentSessionRecord {
            id: "session-1".to_owned(),
            project_root: project_a.display().to_string(),
            title: "First".to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 100,
            updated_at_ms: 100,
        };
        let second = AgentSessionRecord {
            id: "session-2".to_owned(),
            project_root: project_a.display().to_string(),
            title: "Second".to_owned(),
            mode: "build".to_owned(),
            provider_id: Some("local".to_owned()),
            model: Some("model".to_owned()),
            created_at_ms: 200,
            updated_at_ms: 300,
        };
        let other = AgentSessionRecord {
            id: "session-3".to_owned(),
            project_root: project_b.display().to_string(),
            title: "Other project".to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 400,
            updated_at_ms: 400,
        };
        store.insert_agent_session(&first).unwrap();
        store.insert_agent_session(&second).unwrap();
        store.insert_agent_session(&other).unwrap();

        let sessions = store.agent_sessions_for_project(project_a, 10).unwrap();
        assert_eq!(
            sessions
                .iter()
                .map(|session| session.id.as_str())
                .collect::<Vec<_>>(),
            vec!["session-2", "session-1"]
        );
        assert_eq!(
            store.agent_session("session-2").unwrap(),
            Some(second.clone())
        );
        assert!(store.agent_session("missing").unwrap().is_none());

        assert!(
            store
                .set_agent_session_mode("session-1", "plan", 150)
                .unwrap()
        );
        assert!(
            store
                .set_agent_session_provider("session-1", Some("local"), Some("mock"), 160)
                .unwrap()
        );
        assert!(
            store
                .rename_agent_session("session-1", "Renamed", 170)
                .unwrap()
        );
        assert!(store.touch_agent_session("session-1", 180).unwrap());
        assert!(!store.touch_agent_session("missing", 180).unwrap());
        let updated = store.agent_session("session-1").unwrap().unwrap();
        assert_eq!(updated.mode, "plan");
        assert_eq!(updated.provider_id.as_deref(), Some("local"));
        assert_eq!(updated.model.as_deref(), Some("mock"));
        assert_eq!(updated.title, "Renamed");
        assert_eq!(updated.updated_at_ms, 180);

        let message_one = AgentMessageRecord {
            id: "message-1".to_owned(),
            session_id: "session-1".to_owned(),
            role: "user".to_owned(),
            content: "Read the file".to_owned(),
            metadata: None,
            created_at_ms: 10,
        };
        let message_two = AgentMessageRecord {
            id: "message-2".to_owned(),
            session_id: "session-1".to_owned(),
            role: "assistant".to_owned(),
            content: "Done".to_owned(),
            metadata: Some(r#"{"toolCall":{"name":"read_file"}}"#.to_owned()),
            created_at_ms: 20,
        };
        store.insert_agent_message(&message_one).unwrap();
        store.insert_agent_message(&message_two).unwrap();
        assert_eq!(
            store.agent_messages("session-1").unwrap(),
            vec![message_one.clone(), message_two.clone()]
        );

        let change = AgentFileChangeRecord {
            id: "change-1".to_owned(),
            session_id: "session-1".to_owned(),
            tool_call_id: "call-1".to_owned(),
            path: "src/app.ts".to_owned(),
            action: "write".to_owned(),
            before_hash: Some("before".to_owned()),
            after_hash: Some("after".to_owned()),
            before_content: Some("old".to_owned()),
            after_content: Some("new".to_owned()),
            created_at_ms: 30,
        };
        store.insert_agent_file_change(&change).unwrap();
        assert_eq!(
            store.agent_file_changes("session-1").unwrap(),
            vec![change.clone()]
        );
        assert_eq!(
            store.agent_file_change("change-1").unwrap(),
            Some(change.clone())
        );
        assert!(store.agent_file_change("missing").unwrap().is_none());

        assert!(store.delete_agent_session("session-1").unwrap());
        assert!(!store.delete_agent_session("session-1").unwrap());
        assert!(store.agent_session("session-1").unwrap().is_none());
        assert!(store.agent_messages("session-1").unwrap().is_empty());
        assert!(store.agent_file_changes("session-1").unwrap().is_empty());
        assert_eq!(
            store
                .agent_sessions_for_project(project_a, 10)
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn retention_includes_agent_history_and_file_checkpoints() {
        let dir = tempdir().unwrap();
        let store = Store::open(&dir.path().join("data")).unwrap();
        let old = AgentSessionRecord {
            id: "agent-old".to_owned(),
            project_root: "/tmp/project".to_owned(),
            title: "Old session".to_owned(),
            mode: "build".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 100,
            updated_at_ms: 100,
        };
        let recent = AgentSessionRecord {
            id: "agent-recent".to_owned(),
            project_root: "/tmp/project".to_owned(),
            title: "Recent session".to_owned(),
            mode: "ask".to_owned(),
            provider_id: None,
            model: None,
            created_at_ms: 9_000,
            updated_at_ms: 9_000,
        };
        store.insert_agent_session(&old).unwrap();
        store.insert_agent_session(&recent).unwrap();
        for (session, suffix, timestamp) in
            [("agent-old", "old", 110), ("agent-recent", "recent", 9_100)]
        {
            store
                .insert_agent_message(&AgentMessageRecord {
                    id: format!("message-{suffix}"),
                    session_id: session.to_owned(),
                    role: "assistant".to_owned(),
                    content: "A stored answer.".to_owned(),
                    metadata: Some("{\"toolCall\":{\"name\":\"read_file\"}}".to_owned()),
                    created_at_ms: timestamp,
                })
                .unwrap();
        }
        store
            .insert_agent_file_change(&AgentFileChangeRecord {
                id: "change-old".to_owned(),
                session_id: "agent-old".to_owned(),
                tool_call_id: "call-1".to_owned(),
                path: "src/app.ts".to_owned(),
                action: "write".to_owned(),
                before_hash: Some("before".to_owned()),
                after_hash: Some("after".to_owned()),
                before_content: Some("old file contents".to_owned()),
                after_content: Some("new file contents".to_owned()),
                created_at_ms: 120,
            })
            .unwrap();

        let usage = store.evidence_usage().unwrap();
        assert_eq!(
            (
                usage.agent_sessions,
                usage.agent_messages,
                usage.agent_file_changes
            ),
            (2, 2, 1)
        );
        assert!(usage.agent_bytes > 0);
        assert!(usage.evidence_bytes >= usage.agent_bytes);

        let report = store.prune_evidence(5_000, u64::MAX).unwrap();
        assert_eq!(report.agent_sessions, 1);
        assert!(store.agent_session("agent-old").unwrap().is_none());
        assert!(store.agent_messages("agent-old").unwrap().is_empty());
        assert!(store.agent_file_changes("agent-old").unwrap().is_empty());
        assert!(store.agent_session("agent-recent").unwrap().is_some());

        let report = store.prune_evidence(0, 1).unwrap();
        assert_eq!(report.agent_sessions, 1);
        assert!(store.agent_session("agent-recent").unwrap().is_none());
        assert!(store.agent_messages("agent-recent").unwrap().is_empty());

        store.insert_agent_session(&old).unwrap();
        store.delete_evidence(false).unwrap();
        assert!(
            store
                .agent_sessions_for_project(Path::new("/tmp/project"), 10)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn schema_version_tracks_the_latest_migration() {
        assert_eq!(
            super::SCHEMA_VERSION,
            MIGRATIONS.last().expect("at least one migration").0
        );
    }

    #[test]
    fn migration_eleven_backfills_action_project_roots() {
        let dir = tempdir().unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let database = data.join("engine.db");
        let session_id = "01ARZ3NDEKTSV4RRFFQ69G5FAX";
        let action_id_value = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
        {
            let conn = Connection::open(&database).unwrap();
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS schema_migrations (
                    version INTEGER PRIMARY KEY NOT NULL,
                    applied_at_ms INTEGER NOT NULL
                );",
            )
            .unwrap();
            for &(version, sql) in MIGRATIONS.iter().filter(|(version, _)| *version <= 10) {
                conn.execute_batch(sql).unwrap();
                conn.execute(
                    "INSERT INTO schema_migrations (version, applied_at_ms) VALUES (?1, 0)",
                    params![version],
                )
                .unwrap();
            }
            conn.execute(
                "INSERT INTO run_sessions (
                    session_id, project_root, plan_json, state, started_at_ms
                 ) VALUES (?1, '/tmp/project-a', '{}', 'stopped', 1000)",
                params![session_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO actions (id, session_id, kind, label, trigger_text, root_trace_ids,
                    started_at_ms, ended_at_ms, duration_ms, status, source_refs)
                 VALUES (?1, ?2, 'ui', 'legacy action', NULL, '[]', 1000, NULL, NULL, 'completed', '[]')",
                params![action_id_value, session_id],
            )
            .unwrap();
        }

        let store = Store::open(&data).unwrap();
        let actions = store
            .list_actions_for_project(Path::new("/tmp/project-a"))
            .unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].label, "legacy action");
        let conn = Connection::open(&database).unwrap();
        let version: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM schema_migrations WHERE version = 11",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(version, 1);
    }
}
