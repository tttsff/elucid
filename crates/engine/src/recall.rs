//! Session recall, user History data, the agent cross-project recall setting,
//! agent-data usage and the P3-17 administrative wipes.
//!
//! Recall never returns raw stored message bytes. Every hit/read message is
//! passed in full through `engine-secrets` before a snippet is built or a read
//! page is returned; a scanner failure fails the whole call closed. Only
//! user/assistant rows are indexed and selected, so tool/context/tool-result
//! payloads are never returned.
//!
//! The user-driven History commands (`Engine::session_search` /
//! `Engine::session_read`) are deliberately separate from the agent-facing
//! methods (`Engine::session_search_agent` / `Engine::session_read_agent`).
//! History searches and reads retained sessions across projects and is not
//! gated by the cross-project setting. Agent recall defaults to the current
//! project; crossing projects requires both the persisted setting and an
//! explicit `all_projects` argument. The agent methods are the only entry
//! points Task 8's tools may call.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_search::code_tokens;
use engine_secrets::redact_text;
use engine_store::{AgentDataUsage, AgentDeleteCounts, AgentSessionRecord, Store, StoreError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Arc;

/// Stable app-settings key for the agent cross-project recall capability.
/// The default is false. The user-driven History commands never read it.
pub const MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY: &str = "memory.recall.cross_project.v1";
/// Query length bound in Unicode scalars.
pub const SESSION_SEARCH_QUERY_MAX_CHARS: usize = 512;
/// Maximum hits returned by one search (top 20).
pub const SESSION_SEARCH_LIMIT_MAX: usize = 20;
/// Default hits returned by one search.
pub const SESSION_SEARCH_LIMIT_DEFAULT: usize = 20;
/// Default messages returned by one bounded session read.
pub const SESSION_READ_LIMIT_DEFAULT: usize = 20;
/// Maximum messages returned by one bounded session read.
pub const SESSION_READ_LIMIT_MAX: usize = 50;
/// Maximum returned characters of each redacted message in a session read.
/// The full stored message is always redacted before this bound is applied.
pub const SESSION_READ_MESSAGE_MAX_CHARS: usize = 8_000;
/// Maximum characters in one redacted search snippet.
pub const SESSION_SNIPPET_MAX_CHARS: usize = 240;

const CROSS_PROJECT_WARNING: &str = "Agent cross-project session recall is off by default. When enabled, the agent must still pass all_projects explicitly, and excerpts from other projects may be sent to the selected remote model and, if web access is enabled, through existing web/search tools. The user-driven History search is not gated by this setting.";

#[derive(Debug, thiserror::Error)]
pub enum RecallError {
    #[error("invalid session recall request: {0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error(
        "cross-project session recall is not enabled; enable it in Memory settings and pass all_projects explicitly"
    )]
    CrossProjectDisabled,
    #[error("no project is open")]
    ProjectNotOpen,
    #[error("secret scanning failed while redacting recalled session text: {0}")]
    Scanner(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// Persisted agent cross-project recall setting plus warning metadata. This
/// setting affects agent recall only; History is never gated by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySettings {
    pub cross_project_recall_enabled: bool,
    pub cross_project_recall_default: bool,
    pub cross_project_recall_setting_key: String,
    pub cross_project_recall_requires_explicit_all_projects: bool,
    pub cross_project_recall_warning: String,
    pub history_search_gated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemorySettingsUpdate {
    pub cross_project_recall_enabled: bool,
}

impl Default for MemorySettings {
    fn default() -> Self {
        Self {
            cross_project_recall_enabled: false,
            cross_project_recall_default: false,
            cross_project_recall_setting_key: MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY.to_owned(),
            cross_project_recall_requires_explicit_all_projects: true,
            cross_project_recall_warning: CROSS_PROJECT_WARNING.to_owned(),
            history_search_gated: false,
        }
    }
}

/// One redacted History/recall search hit. `project_root` is present only for
/// the user-driven History search, where it is the navigation locator for the
/// approved open-project action; the agent-facing path omits it. No command
/// accepts this field as an input or uses it to authorize data access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSearchHit {
    pub message_id: String,
    pub session_id: String,
    /// Prompt-derived session title, redacted at the recall boundary (a title
    /// can repeat text from the first user prompt).
    pub session_title: String,
    pub project_id: String,
    pub project_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    pub project_available: bool,
    pub role: String,
    /// Bounded, fully redacted snippet built after redacting the whole message.
    pub snippet: String,
    /// Redacted spans in the title plus the complete message.
    pub redaction_count: u64,
    pub created_at_ms: i64,
}

/// Search results plus the aggregate number of redacted spans across hits.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSearchResponse {
    pub hits: Vec<SessionSearchHit>,
    pub redaction_count: u64,
}

/// One redacted, bounded human-readable message from a session read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReadMessage {
    pub message_id: String,
    pub role: String,
    /// Full message redacted with `engine-secrets`, then bounded to
    /// [`SESSION_READ_MESSAGE_MAX_CHARS`] characters.
    pub content: String,
    pub truncated: bool,
    pub redaction_count: u64,
    pub created_at_ms: i64,
}

/// One bounded page of a retained session's user/assistant messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRead {
    pub session_id: String,
    /// Prompt-derived session title, redacted at the recall boundary.
    pub session_title: String,
    pub project_id: String,
    pub project_label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
    pub project_available: bool,
    pub session_created_at_ms: i64,
    pub session_updated_at_ms: i64,
    pub offset: u64,
    pub limit: u64,
    pub total: u64,
    pub has_more: bool,
    pub redaction_count: u64,
    pub messages: Vec<SessionReadMessage>,
}

fn project_id_for_root(root: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"elucid.project.v1\0");
    hasher.update(root.as_bytes());
    let digest = hasher.finalize();
    let mut id = String::with_capacity(4 + digest.len() * 2);
    id.push_str("prj_");
    for byte in digest {
        id.push_str(&format!("{byte:02x}"));
    }
    id
}

fn project_label(root: &str) -> String {
    Path::new(root)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| "Project".to_owned())
}

fn project_available(root: &str) -> bool {
    Path::new(root).is_dir()
}

pub(crate) fn ensure_session_query(query: &str) -> Result<(), RecallError> {
    if query.chars().count() > SESSION_SEARCH_QUERY_MAX_CHARS {
        return Err(RecallError::Invalid(format!(
            "the query exceeds {SESSION_SEARCH_QUERY_MAX_CHARS} characters"
        )));
    }
    Ok(())
}

fn redact_session_text(text: &str) -> Result<engine_secrets::RedactedText, RecallError> {
    redact_text(text).map_err(|error| RecallError::Scanner(error.to_string()))
}

fn find_term_byte(text: &str, term: &str) -> Option<usize> {
    if term.is_empty() {
        return None;
    }
    if let Some(position) = text.find(term) {
        return Some(position);
    }
    if term.is_ascii() {
        let lowered = text.to_ascii_lowercase();
        lowered.find(term)
    } else {
        None
    }
}

/// Build a bounded, already-redacted snippet. The caller must have redacted the
/// complete stored message before calling this function.
fn make_snippet(redacted: &str, query: &str) -> String {
    let characters = redacted.chars().collect::<Vec<_>>();
    if characters.len() <= SESSION_SNIPPET_MAX_CHARS {
        return redacted.to_owned();
    }
    let terms = code_tokens(query);
    let term_position = terms.iter().find_map(|term| find_term_byte(redacted, term));
    let window = SESSION_SNIPPET_MAX_CHARS.saturating_sub(2).max(1);
    let mut start = 0usize;
    if let Some(position) = term_position {
        let char_position = redacted[..position].chars().count();
        start = char_position.saturating_sub(window / 3);
    }
    let start = start.min(characters.len().saturating_sub(window));
    let end = (start + window).min(characters.len());
    let mut snippet = String::new();
    if start > 0 {
        snippet.push('…');
    }
    snippet.extend(characters[start..end].iter());
    if end < characters.len() {
        snippet.push('…');
    }
    snippet
}

fn bounded_content(redacted: &str) -> (String, bool) {
    if redacted.chars().count() <= SESSION_READ_MESSAGE_MAX_CHARS {
        return (redacted.to_owned(), false);
    }
    let content = redacted
        .chars()
        .take(SESSION_READ_MESSAGE_MAX_CHARS)
        .collect::<String>();
    (content, true)
}

fn redacted_hit(
    hit: engine_store::AgentMessageSearchHit,
    query: &str,
    include_project_root: bool,
) -> Result<SessionSearchHit, RecallError> {
    // The stored title is derived from the first user prompt, so it is a
    // content-bearing field and must pass the same recall-boundary scanner as
    // the message body. A title scan failure fails the whole search closed.
    let redacted_title = redact_session_text(&hit.session_title)?;
    let redacted_content = redact_session_text(&hit.content)?;
    let redaction_count = redacted_title.count.saturating_add(redacted_content.count) as u64;
    Ok(SessionSearchHit {
        message_id: hit.message_id,
        session_id: hit.session_id,
        session_title: redacted_title.text,
        project_id: project_id_for_root(&hit.project_root),
        project_label: project_label(&hit.project_root),
        project_root: include_project_root.then(|| hit.project_root.clone()),
        project_available: project_available(&hit.project_root),
        role: hit.role,
        snippet: make_snippet(&redacted_content.text, query),
        redaction_count,
        created_at_ms: hit.created_at_ms,
    })
}

fn redacted_read(
    store: &Store,
    session: AgentSessionRecord,
    offset: usize,
    limit: usize,
    include_project_root: bool,
) -> Result<SessionRead, RecallError> {
    let redacted_title = redact_session_text(&session.title)?;
    let page = store.agent_session_message_page(&session.id, offset, limit)?;
    let mut messages = Vec::with_capacity(page.messages.len());
    let mut redaction_count = redacted_title.count as u64;
    for message in page.messages {
        let redacted = redact_session_text(&message.content)?;
        let (content, truncated) = bounded_content(&redacted.text);
        redaction_count = redaction_count.saturating_add(redacted.count as u64);
        messages.push(SessionReadMessage {
            message_id: message.message_id,
            role: message.role,
            content,
            truncated,
            redaction_count: redacted.count as u64,
            created_at_ms: message.created_at_ms,
        });
    }
    let returned = messages.len() as u64;
    let offset_u64 = offset as u64;
    Ok(SessionRead {
        session_id: session.id,
        session_title: redacted_title.text,
        project_id: project_id_for_root(&session.project_root),
        project_label: project_label(&session.project_root),
        project_root: include_project_root.then(|| session.project_root.clone()),
        project_available: project_available(&session.project_root),
        session_created_at_ms: session.created_at_ms,
        session_updated_at_ms: session.updated_at_ms,
        offset: offset_u64,
        limit: limit as u64,
        total: page.total,
        has_more: offset_u64.saturating_add(returned) < page.total,
        redaction_count,
        messages,
    })
}

/// Recall service over the single Store.
#[derive(Clone)]
pub struct RecallService {
    store: Arc<Store>,
}

impl RecallService {
    pub fn new(store: Arc<Store>) -> Self {
        Self { store }
    }

    /// User-driven History search. Searches all retained sessions unless an
    /// explicit project filter is supplied; never gated by the agent setting.
    pub fn search_history(
        &self,
        query: &str,
        project_filter: Option<&Path>,
        limit: usize,
    ) -> Result<SessionSearchResponse, RecallError> {
        ensure_session_query(query)?;
        self.search(query, project_filter, limit, true)
    }

    /// User-driven History read. This is the explicit user scope for
    /// cross-project retained-session reads; the agent-facing read below is
    /// separately authorized against the current project or the setting.
    pub fn read_history(
        &self,
        session_id: &str,
        offset: usize,
        limit: usize,
    ) -> Result<SessionRead, RecallError> {
        let session = self.session(session_id)?;
        redacted_read(&self.store, session, offset, limit, true)
    }

    /// Agent recall search. `all_projects` is honored only when the persisted
    /// setting is enabled; otherwise the current project is the only scope.
    pub fn search_agent(
        &self,
        query: &str,
        current_project: Option<&Path>,
        all_projects: bool,
        cross_project_enabled: bool,
        limit: usize,
    ) -> Result<SessionSearchResponse, RecallError> {
        ensure_session_query(query)?;
        if all_projects && !cross_project_enabled {
            return Err(RecallError::CrossProjectDisabled);
        }
        let filter = if all_projects {
            None
        } else {
            Some(
                current_project
                    .ok_or(RecallError::ProjectNotOpen)?
                    .to_path_buf(),
            )
        };
        self.search(query, filter.as_deref(), limit, false)
    }

    /// Agent recall read. Cross-project reads require the persisted setting and
    /// an explicit `all_projects`; otherwise the session must belong to the
    /// current project. A session in another project is reported as not found
    /// rather than revealing that it exists.
    pub fn read_agent(
        &self,
        session_id: &str,
        current_project: Option<&Path>,
        all_projects: bool,
        cross_project_enabled: bool,
        offset: usize,
        limit: usize,
    ) -> Result<SessionRead, RecallError> {
        if all_projects {
            if !cross_project_enabled {
                return Err(RecallError::CrossProjectDisabled);
            }
        } else {
            current_project.ok_or(RecallError::ProjectNotOpen)?;
        }
        let session = self.session(session_id)?;
        if !all_projects {
            let current = current_project
                .map(|root| root.to_string_lossy().into_owned())
                .unwrap_or_default();
            if session.project_root != current {
                return Err(RecallError::NotFound(
                    "the session was not found in the current project".to_owned(),
                ));
            }
        }
        redacted_read(&self.store, session, offset, limit, false)
    }

    fn session(&self, session_id: &str) -> Result<AgentSessionRecord, RecallError> {
        if session_id.is_empty() {
            return Err(RecallError::NotFound(
                "the session is no longer available; it may have been pruned or deleted".to_owned(),
            ));
        }
        self.store.agent_session(session_id)?.ok_or_else(|| {
            RecallError::NotFound(
                "the session is no longer available; it may have been pruned or deleted".to_owned(),
            )
        })
    }

    fn search(
        &self,
        query: &str,
        project_filter: Option<&Path>,
        limit: usize,
        include_project_root: bool,
    ) -> Result<SessionSearchResponse, RecallError> {
        let limit = limit.min(SESSION_SEARCH_LIMIT_MAX);
        let raw_hits = self
            .store
            .search_agent_messages(query, project_filter, limit)?;
        let mut hits = Vec::with_capacity(raw_hits.len());
        let mut redaction_count = 0u64;
        for hit in raw_hits {
            let hit = redacted_hit(hit, query, include_project_root)?;
            redaction_count = redaction_count.saturating_add(hit.redaction_count);
            hits.push(hit);
        }
        Ok(SessionSearchResponse {
            hits,
            redaction_count,
        })
    }
}

impl Engine {
    fn recall_service(&self) -> RecallService {
        RecallService::new(self.retention_store())
    }

    pub fn cross_project_recall_enabled(&self) -> Result<bool, EngineError> {
        Ok(self
            .retention_store()
            .app_setting(MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY)?
            .is_some_and(|value| value == "true"))
    }

    /// The persisted cross-project recall setting, its default and its warning
    /// metadata. The History commands do not consult this setting.
    pub fn memory_settings(&self) -> Result<MemorySettings, EngineError> {
        Ok(MemorySettings {
            cross_project_recall_enabled: self.cross_project_recall_enabled()?,
            ..MemorySettings::default()
        })
    }

    pub fn set_memory_settings(
        &self,
        update: MemorySettingsUpdate,
    ) -> Result<MemorySettings, EngineError> {
        self.retention_store().set_app_setting(
            MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY,
            if update.cross_project_recall_enabled {
                "true"
            } else {
                "false"
            },
        )?;
        self.memory_settings()
    }

    /// User-driven History search across retained sessions. `project_id` is an
    /// opaque project identifier from a previous History hit; `current_only`
    /// narrows to the Engine's current project. Both together are refused.
    pub async fn session_search(
        &self,
        query: &str,
        project_id: Option<&str>,
        current_only: bool,
        limit: Option<u32>,
    ) -> Result<SessionSearchResponse, EngineError> {
        if current_only && project_id.is_some() {
            return Err(RecallError::Invalid(
                "choose either the current project or an explicit project, not both".to_owned(),
            )
            .into());
        }
        ensure_session_query(query)?;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(SESSION_SEARCH_LIMIT_DEFAULT)
            .min(SESSION_SEARCH_LIMIT_MAX);
        if let Some(project_id) = project_id {
            let roots = self.retention_store().agent_session_projects()?;
            let Some(root) = roots
                .into_iter()
                .find(|root| project_id_for_root(root) == project_id)
            else {
                return Ok(SessionSearchResponse::default());
            };
            return Ok(self.recall_service().search_history(
                query,
                Some(Path::new(&root)),
                limit,
            )?);
        }
        let filter = if current_only {
            Some(
                self.active_project_root()
                    .await
                    .ok_or(EngineError::ProjectNotOpen)?,
            )
        } else {
            None
        };
        Ok(self
            .recall_service()
            .search_history(query, filter.as_deref(), limit)?)
    }

    /// User-driven History read of a retained session, across projects and not
    /// gated by the agent recall setting. Every message is redacted first.
    pub async fn session_read(
        &self,
        session_id: &str,
        offset: Option<u32>,
        limit: Option<u32>,
    ) -> Result<SessionRead, EngineError> {
        let offset = offset.unwrap_or(0) as usize;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(SESSION_READ_LIMIT_DEFAULT)
            .min(SESSION_READ_LIMIT_MAX);
        Ok(self
            .recall_service()
            .read_history(session_id, offset, limit)?)
    }

    /// Agent search path. Requires the persisted setting AND an explicit
    /// `all_projects` argument for cross-project results.
    pub async fn session_search_agent(
        &self,
        query: &str,
        all_projects: bool,
        limit: Option<u32>,
    ) -> Result<SessionSearchResponse, EngineError> {
        let enabled = self.cross_project_recall_enabled()?;
        let current = self.active_project_root().await;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(SESSION_SEARCH_LIMIT_DEFAULT)
            .min(SESSION_SEARCH_LIMIT_MAX);
        Ok(self.recall_service().search_agent(
            query,
            current.as_deref(),
            all_projects,
            enabled,
            limit,
        )?)
    }

    /// Agent read path under the same current-project or setting+all rule.
    pub async fn session_read_agent(
        &self,
        session_id: &str,
        all_projects: bool,
        offset: Option<u32>,
        limit: Option<u32>,
    ) -> Result<SessionRead, EngineError> {
        let enabled = self.cross_project_recall_enabled()?;
        let current = self.active_project_root().await;
        let offset = offset.unwrap_or(0) as usize;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(SESSION_READ_LIMIT_DEFAULT)
            .min(SESSION_READ_LIMIT_MAX);
        Ok(self.recall_service().read_agent(
            session_id,
            current.as_deref(),
            all_projects,
            enabled,
            offset,
            limit,
        )?)
    }

    /// Counts-only usage for every agent-data category. The Store returns zero
    /// placeholders for file-layer staging; the Engine fills those from the
    /// Task 4 skill and Task 6 memory-import file/token layers. Counts are
    /// app-wide (matching the Store), never content from another project.
    pub fn agent_data_usage(&self) -> Result<AgentDataUsage, EngineError> {
        let mut usage = self.retention_store().agent_data_usage()?;
        let skills = self.skill_staging_counts();
        let memory = self.memory_staging_counts();
        usage.staged_previews = skills
            .staged_previews
            .saturating_add(memory.staged_previews);
        usage.staged_tokens = skills.staged_tokens.saturating_add(memory.staged_tokens);
        Ok(usage)
    }

    fn ensure_agent_data_idle(&self) -> Result<(), EngineError> {
        if self.agent_runtime().active_session().is_some() {
            Err(EngineError::Agent(
                "stop the active agent turn before deleting agent data".to_owned(),
            ))
        } else {
            Ok(())
        }
    }

    /// Administrative all-project memory wipe: profile, all entries, proposals,
    /// memory FTS and all import batches/items. Sessions, evidence, skill
    /// preferences/pins, skill roots, app settings, exports and file-layer
    /// staging are left untouched.
    pub fn delete_all_agent_memory(&self) -> Result<AgentDeleteCounts, EngineError> {
        self.ensure_agent_data_idle()?;
        Ok(self.retention_store().wipe_agent_memory()?)
    }

    /// P3-17 full breadth wipe: all retained evidence, agent sessions/messages/
    /// file changes and indexes, all memory/profile/proposals/import batches,
    /// all skill preference/pin rows, and all file-layer staged previews/tokens
    /// in both the skill and memory-import namespaces. Skill files/roots,
    /// optional-root records, app settings, exports/backups and provider/web
    /// copies are preserved. This is its own command, never an alias for the
    /// narrower whole-evidence delete.
    pub fn delete_all_agent_data(&self) -> Result<AgentDeleteCounts, EngineError> {
        self.ensure_agent_data_idle()?;
        let skills = self.skill_staging_counts();
        let memory = self.memory_staging_counts();
        let staged_previews = skills
            .staged_previews
            .saturating_add(memory.staged_previews);
        let staged_tokens = skills.staged_tokens.saturating_add(memory.staged_tokens);
        // Invalidate every process-lifetime token and attempt both private
        // namespace cleanups before any Store commit. Both owners are always
        // called, even when the first fails; a cleanup failure stops the wipe
        // before the Store transaction and is surfaced instead of reporting
        // success. In the normal path both token maps are empty and both
        // namespaces are clean before the Store wipe commits.
        let skill_cleanup = self.wipe_skill_import_staging();
        let memory_cleanup = self.wipe_memory_import_staging();
        match (skill_cleanup, memory_cleanup) {
            (Ok(_), Ok(_)) => {}
            (skill, memory) => {
                let mut failures = Vec::new();
                if let Err(error) = skill {
                    failures.push(format!("skill staging: {error}"));
                }
                if let Err(error) = memory {
                    failures.push(format!("memory import staging: {error}"));
                }
                return Err(EngineError::Agent(format!(
                    "the full agent-data wipe was stopped before changing the Store because staging cleanup failed: {}",
                    failures.join("; ")
                )));
            }
        }
        let mut counts = self.retention_store().wipe_agent_data()?;
        counts.staged_previews = Some(staged_previews);
        counts.staged_tokens = Some(staged_tokens);
        Ok(counts)
    }
}
