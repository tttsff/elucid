use super::{Store, StoreError, sha256_hex};
use engine_search::fts_query;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

pub const AGENT_PROFILE_MAX_CHARS: usize = 4_000;
pub const MEMORY_TITLE_MAX_CHARS: usize = 200;
pub const MEMORY_CONTENT_MAX_CHARS: usize = 8_000;
pub const MEMORY_TAGS_MAX: usize = 20;
pub const MEMORY_TAG_MAX_CHARS: usize = 40;
pub const MEMORY_SEARCH_QUERY_MAX_CHARS: usize = 512;
pub const MEMORY_SEARCH_LIMIT_MAX: usize = 20;
pub const MEMORY_PENDING_MAX: usize = 50;
pub const MEMORY_PINNED_GLOBAL_MAX_CHARS: usize = 4_000;
pub const MEMORY_PINNED_PROJECT_MAX_CHARS: usize = 3_000;
pub const MEMORY_ARCHIVE_GLOBAL_ENTRIES: u64 = 2_000;
pub const MEMORY_ARCHIVE_GLOBAL_BYTES: u64 = 8 * 1024 * 1024;
pub const MEMORY_ARCHIVE_PROJECT_ENTRIES: u64 = 1_000;
pub const MEMORY_ARCHIVE_PROJECT_BYTES: u64 = 4 * 1024 * 1024;
pub const MEMORY_ARCHIVE_TOTAL_ENTRIES: u64 = 10_000;
pub const MEMORY_ARCHIVE_TOTAL_BYTES: u64 = 40 * 1024 * 1024;
/// Maximum number of live (unexpired) import batches app-wide. Expired batches
/// are swept first; a 101st live batch is refused without evicting a live one.
pub const MEMORY_IMPORT_LIVE_BATCH_MAX: u64 = 100;
/// Import batches remain undoable for 90 days.
pub const MEMORY_IMPORT_BATCH_TTL_MS: i64 = 90 * 24 * 60 * 60 * 1_000;

const MEMORY_ENTRY_COLUMNS: &str = "m.id, m.scope, m.project_root, m.category, m.title, \
    m.content, m.tags, m.pinned, m.origin, m.source_session_id, m.source_label, \
    m.content_hash, m.import_batch_id, m.created_at_ms, m.updated_at_ms, m.last_used_at_ms";
const MEMORY_PROPOSAL_COLUMNS: &str = "p.id, p.action, p.target_id, p.base_hash, p.scope, \
    p.project_root, p.category, p.title, p.content, p.tags, p.pinned, p.origin, \
    p.source_session_id, p.source_label, p.created_at_ms, p.expires_at_ms";
const IMPORT_BATCH_COLUMNS: &str = "b.id, b.source_format, b.source_version, b.source_digest, \
    b.source_label, b.target_mapping, b.imported_at_ms, b.expires_at_ms, b.status, \
    b.profile_replaced, b.previous_profile_content, b.profile_post_hash, b.pins_applied, \
    b.entry_count";
const IMPORT_BATCH_ITEM_COLUMNS: &str = "i.batch_id, i.entry_id, i.scope, i.project_root, \
    i.title, i.initial_content_hash, i.initial_updated_at_ms, i.initial_pinned";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryScope {
    Global,
    Project,
}

impl MemoryScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project => "project",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "global" => Some(Self::Global),
            "project" => Some(Self::Project),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryCategory {
    Preference,
    Fact,
    Lesson,
    Decision,
}

impl MemoryCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preference => "preference",
            Self::Fact => "fact",
            Self::Lesson => "lesson",
            Self::Decision => "decision",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "preference" => Some(Self::Preference),
            "fact" => Some(Self::Fact),
            "lesson" => Some(Self::Lesson),
            "decision" => Some(Self::Decision),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryOrigin {
    User,
    Agent,
    Import,
}

impl MemoryOrigin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
            Self::Import => "import",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "user" => Some(Self::User),
            "agent" => Some(Self::Agent),
            "import" => Some(Self::Import),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryProposalAction {
    Add,
    Update,
    Remove,
}

impl MemoryProposalAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Update => "update",
            Self::Remove => "remove",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "add" => Some(Self::Add),
            "update" => Some(Self::Update),
            "remove" => Some(Self::Remove),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryImportBatchStatus {
    Applied,
    Undone,
}

impl MemoryImportBatchStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::Undone => "undone",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "applied" => Some(Self::Applied),
            "undone" => Some(Self::Undone),
            _ => None,
        }
    }
}

/// A resolved memory target. `project` always carries the canonical current
/// project root; a project query or mutation is never issued without it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryTarget {
    scope: MemoryScope,
    project_root: Option<String>,
}

impl MemoryTarget {
    pub fn global() -> Self {
        Self {
            scope: MemoryScope::Global,
            project_root: None,
        }
    }

    pub fn project(project_root: impl Into<String>) -> Self {
        Self {
            scope: MemoryScope::Project,
            project_root: Some(project_root.into()),
        }
    }

    pub fn scope(&self) -> MemoryScope {
        self.scope
    }

    pub fn project_root(&self) -> Option<&str> {
        self.project_root.as_deref()
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        match self.scope {
            MemoryScope::Global => {
                if self.project_root.is_some() {
                    return Err(StoreError::InvalidAgentData(
                        "global memory must not carry a project root".to_owned(),
                    ));
                }
            }
            MemoryScope::Project => match self.project_root.as_deref() {
                Some(root) if !root.trim().is_empty() && !root.contains('\0') => {}
                _ => {
                    return Err(StoreError::InvalidAgentData(
                        "project memory requires a canonical project root".to_owned(),
                    ));
                }
            },
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProfileRecord {
    pub content: String,
    pub content_hash: String,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntryRecord {
    pub id: String,
    pub scope: MemoryScope,
    pub project_root: Option<String>,
    pub category: MemoryCategory,
    pub title: String,
    pub content: String,
    pub tags: Vec<String>,
    pub pinned: bool,
    pub origin: MemoryOrigin,
    pub source_session_id: Option<String>,
    pub source_label: Option<String>,
    pub content_hash: String,
    pub import_batch_id: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub last_used_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProposalRecord {
    pub id: String,
    pub action: MemoryProposalAction,
    pub target_id: Option<String>,
    pub base_hash: Option<String>,
    pub scope: MemoryScope,
    pub project_root: Option<String>,
    pub category: Option<MemoryCategory>,
    pub title: Option<String>,
    pub content: Option<String>,
    pub tags: Vec<String>,
    pub pinned: Option<bool>,
    pub origin: MemoryOrigin,
    pub source_session_id: Option<String>,
    pub source_label: Option<String>,
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportBatchRecord {
    pub id: String,
    pub source_format: String,
    pub source_version: i64,
    pub source_digest: String,
    pub source_label: Option<String>,
    pub target_mapping: String,
    pub imported_at_ms: i64,
    pub expires_at_ms: i64,
    pub status: MemoryImportBatchStatus,
    pub profile_replaced: bool,
    pub previous_profile_content: Option<String>,
    pub profile_post_hash: Option<String>,
    pub pins_applied: bool,
    pub entry_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportBatchItemRecord {
    pub batch_id: String,
    pub entry_id: String,
    pub scope: MemoryScope,
    pub project_root: Option<String>,
    pub title: String,
    pub initial_content_hash: String,
    pub initial_updated_at_ms: i64,
    pub initial_pinned: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSweepReport {
    pub proposals: u64,
    pub import_batches: u64,
    pub import_batch_items: u64,
}

/// Current usage for one memory target. Pending counts cover proposals whose
/// scope/project match the target; they are never indexed in FTS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryScopeUsage {
    pub entries: u64,
    pub pinned: u64,
    pub pinned_chars: u64,
    pub text_bytes: u64,
    pub pending: u64,
}

/// Counts for one target clear. `import_batches` counts batches deleted because
/// their last entry effect disappeared without a profile-replacement snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryTargetClearReport {
    pub entries: u64,
    pub proposals: u64,
    pub import_batch_items: u64,
    pub import_batches: u64,
}

/// App-wide active memory archive usage. It carries aggregate counts only and
/// never exposes another project's entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryArchiveUsage {
    pub entries: u64,
    pub text_bytes: u64,
}

/// Result of the single-transaction memory import apply helper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportApplyReport {
    pub batch_id: String,
    pub entries: u64,
    pub items: u64,
    pub profile_replaced: bool,
    pub expired_batches_swept: u64,
}

/// Why a batch item could not be undone. `Changed` and `PinChanged` entries are
/// left in place; `Deleted` entries are already gone; the profile conflict is a
/// changed or cleared profile that no longer matches the post-import hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryImportUndoConflictKind {
    Changed,
    Deleted,
    PinChanged,
    Profile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportUndoConflict {
    pub kind: MemoryImportUndoConflictKind,
    pub entry_id: Option<String>,
    pub title: Option<String>,
}

/// Result of the single-transaction import undo helper. It reports exact
/// removals, restorations and every skipped/conflicting effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportUndoOutcome {
    pub batch_id: String,
    pub entries_removed: u64,
    pub entries_changed: u64,
    pub entries_deleted: u64,
    pub entries_pin_changed: u64,
    pub profile_restored: bool,
    pub profile_cleared: bool,
    pub profile_conflict: bool,
    pub profile_snapshot_dropped: bool,
    pub items_removed: u64,
    pub items_remaining: u64,
    pub batch_deleted: bool,
    pub conflicts: Vec<MemoryImportUndoConflict>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDataUsage {
    pub actions: u64,
    pub steps: u64,
    pub payloads: u64,
    pub run_sessions: u64,
    pub answers: u64,
    pub agent_sessions: u64,
    pub agent_messages: u64,
    pub agent_file_changes: u64,
    pub memory_profiles: u64,
    pub memory_entries: u64,
    pub memory_proposals: u64,
    pub import_batches: u64,
    pub import_batch_items: u64,
    pub memory_index_rows: u64,
    pub session_index_rows: u64,
    pub skill_preferences: u64,
    pub skill_pins: u64,
    pub skill_roots: u64,
    /// Staging lives in the private file area, not the Store. The Store
    /// reports zero here; the Engine's file layer fills these counts.
    pub staged_previews: u64,
    /// See `staged_previews`.
    pub staged_tokens: u64,
}

/// Per-category counts for the explicit administrative delete commands. A
/// command populates only the categories it removes, so every field is
/// optional and omitted from serialization when absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDeleteCounts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payloads: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_sessions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answers: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_sessions: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_messages: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_file_changes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_profiles: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_entries: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_proposals: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_batches: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_batch_items: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory_index_rows: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_index_rows: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_preferences: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill_pins: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged_previews: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged_tokens: Option<u64>,
}

/// SHA-256 of the exact profile content bytes.
pub fn profile_content_hash(content: &str) -> String {
    sha256_hex(content.as_bytes())
}

/// SHA-256 of the canonical memory dedupe input: category, title, content and
/// sorted tags, serialized as a JSON array. There is deliberately no unique
/// constraint on the resulting hash.
pub fn memory_content_hash(
    category: MemoryCategory,
    title: &str,
    content: &str,
    tags: &[String],
) -> String {
    let mut sorted = tags.iter().map(String::as_str).collect::<Vec<_>>();
    sorted.sort_unstable();
    let canonical = serde_json::json!([category.as_str(), title, content, sorted]).to_string();
    sha256_hex(canonical.as_bytes())
}

pub(super) fn limit_i64(limit: usize) -> Result<i64, StoreError> {
    i64::try_from(limit).map_err(|_| StoreError::Conversion("query limit exceeds i64".to_owned()))
}

pub(super) fn search_limit(limit: usize) -> usize {
    limit.min(MEMORY_SEARCH_LIMIT_MAX)
}

pub(super) fn bounded_fts_query(query: &str) -> Result<Option<String>, StoreError> {
    if query.chars().count() > MEMORY_SEARCH_QUERY_MAX_CHARS {
        return Err(StoreError::InvalidAgentData(format!(
            "search query exceeds {MEMORY_SEARCH_QUERY_MAX_CHARS} characters"
        )));
    }
    Ok(fts_query(query))
}

fn require_nonempty(field: &str, value: &str) -> Result<(), StoreError> {
    if value.trim().is_empty() {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must not be empty"
        )));
    }
    Ok(())
}

fn require_text(field: &str, value: &str, max_chars: usize) -> Result<(), StoreError> {
    let count = value.chars().count();
    if count == 0 || count > max_chars {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must be 1..={max_chars} characters"
        )));
    }
    Ok(())
}

fn validate_optional_text(
    field: &str,
    value: Option<&str>,
    max_chars: usize,
) -> Result<(), StoreError> {
    if let Some(value) = value {
        require_text(field, value, max_chars)?;
    }
    Ok(())
}

fn validate_tags(tags: &[String]) -> Result<(), StoreError> {
    if tags.len() > MEMORY_TAGS_MAX {
        return Err(StoreError::InvalidAgentData(format!(
            "memory tags must have at most {MEMORY_TAGS_MAX} entries"
        )));
    }
    for tag in tags {
        if tag.chars().count() > MEMORY_TAG_MAX_CHARS {
            return Err(StoreError::InvalidAgentData(format!(
                "a memory tag must be at most {MEMORY_TAG_MAX_CHARS} characters"
            )));
        }
    }
    Ok(())
}

fn validate_digest(field: &str, value: &str) -> Result<(), StoreError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(StoreError::InvalidAgentData(format!(
            "{field} must be a 64-character hexadecimal SHA-256 digest"
        )));
    }
    Ok(())
}

fn validate_json(field: &str, value: &str) -> Result<(), StoreError> {
    serde_json::from_str::<serde_json::Value>(value)
        .map(|_| ())
        .map_err(|_| StoreError::InvalidAgentData(format!("{field} must be valid JSON")))
}

fn target_for_parts(
    scope: MemoryScope,
    project_root: Option<&str>,
) -> Result<MemoryTarget, StoreError> {
    let target = match scope {
        MemoryScope::Global => {
            if project_root.is_some() {
                return Err(StoreError::InvalidAgentData(
                    "global memory must not carry a project root".to_owned(),
                ));
            }
            MemoryTarget::global()
        }
        MemoryScope::Project => {
            let root = project_root.ok_or_else(|| {
                StoreError::InvalidAgentData(
                    "project memory requires a canonical project root".to_owned(),
                )
            })?;
            MemoryTarget::project(root)
        }
    };
    target.validate()?;
    Ok(target)
}

fn validate_profile_content(content: &str) -> Result<(), StoreError> {
    require_text("agent profile", content, AGENT_PROFILE_MAX_CHARS)
}

fn validate_entry_fields(entry: &MemoryEntryRecord) -> Result<(), StoreError> {
    if entry.id.is_empty() {
        return Err(StoreError::InvalidAgentData(
            "memory entry id must not be empty".to_owned(),
        ));
    }
    target_for_parts(entry.scope, entry.project_root.as_deref())?;
    require_text("memory title", &entry.title, MEMORY_TITLE_MAX_CHARS)?;
    require_text("memory content", &entry.content, MEMORY_CONTENT_MAX_CHARS)?;
    validate_tags(&entry.tags)
}

fn validate_proposal_shape(proposal: &MemoryProposalRecord) -> Result<(), StoreError> {
    if proposal.id.is_empty() {
        return Err(StoreError::InvalidAgentData(
            "memory proposal id must not be empty".to_owned(),
        ));
    }
    target_for_parts(proposal.scope, proposal.project_root.as_deref())?;
    if proposal.expires_at_ms <= proposal.created_at_ms {
        return Err(StoreError::InvalidAgentData(
            "a memory proposal must expire after it was created".to_owned(),
        ));
    }
    validate_tags(&proposal.tags)?;
    validate_optional_text(
        "memory proposal title",
        proposal.title.as_deref(),
        MEMORY_TITLE_MAX_CHARS,
    )?;
    validate_optional_text(
        "memory proposal content",
        proposal.content.as_deref(),
        MEMORY_CONTENT_MAX_CHARS,
    )?;
    if let Some(target_id) = proposal.target_id.as_deref()
        && target_id.is_empty()
    {
        return Err(StoreError::InvalidAgentData(
            "memory proposal target must not be empty".to_owned(),
        ));
    }
    if let Some(base_hash) = proposal.base_hash.as_deref() {
        validate_digest("memory proposal base hash", base_hash)?;
    }
    match proposal.action {
        MemoryProposalAction::Add => {
            if proposal.target_id.is_some() || proposal.base_hash.is_some() {
                return Err(StoreError::InvalidAgentData(
                    "an add proposal must not carry a target or base hash".to_owned(),
                ));
            }
            proposal_requires_fields(proposal)?;
        }
        MemoryProposalAction::Update => {
            if proposal.target_id.is_none() || proposal.base_hash.is_none() {
                return Err(StoreError::InvalidAgentData(
                    "an update proposal requires a target and base hash".to_owned(),
                ));
            }
            proposal_requires_fields(proposal)?;
        }
        MemoryProposalAction::Remove => {
            if proposal.target_id.is_none() || proposal.base_hash.is_none() {
                return Err(StoreError::InvalidAgentData(
                    "a remove proposal requires a target and base hash".to_owned(),
                ));
            }
        }
    }
    Ok(())
}

fn proposal_requires_fields(proposal: &MemoryProposalRecord) -> Result<(), StoreError> {
    if proposal.category.is_none()
        || proposal.title.is_none()
        || proposal.content.is_none()
        || proposal.pinned.is_none()
    {
        return Err(StoreError::InvalidAgentData(
            "an add or update proposal requires all proposed fields".to_owned(),
        ));
    }
    Ok(())
}

fn validate_batch(
    batch: &MemoryImportBatchRecord,
    items: &[MemoryImportBatchItemRecord],
) -> Result<(), StoreError> {
    if batch.id.is_empty() {
        return Err(StoreError::InvalidAgentData(
            "import batch id must not be empty".to_owned(),
        ));
    }
    require_nonempty("import source format", &batch.source_format)?;
    validate_digest("import source digest", &batch.source_digest)?;
    validate_json("import target mapping", &batch.target_mapping)?;
    if batch.expires_at_ms <= batch.imported_at_ms {
        return Err(StoreError::InvalidAgentData(
            "an import batch must expire after it was imported".to_owned(),
        ));
    }
    if let Some(previous) = batch.previous_profile_content.as_deref() {
        validate_profile_content(previous)?;
    }
    if let Some(hash) = batch.profile_post_hash.as_deref() {
        validate_digest("import profile post hash", hash)?;
    }
    if batch.profile_replaced != batch.profile_post_hash.is_some() {
        return Err(StoreError::InvalidAgentData(
            "import profile replacement and post hash must agree".to_owned(),
        ));
    }
    if batch.previous_profile_content.is_some() && !batch.profile_replaced {
        return Err(StoreError::InvalidAgentData(
            "a previous profile snapshot requires profile replacement".to_owned(),
        ));
    }
    let item_count = u64::try_from(items.len())
        .map_err(|_| StoreError::Conversion("import item count exceeds u64".to_owned()))?;
    if batch.entry_count != item_count {
        return Err(StoreError::InvalidAgentData(
            "import batch entry count must match its items".to_owned(),
        ));
    }
    for item in items {
        if item.batch_id != batch.id {
            return Err(StoreError::InvalidAgentData(
                "import batch item belongs to a different batch".to_owned(),
            ));
        }
        if item.entry_id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "import batch item entry id must not be empty".to_owned(),
            ));
        }
        target_for_parts(item.scope, item.project_root.as_deref())?;
        require_text(
            "import batch item title",
            &item.title,
            MEMORY_TITLE_MAX_CHARS,
        )?;
        validate_digest("import batch item initial hash", &item.initial_content_hash)?;
    }
    Ok(())
}

fn insert_import_batch_row(
    conn: &Connection,
    batch: &MemoryImportBatchRecord,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO import_batches (
            id, source_format, source_version, source_digest, source_label,
            target_mapping, imported_at_ms, expires_at_ms, status, profile_replaced,
            previous_profile_content, profile_post_hash, pins_applied, entry_count
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            &batch.id,
            &batch.source_format,
            batch.source_version,
            &batch.source_digest,
            batch.source_label.as_deref(),
            &batch.target_mapping,
            batch.imported_at_ms,
            batch.expires_at_ms,
            batch.status.as_str(),
            batch.profile_replaced,
            batch.previous_profile_content.as_deref(),
            batch.profile_post_hash.as_deref(),
            batch.pins_applied,
            i64::try_from(batch.entry_count).map_err(|_| {
                StoreError::InvalidAgentData("import batch entry count exceeds i64".to_owned())
            })?,
        ],
    )?;
    Ok(())
}

fn insert_import_batch_item_row(
    conn: &Connection,
    item: &MemoryImportBatchItemRecord,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO import_batch_items (
            batch_id, entry_id, scope, project_root, title,
            initial_content_hash, initial_updated_at_ms, initial_pinned
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            &item.batch_id,
            &item.entry_id,
            item.scope.as_str(),
            item.project_root.as_deref(),
            &item.title,
            &item.initial_content_hash,
            item.initial_updated_at_ms,
            item.initial_pinned,
        ],
    )?;
    Ok(())
}

fn import_batch_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<MemoryImportBatchRecord>, StoreError> {
    let sql = format!("SELECT {IMPORT_BATCH_COLUMNS} FROM import_batches b WHERE b.id = ?1");
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params![id])?;
    match rows.next()? {
        Some(row) => Ok(Some(import_batch_from_row(row)?)),
        None => Ok(None),
    }
}

fn import_batch_items_by_batch(
    conn: &Connection,
    batch_id: &str,
) -> Result<Vec<MemoryImportBatchItemRecord>, StoreError> {
    let sql = format!(
        "SELECT {IMPORT_BATCH_ITEM_COLUMNS}
         FROM import_batch_items i
         WHERE i.batch_id = ?1
         ORDER BY i.entry_id ASC"
    );
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params![batch_id])?;
    let mut items = Vec::new();
    while let Some(row) = rows.next()? {
        items.push(import_batch_item_from_row(row)?);
    }
    Ok(items)
}

fn memory_entry_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<MemoryEntryRecord>, StoreError> {
    let sql = format!("SELECT {MEMORY_ENTRY_COLUMNS} FROM memory_entries m WHERE m.id = ?1");
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params![id])?;
    match rows.next()? {
        Some(row) => Ok(Some(memory_entry_from_row(row)?)),
        None => Ok(None),
    }
}

fn row_text(row: &Row<'_>, index: usize, field: &str) -> Result<String, StoreError> {
    row.get::<_, String>(index)
        .map_err(|error| StoreError::Conversion(format!("{field}: {error}")))
}

fn row_optional_text(
    row: &Row<'_>,
    index: usize,
    field: &str,
) -> Result<Option<String>, StoreError> {
    row.get::<_, Option<String>>(index)
        .map_err(|error| StoreError::Conversion(format!("{field}: {error}")))
}

fn parse_required<T>(
    value: String,
    parser: fn(&str) -> Option<T>,
    field: &str,
) -> Result<T, StoreError> {
    parser(&value).ok_or_else(|| StoreError::Conversion(format!("unknown {field}: {value}")))
}

fn memory_entry_from_row(row: &Row<'_>) -> Result<MemoryEntryRecord, StoreError> {
    let tags_json = row_text(row, 6, "memory tags")?;
    let tags = serde_json::from_str::<Vec<String>>(&tags_json)?;
    Ok(MemoryEntryRecord {
        id: row_text(row, 0, "memory id")?,
        scope: parse_required(
            row_text(row, 1, "memory scope")?,
            MemoryScope::parse,
            "memory scope",
        )?,
        project_root: row_optional_text(row, 2, "memory project root")?,
        category: parse_required(
            row_text(row, 3, "memory category")?,
            MemoryCategory::parse,
            "memory category",
        )?,
        title: row_text(row, 4, "memory title")?,
        content: row_text(row, 5, "memory content")?,
        tags,
        pinned: row.get(7)?,
        origin: parse_required(
            row_text(row, 8, "memory origin")?,
            MemoryOrigin::parse,
            "memory origin",
        )?,
        source_session_id: row_optional_text(row, 9, "memory source session")?,
        source_label: row_optional_text(row, 10, "memory source label")?,
        content_hash: row_text(row, 11, "memory content hash")?,
        import_batch_id: row_optional_text(row, 12, "memory import batch")?,
        created_at_ms: row.get(13)?,
        updated_at_ms: row.get(14)?,
        last_used_at_ms: row.get(15)?,
    })
}

fn memory_proposal_from_row(row: &Row<'_>) -> Result<MemoryProposalRecord, StoreError> {
    let tags_json = row_text(row, 9, "memory proposal tags")?;
    let tags = serde_json::from_str::<Vec<String>>(&tags_json)?;
    let category = row_optional_text(row, 6, "memory proposal category")?
        .map(|value| {
            MemoryCategory::parse(&value).ok_or_else(|| {
                StoreError::Conversion(format!("unknown memory proposal category: {value}"))
            })
        })
        .transpose()?;
    Ok(MemoryProposalRecord {
        id: row_text(row, 0, "memory proposal id")?,
        action: parse_required(
            row_text(row, 1, "memory proposal action")?,
            MemoryProposalAction::parse,
            "memory proposal action",
        )?,
        target_id: row_optional_text(row, 2, "memory proposal target")?,
        base_hash: row_optional_text(row, 3, "memory proposal base hash")?,
        scope: parse_required(
            row_text(row, 4, "memory proposal scope")?,
            MemoryScope::parse,
            "memory proposal scope",
        )?,
        project_root: row_optional_text(row, 5, "memory proposal project root")?,
        category,
        title: row_optional_text(row, 7, "memory proposal title")?,
        content: row_optional_text(row, 8, "memory proposal content")?,
        tags,
        pinned: row.get(10)?,
        origin: parse_required(
            row_text(row, 11, "memory proposal origin")?,
            MemoryOrigin::parse,
            "memory proposal origin",
        )?,
        source_session_id: row_optional_text(row, 12, "memory proposal source session")?,
        source_label: row_optional_text(row, 13, "memory proposal source label")?,
        created_at_ms: row.get(14)?,
        expires_at_ms: row.get(15)?,
    })
}

fn import_batch_from_row(row: &Row<'_>) -> Result<MemoryImportBatchRecord, StoreError> {
    let entry_count = row.get::<_, i64>(13)?;
    let entry_count = u64::try_from(entry_count)
        .map_err(|_| StoreError::Conversion("negative import batch entry count".to_owned()))?;
    Ok(MemoryImportBatchRecord {
        id: row_text(row, 0, "import batch id")?,
        source_format: row_text(row, 1, "import source format")?,
        source_version: row.get(2)?,
        source_digest: row_text(row, 3, "import source digest")?,
        source_label: row_optional_text(row, 4, "import source label")?,
        target_mapping: row_text(row, 5, "import target mapping")?,
        imported_at_ms: row.get(6)?,
        expires_at_ms: row.get(7)?,
        status: parse_required(
            row_text(row, 8, "import batch status")?,
            MemoryImportBatchStatus::parse,
            "import batch status",
        )?,
        profile_replaced: row.get(9)?,
        previous_profile_content: row_optional_text(row, 10, "import previous profile content")?,
        profile_post_hash: row_optional_text(row, 11, "import profile post hash")?,
        pins_applied: row.get(12)?,
        entry_count,
    })
}

fn import_batch_item_from_row(row: &Row<'_>) -> Result<MemoryImportBatchItemRecord, StoreError> {
    Ok(MemoryImportBatchItemRecord {
        batch_id: row_text(row, 0, "import batch item batch id")?,
        entry_id: row_text(row, 1, "import batch item entry id")?,
        scope: parse_required(
            row_text(row, 2, "import batch item scope")?,
            MemoryScope::parse,
            "import batch item scope",
        )?,
        project_root: row_optional_text(row, 3, "import batch item project root")?,
        title: row_text(row, 4, "import batch item title")?,
        initial_content_hash: row_text(row, 5, "import batch item initial hash")?,
        initial_updated_at_ms: row.get(6)?,
        initial_pinned: row.get(7)?,
    })
}

fn count(conn: &Connection, sql: &str) -> Result<u64, StoreError> {
    let value: i64 = conn.query_row(sql, [], |row| row.get(0))?;
    u64::try_from(value.max(0)).map_err(|_| StoreError::Conversion("negative row count".to_owned()))
}

fn nonnegative_u64(value: i64, field: &str) -> Result<u64, StoreError> {
    u64::try_from(value.max(0))
        .map_err(|_| StoreError::Conversion(format!("negative {field} count")))
}

fn memory_entry_text_bytes(entry: &MemoryEntryRecord) -> u64 {
    let mut bytes = entry.title.len().saturating_add(entry.content.len());
    for tag in &entry.tags {
        bytes = bytes.saturating_add(tag.len());
    }
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

fn memory_target_label(target: &MemoryTarget) -> &'static str {
    match target.scope() {
        MemoryScope::Global => "global memory",
        MemoryScope::Project => "project memory",
    }
}

fn memory_target_limits(target: &MemoryTarget) -> (u64, u64, u64) {
    match target.scope() {
        MemoryScope::Global => (
            MEMORY_ARCHIVE_GLOBAL_ENTRIES,
            MEMORY_ARCHIVE_GLOBAL_BYTES,
            MEMORY_PINNED_GLOBAL_MAX_CHARS as u64,
        ),
        MemoryScope::Project => (
            MEMORY_ARCHIVE_PROJECT_ENTRIES,
            MEMORY_ARCHIVE_PROJECT_BYTES,
            MEMORY_PINNED_PROJECT_MAX_CHARS as u64,
        ),
    }
}

fn memory_usage_for_target(
    conn: &Connection,
    target: &MemoryTarget,
    exclude_id: Option<&str>,
) -> Result<(u64, u64, u64, u64), StoreError> {
    target.validate()?;
    let (entries, pinned, pinned_chars, text_bytes): (i64, i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN pinned THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN pinned THEN length(content) ELSE 0 END), 0),
                COALESCE(SUM(
                    length(CAST(title AS BLOB))
                    + length(CAST(content AS BLOB))
                    + COALESCE((
                        SELECT SUM(length(CAST(tag.value AS BLOB)))
                        FROM json_each(tags) AS tag
                    ), 0)
                ), 0)
         FROM memory_entries
         WHERE scope = ?1
           AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)
           AND (?3 IS NULL OR id <> ?3)",
        params![target.scope().as_str(), target.project_root(), exclude_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    Ok((
        nonnegative_u64(entries, "memory entry")?,
        nonnegative_u64(pinned, "pinned memory entry")?,
        nonnegative_u64(pinned_chars, "pinned character")?,
        nonnegative_u64(text_bytes, "memory text byte")?,
    ))
}

fn memory_usage_total(
    conn: &Connection,
    exclude_id: Option<&str>,
) -> Result<(u64, u64), StoreError> {
    let (entries, text_bytes): (i64, i64) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(
                    length(CAST(title AS BLOB))
                    + length(CAST(content AS BLOB))
                    + COALESCE((
                        SELECT SUM(length(CAST(tag.value AS BLOB)))
                        FROM json_each(tags) AS tag
                    ), 0)
                ), 0)
         FROM memory_entries
         WHERE (?1 IS NULL OR id <> ?1)",
        params![exclude_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok((
        nonnegative_u64(entries, "memory entry")?,
        nonnegative_u64(text_bytes, "memory text byte")?,
    ))
}

fn enforce_memory_caps(
    conn: &Connection,
    entry: &MemoryEntryRecord,
    exclude_id: Option<&str>,
) -> Result<(), StoreError> {
    let target = target_for_parts(entry.scope, entry.project_root.as_deref())?;
    let (entries, _pinned, pinned_chars, text_bytes) =
        memory_usage_for_target(conn, &target, exclude_id)?;
    let (total_entries, total_text_bytes) = memory_usage_total(conn, exclude_id)?;
    let entry_text_bytes = memory_entry_text_bytes(entry);
    let new_entries = entries.saturating_add(1);
    let new_bytes = text_bytes.saturating_add(entry_text_bytes);
    let new_total_entries = total_entries.saturating_add(1);
    let new_total_bytes = total_text_bytes.saturating_add(entry_text_bytes);
    let (entries_limit, bytes_limit, pinned_limit) = memory_target_limits(&target);
    let target_label = memory_target_label(&target);
    if new_entries > entries_limit {
        return Err(StoreError::InvalidAgentData(format!(
            "memory archive cap reached for {target_label}: {new_entries} of {entries_limit} entries; delete an entry in that scope before adding another"
        )));
    }
    if new_bytes > bytes_limit {
        return Err(StoreError::InvalidAgentData(format!(
            "memory archive text budget reached for {target_label}: {new_bytes} of {bytes_limit} bytes; shorten or delete an entry in that scope"
        )));
    }
    if new_total_entries > MEMORY_ARCHIVE_TOTAL_ENTRIES {
        return Err(StoreError::InvalidAgentData(format!(
            "app-wide memory archive cap reached: {new_total_entries} of {MEMORY_ARCHIVE_TOTAL_ENTRIES} entries; delete memory entries from any project"
        )));
    }
    if new_total_bytes > MEMORY_ARCHIVE_TOTAL_BYTES {
        return Err(StoreError::InvalidAgentData(format!(
            "app-wide memory archive text budget reached: {new_total_bytes} of {MEMORY_ARCHIVE_TOTAL_BYTES} bytes; delete or shorten memory entries"
        )));
    }
    if entry.pinned {
        let new_pinned_chars = pinned_chars.saturating_add(entry.content.chars().count() as u64);
        if new_pinned_chars > pinned_limit {
            return Err(StoreError::InvalidAgentData(format!(
                "pinned memory budget reached for {target_label}: {new_pinned_chars} of {pinned_limit} characters; unpin or shorten a pinned entry"
            )));
        }
    }
    Ok(())
}

fn insert_memory_entry_row(
    conn: &Connection,
    entry: &MemoryEntryRecord,
    tags: &str,
    content_hash: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO memory_entries (
            id, scope, project_root, category, title, content, tags, pinned, origin,
            source_session_id, source_label, content_hash, import_batch_id,
            created_at_ms, updated_at_ms, last_used_at_ms
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            &entry.id,
            entry.scope.as_str(),
            entry.project_root.as_deref(),
            entry.category.as_str(),
            &entry.title,
            &entry.content,
            tags,
            entry.pinned,
            entry.origin.as_str(),
            entry.source_session_id.as_deref(),
            entry.source_label.as_deref(),
            content_hash,
            entry.import_batch_id.as_deref(),
            entry.created_at_ms,
            entry.updated_at_ms,
            entry.last_used_at_ms,
        ],
    )?;
    Ok(())
}

fn update_memory_entry_row(
    conn: &Connection,
    entry: &MemoryEntryRecord,
    target: &MemoryTarget,
    tags: &str,
    content_hash: &str,
) -> Result<usize, StoreError> {
    conn.execute(
        "UPDATE memory_entries
         SET category = ?1, title = ?2, content = ?3, tags = ?4, pinned = ?5,
             content_hash = ?6, updated_at_ms = ?7
         WHERE id = ?8 AND scope = ?9
           AND ((?10 IS NULL AND project_root IS NULL) OR project_root = ?10)",
        params![
            entry.category.as_str(),
            &entry.title,
            &entry.content,
            tags,
            entry.pinned,
            content_hash,
            entry.updated_at_ms,
            &entry.id,
            target.scope().as_str(),
            target.project_root(),
        ],
    )
    .map_err(StoreError::from)
}

fn memory_proposal_by_id(
    conn: &Connection,
    id: &str,
) -> Result<Option<MemoryProposalRecord>, StoreError> {
    let sql = format!("SELECT {MEMORY_PROPOSAL_COLUMNS} FROM memory_proposals p WHERE p.id = ?1");
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params![id])?;
    match rows.next()? {
        Some(row) => Ok(Some(memory_proposal_from_row(row)?)),
        None => Ok(None),
    }
}

fn current_memory_hash(
    conn: &Connection,
    id: &str,
    target: &MemoryTarget,
) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT content_hash FROM memory_entries
         WHERE id = ?1 AND scope = ?2
           AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
        params![id, target.scope().as_str(), target.project_root()],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(StoreError::from)
}

impl Store {
    pub fn agent_profile(&self) -> Result<Option<AgentProfileRecord>, StoreError> {
        let conn = self.lock()?;
        let record = conn
            .query_row(
                "SELECT content, content_hash, updated_at_ms
                 FROM agent_profile WHERE id = 1",
                [],
                |row| {
                    Ok(AgentProfileRecord {
                        content: row.get(0)?,
                        content_hash: row.get(1)?,
                        updated_at_ms: row.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(record)
    }

    pub fn set_agent_profile(
        &self,
        content: &str,
        updated_at_ms: i64,
    ) -> Result<AgentProfileRecord, StoreError> {
        validate_profile_content(content)?;
        let record = AgentProfileRecord {
            content: content.to_owned(),
            content_hash: profile_content_hash(content),
            updated_at_ms,
        };
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO agent_profile (id, content, content_hash, updated_at_ms)
             VALUES (1, ?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET
                content = excluded.content,
                content_hash = excluded.content_hash,
                updated_at_ms = excluded.updated_at_ms",
            params![&record.content, &record.content_hash, record.updated_at_ms],
        )?;
        Ok(record)
    }

    /// Clears the singleton profile and drops every import-batch snapshot that
    /// could restore a profile, making profile undo unavailable for those
    /// batches while their entry-undo items remain.
    pub fn clear_agent_profile(&self) -> Result<bool, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "UPDATE import_batches
             SET profile_replaced = 0,
                 previous_profile_content = NULL,
                 profile_post_hash = NULL
             WHERE profile_replaced <> 0
                OR previous_profile_content IS NOT NULL
                OR profile_post_hash IS NOT NULL",
            [],
        )?;
        let removed = tx.execute("DELETE FROM agent_profile", [])?;
        tx.commit()?;
        Ok(removed > 0)
    }

    /// Inserts an entry with the Store-computed canonical content hash; the
    /// supplied `entry.content_hash` is ignored.
    pub fn insert_memory_entry(&self, entry: &MemoryEntryRecord) -> Result<(), StoreError> {
        validate_entry_fields(entry)?;
        let tags = serde_json::to_string(&entry.tags)?;
        let content_hash =
            memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO memory_entries (
                id, scope, project_root, category, title, content, tags, pinned, origin,
                source_session_id, source_label, content_hash, import_batch_id,
                created_at_ms, updated_at_ms, last_used_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                &entry.id,
                entry.scope.as_str(),
                entry.project_root.as_deref(),
                entry.category.as_str(),
                &entry.title,
                &entry.content,
                &tags,
                entry.pinned,
                entry.origin.as_str(),
                entry.source_session_id.as_deref(),
                entry.source_label.as_deref(),
                &content_hash,
                entry.import_batch_id.as_deref(),
                entry.created_at_ms,
                entry.updated_at_ms,
                entry.last_used_at_ms,
            ],
        )?;
        Ok(())
    }

    pub fn memory_entry(&self, id: &str) -> Result<Option<MemoryEntryRecord>, StoreError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {MEMORY_ENTRY_COLUMNS} FROM memory_entries m WHERE m.id = ?1");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![id])?;
        match rows.next()? {
            Some(row) => Ok(Some(memory_entry_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn memory_entries(
        &self,
        target: &MemoryTarget,
        limit: usize,
    ) -> Result<Vec<MemoryEntryRecord>, StoreError> {
        target.validate()?;
        let limit = limit_i64(limit)?;
        let sql = format!(
            "SELECT {MEMORY_ENTRY_COLUMNS}
             FROM memory_entries m
             WHERE m.scope = ?1
               AND ((?2 IS NULL AND m.project_root IS NULL) OR m.project_root = ?2)
             ORDER BY m.updated_at_ms DESC, m.id ASC
             LIMIT ?3"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![
            target.scope().as_str(),
            target.project_root(),
            limit
        ])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            entries.push(memory_entry_from_row(row)?);
        }
        Ok(entries)
    }

    /// Current entries/pinned/text/pending usage for one target.
    pub fn memory_scope_usage(
        &self,
        target: &MemoryTarget,
    ) -> Result<MemoryScopeUsage, StoreError> {
        target.validate()?;
        let conn = self.lock()?;
        let (entries, pinned, pinned_chars, text_bytes) =
            memory_usage_for_target(&conn, target, None)?;
        let pending = conn.query_row(
            "SELECT COUNT(*) FROM memory_proposals
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(MemoryScopeUsage {
            entries,
            pinned,
            pinned_chars,
            text_bytes,
            pending: nonnegative_u64(pending, "memory proposal")?,
        })
    }

    /// App-wide active memory archive usage (entries and UTF-8 text bytes).
    /// Aggregate counts only: no other project's entries are returned.
    pub fn memory_archive_usage(&self) -> Result<MemoryArchiveUsage, StoreError> {
        let conn = self.lock()?;
        let (entries, text_bytes) = memory_usage_total(&conn, None)?;
        Ok(MemoryArchiveUsage {
            entries,
            text_bytes,
        })
    }

    /// Inserts an entry after checking all archive and pinned budgets in the
    /// same transaction as the insert.
    pub fn insert_memory_entry_within_caps(
        &self,
        entry: &MemoryEntryRecord,
    ) -> Result<(), StoreError> {
        validate_entry_fields(entry)?;
        let tags = serde_json::to_string(&entry.tags)?;
        let content_hash =
            memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        enforce_memory_caps(&tx, entry, None)?;
        insert_memory_entry_row(&tx, entry, &tags, &content_hash)?;
        tx.commit()?;
        Ok(())
    }

    /// Updates an entry after checking budgets (excluding the old row) and an
    /// optional expected base hash, transactionally. Returns false when the
    /// target is missing or the expected hash is stale.
    pub fn update_memory_entry_within_caps(
        &self,
        entry: &MemoryEntryRecord,
        target: &MemoryTarget,
        expected_content_hash: Option<&str>,
    ) -> Result<bool, StoreError> {
        target.validate()?;
        validate_entry_fields(entry)?;
        let entry_target = target_for_parts(entry.scope, entry.project_root.as_deref())?;
        if entry_target != *target {
            return Err(StoreError::InvalidAgentData(
                "memory entry update target does not match the entry".to_owned(),
            ));
        }
        let tags = serde_json::to_string(&entry.tags)?;
        let content_hash =
            memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let Some(current_hash) = current_memory_hash(&tx, &entry.id, target)? else {
            return Ok(false);
        };
        if let Some(expected) = expected_content_hash
            && current_hash != expected
        {
            return Ok(false);
        }
        enforce_memory_caps(&tx, entry, Some(&entry.id))?;
        let updated = update_memory_entry_row(&tx, entry, target, &tags, &content_hash)?;
        tx.commit()?;
        Ok(updated > 0)
    }

    /// Pins/unpins an entry with the pinned character budget checked in the same
    /// transaction.
    pub fn set_memory_pinned_within_caps(
        &self,
        id: &str,
        target: &MemoryTarget,
        pinned: bool,
        updated_at_ms: i64,
    ) -> Result<bool, StoreError> {
        target.validate()?;
        if id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "memory entry id must not be empty".to_owned(),
            ));
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let content = tx
            .query_row(
                "SELECT content FROM memory_entries
                 WHERE id = ?1 AND scope = ?2
                   AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
                params![id, target.scope().as_str(), target.project_root()],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(content) = content else {
            return Ok(false);
        };
        if pinned {
            let (_entries, _pinned, pinned_chars, _text_bytes) =
                memory_usage_for_target(&tx, target, Some(id))?;
            let (_entries_limit, _bytes_limit, pinned_limit) = memory_target_limits(target);
            let new_chars = pinned_chars.saturating_add(content.chars().count() as u64);
            if new_chars > pinned_limit {
                return Err(StoreError::InvalidAgentData(format!(
                    "pinned memory budget reached for {}: {new_chars} of {pinned_limit} characters; unpin or shorten a pinned entry",
                    memory_target_label(target)
                )));
            }
        }
        let updated = tx.execute(
            "UPDATE memory_entries
             SET pinned = ?1, updated_at_ms = ?2
             WHERE id = ?3 AND scope = ?4
               AND ((?5 IS NULL AND project_root IS NULL) OR project_root = ?5)",
            params![
                pinned,
                updated_at_ms,
                id,
                target.scope().as_str(),
                target.project_root(),
            ],
        )?;
        tx.commit()?;
        Ok(updated > 0)
    }

    pub fn update_memory_entry(
        &self,
        entry: &MemoryEntryRecord,
        target: &MemoryTarget,
    ) -> Result<bool, StoreError> {
        target.validate()?;
        validate_entry_fields(entry)?;
        let entry_target = target_for_parts(entry.scope, entry.project_root.as_deref())?;
        if entry_target != *target {
            return Err(StoreError::InvalidAgentData(
                "memory entry update target does not match the entry".to_owned(),
            ));
        }
        let tags = serde_json::to_string(&entry.tags)?;
        let content_hash =
            memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE memory_entries
             SET category = ?1, title = ?2, content = ?3, tags = ?4, pinned = ?5,
                 content_hash = ?6, updated_at_ms = ?7
             WHERE id = ?8 AND scope = ?9
               AND ((?10 IS NULL AND project_root IS NULL) OR project_root = ?10)",
            params![
                entry.category.as_str(),
                &entry.title,
                &entry.content,
                &tags,
                entry.pinned,
                &content_hash,
                entry.updated_at_ms,
                &entry.id,
                target.scope().as_str(),
                target.project_root(),
            ],
        )?;
        Ok(updated > 0)
    }

    pub fn set_memory_pinned(
        &self,
        id: &str,
        target: &MemoryTarget,
        pinned: bool,
        updated_at_ms: i64,
    ) -> Result<bool, StoreError> {
        target.validate()?;
        if id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "memory entry id must not be empty".to_owned(),
            ));
        }
        let conn = self.lock()?;
        let updated = conn.execute(
            "UPDATE memory_entries
             SET pinned = ?1, updated_at_ms = ?2
             WHERE id = ?3 AND scope = ?4
               AND ((?5 IS NULL AND project_root IS NULL) OR project_root = ?5)",
            params![
                pinned,
                updated_at_ms,
                id,
                target.scope().as_str(),
                target.project_root(),
            ],
        )?;
        Ok(updated > 0)
    }

    pub fn delete_memory_entry(&self, id: &str, target: &MemoryTarget) -> Result<bool, StoreError> {
        target.validate()?;
        if id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "memory entry id must not be empty".to_owned(),
            ));
        }
        let conn = self.lock()?;
        let deleted = conn.execute(
            "DELETE FROM memory_entries
             WHERE id = ?1 AND scope = ?2
               AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
            params![id, target.scope().as_str(), target.project_root()],
        )?;
        Ok(deleted > 0)
    }

    /// FTS over active entries only. Pending proposals are not indexed. The
    /// caller decides when returned ids count as last-used (agent search and
    /// turn injection do; manager browsing does not).
    pub fn search_memory(
        &self,
        query: &str,
        target: &MemoryTarget,
        limit: usize,
    ) -> Result<Vec<MemoryEntryRecord>, StoreError> {
        self.search_memory_with_category(query, target, None, limit)
    }

    pub fn search_memory_with_category(
        &self,
        query: &str,
        target: &MemoryTarget,
        category: Option<MemoryCategory>,
        limit: usize,
    ) -> Result<Vec<MemoryEntryRecord>, StoreError> {
        target.validate()?;
        let limit = search_limit(limit);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let Some(match_query) = bounded_fts_query(query)? else {
            return Ok(Vec::new());
        };
        let sql = format!(
            "SELECT {MEMORY_ENTRY_COLUMNS}
             FROM memory_entries m
             JOIN memory_entries_fts ON memory_entries_fts.rowid = m.rowid
             WHERE memory_entries_fts MATCH ?1
               AND m.scope = ?2
               AND ((?3 IS NULL AND m.project_root IS NULL) OR m.project_root = ?3)
               AND (?4 IS NULL OR m.category = ?4)
             ORDER BY bm25(memory_entries_fts), m.updated_at_ms DESC, m.id ASC
             LIMIT ?5"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![
            &match_query,
            target.scope().as_str(),
            target.project_root(),
            category.map(|category| category.as_str()),
            limit_i64(limit)?,
        ])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            entries.push(memory_entry_from_row(row)?);
        }
        Ok(entries)
    }

    /// Updates last-used only for the supplied ids. UI browse/search paths must
    /// not call this; agent search and injection paths must.
    pub fn mark_memory_entries_last_used(
        &self,
        ids: &[String],
        used_at_ms: i64,
    ) -> Result<u64, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let mut seen = BTreeSet::new();
        let mut updated = 0_usize;
        for id in ids {
            if !seen.insert(id.as_str()) {
                continue;
            }
            updated += tx.execute(
                "UPDATE memory_entries
                 SET last_used_at_ms = CASE
                    WHEN last_used_at_ms IS NULL OR last_used_at_ms < ?1 THEN ?1
                    ELSE last_used_at_ms
                 END
                 WHERE id = ?2",
                params![used_at_ms, id],
            )?;
        }
        tx.commit()?;
        u64::try_from(updated)
            .map_err(|_| StoreError::Conversion("updated count exceeds u64".to_owned()))
    }

    pub fn memory_proposal(&self, id: &str) -> Result<Option<MemoryProposalRecord>, StoreError> {
        let conn = self.lock()?;
        let sql =
            format!("SELECT {MEMORY_PROPOSAL_COLUMNS} FROM memory_proposals p WHERE p.id = ?1");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![id])?;
        match rows.next()? {
            Some(row) => Ok(Some(memory_proposal_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn memory_proposals(
        &self,
        target: &MemoryTarget,
        limit: usize,
    ) -> Result<Vec<MemoryProposalRecord>, StoreError> {
        target.validate()?;
        let limit = limit_i64(limit)?;
        let sql = format!(
            "SELECT {MEMORY_PROPOSAL_COLUMNS}
             FROM memory_proposals p
             WHERE p.scope = ?1
               AND ((?2 IS NULL AND p.project_root IS NULL) OR p.project_root = ?2)
             ORDER BY p.created_at_ms ASC, p.id ASC
             LIMIT ?3"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![
            target.scope().as_str(),
            target.project_root(),
            limit
        ])?;
        let mut proposals = Vec::new();
        while let Some(row) = rows.next()? {
            proposals.push(memory_proposal_from_row(row)?);
        }
        Ok(proposals)
    }

    pub fn insert_memory_proposal(
        &self,
        proposal: &MemoryProposalRecord,
    ) -> Result<(), StoreError> {
        validate_proposal_shape(proposal)?;
        let tags = serde_json::to_string(&proposal.tags)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if proposal.action != MemoryProposalAction::Add {
            let target_id = proposal.target_id.as_deref().ok_or_else(|| {
                StoreError::InvalidAgentData(
                    "an update or remove proposal requires a target".to_owned(),
                )
            })?;
            let target = tx
                .query_row(
                    "SELECT scope, project_root, content_hash
                     FROM memory_entries WHERE id = ?1",
                    params![target_id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, Option<String>>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
                .ok_or_else(|| {
                    StoreError::InvalidAgentData("a memory proposal target must exist".to_owned())
                })?;
            if target.0 != proposal.scope.as_str()
                || target.1.as_deref() != proposal.project_root.as_deref()
            {
                return Err(StoreError::InvalidAgentData(
                    "a memory proposal target must match its scope and project".to_owned(),
                ));
            }
            if Some(target.2.as_str()) != proposal.base_hash.as_deref() {
                return Err(StoreError::InvalidAgentData(
                    "a memory proposal base hash is stale".to_owned(),
                ));
            }
        }
        let live: i64 = tx.query_row(
            "SELECT COUNT(*) FROM memory_proposals WHERE expires_at_ms > ?1",
            params![proposal.created_at_ms],
            |row| row.get(0),
        )?;
        let live = nonnegative_u64(live, "memory proposal")?;
        if live >= MEMORY_PENDING_MAX as u64 {
            return Err(StoreError::InvalidAgentData(format!(
                "memory pending proposal queue is full: {live} of {MEMORY_PENDING_MAX} pending; review or reject pending proposals before adding more"
            )));
        }
        tx.execute(
            "INSERT INTO memory_proposals (
                id, action, target_id, base_hash, scope, project_root, category,
                title, content, tags, pinned, origin, source_session_id, source_label,
                created_at_ms, expires_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                &proposal.id,
                proposal.action.as_str(),
                proposal.target_id.as_deref(),
                proposal.base_hash.as_deref(),
                proposal.scope.as_str(),
                proposal.project_root.as_deref(),
                proposal.category.map(MemoryCategory::as_str),
                proposal.title.as_deref(),
                proposal.content.as_deref(),
                &tags,
                proposal.pinned,
                proposal.origin.as_str(),
                proposal.source_session_id.as_deref(),
                proposal.source_label.as_deref(),
                proposal.created_at_ms,
                proposal.expires_at_ms,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_memory_proposal(
        &self,
        id: &str,
        target: &MemoryTarget,
    ) -> Result<bool, StoreError> {
        target.validate()?;
        if id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "memory proposal id must not be empty".to_owned(),
            ));
        }
        let conn = self.lock()?;
        let deleted = conn.execute(
            "DELETE FROM memory_proposals
             WHERE id = ?1 AND scope = ?2
               AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
            params![id, target.scope().as_str(), target.project_root()],
        )?;
        Ok(deleted > 0)
    }

    pub fn import_batch(&self, id: &str) -> Result<Option<MemoryImportBatchRecord>, StoreError> {
        let conn = self.lock()?;
        let sql = format!("SELECT {IMPORT_BATCH_COLUMNS} FROM import_batches b WHERE b.id = ?1");
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![id])?;
        match rows.next()? {
            Some(row) => Ok(Some(import_batch_from_row(row)?)),
            None => Ok(None),
        }
    }

    pub fn import_batches(&self, limit: usize) -> Result<Vec<MemoryImportBatchRecord>, StoreError> {
        let limit = limit_i64(limit)?;
        let sql = format!(
            "SELECT {IMPORT_BATCH_COLUMNS}
             FROM import_batches b
             ORDER BY b.imported_at_ms DESC, b.id ASC
             LIMIT ?1"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![limit])?;
        let mut batches = Vec::new();
        while let Some(row) = rows.next()? {
            batches.push(import_batch_from_row(row)?);
        }
        Ok(batches)
    }

    pub fn import_batch_items(
        &self,
        batch_id: &str,
    ) -> Result<Vec<MemoryImportBatchItemRecord>, StoreError> {
        let sql = format!(
            "SELECT {IMPORT_BATCH_ITEM_COLUMNS}
             FROM import_batch_items i
             WHERE i.batch_id = ?1
             ORDER BY i.entry_id ASC"
        );
        let conn = self.lock()?;
        let mut statement = conn.prepare(&sql)?;
        let mut rows = statement.query(params![batch_id])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            items.push(import_batch_item_from_row(row)?);
        }
        Ok(items)
    }

    pub fn insert_import_batch(
        &self,
        batch: &MemoryImportBatchRecord,
        items: &[MemoryImportBatchItemRecord],
    ) -> Result<(), StoreError> {
        validate_batch(batch, items)?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        insert_import_batch_row(&tx, batch)?;
        for item in items {
            insert_import_batch_item_row(&tx, item)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Applies one import in a single transaction: the batch row, its items,
    /// all new entries and an optional profile replacement are committed
    /// together. Expired batches are swept first; a 101st live batch is refused
    /// with counts and no live batch is evicted. Any validation or SQL failure
    /// (for example a late per-entry budget conflict or a duplicate entry id)
    /// rolls the whole import back, including FTS trigger writes and the
    /// profile change. `batch.entry_count` must equal `items.len()` and
    /// `entries.len()`, and every item must describe its entry's initial state.
    pub fn apply_memory_import(
        &self,
        batch: &MemoryImportBatchRecord,
        items: &[MemoryImportBatchItemRecord],
        entries: &[MemoryEntryRecord],
        profile_content: Option<&str>,
    ) -> Result<MemoryImportApplyReport, StoreError> {
        validate_batch(batch, items)?;
        if batch.status != MemoryImportBatchStatus::Applied {
            return Err(StoreError::InvalidAgentData(
                "a new import batch must be applied".to_owned(),
            ));
        }
        if entries.len() != items.len() {
            return Err(StoreError::InvalidAgentData(
                "import batch entry count must match its items".to_owned(),
            ));
        }
        if let Some(content) = profile_content {
            validate_profile_content(content)?;
            if !batch.profile_replaced {
                return Err(StoreError::InvalidAgentData(
                    "import profile content requires a profile replacement batch".to_owned(),
                ));
            }
            let expected = batch.profile_post_hash.as_deref().ok_or_else(|| {
                StoreError::InvalidAgentData(
                    "import profile replacement requires a post-import hash".to_owned(),
                )
            })?;
            if profile_content_hash(content) != expected {
                return Err(StoreError::InvalidAgentData(
                    "import profile post hash does not match its content".to_owned(),
                ));
            }
        } else if batch.profile_replaced {
            return Err(StoreError::InvalidAgentData(
                "import profile replacement requires the new profile content".to_owned(),
            ));
        }
        let mut by_id = HashMap::<&str, &MemoryEntryRecord>::new();
        for entry in entries {
            validate_entry_fields(entry)?;
            if entry.origin != MemoryOrigin::Import {
                return Err(StoreError::InvalidAgentData(
                    "an imported memory entry must have import origin".to_owned(),
                ));
            }
            if entry.import_batch_id.as_deref() != Some(batch.id.as_str()) {
                return Err(StoreError::InvalidAgentData(
                    "an imported memory entry must belong to its batch".to_owned(),
                ));
            }
            if entry.content_hash
                != memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags)
            {
                return Err(StoreError::InvalidAgentData(
                    "an imported memory entry content hash does not match its content".to_owned(),
                ));
            }
            if by_id.insert(entry.id.as_str(), entry).is_some() {
                return Err(StoreError::InvalidAgentData(
                    "import batch entry ids must be unique".to_owned(),
                ));
            }
        }
        for item in items {
            let entry = by_id.get(item.entry_id.as_str()).ok_or_else(|| {
                StoreError::InvalidAgentData(
                    "an import batch item must describe an imported entry".to_owned(),
                )
            })?;
            if item.scope != entry.scope
                || item.project_root != entry.project_root
                || item.title != entry.title
                || item.initial_content_hash != entry.content_hash
                || item.initial_updated_at_ms != entry.updated_at_ms
                || item.initial_pinned != entry.pinned
            {
                return Err(StoreError::InvalidAgentData(
                    "an import batch item must match its entry's initial state".to_owned(),
                ));
            }
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if batch.profile_replaced {
            let current: Option<String> = tx
                .query_row(
                    "SELECT content FROM agent_profile WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            if current.as_deref() != batch.previous_profile_content.as_deref() {
                return Err(StoreError::InvalidAgentData(
                    "the agent profile changed before the import could be applied".to_owned(),
                ));
            }
        }
        let expired = tx.execute(
            "DELETE FROM import_batches WHERE expires_at_ms <= ?1",
            params![batch.imported_at_ms],
        )?;
        let live: i64 =
            tx.query_row("SELECT COUNT(*) FROM import_batches", [], |row| row.get(0))?;
        let limit = i64::try_from(MEMORY_IMPORT_LIVE_BATCH_MAX)
            .map_err(|_| StoreError::Conversion("import batch limit exceeds i64".to_owned()))?;
        if live >= limit {
            // Keep the expired-batch sweep; no live batch is touched and no
            // batch is evicted to make room for this one.
            tx.commit()?;
            return Err(StoreError::InvalidAgentData(format!(
                "import batch cap reached: {live} live import batches of {limit}; undo an import or wait for expiry before importing again"
            )));
        }
        insert_import_batch_row(&tx, batch)?;
        if let Some(content) = profile_content {
            tx.execute(
                "INSERT INTO agent_profile (id, content, content_hash, updated_at_ms)
                 VALUES (1, ?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET
                    content = excluded.content,
                    content_hash = excluded.content_hash,
                    updated_at_ms = excluded.updated_at_ms",
                params![content, profile_content_hash(content), batch.imported_at_ms,],
            )?;
        }
        for entry in entries {
            enforce_memory_caps(&tx, entry, None)?;
            let tags = serde_json::to_string(&entry.tags)?;
            let content_hash =
                memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
            insert_memory_entry_row(&tx, entry, &tags, &content_hash)?;
        }
        for item in items {
            insert_import_batch_item_row(&tx, item)?;
        }
        tx.commit()?;
        Ok(MemoryImportApplyReport {
            batch_id: batch.id.clone(),
            entries: u64::try_from(entries.len())
                .map_err(|_| StoreError::Conversion("import entry count exceeds u64".to_owned()))?,
            items: u64::try_from(items.len())
                .map_err(|_| StoreError::Conversion("import item count exceeds u64".to_owned()))?,
            profile_replaced: profile_content.is_some(),
            expired_batches_swept: rows_to_u64(expired)?,
        })
    }

    pub fn delete_import_batch(&self, id: &str) -> Result<bool, StoreError> {
        let conn = self.lock()?;
        let deleted = conn.execute("DELETE FROM import_batches WHERE id = ?1", params![id])?;
        Ok(deleted > 0)
    }

    /// Undoes one applied import transactionally. Only entries whose content
    /// hash and pin state still match the batch item are removed; changed,
    /// deleted or pin-changed entries are reported as conflicts and left
    /// alone. The previous profile is restored only when the current profile
    /// still matches the post-import hash. The profile snapshot is dropped on
    /// restore or conflict, items for removed entries are removed, and a batch
    /// left with no items is deleted. Project-scoped items must belong to the
    /// supplied current project root; anything else is refused before any
    /// change, so an undo cannot touch another project's memory.
    pub fn undo_memory_import(
        &self,
        batch_id: &str,
        allowed_project_root: Option<&str>,
        now_ms: i64,
    ) -> Result<MemoryImportUndoOutcome, StoreError> {
        if batch_id.is_empty() {
            return Err(StoreError::InvalidAgentData(
                "import batch id must not be empty".to_owned(),
            ));
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let batch = import_batch_by_id(&tx, batch_id)?.ok_or_else(|| {
            StoreError::InvalidAgentData("the import batch was not found".to_owned())
        })?;
        if batch.expires_at_ms <= now_ms {
            return Err(StoreError::InvalidAgentData(
                "the import batch has expired and can no longer be undone".to_owned(),
            ));
        }
        let items = import_batch_items_by_batch(&tx, batch_id)?;
        for item in &items {
            if item.scope == MemoryScope::Project
                && allowed_project_root != item.project_root.as_deref()
            {
                return Err(StoreError::InvalidAgentData(
                    "the import batch is not in the current memory view".to_owned(),
                ));
            }
        }
        let mut entries_removed = 0u64;
        let mut entries_changed = 0u64;
        let mut entries_deleted = 0u64;
        let mut entries_pin_changed = 0u64;
        let mut items_removed = 0u64;
        let mut conflicts = Vec::new();
        let mut profile_restored = false;
        let mut profile_cleared = false;
        let mut profile_conflict = false;
        let profile_snapshot_dropped = batch.profile_replaced;
        if batch.profile_replaced {
            let current: Option<String> = tx
                .query_row(
                    "SELECT content FROM agent_profile WHERE id = 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            let current_hash = current.as_deref().map(profile_content_hash);
            if current_hash.as_deref() == batch.profile_post_hash.as_deref() {
                match batch.previous_profile_content.as_deref() {
                    Some(previous) => {
                        validate_profile_content(previous)?;
                        tx.execute(
                            "INSERT INTO agent_profile (id, content, content_hash, updated_at_ms)
                             VALUES (1, ?1, ?2, ?3)
                             ON CONFLICT(id) DO UPDATE SET
                                content = excluded.content,
                                content_hash = excluded.content_hash,
                                updated_at_ms = excluded.updated_at_ms",
                            params![previous, profile_content_hash(previous), now_ms],
                        )?;
                        profile_restored = true;
                    }
                    None => {
                        tx.execute("DELETE FROM agent_profile", [])?;
                        profile_restored = true;
                        profile_cleared = true;
                    }
                }
            } else {
                profile_conflict = true;
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::Profile,
                    entry_id: None,
                    title: None,
                });
            }
        }
        for item in &items {
            let Some(entry) = memory_entry_by_id(&tx, &item.entry_id)? else {
                entries_deleted = entries_deleted.saturating_add(1);
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::Deleted,
                    entry_id: Some(item.entry_id.clone()),
                    title: Some(item.title.clone()),
                });
                continue;
            };
            if entry.scope != item.scope || entry.project_root != item.project_root {
                entries_changed = entries_changed.saturating_add(1);
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::Changed,
                    entry_id: Some(item.entry_id.clone()),
                    title: Some(item.title.clone()),
                });
                continue;
            }
            let hash =
                memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
            if hash != item.initial_content_hash {
                entries_changed = entries_changed.saturating_add(1);
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::Changed,
                    entry_id: Some(item.entry_id.clone()),
                    title: Some(item.title.clone()),
                });
                continue;
            }
            if entry.pinned != item.initial_pinned {
                entries_pin_changed = entries_pin_changed.saturating_add(1);
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::PinChanged,
                    entry_id: Some(item.entry_id.clone()),
                    title: Some(item.title.clone()),
                });
                continue;
            }
            let deleted = tx.execute(
                "DELETE FROM memory_entries
                 WHERE id = ?1 AND scope = ?2
                   AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
                params![
                    &item.entry_id,
                    item.scope.as_str(),
                    item.project_root.as_deref()
                ],
            )?;
            if deleted == 0 {
                entries_deleted = entries_deleted.saturating_add(1);
                conflicts.push(MemoryImportUndoConflict {
                    kind: MemoryImportUndoConflictKind::Deleted,
                    entry_id: Some(item.entry_id.clone()),
                    title: Some(item.title.clone()),
                });
                continue;
            }
            entries_removed = entries_removed.saturating_add(1);
            let removed_items = tx.execute(
                "DELETE FROM import_batch_items WHERE batch_id = ?1 AND entry_id = ?2",
                params![batch_id, &item.entry_id],
            )?;
            items_removed = items_removed.saturating_add(rows_to_u64(removed_items)?);
        }
        let remaining: i64 = tx.query_row(
            "SELECT COUNT(*) FROM import_batch_items WHERE batch_id = ?1",
            params![batch_id],
            |row| row.get(0),
        )?;
        tx.execute(
            "UPDATE import_batches
             SET previous_profile_content = NULL,
                 profile_replaced = 0,
                 profile_post_hash = NULL,
                 entry_count = ?1
             WHERE id = ?2",
            params![remaining, batch_id],
        )?;
        let mut batch_deleted = false;
        if remaining == 0 {
            let deleted = tx.execute(
                "DELETE FROM import_batches WHERE id = ?1",
                params![batch_id],
            )?;
            batch_deleted = deleted > 0;
        }
        tx.commit()?;
        Ok(MemoryImportUndoOutcome {
            batch_id: batch_id.to_owned(),
            entries_removed,
            entries_changed,
            entries_deleted,
            entries_pin_changed,
            profile_restored,
            profile_cleared,
            profile_conflict,
            profile_snapshot_dropped,
            items_removed,
            items_remaining: nonnegative_u64(remaining, "remaining import batch item")?,
            batch_deleted,
            conflicts,
        })
    }

    /// Clears one scope (global or the supplied project) transactionally:
    /// active entries and their FTS rows, pending proposals for that scope, and
    /// the import-batch items/effects for the removed entries. Batches retain a
    /// profile-replacement snapshot; otherwise batches with no remaining items
    /// or profile effect are removed. The profile and other scopes are untouched.
    pub fn clear_memory_target(
        &self,
        target: &MemoryTarget,
    ) -> Result<MemoryTargetClearReport, StoreError> {
        target.validate()?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let entries: i64 = tx.query_row(
            "SELECT COUNT(*) FROM memory_entries
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
            |row| row.get(0),
        )?;
        let proposals: i64 = tx.query_row(
            "SELECT COUNT(*) FROM memory_proposals
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
            |row| row.get(0),
        )?;
        let items: i64 = tx.query_row(
            "SELECT COUNT(*) FROM import_batch_items
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
            |row| row.get(0),
        )?;
        tx.execute(
            "DELETE FROM import_batch_items
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
        )?;
        tx.execute(
            "DELETE FROM memory_entries
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
        )?;
        tx.execute(
            "DELETE FROM memory_proposals
             WHERE scope = ?1
               AND ((?2 IS NULL AND project_root IS NULL) OR project_root = ?2)",
            params![target.scope().as_str(), target.project_root()],
        )?;
        tx.execute(
            "UPDATE import_batches
             SET entry_count = (
                SELECT COUNT(*) FROM import_batch_items i
                WHERE i.batch_id = import_batches.id
             )",
            [],
        )?;
        let batches = tx.execute(
            "DELETE FROM import_batches
             WHERE entry_count = 0
               AND (profile_replaced = 0 OR status = 'undone')",
            [],
        )?;
        tx.commit()?;
        Ok(MemoryTargetClearReport {
            entries: nonnegative_u64(entries, "cleared memory entry")?,
            proposals: nonnegative_u64(proposals, "cleared memory proposal")?,
            import_batch_items: nonnegative_u64(items, "cleared import batch item")?,
            import_batches: u64::try_from(batches).map_err(|_| {
                StoreError::Conversion("import batch delete count exceeds u64".to_owned())
            })?,
        })
    }

    /// Applies an approved memory proposal transactionally. Add/update require
    /// the fully constructed replacement entry; remove requires no entry. The
    /// target entry's current content hash is checked against the proposal's
    /// base hash inside the transaction, and budgets are rechecked for add and
    /// update. Stale or missing targets leave the proposal pending.
    pub fn apply_memory_proposal(
        &self,
        proposal_id: &str,
        target: &MemoryTarget,
        entry: Option<&MemoryEntryRecord>,
    ) -> Result<(), StoreError> {
        target.validate()?;
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let proposal = memory_proposal_by_id(&tx, proposal_id)?.ok_or_else(|| {
            StoreError::InvalidAgentData("a memory proposal must exist".to_owned())
        })?;
        let proposal_target = target_for_parts(proposal.scope, proposal.project_root.as_deref())?;
        if proposal_target != *target {
            return Err(StoreError::InvalidAgentData(
                "a memory proposal must match its scope and project".to_owned(),
            ));
        }
        match proposal.action {
            MemoryProposalAction::Add => {
                let entry = entry.ok_or_else(|| {
                    StoreError::InvalidAgentData(
                        "an approved add proposal requires the new memory entry".to_owned(),
                    )
                })?;
                validate_entry_fields(entry)?;
                if target_for_parts(entry.scope, entry.project_root.as_deref())? != *target {
                    return Err(StoreError::InvalidAgentData(
                        "an approved add proposal entry must match its target".to_owned(),
                    ));
                }
                let tags = serde_json::to_string(&entry.tags)?;
                let content_hash =
                    memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
                enforce_memory_caps(&tx, entry, None)?;
                insert_memory_entry_row(&tx, entry, &tags, &content_hash)?;
            }
            MemoryProposalAction::Update => {
                let entry = entry.ok_or_else(|| {
                    StoreError::InvalidAgentData(
                        "an approved update proposal requires the replacement entry".to_owned(),
                    )
                })?;
                validate_entry_fields(entry)?;
                if target_for_parts(entry.scope, entry.project_root.as_deref())? != *target {
                    return Err(StoreError::InvalidAgentData(
                        "an approved update proposal entry must match its target".to_owned(),
                    ));
                }
                if proposal.target_id.as_deref() != Some(entry.id.as_str()) {
                    return Err(StoreError::InvalidAgentData(
                        "an approved update proposal entry must match its target id".to_owned(),
                    ));
                }
                let current = current_memory_hash(&tx, &entry.id, target)?.ok_or_else(|| {
                    StoreError::InvalidAgentData(
                        "a memory proposal target no longer exists".to_owned(),
                    )
                })?;
                if proposal.base_hash.as_deref() != Some(current.as_str()) {
                    return Err(StoreError::InvalidAgentData(
                        "a memory proposal base hash is stale".to_owned(),
                    ));
                }
                let tags = serde_json::to_string(&entry.tags)?;
                let content_hash =
                    memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
                enforce_memory_caps(&tx, entry, Some(&entry.id))?;
                update_memory_entry_row(&tx, entry, target, &tags, &content_hash)?;
            }
            MemoryProposalAction::Remove => {
                if entry.is_some() {
                    return Err(StoreError::InvalidAgentData(
                        "an approved remove proposal cannot carry entry fields".to_owned(),
                    ));
                }
                let target_id = proposal.target_id.as_deref().ok_or_else(|| {
                    StoreError::InvalidAgentData(
                        "an approved remove proposal requires a target".to_owned(),
                    )
                })?;
                let current = current_memory_hash(&tx, target_id, target)?.ok_or_else(|| {
                    StoreError::InvalidAgentData(
                        "a memory proposal target no longer exists".to_owned(),
                    )
                })?;
                if proposal.base_hash.as_deref() != Some(current.as_str()) {
                    return Err(StoreError::InvalidAgentData(
                        "a memory proposal base hash is stale".to_owned(),
                    ));
                }
                tx.execute(
                    "DELETE FROM memory_entries
                     WHERE id = ?1 AND scope = ?2
                       AND ((?3 IS NULL AND project_root IS NULL) OR project_root = ?3)",
                    params![target_id, target.scope().as_str(), target.project_root(),],
                )?;
            }
        }
        tx.execute(
            "DELETE FROM memory_proposals WHERE id = ?1",
            params![proposal_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Deletes expired proposals and import batches (with their items and
    /// profile snapshots). Active entries carry no expiry and are kept; an
    /// entry's import-batch link becomes NULL when its batch is removed.
    /// Staging directories are a private file concern outside the Store.
    pub fn sweep_agent_data(&self, now_ms: i64) -> Result<AgentSweepReport, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let expired_items = tx.query_row(
            "SELECT COUNT(*) FROM import_batch_items
             WHERE batch_id IN (
                SELECT id FROM import_batches WHERE expires_at_ms <= ?1
             )",
            params![now_ms],
            |row| row.get::<_, i64>(0),
        )?;
        let expired_batches = tx.execute(
            "DELETE FROM import_batches WHERE expires_at_ms <= ?1",
            params![now_ms],
        )?;
        let expired_proposals = tx.execute(
            "DELETE FROM memory_proposals WHERE expires_at_ms <= ?1",
            params![now_ms],
        )?;
        tx.commit()?;
        Ok(AgentSweepReport {
            proposals: rows_to_u64(expired_proposals)?,
            import_batches: rows_to_u64(expired_batches)?,
            import_batch_items: u64::try_from(expired_items.max(0))
                .map_err(|_| StoreError::Conversion("negative import item count".to_owned()))?,
        })
    }

    pub fn agent_data_usage(&self) -> Result<AgentDataUsage, StoreError> {
        let conn = self.lock()?;
        Ok(AgentDataUsage {
            actions: count(&conn, "SELECT COUNT(*) FROM actions")?,
            steps: count(&conn, "SELECT COUNT(*) FROM steps")?,
            payloads: count(&conn, "SELECT COUNT(*) FROM payloads")?,
            run_sessions: count(&conn, "SELECT COUNT(*) FROM run_sessions")?,
            answers: count(&conn, "SELECT COUNT(*) FROM ai_answers")?,
            agent_sessions: count(&conn, "SELECT COUNT(*) FROM agent_sessions")?,
            agent_messages: count(&conn, "SELECT COUNT(*) FROM agent_messages")?,
            agent_file_changes: count(&conn, "SELECT COUNT(*) FROM agent_file_changes")?,
            memory_profiles: count(&conn, "SELECT COUNT(*) FROM agent_profile")?,
            memory_entries: count(&conn, "SELECT COUNT(*) FROM memory_entries")?,
            memory_proposals: count(&conn, "SELECT COUNT(*) FROM memory_proposals")?,
            import_batches: count(&conn, "SELECT COUNT(*) FROM import_batches")?,
            import_batch_items: count(&conn, "SELECT COUNT(*) FROM import_batch_items")?,
            memory_index_rows: count(&conn, "SELECT COUNT(*) FROM memory_entries")?,
            session_index_rows: count(
                &conn,
                "SELECT COUNT(*) FROM agent_messages
                 WHERE role IN ('user', 'assistant')",
            )?,
            skill_preferences: count(&conn, "SELECT COUNT(*) FROM skill_preferences")?,
            skill_pins: count(
                &conn,
                "SELECT COUNT(*) FROM skill_preferences
                 WHERE scope <> 'bundled' AND pinned_at_ms IS NOT NULL",
            )?,
            skill_roots: count(&conn, "SELECT COUNT(*) FROM skill_roots")?,
            staged_previews: 0,
            staged_tokens: 0,
        })
    }

    /// Administrative all-project memory wipe. Removes the profile, active
    /// entries and their FTS rows, pending proposals, import batches and their
    /// items. Sessions, evidence, skill preferences/roots, settings, exports and
    /// the file-layer staging namespaces are not touched.
    pub fn wipe_agent_memory(&self) -> Result<AgentDeleteCounts, StoreError> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let counts = AgentDeleteCounts {
            memory_profiles: Some(count(&tx, "SELECT COUNT(*) FROM agent_profile")?),
            memory_entries: Some(count(&tx, "SELECT COUNT(*) FROM memory_entries")?),
            memory_proposals: Some(count(&tx, "SELECT COUNT(*) FROM memory_proposals")?),
            import_batches: Some(count(&tx, "SELECT COUNT(*) FROM import_batches")?),
            import_batch_items: Some(count(&tx, "SELECT COUNT(*) FROM import_batch_items")?),
            memory_index_rows: Some(count(&tx, "SELECT COUNT(*) FROM memory_entries")?),
            ..AgentDeleteCounts::default()
        };
        tx.execute("DELETE FROM memory_proposals", [])?;
        tx.execute("DELETE FROM memory_entries", [])?;
        tx.execute("DELETE FROM import_batches", [])?;
        tx.execute("DELETE FROM agent_profile", [])?;
        tx.commit()?;
        Ok(counts)
    }

    /// Apply provider-assembly metadata changes (including skill/context drops)
    /// in one transaction. The metadata contains evidence only, never raw
    /// phase-5 provider text.
    pub fn update_agent_message_metadata(
        &self,
        session_id: &str,
        updates: &[(String, Value)],
    ) -> Result<(), StoreError> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (message_id, metadata) in updates {
            tx.execute(
                "UPDATE agent_messages SET metadata = ?1 WHERE id = ?2 AND session_id = ?3",
                params![metadata.to_string(), message_id, session_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn rows_to_u64(rows: usize) -> Result<u64, StoreError> {
    u64::try_from(rows).map_err(|_| StoreError::Conversion("row count exceeds u64".to_owned()))
}
