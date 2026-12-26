//! Global profile and memory service for agent data.
//!
//! The service owns value-free pre-store scanning, display redaction, review,
//! budgets, deletion and the lazy sweeper. Project memory is always addressed
//! through a [`MemoryTarget`] carrying the canonical current project root; a
//! by-id operation resolves the entry/proposal first and then authorizes its
//! target against the targets the caller supplied (global plus the current
//! project), never by trusting an id alone.
//!
//! Manager list/search paths never update `last_used_at_ms`. The separate
//! agent search and turn-injection paths update it for the ids they return or
//! inject.

use crate::engine::Engine;
use crate::error::EngineError;
use engine_domain::RedactionState;
use engine_evidence::redact_text;
use engine_secrets::{redact_text as redact_secret_text, scan_text};
use engine_store::{
    AGENT_PROFILE_MAX_CHARS, AgentProfileRecord, MEMORY_ARCHIVE_GLOBAL_BYTES,
    MEMORY_ARCHIVE_GLOBAL_ENTRIES, MEMORY_ARCHIVE_PROJECT_BYTES, MEMORY_ARCHIVE_PROJECT_ENTRIES,
    MEMORY_PENDING_MAX, MEMORY_PINNED_GLOBAL_MAX_CHARS, MEMORY_PINNED_PROJECT_MAX_CHARS,
    MEMORY_SEARCH_LIMIT_MAX, MemoryCategory, MemoryEntryRecord, MemoryOrigin, MemoryProposalAction,
    MemoryProposalRecord, MemoryScope, MemoryScopeUsage, MemoryTarget, Store, StoreError,
    memory_content_hash,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Maximum number of entries the manager list command returns for the current
/// view (the global archive maximum plus the project archive maximum).
const MEMORY_LIST_LIMIT_MAX: usize =
    MEMORY_ARCHIVE_GLOBAL_ENTRIES as usize + MEMORY_ARCHIVE_PROJECT_ENTRIES as usize;
#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("secret scan blocked memory storage: {0}; remove or replace the value before saving")]
    Secret(String),
    #[error("secret scan failed and memory was not changed: {0}")]
    Scanner(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(
        "a memory operation that deletes or reviews memory is not allowed while an agent turn is running; stop the agent turn first"
    )]
    ActiveTurn,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn scan_field(path: &str, text: &str) -> Result<(), MemoryError> {
    match scan_text(Some(path), text) {
        Ok(findings) if findings.is_empty() => Ok(()),
        Ok(findings) => {
            let mut details = findings
                .iter()
                .take(4)
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            if findings.len() > 4 {
                details.push_str(&format!(" (and {} more)", findings.len() - 4));
            }
            Err(MemoryError::Secret(details))
        }
        Err(error) => Err(MemoryError::Scanner(error.to_string())),
    }
}

fn scan_memory_fields(title: &str, content: &str, tags: &[String]) -> Result<(), MemoryError> {
    scan_field("memory.title", title)?;
    scan_field("memory.content", content)?;
    for (index, tag) in tags.iter().enumerate() {
        scan_field(&format!("memory.tags[{index}]"), tag)?;
    }
    Ok(())
}

fn scan_source_fields(
    source_session_id: Option<&str>,
    source_label: Option<&str>,
) -> Result<(), MemoryError> {
    if let Some(id) = source_session_id {
        scan_field("memory.sourceSessionId", id)?;
    }
    if let Some(label) = source_label {
        scan_field("memory.sourceLabel", label)?;
    }
    Ok(())
}

fn redact_text_if_needed(text: &str, changed: &mut bool) -> String {
    let (redacted, state) = redact_text(text);
    if state != RedactionState::Clean {
        *changed = true;
    }
    redacted
}

fn display_redact_entry(entry: &MemoryEntryRecord) -> (MemoryEntryRecord, bool) {
    let mut redacted = false;
    let mut display = entry.clone();
    display.title = redact_text_if_needed(&entry.title, &mut redacted);
    display.content = redact_text_if_needed(&entry.content, &mut redacted);
    display.tags = entry
        .tags
        .iter()
        .map(|tag| redact_text_if_needed(tag, &mut redacted))
        .collect();
    display.source_label = entry
        .source_label
        .as_deref()
        .map(|label| redact_text_if_needed(label, &mut redacted));
    (display, redacted)
}

fn agent_redact_entry(entry: &MemoryEntryRecord) -> Result<(MemoryEntryRecord, bool), MemoryError> {
    let mut display = entry.clone();
    let mut redacted = false;
    let mut redact = |text: &str, path: &str| -> Result<String, MemoryError> {
        match engine_secrets::redact_text(text) {
            Ok(copy) => {
                if copy.count > 0 {
                    redacted = true;
                }
                Ok(copy.text)
            }
            Err(error) => Err(MemoryError::Scanner(format!(
                "secret scanner failed while redacting {path}: {error}"
            ))),
        }
    };
    display.title = redact(&entry.title, "memory.title")?;
    display.content = redact(&entry.content, "memory.content")?;
    display.tags = entry
        .tags
        .iter()
        .enumerate()
        .map(|(index, tag)| redact(tag, &format!("memory.tags[{index}]")))
        .collect::<Result<Vec<_>, _>>()?;
    display.source_label = entry
        .source_label
        .as_deref()
        .map(|label| redact(label, "memory.sourceLabel"))
        .transpose()?;
    Ok((display, redacted))
}

fn target_of_entry(entry: &MemoryEntryRecord) -> MemoryTarget {
    match entry.scope {
        MemoryScope::Global => MemoryTarget::global(),
        MemoryScope::Project => {
            MemoryTarget::project(entry.project_root.clone().unwrap_or_default())
        }
    }
}

fn target_of_proposal(proposal: &MemoryProposalRecord) -> MemoryTarget {
    match proposal.scope {
        MemoryScope::Global => MemoryTarget::global(),
        MemoryScope::Project => {
            MemoryTarget::project(proposal.project_root.clone().unwrap_or_default())
        }
    }
}

fn normalize_targets(targets: &[MemoryTarget]) -> Result<Vec<MemoryTarget>, MemoryError> {
    let mut unique = Vec::new();
    for target in targets {
        target.validate()?;
        if !unique.contains(target) {
            unique.push(target.clone());
        }
    }
    if unique.is_empty() {
        return Err(MemoryError::Invalid(
            "a memory operation requires at least one target".to_owned(),
        ));
    }
    Ok(unique)
}

fn allowed_targets(project_root: Option<&str>) -> Result<Vec<MemoryTarget>, MemoryError> {
    let mut targets = vec![MemoryTarget::global()];
    if let Some(root) = project_root {
        let target = MemoryTarget::project(root);
        target.validate()?;
        targets.push(target);
    }
    Ok(targets)
}

fn project_target(project_root: Option<&str>) -> Result<MemoryTarget, MemoryError> {
    let root = project_root.ok_or_else(|| {
        MemoryError::Invalid("project memory requires an open project".to_owned())
    })?;
    let target = MemoryTarget::project(root);
    target.validate()?;
    Ok(target)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryInput {
    pub scope: MemoryScope,
    pub category: MemoryCategory,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPatch {
    pub id: String,
    /// Optional optimistic-concurrency base hash from the manager's loaded
    /// entry. The Store rechecks it in the update transaction.
    #[serde(default)]
    pub expected_content_hash: Option<String>,
    #[serde(default)]
    pub category: Option<MemoryCategory>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryReviewAction {
    Approve,
    Reject,
}

/// Review decision for one pending proposal. The optional fields are the
/// user's final edits and override the proposed fields on approval; they must
/// be absent for a remove proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReviewDecision {
    pub proposal_id: String,
    pub action: MemoryReviewAction,
    #[serde(default)]
    pub category: Option<MemoryCategory>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub content: Option<String>,
    #[serde(default)]
    pub tags: Option<Vec<String>>,
    #[serde(default)]
    pub pinned: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryClear {
    Profile,
    Global,
    Project,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntryView {
    #[serde(flatten)]
    pub entry: MemoryEntryRecord,
    /// `None` when the entry has no source session; otherwise whether that
    /// session still exists. The source id/label stay after session deletion.
    pub source_session_available: Option<bool>,
    /// True when a manager/search display copy was redacted.
    pub redacted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryScopeOverview {
    pub entries: u64,
    pub entries_limit: u64,
    pub text_bytes: u64,
    pub text_bytes_limit: u64,
    pub pinned: u64,
    pub pinned_chars: u64,
    pub pinned_chars_limit: u64,
    pub pending: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryOverview {
    pub profile_chars: u64,
    pub profile_limit_chars: u64,
    pub pending: u64,
    pub pending_limit: u64,
    pub global: MemoryScopeOverview,
    pub project: Option<MemoryScopeOverview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReviewOutcome {
    pub proposal_id: String,
    pub decision: MemoryReviewAction,
    pub proposal_action: MemoryProposalAction,
    pub entry_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryDeleteReport {
    pub id: String,
    pub removed: bool,
    pub proposals_removed: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryClearReport {
    pub scope: MemoryClear,
    pub entries: u64,
    pub proposals: u64,
    pub import_batch_items: u64,
    pub import_batches: u64,
    pub profile_cleared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySweepReport {
    pub proposals: u64,
    pub import_batches: u64,
    pub import_batch_items: u64,
    pub staged_previews: u64,
}

#[derive(Clone)]
pub struct MemoryService {
    store: Arc<Store>,
    data_dir: PathBuf,
}

impl MemoryService {
    pub fn new(store: Arc<Store>, data_dir: impl Into<PathBuf>) -> Self {
        Self {
            store,
            data_dir: data_dir.into(),
        }
    }

    pub fn profile(&self) -> Result<Option<AgentProfileRecord>, MemoryError> {
        Ok(self.store.agent_profile()?)
    }

    /// Redacted profile copy for agent injection. The stored profile and its
    /// content hash remain unchanged; scanner failures fail closed.
    pub fn profile_for_injection(&self) -> Result<Option<AgentProfileRecord>, MemoryError> {
        let Some(profile) = self.profile()? else {
            return Ok(None);
        };
        match redact_secret_text(&profile.content) {
            Ok(copy) => {
                let mut redacted = profile;
                redacted.content = copy.text;
                Ok(Some(redacted))
            }
            Err(error) => Err(MemoryError::Scanner(format!(
                "secret scanner failed while redacting agent.profile: {error}"
            ))),
        }
    }

    /// Replaces the profile after scanning it. An empty string clears the
    /// profile and drops prior-profile import-batch copies, matching
    /// `memory_clear` for the profile scope.
    pub fn set_profile(
        &self,
        content: &str,
        updated_at_ms: i64,
    ) -> Result<Option<AgentProfileRecord>, MemoryError> {
        if content.is_empty() {
            self.store.clear_agent_profile()?;
            return Ok(None);
        }
        scan_field("agent.profile", content)?;
        Ok(Some(self.store.set_agent_profile(content, updated_at_ms)?))
    }

    fn entry_view(
        &self,
        entry: MemoryEntryRecord,
        redacted: bool,
    ) -> Result<MemoryEntryView, MemoryError> {
        let source_session_available = match entry.source_session_id.as_deref() {
            Some(id) => Some(self.store.agent_session(id)?.is_some()),
            None => None,
        };
        Ok(MemoryEntryView {
            entry,
            source_session_available,
            redacted,
        })
    }

    pub fn list(
        &self,
        targets: &[MemoryTarget],
        limit: usize,
    ) -> Result<Vec<MemoryEntryView>, MemoryError> {
        let targets = normalize_targets(targets)?;
        let mut entries = Vec::new();
        for target in &targets {
            entries.extend(self.store.memory_entries(target, limit)?);
        }
        if targets.len() > 1 {
            entries.sort_by(|left, right| {
                right
                    .updated_at_ms
                    .cmp(&left.updated_at_ms)
                    .then_with(|| left.id.cmp(&right.id))
            });
        }
        entries.truncate(limit);
        let mut views = Vec::with_capacity(entries.len());
        for entry in entries {
            let (display, redacted) = display_redact_entry(&entry);
            views.push(self.entry_view(display, redacted)?);
        }
        Ok(views)
    }

    fn search_records(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        limit: usize,
    ) -> Result<(Vec<MemoryTarget>, Vec<MemoryEntryRecord>), MemoryError> {
        self.search_records_with_category(targets, query, None, limit)
    }

    fn search_records_with_category(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        category: Option<MemoryCategory>,
        limit: usize,
    ) -> Result<(Vec<MemoryTarget>, Vec<MemoryEntryRecord>), MemoryError> {
        let targets = normalize_targets(targets)?;
        let limit = limit.min(MEMORY_SEARCH_LIMIT_MAX);
        if limit == 0 {
            return Ok((targets, Vec::new()));
        }
        let mut entries = Vec::new();
        for target in &targets {
            entries.extend(
                self.store
                    .search_memory_with_category(query, target, category, limit)?,
            );
        }
        if targets.len() > 1 {
            entries.sort_by(|left, right| {
                right
                    .updated_at_ms
                    .cmp(&left.updated_at_ms)
                    .then_with(|| left.id.cmp(&right.id))
            });
        }
        entries.truncate(limit);
        Ok((targets, entries))
    }

    fn search_views(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryEntryView>, MemoryError> {
        let (_targets, entries) = self.search_records(targets, query, limit)?;
        let mut views = Vec::with_capacity(entries.len());
        for entry in entries {
            let (display, redacted) = display_redact_entry(&entry);
            views.push(self.entry_view(display, redacted)?);
        }
        Ok(views)
    }

    /// Manager/UI search. It is bounded and display-redacted, and it never
    /// updates last-used.
    pub fn search(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        limit: usize,
    ) -> Result<Vec<MemoryEntryView>, MemoryError> {
        self.search_views(targets, query, limit)
    }

    /// Agent search. It is bounded and display-redacted, and it updates
    /// last-used for exactly the returned ids.
    pub fn search_agent(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        limit: usize,
        used_at_ms: i64,
    ) -> Result<Vec<MemoryEntryView>, MemoryError> {
        self.search_agent_with_category(targets, query, None, limit, used_at_ms)
    }

    pub fn search_agent_with_category(
        &self,
        targets: &[MemoryTarget],
        query: &str,
        category: Option<MemoryCategory>,
        limit: usize,
        used_at_ms: i64,
    ) -> Result<Vec<MemoryEntryView>, MemoryError> {
        let (_targets, entries) =
            self.search_records_with_category(targets, query, category, limit)?;
        let ids = entries
            .iter()
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        let mut views = Vec::with_capacity(entries.len());
        for entry in entries {
            let (display, redacted) = agent_redact_entry(&entry)?;
            views.push(self.entry_view(display, redacted)?);
        }
        if !ids.is_empty() {
            self.store.mark_memory_entries_last_used(&ids, used_at_ms)?;
        }
        Ok(views)
    }

    /// Turn-injection snapshot of pinned global and current-project entries in
    /// deterministic order. It updates last-used for the injected ids.
    pub fn pinned_for_injection(
        &self,
        project_root: Option<&str>,
        used_at_ms: i64,
    ) -> Result<Vec<MemoryEntryRecord>, MemoryError> {
        self.pinned_for_injection_mode(project_root, used_at_ms, true)
    }

    pub fn pinned_for_injection_read_only(
        &self,
        project_root: Option<&str>,
    ) -> Result<Vec<MemoryEntryRecord>, MemoryError> {
        self.pinned_for_injection_mode(project_root, 0, false)
    }

    fn pinned_for_injection_mode(
        &self,
        project_root: Option<&str>,
        used_at_ms: i64,
        update_last_used: bool,
    ) -> Result<Vec<MemoryEntryRecord>, MemoryError> {
        let targets = allowed_targets(project_root)?;
        let mut pinned = Vec::new();
        for target in &targets {
            let limit = match target.scope() {
                MemoryScope::Global => MEMORY_ARCHIVE_GLOBAL_ENTRIES as usize,
                MemoryScope::Project => MEMORY_ARCHIVE_PROJECT_ENTRIES as usize,
            };
            let mut entries = self.store.memory_entries(target, limit)?;
            entries.retain(|entry| entry.pinned);
            entries.sort_by(|left, right| {
                left.created_at_ms
                    .cmp(&right.created_at_ms)
                    .then_with(|| left.id.cmp(&right.id))
            });
            for entry in entries {
                let (redacted, _) = agent_redact_entry(&entry)?;
                pinned.push(redacted);
            }
        }
        let ids = pinned
            .iter()
            .map(|entry| entry.id.clone())
            .collect::<Vec<_>>();
        if update_last_used && !ids.is_empty() {
            self.store.mark_memory_entries_last_used(&ids, used_at_ms)?;
        }
        Ok(pinned)
    }

    pub fn create(
        &self,
        target: &MemoryTarget,
        input: MemoryInput,
        created_at_ms: i64,
    ) -> Result<MemoryEntryRecord, MemoryError> {
        target.validate()?;
        if target.scope() != input.scope {
            return Err(MemoryError::Invalid(
                "memory input scope does not match its target".to_owned(),
            ));
        }
        scan_memory_fields(&input.title, &input.content, &input.tags)?;
        let content_hash =
            memory_content_hash(input.category, &input.title, &input.content, &input.tags);
        let entry = MemoryEntryRecord {
            id: Uuid::new_v4().to_string(),
            scope: target.scope(),
            project_root: target.project_root().map(str::to_owned),
            category: input.category,
            title: input.title,
            content: input.content,
            tags: input.tags,
            pinned: input.pinned,
            origin: MemoryOrigin::User,
            source_session_id: None,
            source_label: None,
            content_hash,
            import_batch_id: None,
            created_at_ms,
            updated_at_ms: created_at_ms,
            last_used_at_ms: None,
        };
        self.store.insert_memory_entry_within_caps(&entry)?;
        Ok(entry)
    }

    pub fn update(
        &self,
        targets: &[MemoryTarget],
        patch: MemoryPatch,
        updated_at_ms: i64,
    ) -> Result<MemoryEntryRecord, MemoryError> {
        let targets = normalize_targets(targets)?;
        let (current, target) = self.resolve_entry(&targets, &patch.id)?;
        if let Some(expected) = patch.expected_content_hash.as_deref()
            && expected != current.content_hash
        {
            return Err(MemoryError::Conflict(
                "the memory entry changed since it was loaded; refresh and try again".to_owned(),
            ));
        }
        let category = patch.category.unwrap_or(current.category);
        let title = patch.title.unwrap_or(current.title);
        let content = patch.content.unwrap_or(current.content);
        let tags = patch.tags.unwrap_or(current.tags);
        let pinned = patch.pinned.unwrap_or(current.pinned);
        scan_memory_fields(&title, &content, &tags)?;
        let content_hash = memory_content_hash(category, &title, &content, &tags);
        let updated = MemoryEntryRecord {
            category,
            title,
            content,
            tags,
            pinned,
            content_hash,
            updated_at_ms,
            ..current
        };
        let changed = self.store.update_memory_entry_within_caps(
            &updated,
            &target,
            patch.expected_content_hash.as_deref(),
        )?;
        if !changed {
            return Err(MemoryError::Conflict(
                "the memory entry changed or no longer exists; refresh and try again".to_owned(),
            ));
        }
        Ok(updated)
    }

    pub fn set_pinned(
        &self,
        targets: &[MemoryTarget],
        id: &str,
        pinned: bool,
        updated_at_ms: i64,
    ) -> Result<MemoryEntryView, MemoryError> {
        let targets = normalize_targets(targets)?;
        let (entry, target) = self.resolve_entry(&targets, id)?;
        let changed =
            self.store
                .set_memory_pinned_within_caps(id, &target, pinned, updated_at_ms)?;
        if !changed {
            return Err(MemoryError::NotFound(
                "the memory entry no longer exists; refresh and try again".to_owned(),
            ));
        }
        let entry = self
            .store
            .memory_entry(&entry.id)?
            .ok_or_else(|| MemoryError::NotFound("the memory entry no longer exists".to_owned()))?;
        self.entry_view(entry, false)
    }

    pub fn delete(
        &self,
        targets: &[MemoryTarget],
        id: &str,
    ) -> Result<MemoryDeleteReport, MemoryError> {
        let targets = normalize_targets(targets)?;
        let (_entry, target) = self.resolve_entry(&targets, id)?;
        let proposals_removed = self
            .store
            .memory_proposals(&target, MEMORY_PENDING_MAX.saturating_add(1))?
            .into_iter()
            .filter(|proposal| proposal.target_id.as_deref() == Some(id))
            .count() as u64;
        let removed = self.store.delete_memory_entry(id, &target)?;
        if !removed {
            return Err(MemoryError::NotFound(
                "the memory entry no longer exists; refresh and try again".to_owned(),
            ));
        }
        Ok(MemoryDeleteReport {
            id: id.to_owned(),
            removed,
            proposals_removed,
        })
    }

    pub fn proposals(
        &self,
        targets: &[MemoryTarget],
        limit: usize,
    ) -> Result<Vec<MemoryProposalRecord>, MemoryError> {
        let targets = normalize_targets(targets)?;
        let mut proposals = Vec::new();
        for target in &targets {
            proposals.extend(self.store.memory_proposals(target, limit)?);
        }
        if targets.len() > 1 {
            proposals.sort_by(|left, right| {
                left.created_at_ms
                    .cmp(&right.created_at_ms)
                    .then_with(|| left.id.cmp(&right.id))
            });
        }
        proposals.truncate(limit);
        Ok(proposals)
    }

    pub fn review(
        &self,
        targets: &[MemoryTarget],
        decision: MemoryReviewDecision,
        now: i64,
    ) -> Result<MemoryReviewOutcome, MemoryError> {
        let targets = normalize_targets(targets)?;
        let (proposal, target) = self.resolve_proposal(&targets, &decision.proposal_id)?;
        if decision.action == MemoryReviewAction::Reject {
            let removed = self.store.delete_memory_proposal(&proposal.id, &target)?;
            if !removed {
                return Err(MemoryError::NotFound(
                    "the memory proposal no longer exists".to_owned(),
                ));
            }
            return Ok(MemoryReviewOutcome {
                proposal_id: proposal.id,
                decision: decision.action,
                proposal_action: proposal.action,
                entry_id: None,
            });
        }
        if proposal.expires_at_ms <= now {
            self.store.delete_memory_proposal(&proposal.id, &target)?;
            return Err(MemoryError::Conflict(
                "the memory proposal has expired and was removed; propose it again if still useful"
                    .to_owned(),
            ));
        }
        let entry_id = match proposal.action {
            MemoryProposalAction::Remove => {
                if decision.category.is_some()
                    || decision.title.is_some()
                    || decision.content.is_some()
                    || decision.tags.is_some()
                    || decision.pinned.is_some()
                {
                    return Err(MemoryError::Invalid(
                        "a remove proposal has no fields to edit".to_owned(),
                    ));
                }
                None
            }
            MemoryProposalAction::Add | MemoryProposalAction::Update => {
                let category = decision.category.or(proposal.category).ok_or_else(|| {
                    MemoryError::Invalid(
                        "the memory proposal has no category to approve".to_owned(),
                    )
                })?;
                let title = decision
                    .title
                    .or_else(|| proposal.title.clone())
                    .ok_or_else(|| {
                        MemoryError::Invalid(
                            "the memory proposal has no title to approve".to_owned(),
                        )
                    })?;
                let content = decision
                    .content
                    .or_else(|| proposal.content.clone())
                    .ok_or_else(|| {
                        MemoryError::Invalid(
                            "the memory proposal has no content to approve".to_owned(),
                        )
                    })?;
                let tags = decision.tags.unwrap_or_else(|| proposal.tags.clone());
                let pinned = decision.pinned.or(proposal.pinned).ok_or_else(|| {
                    MemoryError::Invalid(
                        "the memory proposal has no pinned state to approve".to_owned(),
                    )
                })?;
                scan_memory_fields(&title, &content, &tags)?;
                let content_hash = memory_content_hash(category, &title, &content, &tags);
                match proposal.action {
                    MemoryProposalAction::Add => {
                        scan_source_fields(
                            proposal.source_session_id.as_deref(),
                            proposal.source_label.as_deref(),
                        )?;
                        Some(MemoryEntryRecord {
                            id: Uuid::new_v4().to_string(),
                            scope: target.scope(),
                            project_root: target.project_root().map(str::to_owned),
                            category,
                            title,
                            content,
                            tags,
                            pinned,
                            origin: proposal.origin,
                            source_session_id: proposal.source_session_id.clone(),
                            source_label: proposal.source_label.clone(),
                            content_hash,
                            import_batch_id: None,
                            created_at_ms: now,
                            updated_at_ms: now,
                            last_used_at_ms: None,
                        })
                    }
                    MemoryProposalAction::Update => {
                        let target_id = proposal.target_id.as_deref().ok_or_else(|| {
                            MemoryError::Invalid(
                                "the memory proposal has no target to update".to_owned(),
                            )
                        })?;
                        let (current, current_target) = self.resolve_entry(&targets, target_id)?;
                        if current_target != target {
                            return Err(MemoryError::NotFound(
                                "the memory proposal target is not in the current memory view"
                                    .to_owned(),
                            ));
                        }
                        Some(MemoryEntryRecord {
                            category,
                            title,
                            content,
                            tags,
                            pinned,
                            content_hash,
                            updated_at_ms: now,
                            ..current
                        })
                    }
                    MemoryProposalAction::Remove => unreachable!("remove handled above"),
                }
            }
        };
        let stored = if proposal.action == MemoryProposalAction::Remove {
            None
        } else {
            entry_id.as_ref()
        };
        match self
            .store
            .apply_memory_proposal(&proposal.id, &target, stored)
        {
            Ok(()) => {}
            Err(StoreError::InvalidAgentData(message))
                if message.contains("base hash is stale")
                    || message.contains("no longer exists") =>
            {
                return Err(MemoryError::Conflict(
                    "the memory proposal is stale because its target changed; refresh and try again"
                        .to_owned(),
                ));
            }
            Err(error) => return Err(error.into()),
        }
        let outcome_entry_id = match proposal.action {
            MemoryProposalAction::Remove => proposal.target_id.clone(),
            MemoryProposalAction::Add | MemoryProposalAction::Update => {
                entry_id.as_ref().map(|entry| entry.id.clone())
            }
        };
        Ok(MemoryReviewOutcome {
            proposal_id: proposal.id.clone(),
            decision: decision.action,
            proposal_action: proposal.action,
            entry_id: outcome_entry_id,
        })
    }

    pub fn clear(
        &self,
        clear: MemoryClear,
        project_root: Option<&str>,
    ) -> Result<MemoryClearReport, MemoryError> {
        match clear {
            MemoryClear::Profile => Ok(MemoryClearReport {
                scope: clear,
                entries: 0,
                proposals: 0,
                import_batch_items: 0,
                import_batches: 0,
                profile_cleared: self.store.clear_agent_profile()?,
            }),
            MemoryClear::Global => {
                let report = self.store.clear_memory_target(&MemoryTarget::global())?;
                Ok(MemoryClearReport {
                    scope: clear,
                    entries: report.entries,
                    proposals: report.proposals,
                    import_batch_items: report.import_batch_items,
                    import_batches: report.import_batches,
                    profile_cleared: false,
                })
            }
            MemoryClear::Project => {
                let target = project_target(project_root)?;
                let report = self.store.clear_memory_target(&target)?;
                Ok(MemoryClearReport {
                    scope: clear,
                    entries: report.entries,
                    proposals: report.proposals,
                    import_batch_items: report.import_batch_items,
                    import_batches: report.import_batches,
                    profile_cleared: false,
                })
            }
        }
    }

    /// Lazy sweeper: expired proposals/import batches (and their rows) plus
    /// abandoned or expired private import-staging directories. Each staging
    /// namespace is swept by its owner: Task 6 owns `import-staging/memory`
    /// and Task 4 owns `import-staging/skills`. Active entries never expire.
    pub fn sweep(&self, now: i64) -> Result<MemorySweepReport, MemoryError> {
        let report = self.store.sweep_agent_data(now)?;
        let memory_removed =
            crate::memory_import::sweep_memory_staging_orphans(&self.data_dir, now)?;
        // Task 4 owns the skills namespace. Only hand it a real private
        // directory; a symlinked or special namespace is never followed.
        let skills_base = self.data_dir.join("import-staging").join("skills");
        let skill_removed = if std::fs::symlink_metadata(&skills_base).is_ok_and(|metadata| {
            metadata.file_type().is_dir() && !metadata.file_type().is_symlink()
        }) {
            crate::staging::SkillTokenRegistry::new(&self.data_dir)
                .sweep(now)
                .map_err(|error| {
                    MemoryError::Invalid(format!("could not sweep skill import staging: {error}"))
                })?
        } else {
            0
        };
        Ok(MemorySweepReport {
            proposals: report.proposals,
            import_batches: report.import_batches,
            import_batch_items: report.import_batch_items,
            staged_previews: memory_removed.saturating_add(skill_removed),
        })
    }

    pub fn overview(&self, project_root: Option<&str>) -> Result<MemoryOverview, MemoryError> {
        let profile = self.store.agent_profile()?;
        let global_usage = self.store.memory_scope_usage(&MemoryTarget::global())?;
        let project_usage = match project_root {
            Some(_) => Some(
                self.store
                    .memory_scope_usage(&project_target(project_root)?)?,
            ),
            None => None,
        };
        let pending = global_usage
            .pending
            .saturating_add(project_usage.as_ref().map_or(0, |usage| usage.pending));
        Ok(MemoryOverview {
            profile_chars: profile
                .as_ref()
                .map_or(0, |record| record.content.chars().count() as u64),
            profile_limit_chars: AGENT_PROFILE_MAX_CHARS as u64,
            pending,
            pending_limit: MEMORY_PENDING_MAX as u64,
            global: scope_overview(
                &global_usage,
                MEMORY_ARCHIVE_GLOBAL_ENTRIES,
                MEMORY_ARCHIVE_GLOBAL_BYTES,
                MEMORY_PINNED_GLOBAL_MAX_CHARS as u64,
            ),
            project: project_usage.as_ref().map(|usage| {
                scope_overview(
                    usage,
                    MEMORY_ARCHIVE_PROJECT_ENTRIES,
                    MEMORY_ARCHIVE_PROJECT_BYTES,
                    MEMORY_PINNED_PROJECT_MAX_CHARS as u64,
                )
            }),
        })
    }

    fn resolve_entry(
        &self,
        targets: &[MemoryTarget],
        id: &str,
    ) -> Result<(MemoryEntryRecord, MemoryTarget), MemoryError> {
        if id.is_empty() {
            return Err(MemoryError::NotFound(
                "the memory entry was not found in the current memory view".to_owned(),
            ));
        }
        let entry = self.store.memory_entry(id)?.ok_or_else(|| {
            MemoryError::NotFound(
                "the memory entry was not found in the current memory view".to_owned(),
            )
        })?;
        let target = target_of_entry(&entry);
        if !targets.contains(&target) {
            return Err(MemoryError::NotFound(
                "the memory entry was not found in the current memory view".to_owned(),
            ));
        }
        Ok((entry, target))
    }

    fn resolve_proposal(
        &self,
        targets: &[MemoryTarget],
        id: &str,
    ) -> Result<(MemoryProposalRecord, MemoryTarget), MemoryError> {
        if id.is_empty() {
            return Err(MemoryError::NotFound(
                "the memory proposal was not found in the current memory view".to_owned(),
            ));
        }
        let proposal = self.store.memory_proposal(id)?.ok_or_else(|| {
            MemoryError::NotFound(
                "the memory proposal was not found in the current memory view".to_owned(),
            )
        })?;
        let target = target_of_proposal(&proposal);
        if !targets.contains(&target) {
            return Err(MemoryError::NotFound(
                "the memory proposal was not found in the current memory view".to_owned(),
            ));
        }
        Ok((proposal, target))
    }
}

fn scope_overview(
    usage: &MemoryScopeUsage,
    entries_limit: u64,
    text_bytes_limit: u64,
    pinned_chars_limit: u64,
) -> MemoryScopeOverview {
    MemoryScopeOverview {
        entries: usage.entries,
        entries_limit,
        text_bytes: usage.text_bytes,
        text_bytes_limit,
        pinned: usage.pinned,
        pinned_chars: usage.pinned_chars,
        pinned_chars_limit,
        pending: usage.pending,
    }
}

impl Engine {
    fn memory_service(&self) -> MemoryService {
        MemoryService::new(self.retention_store(), self.retention_data_dir())
    }

    pub(crate) fn ensure_memory_idle(&self) -> Result<(), EngineError> {
        if self.agent_runtime().active_session().is_some() {
            Err(MemoryError::ActiveTurn.into())
        } else {
            Ok(())
        }
    }

    async fn memory_allowed_targets(&self) -> Vec<MemoryTarget> {
        let mut targets = vec![MemoryTarget::global()];
        if let Some(root) = self.active_project_root().await {
            targets.push(MemoryTarget::project(root.to_string_lossy().into_owned()));
        }
        targets
    }

    async fn memory_targets_for_scope(
        &self,
        scope: Option<MemoryScope>,
    ) -> Result<Vec<MemoryTarget>, EngineError> {
        match scope {
            None => Ok(self.memory_allowed_targets().await),
            Some(MemoryScope::Global) => Ok(vec![MemoryTarget::global()]),
            Some(MemoryScope::Project) => Ok(vec![self.memory_project_target().await?]),
        }
    }

    async fn memory_project_target(&self) -> Result<MemoryTarget, EngineError> {
        let root = self
            .active_project_root()
            .await
            .ok_or(EngineError::ProjectNotOpen)?;
        Ok(MemoryTarget::project(root.to_string_lossy().into_owned()))
    }

    pub(crate) fn lazy_memory_sweep(&self) {
        if let Err(error) = self.memory_sweep() {
            eprintln!("engine: lazy memory sweep failed: {error}");
        }
    }

    pub async fn agent_profile(&self) -> Result<Option<AgentProfileRecord>, EngineError> {
        Ok(self.memory_service().profile()?)
    }

    /// Sets or clears (empty content) the profile. Clearing is destructive and
    /// is blocked during an active agent turn.
    pub async fn set_agent_profile(
        &self,
        content: &str,
    ) -> Result<Option<AgentProfileRecord>, EngineError> {
        if content.is_empty() {
            self.ensure_memory_idle()?;
        }
        Ok(self.memory_service().set_profile(content, now_ms())?)
    }

    pub async fn memory_entries(
        &self,
        scope: Option<MemoryScope>,
        limit: Option<u32>,
    ) -> Result<Vec<MemoryEntryView>, EngineError> {
        let targets = self.memory_targets_for_scope(scope).await?;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(MEMORY_LIST_LIMIT_MAX)
            .min(MEMORY_LIST_LIMIT_MAX);
        Ok(self.memory_service().list(&targets, limit)?)
    }

    pub async fn memory_search(
        &self,
        query: &str,
        scope: Option<MemoryScope>,
        limit: Option<u32>,
    ) -> Result<Vec<MemoryEntryView>, EngineError> {
        let targets = self.memory_targets_for_scope(scope).await?;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(MEMORY_SEARCH_LIMIT_MAX)
            .min(MEMORY_SEARCH_LIMIT_MAX);
        Ok(self.memory_service().search(&targets, query, limit)?)
    }

    /// Agent `search_memory` path: current-project/global scope only, bounded,
    /// display-redacted and last-used updated for returned ids.
    pub async fn memory_search_agent(
        &self,
        query: &str,
        scope: Option<MemoryScope>,
        limit: Option<u32>,
    ) -> Result<Vec<MemoryEntryView>, EngineError> {
        let targets = self.memory_targets_for_scope(scope).await?;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(MEMORY_SEARCH_LIMIT_MAX)
            .min(MEMORY_SEARCH_LIMIT_MAX);
        Ok(self
            .memory_service()
            .search_agent(&targets, query, limit, now_ms())?)
    }

    /// Turn-injection path: pinned global and current-project entries in
    /// deterministic order, with last-used updated for the injected ids. The
    /// turn assembler reads the profile through `agent_profile` separately.
    pub async fn memory_pinned_for_injection(&self) -> Result<Vec<MemoryEntryRecord>, EngineError> {
        let root = self
            .active_project_root()
            .await
            .map(|path| path.to_string_lossy().into_owned());
        Ok(self
            .memory_service()
            .pinned_for_injection(root.as_deref(), now_ms())?)
    }

    pub async fn memory_overview(&self) -> Result<MemoryOverview, EngineError> {
        self.lazy_memory_sweep();
        let root = self
            .active_project_root()
            .await
            .map(|path| path.to_string_lossy().into_owned());
        Ok(self.memory_service().overview(root.as_deref())?)
    }

    pub async fn memory_create(
        &self,
        input: MemoryInput,
    ) -> Result<MemoryEntryRecord, EngineError> {
        let target = match input.scope {
            MemoryScope::Global => MemoryTarget::global(),
            MemoryScope::Project => self.memory_project_target().await?,
        };
        Ok(self.memory_service().create(&target, input, now_ms())?)
    }

    pub async fn memory_update(
        &self,
        patch: MemoryPatch,
    ) -> Result<MemoryEntryRecord, EngineError> {
        let targets = self.memory_allowed_targets().await;
        Ok(self.memory_service().update(&targets, patch, now_ms())?)
    }

    pub async fn memory_delete(&self, id: &str) -> Result<MemoryDeleteReport, EngineError> {
        self.ensure_memory_idle()?;
        let targets = self.memory_allowed_targets().await;
        Ok(self.memory_service().delete(&targets, id)?)
    }

    pub async fn memory_set_pinned(
        &self,
        id: &str,
        pinned: bool,
    ) -> Result<MemoryEntryView, EngineError> {
        let targets = self.memory_allowed_targets().await;
        Ok(self
            .memory_service()
            .set_pinned(&targets, id, pinned, now_ms())?)
    }

    pub async fn memory_proposals(
        &self,
        limit: Option<u32>,
    ) -> Result<Vec<MemoryProposalRecord>, EngineError> {
        self.lazy_memory_sweep();
        let targets = self.memory_allowed_targets().await;
        let limit = limit
            .map(|value| value as usize)
            .unwrap_or(MEMORY_PENDING_MAX)
            .min(MEMORY_PENDING_MAX);
        Ok(self.memory_service().proposals(&targets, limit)?)
    }

    pub async fn memory_review(
        &self,
        decision: MemoryReviewDecision,
    ) -> Result<MemoryReviewOutcome, EngineError> {
        self.ensure_memory_idle()?;
        let targets = self.memory_allowed_targets().await;
        Ok(self.memory_service().review(&targets, decision, now_ms())?)
    }

    pub async fn memory_clear(&self, clear: MemoryClear) -> Result<MemoryClearReport, EngineError> {
        self.ensure_memory_idle()?;
        let root = self
            .active_project_root()
            .await
            .map(|path| path.to_string_lossy().into_owned());
        if clear == MemoryClear::Project && root.is_none() {
            return Err(EngineError::ProjectNotOpen);
        }
        Ok(self.memory_service().clear(clear, root.as_deref())?)
    }

    /// Runs the lazy memory sweeper. Agent turn assembly calls this before
    /// building its snapshot; manager open commands also call it best-effort.
    pub fn memory_sweep(&self) -> Result<MemorySweepReport, EngineError> {
        let now = now_ms();
        let report = self.memory_service().sweep(now)?;
        // The live memory import token registry owns its process-lifetime
        // preview/export tokens and their staging directories. Sweeping it
        // invalidates expired tokens left behind by the age-based file sweep.
        let _ = self.memory_tokens().sweep(now);
        Ok(report)
    }
}
