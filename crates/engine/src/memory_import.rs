//! Versioned memory export, previewable import and undo batches.
//!
//! Only the global profile, global entries and entries for the current project
//! are exported; sessions, proposals, import history and other projects are
//! never read. The complete export payload is serialized and rescanned with the
//! current secret detector before anything is written. Imports are staged under
//! the private `<app data>/import-staging/memory/<token>/` namespace, retain no
//! value-bearing scanner diagnostics, and apply entries, the batch, its items
//! and an optional profile replacement through one Store transaction.
//!
//! Picker, export-destination and import-review tokens live in process memory
//! only. They are opaque, purpose- and exact-path/digest-bound, expire after 15
//! minutes, and are consumed exactly once. Failed imports discard their staged
//! preview and review token.

use crate::engine::Engine;
use crate::error::EngineError;
use crate::memory::MemoryError;
use crate::selection::{PathSelectionPurpose, PathSelectionToken};
use crate::staging::is_safe_token;
use engine_secrets::{SecretFinding, scan_text};
use engine_store::{
    AGENT_PROFILE_MAX_CHARS, MEMORY_ARCHIVE_GLOBAL_BYTES, MEMORY_ARCHIVE_GLOBAL_ENTRIES,
    MEMORY_ARCHIVE_PROJECT_BYTES, MEMORY_ARCHIVE_PROJECT_ENTRIES, MEMORY_ARCHIVE_TOTAL_BYTES,
    MEMORY_ARCHIVE_TOTAL_ENTRIES, MEMORY_CONTENT_MAX_CHARS, MEMORY_IMPORT_BATCH_TTL_MS,
    MEMORY_IMPORT_LIVE_BATCH_MAX, MEMORY_PINNED_GLOBAL_MAX_CHARS, MEMORY_PINNED_PROJECT_MAX_CHARS,
    MEMORY_TAG_MAX_CHARS, MEMORY_TAGS_MAX, MEMORY_TITLE_MAX_CHARS, MemoryCategory,
    MemoryEntryRecord, MemoryImportBatchItemRecord, MemoryImportBatchRecord,
    MemoryImportBatchStatus, MemoryOrigin, MemoryScope, MemoryTarget, Store, memory_content_hash,
    profile_content_hash,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use similar::{ChangeTag, TextDiff};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Format identifier written to and required from memory export files.
pub const MEMORY_IMPORT_FORMAT: &str = "elucid.agent-memory";
/// The only supported memory export version.
pub const MEMORY_IMPORT_VERSION: u32 = 1;
/// Maximum accepted import file size.
pub const MEMORY_IMPORT_MAX_BYTES: usize = 4 * 1024 * 1024;
/// Maximum accepted entries per import file.
pub const MEMORY_IMPORT_MAX_ENTRIES: usize = 1_000;
/// Lifetime of memory picker and import-review tokens (15 minutes).
pub const MEMORY_TOKEN_TTL_MS: i64 = 15 * 60 * 1_000;

/// Maximum scalar length of a project display label in an export, preview or
/// batch mapping. The canonical project root is stored separately in full.
const MEMORY_PROJECT_LABEL_MAX_CHARS: usize = 200;

const STAGED_SOURCE_FILE: &str = "source.json";

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn findings_summary(findings: &[SecretFinding]) -> String {
    let mut details = findings
        .iter()
        .take(4)
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    if findings.len() > 4 {
        details.push_str(&format!(" (and {} more)", findings.len() - 4));
    }
    details
}

fn scan_required_field(path: &str, text: &str) -> Result<(), MemoryError> {
    match scan_text(Some(path), text) {
        Ok(findings) if findings.is_empty() => Ok(()),
        Ok(findings) => Err(MemoryError::Secret(findings_summary(&findings))),
        Err(error) => Err(MemoryError::Scanner(error.to_string())),
    }
}

/// A source or export project binding, safe to show as metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MemoryProjectRef {
    pub label: String,
    pub root: String,
}

fn project_ref_from_root(root: &str) -> MemoryProjectRef {
    let derived = Path::new(root)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| root.to_owned());
    // A long directory basename is valid on disk but the label is display
    // metadata and the v1 importer bounds it to 200 scalars. Truncate the
    // derived label so an export is always accepted by its own importer; the
    // canonical root above stays complete.
    let label = derived
        .chars()
        .take(MEMORY_PROJECT_LABEL_MAX_CHARS)
        .collect();
    MemoryProjectRef {
        label,
        root: root.to_owned(),
    }
}

/// Where exported project-scoped entries are placed on import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryImportProjectMapping {
    CurrentProject,
    Global,
}

/// Import options. The resolved options are fixed into the preview token and
/// returned in the preview DTO; an import must use exactly those options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportOptions {
    pub project_mapping: MemoryImportProjectMapping,
    #[serde(default)]
    pub replace_profile: bool,
    #[serde(default)]
    pub preserve_pins: bool,
}

/// Mapping metadata stored with an import batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportTargetMapping {
    pub project_mapping: MemoryImportProjectMapping,
    pub global_entries: u64,
    pub project_entries: u64,
    pub source_project: Option<MemoryProjectRef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryProfileDiffLineKind {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProfileDiffLine {
    pub kind: MemoryProfileDiffLineKind,
    pub text: String,
}

/// Line diff between the current profile and the profile in the import file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProfileDiff {
    pub changed: bool,
    pub current_chars: u64,
    pub imported_chars: u64,
    pub lines: Vec<MemoryProfileDiffLine>,
}

fn profile_diff(current: Option<&str>, imported: &str) -> MemoryProfileDiff {
    let old = current.unwrap_or("");
    let diff = TextDiff::from_lines(old, imported);
    let mut lines = Vec::new();
    for change in diff.iter_all_changes() {
        let kind = match change.tag() {
            ChangeTag::Equal => MemoryProfileDiffLineKind::Same,
            ChangeTag::Delete => MemoryProfileDiffLineKind::Removed,
            ChangeTag::Insert => MemoryProfileDiffLineKind::Added,
        };
        lines.push(MemoryProfileDiffLine {
            kind,
            text: change.value().trim_end_matches(['\r', '\n']).to_owned(),
        });
    }
    MemoryProfileDiff {
        changed: current != Some(imported),
        current_chars: old.chars().count() as u64,
        imported_chars: imported.chars().count() as u64,
        lines,
    }
}

/// Usage and budget effect for one memory scope. `None` project effects mean no
/// project target is involved (the import maps project entries to global or no
/// project is open).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportScopeEffect {
    pub entries_before: u64,
    pub entries_after: u64,
    pub entries_limit: u64,
    pub text_bytes_before: u64,
    pub text_bytes_after: u64,
    pub text_bytes_limit: u64,
    pub pinned_chars_before: u64,
    pub pinned_chars_after: u64,
    pub pinned_chars_limit: u64,
}

/// Complete effect report for one resolved import plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportEffects {
    pub source_entries: u64,
    pub import_entries: u64,
    pub duplicate_entries: u64,
    pub pinned_source: u64,
    pub pinned_import: u64,
    pub global: MemoryImportScopeEffect,
    pub project: Option<MemoryImportScopeEffect>,
    pub app_entries_before: u64,
    pub app_entries_after: u64,
    pub app_entries_limit: u64,
    pub app_text_bytes_before: u64,
    pub app_text_bytes_after: u64,
    pub app_text_bytes_limit: u64,
    pub live_batches: u64,
    pub live_batch_limit: u64,
    pub profile_replacement: bool,
    pub profile_chars_before: u64,
    pub profile_chars_after: u64,
}

/// One imported-entry preview. Content is intentionally not echoed: the title,
/// category, tags, target, key duplicate facts and the recomputed content hash
/// are enough to review the effects without duplicating the plaintext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportEntryPreview {
    pub index: u64,
    pub scope: MemoryScope,
    pub target: MemoryScope,
    pub category: MemoryCategory,
    pub title: String,
    pub tags: Vec<String>,
    pub source_pinned: bool,
    pub pinned_applied: bool,
    pub content_hash: String,
    pub duplicate: bool,
    /// Index of an earlier entry in this same file with the same content hash.
    /// `None` for a duplicate already present in the target.
    pub duplicate_of: Option<u64>,
}

/// Preview returned by `memory_import_preview`. It is bound to one staged
/// source digest and a one-use review token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportPreview {
    pub review_token: String,
    pub expires_at_ms: i64,
    pub format: String,
    pub version: u32,
    pub exported_at_ms: i64,
    pub source_label: String,
    pub source_digest: String,
    pub source_bytes: u64,
    pub source_project: Option<MemoryProjectRef>,
    pub current_project: Option<MemoryProjectRef>,
    pub options: MemoryImportOptions,
    pub entries: Vec<MemoryImportEntryPreview>,
    pub entry_count: u64,
    pub duplicate_count: u64,
    pub import_count: u64,
    pub pinned_source_count: u64,
    pub pinned_import_count: u64,
    pub profile_present: bool,
    pub profile_replacement: bool,
    pub profile_diff: Option<MemoryProfileDiff>,
    pub effects: MemoryImportEffects,
    pub can_import: bool,
    pub blocking_reasons: Vec<String>,
    pub warnings: Vec<String>,
}

/// Result of an applied import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportResult {
    pub batch_id: String,
    pub source_digest: String,
    pub source_label: String,
    pub imported_entries: u64,
    pub skipped_duplicates: u64,
    pub pinned_entries: u64,
    pub profile_replaced: bool,
    pub profile_previously_present: bool,
    pub pins_applied: bool,
    pub expires_at_ms: i64,
    pub target_mapping: MemoryImportTargetMapping,
    pub entry_ids: Vec<String>,
    pub warnings: Vec<String>,
}

/// Batch listing view. It never includes the retained previous-profile
/// content; only whether a profile restore is available and whether the prior
/// profile was non-empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryImportBatchView {
    pub id: String,
    pub source_format: String,
    pub source_version: i64,
    pub source_digest: String,
    pub source_label: Option<String>,
    pub target_mapping: Value,
    pub source_project: Option<MemoryProjectRef>,
    pub imported_at_ms: i64,
    pub expires_at_ms: i64,
    pub status: MemoryImportBatchStatus,
    pub profile_replaced: bool,
    pub profile_restore_available: bool,
    pub profile_previous_present: bool,
    pub pins_applied: bool,
    pub entry_count: u64,
}

/// Result of a memory export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryExportResult {
    pub format: String,
    pub version: u32,
    pub destination_label: String,
    pub exported_at_ms: i64,
    pub entries: u64,
    pub pinned_entries: u64,
    pub profile_included: bool,
    pub bytes: u64,
    pub sha256: String,
    pub warnings: Vec<String>,
}

/// File-layer staging counts owned by Task 6. The Store's zeros are
/// placeholders; Task 7 fills `AgentDataUsage` from these owner counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryStagingCounts {
    pub staged_previews: u64,
    pub staged_tokens: u64,
}

// ---------------------------------------------------------------------------
// Export/import document v1
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MemoryExportDocument {
    format: String,
    version: u32,
    exported_at_ms: i64,
    project: Option<MemoryProjectRef>,
    profile: Option<MemoryProfileExport>,
    entries: Vec<MemoryEntryExport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MemoryProfileExport {
    content: String,
    updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MemoryEntryExport {
    scope: MemoryScope,
    category: MemoryCategory,
    title: String,
    content: String,
    tags: Vec<String>,
    pinned: bool,
    source_label: Option<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
}

fn validate_scalar_text(
    field: &str,
    value: &str,
    min: usize,
    max: usize,
) -> Result<(), MemoryError> {
    let count = value.chars().count();
    if count < min || count > max {
        return Err(MemoryError::Invalid(format!(
            "{field} must be {min}..={max} characters"
        )));
    }
    Ok(())
}

fn validate_project_ref(project: &MemoryProjectRef, field: &str) -> Result<(), MemoryError> {
    validate_scalar_text(
        &format!("{field} label"),
        &project.label,
        1,
        MEMORY_PROJECT_LABEL_MAX_CHARS,
    )?;
    validate_scalar_text(&format!("{field} root"), &project.root, 1, 4_096)?;
    Ok(())
}

fn validate_import_document(document: &MemoryExportDocument) -> Result<(), MemoryError> {
    if document.format != MEMORY_IMPORT_FORMAT {
        return Err(MemoryError::Invalid(format!(
            "the import file is not an Elucid memory export (format must be \"{MEMORY_IMPORT_FORMAT}\")"
        )));
    }
    if document.version != MEMORY_IMPORT_VERSION {
        return Err(MemoryError::Invalid(format!(
            "unsupported memory export version: {} (only version {MEMORY_IMPORT_VERSION} is supported)",
            document.version
        )));
    }
    if document.entries.len() > MEMORY_IMPORT_MAX_ENTRIES {
        return Err(MemoryError::Invalid(format!(
            "the memory import has {} entries; the limit is {MEMORY_IMPORT_MAX_ENTRIES} entries",
            document.entries.len()
        )));
    }
    if let Some(project) = &document.project {
        validate_project_ref(project, "memory export project")?;
    }
    if let Some(profile) = &document.profile {
        validate_scalar_text(
            "the imported profile",
            &profile.content,
            1,
            AGENT_PROFILE_MAX_CHARS,
        )?;
    }
    for (index, entry) in document.entries.iter().enumerate() {
        validate_scalar_text(
            &format!("memory entry {index} title"),
            &entry.title,
            1,
            MEMORY_TITLE_MAX_CHARS,
        )?;
        validate_scalar_text(
            &format!("memory entry {index} content"),
            &entry.content,
            1,
            MEMORY_CONTENT_MAX_CHARS,
        )?;
        if entry.tags.len() > MEMORY_TAGS_MAX {
            return Err(MemoryError::Invalid(format!(
                "memory entry {index} has {} tags; the limit is {MEMORY_TAGS_MAX}",
                entry.tags.len()
            )));
        }
        for tag in &entry.tags {
            if tag.chars().count() > MEMORY_TAG_MAX_CHARS {
                return Err(MemoryError::Invalid(format!(
                    "memory entry {index} has a tag longer than {MEMORY_TAG_MAX_CHARS} characters"
                )));
            }
        }
        if entry.scope == MemoryScope::Project && document.project.is_none() {
            return Err(MemoryError::Invalid(format!(
                "memory entry {index} is project-scoped but the export has no project binding"
            )));
        }
    }
    Ok(())
}

fn scan_document_fields(document: &MemoryExportDocument, prefix: &str) -> Result<(), MemoryError> {
    if let Some(profile) = &document.profile {
        scan_required_field(&format!("{prefix}.profile"), &profile.content)?;
    }
    if let Some(project) = &document.project {
        scan_required_field(&format!("{prefix}.project.label"), &project.label)?;
        scan_required_field(&format!("{prefix}.project.root"), &project.root)?;
    }
    for (index, entry) in document.entries.iter().enumerate() {
        scan_required_field(&format!("{prefix}.entries[{index}].title"), &entry.title)?;
        scan_required_field(
            &format!("{prefix}.entries[{index}].content"),
            &entry.content,
        )?;
        for (tag_index, tag) in entry.tags.iter().enumerate() {
            scan_required_field(&format!("{prefix}.entries[{index}].tags[{tag_index}]"), tag)?;
        }
        if let Some(source_label) = &entry.source_label {
            scan_required_field(
                &format!("{prefix}.entries[{index}].sourceLabel"),
                source_label,
            )?;
        }
    }
    Ok(())
}

fn parse_import_bytes(bytes: &[u8]) -> Result<MemoryExportDocument, MemoryError> {
    if bytes.len() > MEMORY_IMPORT_MAX_BYTES {
        return Err(MemoryError::Invalid(format!(
            "the memory import file is {} bytes; the limit is {MEMORY_IMPORT_MAX_BYTES} bytes",
            bytes.len()
        )));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        MemoryError::Invalid("the memory import file is not valid UTF-8".to_owned())
    })?;
    scan_required_field("memory-import", text)?;
    let document: MemoryExportDocument = serde_json::from_str(text).map_err(|error| {
        MemoryError::Invalid(format!(
            "the memory import is not valid Elucid memory export v1 JSON (line {}, column {})",
            error.line(),
            error.column()
        ))
    })?;
    validate_import_document(&document)?;
    scan_document_fields(&document, "memory-import")?;
    Ok(document)
}

// ---------------------------------------------------------------------------
// Private staging and process-lifetime tokens
// ---------------------------------------------------------------------------

fn memory_staging_base(data_dir: &Path) -> PathBuf {
    data_dir.join("import-staging").join("memory")
}

fn set_private_dir(path: &Path) -> Result<(), MemoryError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).map_err(|error| {
            MemoryError::Invalid(format!(
                "could not protect the import staging folder: {error}"
            ))
        })?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn set_private_file(path: &Path) -> Result<(), MemoryError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|error| {
            MemoryError::Invalid(format!("could not protect the staged import file: {error}"))
        })?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Create or verify a private directory (never following a symlink).
fn ensure_private_dir(path: &Path) -> Result<(), MemoryError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() => {}
        Ok(_) => {
            return Err(MemoryError::Invalid(
                "the memory import staging area is not a private folder".to_owned(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => match fs::create_dir(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let metadata = fs::symlink_metadata(path).map_err(|_| {
                    MemoryError::Invalid(
                        "the memory import staging area could not be verified".to_owned(),
                    )
                })?;
                if !metadata.file_type().is_dir() {
                    return Err(MemoryError::Invalid(
                        "the memory import staging area is not a private folder".to_owned(),
                    ));
                }
            }
            Err(error) => {
                return Err(MemoryError::Invalid(format!(
                    "could not prepare the memory import staging area: {error}"
                )));
            }
        },
        Err(error) => {
            return Err(MemoryError::Invalid(format!(
                "could not inspect the memory import staging area: {error}"
            )));
        }
    }
    set_private_dir(path)
}

fn ensure_memory_staging_base(data_dir: &Path) -> Result<PathBuf, MemoryError> {
    let staging = data_dir.join("import-staging");
    ensure_private_dir(&staging)?;
    let base = staging.join("memory");
    ensure_private_dir(&base)?;
    Ok(base)
}

fn create_staging_dir(data_dir: &Path, token: &str) -> Result<PathBuf, MemoryError> {
    if !is_safe_token(token) {
        return Err(MemoryError::Invalid(
            "the staging token is not a safe folder name".to_owned(),
        ));
    }
    let base = ensure_memory_staging_base(data_dir)?;
    let directory = base.join(token);
    match fs::create_dir(&directory) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(MemoryError::Invalid(
                "the memory import staging folder already exists".to_owned(),
            ));
        }
        Err(error) => {
            return Err(MemoryError::Invalid(format!(
                "could not create the memory import staging folder: {error}"
            )));
        }
    }
    if let Err(error) = set_private_dir(&directory) {
        let _ = fs::remove_dir_all(&directory);
        return Err(error);
    }
    Ok(directory)
}

fn stage_source(data_dir: &Path, token: &str, bytes: &[u8]) -> Result<PathBuf, MemoryError> {
    let directory = create_staging_dir(data_dir, token)?;
    let file_path = directory.join(STAGED_SOURCE_FILE);
    let write = (|| -> Result<(), MemoryError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file_path)
            .map_err(|error| {
                MemoryError::Invalid(format!("could not stage the memory import file: {error}"))
            })?;
        set_private_file(&file_path)?;
        file.write_all(bytes).map_err(|error| {
            MemoryError::Invalid(format!("could not write the staged memory import: {error}"))
        })?;
        file.sync_all().map_err(|error| {
            MemoryError::Invalid(format!(
                "could not finish the staged memory import: {error}"
            ))
        })?;
        Ok(())
    })();
    if let Err(error) = write {
        let _ = fs::remove_dir_all(&directory);
        return Err(error);
    }
    Ok(directory)
}

fn read_limited_file(path: &Path, limit: usize, what: &str) -> Result<Vec<u8>, MemoryError> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| MemoryError::Invalid(format!("the selected {what} is no longer available")))?;
    if !metadata.file_type().is_file() {
        return Err(MemoryError::Invalid(format!(
            "the selected {what} is not a regular file"
        )));
    }
    let size = metadata.len();
    if size > limit as u64 {
        return Err(MemoryError::Invalid(format!(
            "the selected {what} is {size} bytes; the limit is {limit} bytes"
        )));
    }
    let file = fs::File::open(path)
        .map_err(|_| MemoryError::Invalid(format!("the selected {what} could not be opened")))?;
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            MemoryError::Invalid(format!("could not read the selected {what}: {error}"))
        })?;
    if bytes.len() > limit {
        return Err(MemoryError::Invalid(format!(
            "the selected {what} is {} bytes; the limit is {limit} bytes",
            bytes.len()
        )));
    }
    Ok(bytes)
}

fn read_import_file(path: &Path) -> Result<Vec<u8>, MemoryError> {
    read_limited_file(path, MEMORY_IMPORT_MAX_BYTES, "memory import file")
}

/// The staging folder itself must be a real directory, never a symlink or a
/// special entry. The digest check still protects staged content, but this
/// prevents a swapped staging parent from being followed at all.
fn verify_staging_directory(staging_dir: &Path) -> Result<(), MemoryError> {
    match fs::symlink_metadata(staging_dir) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            Ok(())
        }
        Ok(_) => Err(MemoryError::Invalid(
            "the memory import staging folder is not a real directory".to_owned(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(MemoryError::Invalid(
            "the memory import staging folder is missing".to_owned(),
        )),
        Err(error) => Err(MemoryError::Invalid(format!(
            "could not inspect the memory import staging folder: {error}"
        ))),
    }
}

fn read_staged_source(staging_dir: &Path) -> Result<Vec<u8>, MemoryError> {
    read_limited_file(
        &staging_dir.join(STAGED_SOURCE_FILE),
        MEMORY_IMPORT_MAX_BYTES,
        "staged memory import",
    )
}

fn remove_staging_dir(path: &Path) -> Result<bool, MemoryError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            match fs::remove_dir_all(path) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(MemoryError::Invalid(format!(
                    "could not remove the memory import staging folder: {error}"
                ))),
            }
        }
        Ok(metadata) if metadata.file_type().is_symlink() || metadata.file_type().is_file() => {
            // Removing the invalid entry itself never follows a symlink.
            match fs::remove_file(path) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(error) => Err(MemoryError::Invalid(format!(
                    "could not remove the invalid memory import staging entry: {error}"
                ))),
            }
        }
        Ok(_) => Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(MemoryError::Invalid(format!(
            "could not inspect the memory import staging folder: {error}"
        ))),
    }
}

/// Commit a fully written and fsynced private export temp file to its final
/// name without ever replacing an existing destination. On Linux/Android the
/// no-clobber rename is atomic. Other platforms use a hard link, which also
/// fails atomically when the destination already exists, then remove the temp.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn commit_export_temp(temp: &Path, destination: &Path) -> std::io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        temp,
        rustix::fs::CWD,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(std::io::Error::from)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn commit_export_temp(temp: &Path, destination: &Path) -> std::io::Result<()> {
    std::fs::hard_link(temp, destination)?;
    let _ = std::fs::remove_file(temp);
    Ok(())
}

fn remove_expired_orphan_dirs(
    base: &Path,
    now: i64,
    live_dirs: &HashSet<PathBuf>,
) -> Result<u64, MemoryError> {
    match fs::symlink_metadata(base) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => return Ok(0),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(MemoryError::Invalid(format!(
                "could not inspect the memory import staging area: {error}"
            )));
        }
    }
    let entries = match fs::read_dir(base) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(MemoryError::Invalid(format!(
                "could not inspect the memory import staging area: {error}"
            )));
        }
    };
    let mut removed = 0u64;
    for entry in entries {
        let entry = entry.map_err(|error| {
            MemoryError::Invalid(format!(
                "could not inspect the memory import staging area: {error}"
            ))
        })?;
        let path = entry.path();
        if live_dirs.contains(&path) {
            continue;
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(MemoryError::Invalid(format!(
                    "could not inspect the memory import staging area: {error}"
                )));
            }
        };
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let modified_ms = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_millis()).ok());
        let Some(modified_ms) = modified_ms else {
            continue;
        };
        if now.saturating_sub(modified_ms) < MEMORY_TOKEN_TTL_MS {
            continue;
        }
        if remove_staging_dir(&path)? {
            removed = removed.saturating_add(1);
        }
    }
    Ok(removed)
}

/// Sweep abandoned `import-staging/memory` directories older than the token
/// TTL. This is the Task 6-owned file-layer sweep; it never touches the skills
/// namespace.
pub fn sweep_memory_staging_orphans(data_dir: &Path, now: i64) -> Result<u64, MemoryError> {
    let base = memory_staging_base(data_dir);
    match fs::symlink_metadata(&base) {
        Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {}
        Ok(_) => {
            return Err(MemoryError::Invalid(
                "the memory import staging area is not a private folder".to_owned(),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(error) => {
            return Err(MemoryError::Invalid(format!(
                "could not inspect the memory import staging area: {error}"
            )));
        }
    }
    remove_expired_orphan_dirs(&base, now, &HashSet::new())
}

#[derive(Debug, Clone)]
enum PickerTarget {
    ImportSource { path: PathBuf },
    ExportDestination { parent: PathBuf, file_name: String },
}

#[derive(Debug, Clone)]
struct PickerRecord {
    target: PickerTarget,
    label: String,
    purpose: PathSelectionPurpose,
    expires_at_ms: i64,
}

#[derive(Debug, Clone)]
struct ReviewRecord {
    token: String,
    expires_at_ms: i64,
    staging_dir: PathBuf,
    source_label: String,
    source_digest: String,
    source_bytes: u64,
    options: MemoryImportOptions,
    current_project_root: Option<String>,
    profile_hash_at_preview: Option<String>,
}

#[derive(Debug, Clone)]
enum RegisteredMemoryToken {
    Picker(PickerRecord),
    Review(ReviewRecord),
}

/// Process-lifetime memory picker and import-review token store.
pub struct MemoryTokenRegistry {
    data_dir: PathBuf,
    tokens: Mutex<HashMap<String, RegisteredMemoryToken>>,
}

impl MemoryTokenRegistry {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            tokens: Mutex::new(HashMap::new()),
        }
    }

    fn lock_tokens(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, HashMap<String, RegisteredMemoryToken>>, MemoryError>
    {
        self.tokens.lock().map_err(|_| {
            MemoryError::Invalid("the memory import token store is unavailable".to_owned())
        })
    }

    /// Issue a one-use token bound to an existing regular file selected as a
    /// memory import source.
    pub fn issue_import_source_at(
        &self,
        path: &Path,
        now: i64,
    ) -> Result<PathSelectionToken, MemoryError> {
        let canonical = fs::canonicalize(path).map_err(|_| {
            MemoryError::Invalid("the selected memory import file is not available".to_owned())
        })?;
        let metadata = fs::metadata(&canonical).map_err(|_| {
            MemoryError::Invalid("the selected memory import file is not available".to_owned())
        })?;
        if !metadata.is_file() {
            return Err(MemoryError::Invalid(
                "the selected memory import source is not a regular file".to_owned(),
            ));
        }
        let label = canonical.to_string_lossy().into_owned();
        let token = format!("memsel_{}", Uuid::new_v4().simple());
        let expires_at_ms = now.saturating_add(MEMORY_TOKEN_TTL_MS);
        let record = PickerRecord {
            target: PickerTarget::ImportSource { path: canonical },
            label: label.clone(),
            purpose: PathSelectionPurpose::MemoryImport,
            expires_at_ms,
        };
        self.lock_tokens()?
            .insert(token.clone(), RegisteredMemoryToken::Picker(record));
        Ok(PathSelectionToken {
            token,
            label,
            purpose: PathSelectionPurpose::MemoryImport,
            expires_at_ms,
        })
    }

    /// Issue a one-use token bound to an exact export file path. The file may
    /// not exist yet; an existing file is never overwritten by the export.
    pub fn issue_export_destination_at(
        &self,
        path: &Path,
        now: i64,
    ) -> Result<PathSelectionToken, MemoryError> {
        let file_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .ok_or_else(|| {
                MemoryError::Invalid("choose a file name for the memory export".to_owned())
            })?;
        let parent = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let parent = fs::canonicalize(parent).map_err(|_| {
            MemoryError::Invalid("the export destination folder is not available".to_owned())
        })?;
        let metadata = fs::metadata(&parent).map_err(|_| {
            MemoryError::Invalid("the export destination folder is not available".to_owned())
        })?;
        if !metadata.is_dir() {
            return Err(MemoryError::Invalid(
                "the export destination parent is not a folder".to_owned(),
            ));
        }
        let target = parent.join(&file_name);
        if let Ok(existing) = fs::symlink_metadata(&target)
            && existing.file_type().is_dir()
        {
            return Err(MemoryError::Invalid(
                "the export destination is a folder; choose a file name".to_owned(),
            ));
        }
        let label = target.to_string_lossy().into_owned();
        let token = format!("memsel_{}", Uuid::new_v4().simple());
        let expires_at_ms = now.saturating_add(MEMORY_TOKEN_TTL_MS);
        let record = PickerRecord {
            target: PickerTarget::ExportDestination { parent, file_name },
            label: label.clone(),
            purpose: PathSelectionPurpose::MemoryExport,
            expires_at_ms,
        };
        self.lock_tokens()?
            .insert(token.clone(), RegisteredMemoryToken::Picker(record));
        Ok(PathSelectionToken {
            token,
            label,
            purpose: PathSelectionPurpose::MemoryExport,
            expires_at_ms,
        })
    }

    pub fn issue_import_source(&self, path: &Path) -> Result<PathSelectionToken, MemoryError> {
        self.issue_import_source_at(path, now_ms())
    }

    pub fn issue_export_destination(&self, path: &Path) -> Result<PathSelectionToken, MemoryError> {
        self.issue_export_destination_at(path, now_ms())
    }

    fn take_picker(
        &self,
        token: &str,
        expected: PathSelectionPurpose,
        now: i64,
    ) -> Result<(PathBuf, String), MemoryError> {
        let mut tokens = self.lock_tokens()?;
        let Some(entry) = tokens.get(token).cloned() else {
            return Err(MemoryError::NotFound(
                "the selected file token is not valid for this operation".to_owned(),
            ));
        };
        let RegisteredMemoryToken::Picker(record) = entry else {
            return Err(MemoryError::Invalid(
                "the token is not a file selection token".to_owned(),
            ));
        };
        if record.purpose != expected {
            return Err(MemoryError::Invalid(
                "the selected file token is bound to a different operation".to_owned(),
            ));
        }
        if now >= record.expires_at_ms {
            tokens.remove(token);
            return Err(MemoryError::NotFound(
                "the selected file token has expired or was already used".to_owned(),
            ));
        }
        tokens.remove(token);
        drop(tokens);
        match record.target {
            PickerTarget::ImportSource { path } => {
                let canonical = fs::canonicalize(&path).map_err(|_| {
                    MemoryError::Invalid(
                        "the selected memory import file is no longer available".to_owned(),
                    )
                })?;
                if canonical != path {
                    return Err(MemoryError::Invalid(
                        "the selected memory import file changed since it was selected".to_owned(),
                    ));
                }
                let metadata = fs::metadata(&canonical).map_err(|_| {
                    MemoryError::Invalid(
                        "the selected memory import file is no longer available".to_owned(),
                    )
                })?;
                if !metadata.is_file() {
                    return Err(MemoryError::Invalid(
                        "the selected memory import source is not a regular file".to_owned(),
                    ));
                }
                Ok((canonical, record.label))
            }
            PickerTarget::ExportDestination { parent, file_name } => {
                let current_parent = fs::canonicalize(&parent).map_err(|_| {
                    MemoryError::Invalid(
                        "the export destination folder is no longer available".to_owned(),
                    )
                })?;
                if current_parent != parent {
                    return Err(MemoryError::Invalid(
                        "the export destination folder changed since it was selected".to_owned(),
                    ));
                }
                let metadata = fs::metadata(&current_parent).map_err(|_| {
                    MemoryError::Invalid(
                        "the export destination folder is no longer available".to_owned(),
                    )
                })?;
                if !metadata.is_dir() {
                    return Err(MemoryError::Invalid(
                        "the export destination parent is not a folder".to_owned(),
                    ));
                }
                Ok((current_parent.join(file_name), record.label))
            }
        }
    }

    fn take_import_source(&self, token: &str, now: i64) -> Result<(PathBuf, String), MemoryError> {
        self.take_picker(token, PathSelectionPurpose::MemoryImport, now)
    }

    fn take_export_destination(
        &self,
        token: &str,
        now: i64,
    ) -> Result<(PathBuf, String), MemoryError> {
        self.take_picker(token, PathSelectionPurpose::MemoryExport, now)
    }

    fn register_review(&self, record: ReviewRecord) -> Result<(), MemoryError> {
        let mut tokens = self.lock_tokens()?;
        if tokens.contains_key(&record.token) {
            return Err(MemoryError::Conflict(
                "the memory import preview token collided; try the preview again".to_owned(),
            ));
        }
        tokens.insert(record.token.clone(), RegisteredMemoryToken::Review(record));
        Ok(())
    }

    fn take_review(&self, token: &str, now: i64) -> Result<ReviewRecord, MemoryError> {
        let mut tokens = self.lock_tokens()?;
        let Some(entry) = tokens.get(token).cloned() else {
            return Err(MemoryError::NotFound(
                "the memory import preview token is not valid; preview the import again".to_owned(),
            ));
        };
        let RegisteredMemoryToken::Review(record) = entry else {
            return Err(MemoryError::Invalid(
                "the token is not a memory import preview token".to_owned(),
            ));
        };
        tokens.remove(token);
        drop(tokens);
        if now >= record.expires_at_ms {
            let _ = remove_staging_dir(&record.staging_dir);
            return Err(MemoryError::NotFound(
                "the memory import preview token has expired or was already used".to_owned(),
            ));
        }
        if let Err(error) = verify_staging_directory(&record.staging_dir) {
            let _ = remove_staging_dir(&record.staging_dir);
            return Err(error);
        }
        Ok(record)
    }

    /// Remove expired tokens and their staging directories, plus staged
    /// directories older than the TTL that no live review token owns.
    pub fn sweep(&self, now: i64) -> Result<u64, MemoryError> {
        let mut expired_dirs = Vec::new();
        let mut live_dirs = HashSet::new();
        let mut removed = 0u64;
        {
            let mut tokens = self.lock_tokens()?;
            let expired = tokens
                .iter()
                .filter_map(|(token, entry)| match entry {
                    RegisteredMemoryToken::Picker(record) if now >= record.expires_at_ms => {
                        Some(token.clone())
                    }
                    RegisteredMemoryToken::Review(record) if now >= record.expires_at_ms => {
                        Some(token.clone())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            for token in expired {
                if let Some(entry) = tokens.remove(&token) {
                    removed = removed.saturating_add(1);
                    if let RegisteredMemoryToken::Review(record) = entry {
                        expired_dirs.push(record.staging_dir);
                    }
                }
            }
            for entry in tokens.values() {
                if let RegisteredMemoryToken::Review(record) = entry {
                    live_dirs.insert(record.staging_dir.clone());
                }
            }
        }
        for directory in expired_dirs {
            if remove_staging_dir(&directory)? {
                removed = removed.saturating_add(1);
            }
        }
        removed = removed.saturating_add(remove_expired_orphan_dirs(
            &memory_staging_base(&self.data_dir),
            now,
            &live_dirs,
        )?);
        Ok(removed)
    }

    /// In a fresh process no staging directory can be owned by a live token,
    /// so every leftover memory staging directory is removed.
    pub fn sweep_startup(&self, _now: i64) -> Result<u64, MemoryError> {
        self.wipe_all()
    }

    /// Clear every memory picker/import token and remove every memory staging
    /// directory. Task 7's P3-17 full wipe calls this hook.
    pub fn wipe_all(&self) -> Result<u64, MemoryError> {
        {
            let mut tokens = self.lock_tokens()?;
            tokens.clear();
        }
        let base = memory_staging_base(&self.data_dir);
        match fs::symlink_metadata(&base) {
            Ok(metadata) if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() => {
            }
            Ok(_) => return Ok(0),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => {
                return Err(MemoryError::Invalid(format!(
                    "could not inspect the memory import staging area: {error}"
                )));
            }
        }
        let entries = match fs::read_dir(&base) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => {
                return Err(MemoryError::Invalid(format!(
                    "could not inspect the memory import staging area: {error}"
                )));
            }
        };
        let mut removed = 0u64;
        for entry in entries {
            let entry = entry.map_err(|error| {
                MemoryError::Invalid(format!(
                    "could not inspect the memory import staging area: {error}"
                ))
            })?;
            if remove_staging_dir(&entry.path())? {
                removed = removed.saturating_add(1);
            }
        }
        Ok(removed)
    }

    /// Live file-layer counts. `staged_previews` counts memory staging
    /// directories; `staged_tokens` counts live import review tokens (the
    /// tokens that own a staged preview), matching the Task 4 skill counts.
    pub fn counts(&self) -> MemoryStagingCounts {
        let staged_tokens = self
            .lock_tokens()
            .map(|tokens| {
                let review = tokens
                    .values()
                    .filter(|token| matches!(token, RegisteredMemoryToken::Review(_)))
                    .count();
                u64::try_from(review).unwrap_or(u64::MAX)
            })
            .unwrap_or(0);
        let mut staged_previews = 0u64;
        let base = memory_staging_base(&self.data_dir);
        if fs::symlink_metadata(&base).is_ok_and(|metadata| {
            metadata.file_type().is_dir() && !metadata.file_type().is_symlink()
        }) && let Ok(entries) = fs::read_dir(&base)
        {
            for entry in entries.flatten() {
                if entry
                    .file_type()
                    .map(|kind| kind.is_dir() && !kind.is_symlink())
                    .unwrap_or(false)
                {
                    staged_previews = staged_previews.saturating_add(1);
                }
            }
        }
        MemoryStagingCounts {
            staged_previews,
            staged_tokens,
        }
    }
}

// ---------------------------------------------------------------------------
// Import planning and service
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct ImportEntryPlan {
    target: MemoryScope,
    target_project_root: Option<String>,
    duplicate: bool,
    duplicate_of: Option<u64>,
    pinned_applied: bool,
    content_hash: String,
}

#[derive(Debug, Clone)]
struct ImportPlan {
    options: MemoryImportOptions,
    rows: Vec<ImportEntryPlan>,
    duplicate_count: u64,
    import_count: u64,
    pinned_source_count: u64,
    pinned_import_count: u64,
    target_mapping: MemoryImportTargetMapping,
    effects: MemoryImportEffects,
    blocking_reasons: Vec<String>,
    warnings: Vec<String>,
    profile_diff_blocked: bool,
    scanner_failed: bool,
    secret_blocked: bool,
    profile_replacement: bool,
    profile_imported: Option<String>,
    current_profile_content: Option<String>,
    current_profile_hash: Option<String>,
    current_project_ref: Option<MemoryProjectRef>,
}

fn entry_text_bytes(entry: &MemoryEntryExport) -> u64 {
    let tag_bytes = entry
        .tags
        .iter()
        .map(|tag| u64::try_from(tag.len()).unwrap_or(u64::MAX))
        .fold(0u64, u64::saturating_add);
    u64::try_from(entry.title.len())
        .unwrap_or(u64::MAX)
        .saturating_add(u64::try_from(entry.content.len()).unwrap_or(u64::MAX))
        .saturating_add(tag_bytes)
}

fn join_u64(values: u64, add: u64) -> u64 {
    values.saturating_add(add)
}

fn limitations_warning() -> String {
    "Secret scanning is heuristic; it can miss unlabelled or novel secrets, so a clean scan is not a guarantee that the data contains no secrets."
        .to_owned()
}

fn export_warnings() -> Vec<String> {
    vec![
        "Memory exports are plaintext JSON. Keep the export file private.".to_owned(),
        "The complete export was rescanned with the current secret detector, but detection is heuristic and does not guarantee the file is free of secrets."
            .to_owned(),
        "Only the global profile, active global entries and active entries for the current project are exported. Sessions, proposals, import history and other projects are excluded."
            .to_owned(),
    ]
}

fn resolve_options(
    options: Option<MemoryImportOptions>,
    project_root: Option<&str>,
) -> Result<MemoryImportOptions, MemoryError> {
    let options = match options {
        Some(options) => options,
        None => MemoryImportOptions {
            project_mapping: if project_root.is_some() {
                MemoryImportProjectMapping::CurrentProject
            } else {
                MemoryImportProjectMapping::Global
            },
            replace_profile: false,
            preserve_pins: false,
        },
    };
    if options.project_mapping == MemoryImportProjectMapping::CurrentProject
        && project_root.is_none()
    {
        return Err(MemoryError::Invalid(
            "project entries cannot be mapped to the current project because no project is open; map them to global or open a project"
                .to_owned(),
        ));
    }
    Ok(options)
}

fn scan_metadata_block(
    label: &str,
    text: &str,
    message: &str,
    blocking_reasons: &mut Vec<String>,
    scanner_failed: &mut bool,
    secret_blocked: &mut bool,
) {
    match scan_text(Some(label), text) {
        Ok(findings) if findings.is_empty() => {}
        Ok(findings) => {
            *secret_blocked = true;
            blocking_reasons.push(format!("{message} ({})", findings_summary(&findings)));
        }
        Err(error) => {
            *scanner_failed = true;
            blocking_reasons.push(format!(
                "the secret scanner failed while checking {label}: {error}"
            ));
        }
    }
}

#[derive(Clone)]
pub struct MemoryImportService {
    store: Arc<Store>,
    data_dir: PathBuf,
    tokens: Arc<MemoryTokenRegistry>,
}

impl MemoryImportService {
    pub fn new(
        store: Arc<Store>,
        data_dir: impl Into<PathBuf>,
        tokens: Arc<MemoryTokenRegistry>,
    ) -> Self {
        Self {
            store,
            data_dir: data_dir.into(),
            tokens,
        }
    }

    pub fn issue_import_source(
        &self,
        path: &Path,
        now: i64,
    ) -> Result<PathSelectionToken, MemoryError> {
        self.tokens.issue_import_source_at(path, now)
    }

    pub fn issue_export_destination(
        &self,
        path: &Path,
        now: i64,
    ) -> Result<PathSelectionToken, MemoryError> {
        self.tokens.issue_export_destination_at(path, now)
    }

    pub fn staging_counts(&self) -> MemoryStagingCounts {
        self.tokens.counts()
    }

    pub fn wipe_staging(&self) -> Result<u64, MemoryError> {
        self.tokens.wipe_all()
    }

    fn import_target_hashes(
        &self,
        target: &MemoryTarget,
        limit: u64,
    ) -> Result<HashSet<String>, MemoryError> {
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        Ok(self
            .store
            .memory_entries(target, limit)?
            .into_iter()
            .map(|entry| entry.content_hash)
            .collect())
    }

    fn build_plan(
        &self,
        document: &MemoryExportDocument,
        options: &MemoryImportOptions,
        project_root: Option<&str>,
        source_label: &str,
        now: i64,
    ) -> Result<ImportPlan, MemoryError> {
        self.store.sweep_agent_data(now)?;
        let current_profile = self.store.agent_profile()?;
        let current_profile_content = current_profile
            .as_ref()
            .map(|profile| profile.content.clone());
        let current_profile_hash = current_profile_content.as_deref().map(profile_content_hash);

        let project_target = match options.project_mapping {
            MemoryImportProjectMapping::CurrentProject => {
                let root = project_root.ok_or_else(|| {
                    MemoryError::Invalid(
                        "project entries cannot be mapped to the current project because no project is open"
                            .to_owned(),
                    )
                })?;
                let target = MemoryTarget::project(root);
                target.validate()?;
                Some((root.to_owned(), target))
            }
            MemoryImportProjectMapping::Global => None,
        };
        let project_limit = MEMORY_ARCHIVE_PROJECT_ENTRIES;
        let project_hashes = match &project_target {
            Some((_, target)) => Some(self.import_target_hashes(target, project_limit)?),
            None => None,
        };
        let global_target = MemoryTarget::global();
        let global_hashes =
            self.import_target_hashes(&global_target, MEMORY_ARCHIVE_GLOBAL_ENTRIES)?;

        let mut seen_global = HashMap::<String, u64>::new();
        let mut seen_project = HashMap::<String, u64>::new();
        let mut rows = Vec::with_capacity(document.entries.len());
        let mut duplicate_count = 0u64;
        let mut import_count = 0u64;
        let mut pinned_source_count = 0u64;
        let mut pinned_import_count = 0u64;
        let mut global_imported = 0u64;
        let mut project_imported = 0u64;
        let mut global_added_bytes = 0u64;
        let mut project_added_bytes = 0u64;
        let mut global_pinned_added = 0u64;
        let mut project_pinned_added = 0u64;
        for (index, entry) in document.entries.iter().enumerate() {
            if entry.pinned {
                pinned_source_count = pinned_source_count.saturating_add(1);
            }
            let (target, target_project_root) = match entry.scope {
                MemoryScope::Project
                    if options.project_mapping == MemoryImportProjectMapping::CurrentProject =>
                {
                    let (root, _) = project_target.as_ref().ok_or_else(|| {
                        MemoryError::Invalid(
                            "project entries cannot be mapped to the current project because no project is open"
                                .to_owned(),
                        )
                    })?;
                    (MemoryScope::Project, Some(root.clone()))
                }
                _ => (MemoryScope::Global, None),
            };
            let content_hash =
                memory_content_hash(entry.category, &entry.title, &entry.content, &entry.tags);
            let duplicate_in_target = match target {
                MemoryScope::Global => global_hashes.contains(&content_hash),
                MemoryScope::Project => project_hashes
                    .as_ref()
                    .map(|hashes| hashes.contains(&content_hash))
                    .unwrap_or(false),
            };
            let seen = match target {
                MemoryScope::Global => &mut seen_global,
                MemoryScope::Project => &mut seen_project,
            };
            let duplicate_of = if duplicate_in_target {
                None
            } else {
                seen.get(&content_hash).copied()
            };
            seen.entry(content_hash.clone()).or_insert(index as u64);
            let duplicate = duplicate_in_target || duplicate_of.is_some();
            let pinned_applied = options.preserve_pins && entry.pinned && !duplicate;
            let bytes = entry_text_bytes(entry);
            if duplicate {
                duplicate_count = duplicate_count.saturating_add(1);
            } else {
                import_count = import_count.saturating_add(1);
                match target {
                    MemoryScope::Global => {
                        global_imported = global_imported.saturating_add(1);
                        global_added_bytes = join_u64(global_added_bytes, bytes);
                        if pinned_applied {
                            pinned_import_count = pinned_import_count.saturating_add(1);
                            global_pinned_added =
                                join_u64(global_pinned_added, entry.content.chars().count() as u64);
                        }
                    }
                    MemoryScope::Project => {
                        project_imported = project_imported.saturating_add(1);
                        project_added_bytes = join_u64(project_added_bytes, bytes);
                        if pinned_applied {
                            pinned_import_count = pinned_import_count.saturating_add(1);
                            project_pinned_added = join_u64(
                                project_pinned_added,
                                entry.content.chars().count() as u64,
                            );
                        }
                    }
                }
            }
            rows.push(ImportEntryPlan {
                target,
                target_project_root,
                duplicate,
                duplicate_of,
                pinned_applied,
                content_hash,
            });
        }

        let global_usage = self.store.memory_scope_usage(&global_target)?;
        let project_usage = match &project_target {
            Some((root, target)) => {
                let usage = self.store.memory_scope_usage(target)?;
                Some((root.clone(), usage))
            }
            None => None,
        };
        let app_usage = self.store.memory_archive_usage()?;
        let live_batches = self
            .store
            .import_batches(
                usize::try_from(MEMORY_IMPORT_LIVE_BATCH_MAX)
                    .unwrap_or(usize::MAX)
                    .saturating_add(1),
            )?
            .len() as u64;
        let profile_imported = document
            .profile
            .as_ref()
            .map(|profile| profile.content.clone());
        let profile_replacement = options.replace_profile && profile_imported.is_some();
        let profile_chars_before = current_profile_content
            .as_ref()
            .map(|content| content.chars().count() as u64)
            .unwrap_or(0);
        let profile_chars_after = if profile_replacement {
            profile_imported
                .as_ref()
                .map(|content| content.chars().count() as u64)
                .unwrap_or(0)
        } else {
            profile_chars_before
        };

        let global_effect = MemoryImportScopeEffect {
            entries_before: global_usage.entries,
            entries_after: global_usage.entries.saturating_add(global_imported),
            entries_limit: MEMORY_ARCHIVE_GLOBAL_ENTRIES,
            text_bytes_before: global_usage.text_bytes,
            text_bytes_after: global_usage.text_bytes.saturating_add(global_added_bytes),
            text_bytes_limit: MEMORY_ARCHIVE_GLOBAL_BYTES,
            pinned_chars_before: global_usage.pinned_chars,
            pinned_chars_after: global_usage
                .pinned_chars
                .saturating_add(global_pinned_added),
            pinned_chars_limit: MEMORY_PINNED_GLOBAL_MAX_CHARS as u64,
        };
        let project_effect = project_usage
            .as_ref()
            .map(|(_, usage)| MemoryImportScopeEffect {
                entries_before: usage.entries,
                entries_after: usage.entries.saturating_add(project_imported),
                entries_limit: MEMORY_ARCHIVE_PROJECT_ENTRIES,
                text_bytes_before: usage.text_bytes,
                text_bytes_after: usage.text_bytes.saturating_add(project_added_bytes),
                text_bytes_limit: MEMORY_ARCHIVE_PROJECT_BYTES,
                pinned_chars_before: usage.pinned_chars,
                pinned_chars_after: usage.pinned_chars.saturating_add(project_pinned_added),
                pinned_chars_limit: MEMORY_PINNED_PROJECT_MAX_CHARS as u64,
            });
        let effects = MemoryImportEffects {
            source_entries: document.entries.len() as u64,
            import_entries: import_count,
            duplicate_entries: duplicate_count,
            pinned_source: pinned_source_count,
            pinned_import: pinned_import_count,
            global: global_effect,
            project: project_effect,
            app_entries_before: app_usage.entries,
            app_entries_after: app_usage.entries.saturating_add(import_count),
            app_entries_limit: MEMORY_ARCHIVE_TOTAL_ENTRIES,
            app_text_bytes_before: app_usage.text_bytes,
            app_text_bytes_after: app_usage
                .text_bytes
                .saturating_add(global_added_bytes)
                .saturating_add(project_added_bytes),
            app_text_bytes_limit: MEMORY_ARCHIVE_TOTAL_BYTES,
            live_batches,
            live_batch_limit: MEMORY_IMPORT_LIVE_BATCH_MAX,
            profile_replacement,
            profile_chars_before,
            profile_chars_after,
        };
        let target_mapping = MemoryImportTargetMapping {
            project_mapping: options.project_mapping,
            global_entries: global_imported,
            project_entries: project_imported,
            source_project: document.project.clone(),
        };
        let target_mapping_json = serde_json::to_string(&target_mapping).map_err(|_| {
            MemoryError::Invalid("the import target mapping could not be serialized".to_owned())
        })?;

        let mut blocking_reasons = Vec::new();
        let mut profile_diff_blocked = false;
        let mut scanner_failed = false;
        let mut secret_blocked = false;
        if effects.global.entries_after > effects.global.entries_limit {
            blocking_reasons.push(format!(
                "the import would exceed the global memory archive cap: {} entries of {}",
                effects.global.entries_after, effects.global.entries_limit
            ));
        }
        if effects.global.text_bytes_after > effects.global.text_bytes_limit {
            blocking_reasons.push(format!(
                "the import would exceed the global memory archive text budget: {} bytes of {}",
                effects.global.text_bytes_after, effects.global.text_bytes_limit
            ));
        }
        if global_pinned_added > 0
            && effects.global.pinned_chars_after > effects.global.pinned_chars_limit
        {
            blocking_reasons.push(format!(
                "preserving pins would exceed the global pinned memory budget: {} characters of {}",
                effects.global.pinned_chars_after, effects.global.pinned_chars_limit
            ));
        }
        if let Some(project_effect) = &effects.project {
            if project_effect.entries_after > project_effect.entries_limit {
                blocking_reasons.push(format!(
                    "the import would exceed the current project memory archive cap: {} entries of {}",
                    project_effect.entries_after, project_effect.entries_limit
                ));
            }
            if project_effect.text_bytes_after > project_effect.text_bytes_limit {
                blocking_reasons.push(format!(
                    "the import would exceed the current project memory archive text budget: {} bytes of {}",
                    project_effect.text_bytes_after, project_effect.text_bytes_limit
                ));
            }
            if project_pinned_added > 0
                && project_effect.pinned_chars_after > project_effect.pinned_chars_limit
            {
                blocking_reasons.push(format!(
                    "preserving pins would exceed the current project pinned memory budget: {} characters of {}",
                    project_effect.pinned_chars_after, project_effect.pinned_chars_limit
                ));
            }
        }
        if effects.app_entries_after > effects.app_entries_limit {
            blocking_reasons.push(format!(
                "the import would exceed the app-wide memory archive cap: {} entries of {}",
                effects.app_entries_after, effects.app_entries_limit
            ));
        }
        if effects.app_text_bytes_after > effects.app_text_bytes_limit {
            blocking_reasons.push(format!(
                "the import would exceed the app-wide memory archive text budget: {} bytes of {}",
                effects.app_text_bytes_after, effects.app_text_bytes_limit
            ));
        }
        if effects.live_batches >= effects.live_batch_limit {
            blocking_reasons.push(format!(
                "the import batch limit is full: {} live batches of {}; undo an import or wait for expiry",
                effects.live_batches, effects.live_batch_limit
            ));
        }
        if import_count == 0 && !profile_replacement {
            blocking_reasons.push(
                "nothing to import: every entry already exists in the target and profile replacement is not enabled"
                    .to_owned(),
            );
        }
        scan_metadata_block(
            "memory-import.source-label",
            source_label,
            "the import file path contains a suspected secret and cannot be recorded in the import history",
            &mut blocking_reasons,
            &mut scanner_failed,
            &mut secret_blocked,
        );
        scan_metadata_block(
            "memory-import.target-mapping",
            &target_mapping_json,
            "the import target mapping contains a suspected secret and cannot be recorded in the import history",
            &mut blocking_reasons,
            &mut scanner_failed,
            &mut secret_blocked,
        );
        // A profile diff would otherwise echo the current profile. Never
        // return a matched value in that diff; a replacement that would copy
        // the current profile into the batch snapshot is blocked outright.
        if document.profile.is_some()
            && let Some(previous) = current_profile_content.as_deref()
        {
            match scan_text(Some("memory-import.current-profile"), previous) {
                Ok(findings) if findings.is_empty() => {}
                Ok(findings) => {
                    profile_diff_blocked = true;
                    if profile_replacement {
                        secret_blocked = true;
                        blocking_reasons.push(format!(
                            "the current profile contains a suspected secret and cannot be retained for undo; remove or replace it before importing ({})",
                            findings_summary(&findings)
                        ));
                    }
                }
                Err(error) => {
                    profile_diff_blocked = true;
                    if profile_replacement {
                        scanner_failed = true;
                        blocking_reasons.push(format!(
                            "the secret scanner failed while checking the current profile: {error}"
                        ));
                    }
                }
            }
        }
        if project_imported > 0
            && let Some(root) = project_target.as_ref().map(|(root, _)| root.as_str())
        {
            scan_metadata_block(
                "memory-import.current-project",
                root,
                "the current project path contains a suspected secret and cannot be recorded in the import history",
                &mut blocking_reasons,
                &mut scanner_failed,
                &mut secret_blocked,
            );
        }
        let mut warnings = vec![
            "Memory import files are plaintext JSON; keep them private.".to_owned(),
            "Existing memory is never overwritten: entries whose content hash already exists in the target are skipped.".to_owned(),
            limitations_warning(),
        ];
        if profile_diff_blocked {
            warnings.push(
                "The current profile failed the secret scan, so the profile diff is not shown."
                    .to_owned(),
            );
        }
        if !options.preserve_pins && pinned_source_count > 0 {
            warnings.push(
                "Pinned entries in the file will be imported unpinned because pin preservation is off."
                    .to_owned(),
            );
        }
        if !options.replace_profile && document.profile.is_some() {
            warnings.push(
                "The exported profile will be skipped because profile replacement is off."
                    .to_owned(),
            );
        }
        if profile_replacement {
            warnings.push(
                "The current profile will be replaced; its previous content is kept for undo until the import batch expires."
                    .to_owned(),
            );
        }
        if options.project_mapping == MemoryImportProjectMapping::Global
            && document
                .entries
                .iter()
                .any(|entry| entry.scope == MemoryScope::Project)
        {
            warnings.push(
                "Project-scoped entries in this file will be imported as global memory.".to_owned(),
            );
        }
        if options.project_mapping == MemoryImportProjectMapping::CurrentProject
            && let Some(source_project) = &document.project
            && project_root.is_some_and(|root| root != source_project.root)
        {
            warnings.push(
                "Project-scoped entries will be added to the current project; the export's source project binding is not changed."
                    .to_owned(),
            );
        }
        Ok(ImportPlan {
            options: options.clone(),
            rows,
            duplicate_count,
            import_count,
            pinned_source_count,
            pinned_import_count,
            target_mapping,
            effects,
            blocking_reasons,
            warnings,
            profile_diff_blocked,
            scanner_failed,
            secret_blocked,
            profile_replacement,
            profile_imported,
            current_profile_content,
            current_profile_hash,
            current_project_ref: project_root.map(project_ref_from_root),
        })
    }

    fn preview_dto(
        &self,
        document: &MemoryExportDocument,
        plan: &ImportPlan,
        record: &ReviewRecord,
    ) -> MemoryImportPreview {
        let entries = document
            .entries
            .iter()
            .zip(plan.rows.iter())
            .enumerate()
            .map(|(index, (entry, row))| MemoryImportEntryPreview {
                index: index as u64,
                scope: entry.scope,
                target: row.target,
                category: entry.category,
                title: entry.title.clone(),
                tags: entry.tags.clone(),
                source_pinned: entry.pinned,
                pinned_applied: row.pinned_applied,
                content_hash: row.content_hash.clone(),
                duplicate: row.duplicate,
                duplicate_of: row.duplicate_of,
            })
            .collect::<Vec<_>>();
        MemoryImportPreview {
            review_token: record.token.clone(),
            expires_at_ms: record.expires_at_ms,
            format: document.format.clone(),
            version: document.version,
            exported_at_ms: document.exported_at_ms,
            source_label: record.source_label.clone(),
            source_digest: record.source_digest.clone(),
            source_bytes: record.source_bytes,
            source_project: document.project.clone(),
            current_project: plan.current_project_ref.clone(),
            options: plan.options.clone(),
            entries,
            entry_count: document.entries.len() as u64,
            duplicate_count: plan.duplicate_count,
            import_count: plan.import_count,
            pinned_source_count: plan.pinned_source_count,
            pinned_import_count: plan.pinned_import_count,
            profile_present: document.profile.is_some(),
            profile_replacement: plan.profile_replacement,
            profile_diff: if plan.profile_diff_blocked {
                None
            } else {
                document.profile.as_ref().map(|profile| {
                    profile_diff(plan.current_profile_content.as_deref(), &profile.content)
                })
            },
            effects: plan.effects.clone(),
            can_import: plan.blocking_reasons.is_empty(),
            blocking_reasons: plan.blocking_reasons.clone(),
            warnings: plan.warnings.clone(),
        }
    }

    fn plan_blocking_error(plan: &ImportPlan) -> MemoryError {
        let summary = plan.blocking_reasons.join("; ");
        if plan.scanner_failed {
            MemoryError::Scanner(format!(
                "the memory import was refused because the secret scanner failed: {summary}"
            ))
        } else if plan.secret_blocked {
            MemoryError::Secret(summary)
        } else {
            MemoryError::Conflict(format!("the memory import cannot be applied: {summary}"))
        }
    }

    pub fn preview(
        &self,
        source_token: &str,
        options: Option<MemoryImportOptions>,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<MemoryImportPreview, MemoryError> {
        let (path, source_label) = self.tokens.take_import_source(source_token, now)?;
        let options = resolve_options(options, project_root)?;
        let bytes = read_import_file(&path)?;
        let source_digest = sha256_hex(&bytes);
        let source_bytes = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let document = parse_import_bytes(&bytes)?;
        let review_token = format!("memimp_{}", Uuid::new_v4().simple());
        let staging_dir = stage_source(&self.data_dir, &review_token, &bytes)?;
        let plan = match self.build_plan(&document, &options, project_root, &source_label, now) {
            Ok(plan) => plan,
            Err(error) => {
                let _ = remove_staging_dir(&staging_dir);
                return Err(error);
            }
        };
        let expires_at_ms = now.saturating_add(MEMORY_TOKEN_TTL_MS);
        let record = ReviewRecord {
            token: review_token.clone(),
            expires_at_ms,
            staging_dir,
            source_label,
            source_digest,
            source_bytes,
            options,
            current_project_root: project_root.map(str::to_owned),
            profile_hash_at_preview: plan.current_profile_hash.clone(),
        };
        if let Err(error) = self.tokens.register_review(record.clone()) {
            let _ = remove_staging_dir(&record.staging_dir);
            return Err(error);
        }
        Ok(self.preview_dto(&document, &plan, &record))
    }

    fn import_with_record(
        &self,
        record: &ReviewRecord,
        expected_digest: &str,
        options: Option<MemoryImportOptions>,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<MemoryImportResult, MemoryError> {
        if expected_digest != record.source_digest {
            return Err(MemoryError::Conflict(
                "the source digest does not match the reviewed memory import preview; preview the import again"
                    .to_owned(),
            ));
        }
        let options = match options {
            Some(options) if options != record.options => {
                return Err(MemoryError::Invalid(
                    "the import options changed since the preview; preview the import again"
                        .to_owned(),
                ));
            }
            Some(_) | None => record.options.clone(),
        };
        if record.options.project_mapping == MemoryImportProjectMapping::CurrentProject
            && project_root != record.current_project_root.as_deref()
        {
            return Err(MemoryError::Conflict(
                "the current project changed since the preview; preview the import again"
                    .to_owned(),
            ));
        }
        verify_staging_directory(&record.staging_dir)?;
        let bytes = read_staged_source(&record.staging_dir)?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) != record.source_bytes
            || sha256_hex(&bytes) != record.source_digest
        {
            return Err(MemoryError::Conflict(
                "the staged memory import no longer matches its preview; preview the import again"
                    .to_owned(),
            ));
        }
        let document = parse_import_bytes(&bytes)?;
        if options.replace_profile
            && document.profile.is_some()
            && self
                .store
                .agent_profile()?
                .as_ref()
                .map(|profile| profile_content_hash(&profile.content))
                != record.profile_hash_at_preview
        {
            return Err(MemoryError::Conflict(
                "the profile changed since the preview; preview the import again".to_owned(),
            ));
        }
        let plan = self.build_plan(&document, &options, project_root, &record.source_label, now)?;
        if options.replace_profile
            && document.profile.is_some()
            && plan.current_profile_hash != record.profile_hash_at_preview
        {
            return Err(MemoryError::Conflict(
                "the profile changed since the preview; preview the import again".to_owned(),
            ));
        }
        if !plan.blocking_reasons.is_empty() {
            return Err(Self::plan_blocking_error(&plan));
        }
        let batch_id = Uuid::new_v4().to_string();
        let expires_at_ms = now.saturating_add(MEMORY_IMPORT_BATCH_TTL_MS);
        let mut entries = Vec::new();
        let mut items = Vec::new();
        for (entry, row) in document.entries.iter().zip(plan.rows.iter()) {
            if row.duplicate {
                continue;
            }
            let project_root_value = match row.target {
                MemoryScope::Project => row.target_project_root.clone(),
                MemoryScope::Global => None,
            };
            let record = MemoryEntryRecord {
                id: Uuid::new_v4().to_string(),
                scope: row.target,
                project_root: project_root_value,
                category: entry.category,
                title: entry.title.clone(),
                content: entry.content.clone(),
                tags: entry.tags.clone(),
                pinned: row.pinned_applied,
                origin: MemoryOrigin::Import,
                source_session_id: None,
                source_label: entry.source_label.clone(),
                content_hash: row.content_hash.clone(),
                import_batch_id: Some(batch_id.clone()),
                created_at_ms: now,
                updated_at_ms: now,
                last_used_at_ms: None,
            };
            items.push(MemoryImportBatchItemRecord {
                batch_id: batch_id.clone(),
                entry_id: record.id.clone(),
                scope: record.scope,
                project_root: record.project_root.clone(),
                title: record.title.clone(),
                initial_content_hash: record.content_hash.clone(),
                initial_updated_at_ms: record.updated_at_ms,
                initial_pinned: record.pinned,
            });
            entries.push(record);
        }
        let profile_content = if plan.profile_replacement {
            plan.profile_imported.as_deref()
        } else {
            None
        };
        let batch = MemoryImportBatchRecord {
            id: batch_id.clone(),
            source_format: MEMORY_IMPORT_FORMAT.to_owned(),
            source_version: i64::from(MEMORY_IMPORT_VERSION),
            source_digest: record.source_digest.clone(),
            source_label: Some(record.source_label.clone()),
            target_mapping: serde_json::to_string(&plan.target_mapping).map_err(|_| {
                MemoryError::Invalid("the import target mapping could not be serialized".to_owned())
            })?,
            imported_at_ms: now,
            expires_at_ms,
            status: MemoryImportBatchStatus::Applied,
            profile_replaced: plan.profile_replacement,
            previous_profile_content: if plan.profile_replacement {
                plan.current_profile_content.clone()
            } else {
                None
            },
            profile_post_hash: profile_content.map(profile_content_hash),
            pins_applied: plan.pinned_import_count > 0,
            entry_count: u64::try_from(entries.len()).map_err(|_| {
                MemoryError::Invalid("the imported entry count is too large".to_owned())
            })?,
        };
        let report = self
            .store
            .apply_memory_import(&batch, &items, &entries, profile_content)?;
        Ok(MemoryImportResult {
            batch_id: report.batch_id,
            source_digest: record.source_digest.clone(),
            source_label: record.source_label.clone(),
            imported_entries: report.entries,
            skipped_duplicates: plan.duplicate_count,
            pinned_entries: plan.pinned_import_count,
            profile_replaced: report.profile_replaced,
            profile_previously_present: plan.current_profile_content.is_some(),
            pins_applied: batch.pins_applied,
            expires_at_ms,
            target_mapping: plan.target_mapping.clone(),
            entry_ids: entries.iter().map(|entry| entry.id.clone()).collect(),
            warnings: plan.warnings.clone(),
        })
    }

    pub fn import(
        &self,
        review_token: &str,
        expected_digest: &str,
        options: Option<MemoryImportOptions>,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<MemoryImportResult, MemoryError> {
        let record = self.tokens.take_review(review_token, now)?;
        let result = self.import_with_record(&record, expected_digest, options, project_root, now);
        let _ = remove_staging_dir(&record.staging_dir);
        result
    }

    pub fn batches(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<Vec<MemoryImportBatchView>, MemoryError> {
        self.store.sweep_agent_data(now)?;
        let limit = usize::try_from(MEMORY_IMPORT_LIVE_BATCH_MAX)
            .unwrap_or(usize::MAX)
            .saturating_add(1);
        let batches = self.store.import_batches(limit)?;
        let mut views = Vec::new();
        for batch in batches {
            let items = self.store.import_batch_items(&batch.id)?;
            if items.iter().any(|item| {
                item.scope == MemoryScope::Project && item.project_root.as_deref() != project_root
            }) {
                continue;
            }
            let target_mapping =
                serde_json::from_str::<Value>(&batch.target_mapping).unwrap_or(Value::Null);
            let source_project = target_mapping
                .get("sourceProject")
                .and_then(|value| serde_json::from_value::<MemoryProjectRef>(value.clone()).ok());
            views.push(MemoryImportBatchView {
                id: batch.id,
                source_format: batch.source_format,
                source_version: batch.source_version,
                source_digest: batch.source_digest,
                source_label: batch.source_label,
                target_mapping,
                source_project,
                imported_at_ms: batch.imported_at_ms,
                expires_at_ms: batch.expires_at_ms,
                status: batch.status,
                profile_replaced: batch.profile_replaced,
                profile_restore_available: batch.profile_replaced,
                profile_previous_present: batch.previous_profile_content.is_some(),
                pins_applied: batch.pins_applied,
                entry_count: batch.entry_count,
            });
        }
        Ok(views)
    }

    pub fn undo(
        &self,
        batch_id: &str,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<engine_store::MemoryImportUndoOutcome, MemoryError> {
        self.store.sweep_agent_data(now)?;
        let Some(batch) = self.store.import_batch(batch_id)? else {
            return Err(MemoryError::NotFound(
                "the import batch was not found in the current memory view".to_owned(),
            ));
        };
        if batch.expires_at_ms <= now {
            return Err(MemoryError::Conflict(
                "the import batch has expired and can no longer be undone".to_owned(),
            ));
        }
        let items = self.store.import_batch_items(batch_id)?;
        if items.iter().any(|item| {
            item.scope == MemoryScope::Project && item.project_root.as_deref() != project_root
        }) {
            return Err(MemoryError::NotFound(
                "the import batch was not found in the current memory view".to_owned(),
            ));
        }
        Ok(self.store.undo_memory_import(batch_id, project_root, now)?)
    }

    fn export_document(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<MemoryExportDocument, MemoryError> {
        let profile = self
            .store
            .agent_profile()?
            .map(|profile| MemoryProfileExport {
                content: profile.content,
                updated_at_ms: profile.updated_at_ms,
            });
        let mut records = Vec::new();
        let global = MemoryTarget::global();
        records.extend(self.store.memory_entries(
            &global,
            usize::try_from(MEMORY_ARCHIVE_GLOBAL_ENTRIES).unwrap_or(usize::MAX),
        )?);
        if let Some(root) = project_root {
            let target = MemoryTarget::project(root);
            target.validate()?;
            records.extend(self.store.memory_entries(
                &target,
                usize::try_from(MEMORY_ARCHIVE_PROJECT_ENTRIES).unwrap_or(usize::MAX),
            )?);
        }
        records.sort_by(|left, right| {
            let rank = |scope: MemoryScope| match scope {
                MemoryScope::Global => 0u8,
                MemoryScope::Project => 1u8,
            };
            rank(left.scope)
                .cmp(&rank(right.scope))
                .then_with(|| left.created_at_ms.cmp(&right.created_at_ms))
                .then_with(|| left.id.cmp(&right.id))
        });
        let entries = records
            .into_iter()
            .map(|entry| MemoryEntryExport {
                scope: entry.scope,
                category: entry.category,
                title: entry.title,
                content: entry.content,
                tags: entry.tags,
                pinned: entry.pinned,
                source_label: entry.source_label,
                created_at_ms: entry.created_at_ms,
                updated_at_ms: entry.updated_at_ms,
            })
            .collect();
        Ok(MemoryExportDocument {
            format: MEMORY_IMPORT_FORMAT.to_owned(),
            version: MEMORY_IMPORT_VERSION,
            exported_at_ms: now,
            project: project_root.map(project_ref_from_root),
            profile,
            entries,
        })
    }

    pub fn export(
        &self,
        destination_token: &str,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<MemoryExportResult, MemoryError> {
        let (path, destination_label) = self
            .tokens
            .take_export_destination(destination_token, now)?;
        let parent = path.parent().ok_or_else(|| {
            MemoryError::Invalid("the memory export destination has no parent folder".to_owned())
        })?;
        let document = self.export_document(project_root, now)?;
        let payload = serde_json::to_string_pretty(&document).map_err(|_| {
            MemoryError::Invalid("the memory export could not be serialized".to_owned())
        })?;
        // The complete serialized payload is the primary export scan; a
        // scanner failure or finding refuses before any file is created.
        scan_required_field("memory-export", &payload)?;
        // Parsed field values are scanned as well so a JSON escape cannot
        // hide a value that would be stored in plaintext by an importer.
        scan_document_fields(&document, "memory-export")?;
        let temp_path = parent.join(format!(
            ".elucid-memory-export-{}.tmp",
            Uuid::new_v4().simple()
        ));
        let write_result = (|| -> Result<(), MemoryError> {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&temp_path).map_err(|error| {
                MemoryError::Invalid(format!("could not create the memory export: {error}"))
            })?;
            set_private_file(&temp_path)?;
            file.write_all(payload.as_bytes()).map_err(|error| {
                MemoryError::Invalid(format!("could not write the memory export: {error}"))
            })?;
            file.sync_all().map_err(|error| {
                MemoryError::Invalid(format!("could not finish the memory export: {error}"))
            })?;
            drop(file);
            match commit_export_temp(&temp_path, &path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    Err(MemoryError::Conflict(
                        "the memory export destination already exists; choose a new file name"
                            .to_owned(),
                    ))
                }
                Err(error) => Err(MemoryError::Invalid(format!(
                    "could not commit the memory export: {error}"
                ))),
            }
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(error);
        }
        // Linux rename moved the temp; other platforms removed it in the
        // helper. This is a harmless best-effort cleanup for any residual.
        let _ = fs::remove_file(&temp_path);
        let bytes = u64::try_from(payload.len()).unwrap_or(u64::MAX);
        Ok(MemoryExportResult {
            format: document.format,
            version: document.version,
            destination_label,
            exported_at_ms: now,
            entries: document.entries.len() as u64,
            pinned_entries: document.entries.iter().filter(|entry| entry.pinned).count() as u64,
            profile_included: document.profile.is_some(),
            bytes,
            sha256: sha256_hex(payload.as_bytes()),
            warnings: export_warnings(),
        })
    }
}

impl Engine {
    fn memory_import_service(&self) -> MemoryImportService {
        MemoryImportService::new(
            self.retention_store(),
            self.retention_data_dir(),
            self.memory_tokens(),
        )
    }

    async fn memory_import_project_root(&self) -> Option<String> {
        self.active_project_root()
            .await
            .map(|path| path.to_string_lossy().into_owned())
    }

    pub async fn memory_export(
        &self,
        destination_token: &str,
    ) -> Result<MemoryExportResult, EngineError> {
        let root = self.memory_import_project_root().await;
        Ok(self
            .memory_import_service()
            .export(destination_token, root.as_deref(), now_ms())?)
    }

    pub async fn memory_import_preview(
        &self,
        source_token: &str,
        options: Option<MemoryImportOptions>,
    ) -> Result<MemoryImportPreview, EngineError> {
        self.lazy_memory_sweep();
        let root = self.memory_import_project_root().await;
        Ok(self.memory_import_service().preview(
            source_token,
            options,
            root.as_deref(),
            now_ms(),
        )?)
    }

    pub async fn memory_import(
        &self,
        review_token: &str,
        expected_digest: &str,
        options: Option<MemoryImportOptions>,
    ) -> Result<MemoryImportResult, EngineError> {
        self.ensure_memory_idle()?;
        self.lazy_memory_sweep();
        let root = self.memory_import_project_root().await;
        Ok(self.memory_import_service().import(
            review_token,
            expected_digest,
            options,
            root.as_deref(),
            now_ms(),
        )?)
    }

    pub async fn memory_import_batches(&self) -> Result<Vec<MemoryImportBatchView>, EngineError> {
        self.lazy_memory_sweep();
        let root = self.memory_import_project_root().await;
        Ok(self
            .memory_import_service()
            .batches(root.as_deref(), now_ms())?)
    }

    pub async fn memory_import_undo(
        &self,
        batch_id: &str,
    ) -> Result<engine_store::MemoryImportUndoOutcome, EngineError> {
        self.ensure_memory_idle()?;
        self.lazy_memory_sweep();
        let root = self.memory_import_project_root().await;
        Ok(self
            .memory_import_service()
            .undo(batch_id, root.as_deref(), now_ms())?)
    }

    pub fn issue_memory_import_selection(
        &self,
        path: PathBuf,
    ) -> Result<PathSelectionToken, EngineError> {
        Ok(self
            .memory_import_service()
            .issue_import_source(&path, now_ms())?)
    }

    pub fn issue_memory_export_selection(
        &self,
        path: PathBuf,
    ) -> Result<PathSelectionToken, EngineError> {
        Ok(self
            .memory_import_service()
            .issue_export_destination(&path, now_ms())?)
    }

    pub fn memory_staging_counts(&self) -> MemoryStagingCounts {
        self.memory_tokens().counts()
    }

    /// Clear memory import staging and tokens for Task 7's P3-17 full wipe.
    pub fn wipe_memory_import_staging(&self) -> Result<u64, EngineError> {
        Ok(self.memory_tokens().wipe_all()?)
    }
}
