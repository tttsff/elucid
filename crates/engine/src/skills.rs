//! Skills manager service: discovery, roots, precedence, trust pins, staging,
//! selection and the frozen Phase 3 skills API.
//!
//! The service never executes scripts, follows interior symlinks, writes into
//! `.engine`/project `.agents` skill folders from the manager, or treats a skill
//! key as a trust token. Every persisted lookup re-derives the current candidate
//! from a fresh verified tree and checks scope, project root, optional root,
//! relative path and manifest digest before applying a preference.
//!
//! Content-bearing types ([`engine_skills::SkillInspection`], bodies and
//! resources) are used for manager display only and are never logged or
//! serialized into the operation log, evidence or errors.

use crate::engine::Engine;
use crate::error::EngineError;
use crate::selection::{
    PathSelectionPurpose, PathSelectionService, PathSelectionToken, SKILL_TOKEN_TTL_MS,
    SelectionError, SkillRootScope,
};
use crate::staging::{
    ExportTokenRecord, ImportTokenRecord, SkillTokenRegistry, StagedCandidate, StagingError,
    copy_verified_tree_to_staging, is_safe_token, remove_staging_dir,
};
use engine_secrets::scan_text;
use engine_skills::{
    ActivationEnvelope, BaseDirectory, CatalogSkill, DEFAULT_EXCLUDED_NAMES, DeliveryEnvelope,
    FindingKind, Invocation, MAX_BODY_SCALARS, MAX_CATALOG_SCALARS, MAX_CATALOG_SKILLS,
    MAX_DELIVERY_SCALARS, MAX_RESOURCE_SUMMARY_ENTRIES, MAX_TREE_BYTES, MAX_TREE_DEPTH,
    MAX_TREE_FILES, ManifestFile, ModelCatalog, ResourceKind, ResourcePage, ScanOptions,
    SkillFileName, SkillInspection, SkillKeyInput, SkillTree, TreeError, TreeErrorKind,
    build_activation_envelope, build_model_catalog, build_resource_envelope, inspect_skill,
    inspect_skill_file, inspect_skill_in, is_skill_key, read_verified_file, resource_page,
    scan_skill_tree, sha256_hex, skill_key, skill_key_matches_identity, skill_keys_with_reserved,
};
use engine_store::{
    SkillPreferenceRecord, SkillRootRecord as StoreSkillRootRecord,
    SkillRootScope as StoreRootScope, SkillScope as StoreScope, Store, StoreError,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const MASTER_SETTING_KEY: &str = "skills.master.enabled.v1";
const OPERATION_LOG_KEY: &str = "skills.operationLog.v1";
const OPERATION_LOG_LIMIT: usize = 100;
/// Reserved prefix for crash-residue temporary files and folders. These are
/// never skill candidate names, imports, trust-manifest entries or exports.
fn is_reserved_temp_name(name: &str) -> bool {
    name.starts_with(engine_skills::tree::RESERVED_TEMP_PREFIX)
}

fn paths_overlap(left: &Path, right: &Path) -> bool {
    left == right || left.starts_with(right) || right.starts_with(left)
}

/// Maximum directories visited while discovering nested import layouts.
const IMPORT_SCAN_DIR_LIMIT: usize = 2_000;
/// Maximum directory depth (source root is depth 0) for nested import layouts.
const IMPORT_SCAN_DEPTH_LIMIT: usize = 6;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Frozen DTOs (Task 9 ui/src/types.ts, serde camelCase)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillScope {
    ProjectNative,
    ProjectCrossClient,
    ProjectOptional,
    UserNative,
    UserCrossClient,
    UserOptional,
    Bundled,
}

impl SkillScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProjectNative => "project_native",
            Self::ProjectCrossClient => "project_cross_client",
            Self::ProjectOptional => "project_optional",
            Self::UserNative => "user_native",
            Self::UserCrossClient => "user_cross_client",
            Self::UserOptional => "user_optional",
            Self::Bundled => "bundled",
        }
    }

    pub const fn from_store(scope: StoreScope) -> Self {
        match scope {
            StoreScope::ProjectNative => Self::ProjectNative,
            StoreScope::ProjectCrossClient => Self::ProjectCrossClient,
            StoreScope::ProjectOptional => Self::ProjectOptional,
            StoreScope::UserNative => Self::UserNative,
            StoreScope::UserCrossClient => Self::UserCrossClient,
            StoreScope::UserOptional => Self::UserOptional,
            StoreScope::Bundled => Self::Bundled,
        }
    }

    pub const fn store(self) -> StoreScope {
        match self {
            Self::ProjectNative => StoreScope::ProjectNative,
            Self::ProjectCrossClient => StoreScope::ProjectCrossClient,
            Self::ProjectOptional => StoreScope::ProjectOptional,
            Self::UserNative => StoreScope::UserNative,
            Self::UserCrossClient => StoreScope::UserCrossClient,
            Self::UserOptional => StoreScope::UserOptional,
            Self::Bundled => StoreScope::Bundled,
        }
    }

    pub const fn rank(self) -> u8 {
        match self {
            Self::ProjectNative => 0,
            Self::ProjectCrossClient => 1,
            Self::ProjectOptional => 2,
            Self::UserNative => 3,
            Self::UserCrossClient => 4,
            Self::UserOptional => 5,
            Self::Bundled => 6,
        }
    }

    pub const fn is_project(self) -> bool {
        matches!(
            self,
            Self::ProjectNative | Self::ProjectCrossClient | Self::ProjectOptional
        )
    }

    pub const fn is_optional(self) -> bool {
        matches!(self, Self::ProjectOptional | Self::UserOptional)
    }

    pub const fn is_bundled(self) -> bool {
        matches!(self, Self::Bundled)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillCandidateStatus {
    Active,
    Shadowed,
    Disabled,
    NeedsReview,
    HardFailure,
    Unexposed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillFindingKind {
    Spec,
    Extension,
    Secret,
    Delivery,
    Tree,
    Path,
    Symlink,
    Scanner,
    Import,
    Export,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillFindingSeverity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillFinding {
    pub kind: SkillFindingKind,
    pub severity: SkillFindingSeverity,
    pub code: String,
    pub message: String,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillResourceKind {
    Directory,
    Text,
    Binary,
    TooLarge,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillResourceNode {
    pub path: String,
    pub name: String,
    pub kind: SkillResourceKind,
    pub size: Option<u64>,
    pub children: Vec<SkillResourceNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkillRiskSummary {
    pub scripts: Vec<String>,
    pub external_urls: Vec<String>,
    pub commands: Vec<String>,
    pub tool_references: Vec<String>,
    pub unknown_extensions: Vec<String>,
    pub invocation_restrictions: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub secret_finding_count: usize,
    pub binary_assets: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillInvocationInfo {
    pub model_invocable: bool,
    pub user_invocable: bool,
    pub restrictions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCandidate {
    pub key: String,
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub source: String,
    pub root_id: Option<String>,
    pub relative_path: String,
    pub base_directory: String,
    pub status: SkillCandidateStatus,
    pub winner: bool,
    pub enabled: bool,
    pub trusted: bool,
    pub pinned: bool,
    pub hard_failure: bool,
    pub secret_findings: bool,
    pub needs_review: bool,
    pub spec_valid: bool,
    pub loadable: bool,
    pub read_only: bool,
    pub editable: bool,
    pub deletable: bool,
    pub model_exposed: bool,
    pub user_selectable: bool,
    pub delivery_limit_exceeded: bool,
    pub shadowed: bool,
    pub shadowed_by_key: Option<String>,
    pub manifest_digest: Option<String>,
    pub body_digest: Option<String>,
    pub license: Option<String>,
    pub compatibility: Option<String>,
    pub invocation: SkillInvocationInfo,
    pub risks: SkillRiskSummary,
    pub findings: Vec<SkillFinding>,
    pub resources: Vec<SkillResourceNode>,
    pub resource_count: usize,
    pub binary_resource_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRootRecord {
    pub id: String,
    pub scope: SkillRootScope,
    pub project_root: Option<String>,
    pub kind: String,
    pub label: String,
    pub path: String,
    pub read_only: bool,
    pub optional: bool,
    pub available: bool,
    pub skill_count: usize,
    pub trusted_skill_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillRootSuggestion {
    pub id: String,
    pub scope: SkillRootScope,
    pub kind: String,
    pub label: String,
    pub path: String,
    pub available: bool,
    pub added: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillModelCatalogEntry {
    pub key: String,
    pub name: String,
    pub description: String,
    pub scope: SkillScope,
    pub description_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUserChoice {
    pub key: String,
    pub name: String,
    pub scope: SkillScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillOperationOutcome {
    Ok,
    Refused,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillOperationLogEntry {
    pub at_ms: i64,
    pub action: String,
    pub outcome: SkillOperationOutcome,
    pub summary: String,
    pub key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillStagingCounts {
    pub staged_previews: u64,
    pub staged_tokens: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillLimits {
    pub max_catalog_skills: usize,
    pub max_catalog_characters: usize,
    pub max_body_characters: usize,
    pub max_envelope_characters: usize,
    pub max_resource_entries: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillsOverview {
    pub master: bool,
    pub project_root: Option<String>,
    pub roots: Vec<SkillRootRecord>,
    pub root_suggestions: Vec<SkillRootSuggestion>,
    pub candidates: Vec<SkillCandidate>,
    pub model_catalog: Vec<SkillModelCatalogEntry>,
    pub user_choices: Vec<SkillUserChoice>,
    pub warnings: Vec<String>,
    pub operation_log: Vec<SkillOperationLogEntry>,
    pub limits: SkillLimits,
}

pub(crate) struct AgentSkillsSnapshot {
    pub overview: SkillsOverview,
    pub catalog: ModelCatalog,
}

impl AgentSkillsSnapshot {
    /// For turns that offer no skills: nothing is read from disk.
    pub(crate) fn none() -> Self {
        Self {
            overview: SkillsOverview {
                master: false,
                project_root: None,
                roots: Vec::new(),
                root_suggestions: Vec::new(),
                candidates: Vec::new(),
                model_catalog: Vec::new(),
                user_choices: Vec::new(),
                warnings: Vec::new(),
                operation_log: Vec::new(),
                limits: SkillLimits {
                    max_catalog_skills: 0,
                    max_catalog_characters: 0,
                    max_body_characters: 0,
                    max_envelope_characters: 0,
                    max_resource_entries: 0,
                },
            },
            catalog: ModelCatalog {
                entries: Vec::new(),
                omitted: Vec::new(),
                text: String::new(),
                scalar_count: 0,
            },
        }
    }
}

#[derive(Clone)]
pub(crate) struct AgentSkillDelivery {
    pub key: String,
    pub name: String,
    pub manifest_digest: String,
    pub body_digest: String,
    pub base_directory: String,
    pub envelope: ActivationEnvelope,
}

pub(crate) struct AgentSkillResourceDelivery {
    pub key: String,
    pub name: String,
    pub manifest_digest: String,
    pub body_digest: String,
    pub base_directory: String,
    pub resource_path: String,
    pub page: ResourcePage,
    pub envelope: DeliveryEnvelope,
    pub digest: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillManifestFileKind {
    Text,
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillManifestFile {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub kind: SkillManifestFileKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillManifest {
    pub digest: String,
    pub files: Vec<SkillManifestFile>,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDetail {
    pub candidate: SkillCandidate,
    pub skill_md: String,
    pub manifest: SkillManifest,
    pub resources: Vec<SkillResourceNode>,
    pub findings: Vec<SkillFinding>,
    pub body_characters: usize,
    pub envelope_characters: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillPreview {
    pub key: String,
    pub name: String,
    pub scope: SkillScope,
    pub source: String,
    pub base_directory: String,
    pub manifest_digest: String,
    pub body_digest: String,
    pub manifest: SkillManifest,
    pub findings: Vec<SkillFinding>,
    pub risks: SkillRiskSummary,
    pub spec_valid: bool,
    pub loadable: bool,
    pub enableable: bool,
    pub delivery_limit_exceeded: bool,
    pub body_characters: usize,
    pub envelope_characters: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillImportDestination {
    User,
    Project,
}

impl SkillImportDestination {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Project => "project",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillImportCandidate {
    pub name: String,
    pub relative_path: String,
    pub manifest_digest: String,
    pub spec_valid: bool,
    pub loadable: bool,
    pub findings: Vec<SkillFinding>,
    pub resource_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillImportConflict {
    pub name: String,
    pub path: String,
    pub existing_key: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillImportPreview {
    pub review_token: String,
    pub expires_at_ms: i64,
    pub source_label: String,
    pub source_digest: String,
    pub manifest_digest: String,
    pub destination: SkillImportDestination,
    pub candidates: Vec<SkillImportCandidate>,
    pub findings: Vec<SkillFinding>,
    pub resources: Vec<SkillResourceNode>,
    pub resource_count: usize,
    pub binary_count: usize,
    pub conflicts: Vec<SkillImportConflict>,
    pub occupied_destination: bool,
    pub can_import: bool,
    pub blocking_reasons: Vec<String>,
    pub warnings: Vec<String>,
    pub nested_layouts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillExportResult {
    pub status: SkillExportStatus,
    pub key: String,
    pub destination_label: String,
    pub findings: Vec<SkillFinding>,
    pub binary_assets: Vec<String>,
    pub binary_count: usize,
    pub requires_acknowledgement: bool,
    pub review_token: Option<String>,
    pub expires_at_ms: Option<i64>,
    pub exported_files: usize,
    pub exported_bytes: u64,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillExportStatus {
    Review,
    Exported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillCreateScope {
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillSetEnabledRequest {
    pub key: String,
    pub enabled: bool,
    pub expected_manifest_digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillCreateRequest {
    pub scope: SkillCreateScope,
    pub content: String,
    pub enable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillUpdateRequest {
    pub key: String,
    pub content: String,
    pub expected_manifest_digest: String,
    pub enable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDeleteRequest {
    pub key: String,
    pub expected_manifest_digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillExportRequest {
    pub key: String,
    #[serde(default)]
    pub destination_token: Option<String>,
    #[serde(default)]
    pub review_token: Option<String>,
    #[serde(default)]
    pub acknowledge: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillTrustCurrentEntry {
    pub key: String,
    pub manifest_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "lowercase")]
pub enum SkillRootsUpdateRequest {
    Add {
        scope: SkillRootScope,
        #[serde(default, rename = "selectionToken")]
        selection_token: Option<String>,
        #[serde(default, rename = "suggestionId")]
        suggestion_id: Option<String>,
    },
    Remove {
        #[serde(rename = "rootId")]
        root_id: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum SkillsError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("skill selection: {0}")]
    Selection(#[from] SelectionError),
    #[error("skill staging: {0}")]
    Staging(#[from] StagingError),
    #[error("i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error(
        "secret scan blocked the skill operation: {0}; remove or replace the value and try again"
    )]
    Secret(String),
    #[error("secret scan failed and the skill operation was not applied: {0}")]
    Scanner(String),
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct DirBuilder {
    dirs: BTreeMap<String, DirBuilder>,
    files: BTreeMap<String, SkillResourceNode>,
}

fn add_resource_entry(root: &mut DirBuilder, path: &str, kind: ResourceKind, size: u64) {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.is_empty() {
        return;
    }
    let mut current = root;
    for (index, part) in parts.iter().enumerate() {
        if index + 1 == parts.len() {
            current.files.insert(
                (*part).to_owned(),
                SkillResourceNode {
                    path: path.to_owned(),
                    name: (*part).to_owned(),
                    kind: resource_kind_dto(kind),
                    size: Some(size),
                    children: Vec::new(),
                },
            );
        } else {
            current = current.dirs.entry((*part).to_owned()).or_default();
        }
    }
}

fn resource_kind_dto(kind: ResourceKind) -> SkillResourceKind {
    match kind {
        ResourceKind::Text => SkillResourceKind::Text,
        ResourceKind::Binary => SkillResourceKind::Binary,
        ResourceKind::TextTooLarge => SkillResourceKind::TooLarge,
    }
}

fn dir_builder_nodes(builder: DirBuilder, prefix: &str) -> Vec<SkillResourceNode> {
    let mut nodes = Vec::new();
    for (name, child) in builder.dirs {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        nodes.push(SkillResourceNode {
            path: path.clone(),
            name,
            kind: SkillResourceKind::Directory,
            size: None,
            children: dir_builder_nodes(child, &path),
        });
    }
    nodes.extend(builder.files.into_values());
    nodes.sort_by(|left, right| left.name.cmp(&right.name).then(left.path.cmp(&right.path)));
    nodes
}

fn build_resource_nodes(entries: &[(String, ResourceKind, u64)]) -> Vec<SkillResourceNode> {
    let mut root = DirBuilder::default();
    for (path, kind, size) in entries {
        add_resource_entry(&mut root, path, *kind, *size);
    }
    dir_builder_nodes(root, "")
}

fn manifest_dto(tree: &SkillTree) -> SkillManifest {
    let files = tree
        .files
        .iter()
        .map(|file| SkillManifestFile {
            path: file.path.clone(),
            size: file.size,
            sha256: file.sha256.clone(),
            kind: match file.kind {
                ResourceKind::Binary => SkillManifestFileKind::Binary,
                ResourceKind::Text | ResourceKind::TextTooLarge => SkillManifestFileKind::Text,
            },
        })
        .collect();
    SkillManifest {
        digest: tree.manifest.manifest_digest.clone(),
        files,
        total_bytes: tree.manifest.total_bytes,
    }
}

fn stored_manifest_json(tree: &SkillTree) -> String {
    serde_json::json!({
        "digest": tree.manifest.manifest_digest,
        "files": tree.files.iter().map(|file| serde_json::json!({
            "path": file.path,
            "size": file.size,
            "sha256": file.sha256,
            "kind": match file.kind {
                ResourceKind::Binary => "binary",
                ResourceKind::Text | ResourceKind::TextTooLarge => "text",
            },
        })).collect::<Vec<_>>(),
        "totalBytes": tree.manifest.total_bytes,
    })
    .to_string()
}

fn tree_error_kind(kind: TreeErrorKind) -> SkillFindingKind {
    match kind {
        TreeErrorKind::InteriorSymlink => SkillFindingKind::Symlink,
        TreeErrorKind::UnsafePath
        | TreeErrorKind::InvalidRelativePath
        | TreeErrorKind::NonUtf8Path
        | TreeErrorKind::ResourceNotFound => SkillFindingKind::Path,
        _ => SkillFindingKind::Tree,
    }
}

fn tree_error_finding(error: &TreeError) -> SkillFinding {
    let code = serde_json::to_value(error.kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "tree_error".to_owned());
    SkillFinding {
        kind: tree_error_kind(error.kind),
        severity: SkillFindingSeverity::Error,
        code,
        message: format!("skill tree finding: {}", error.kind.kind_name()),
        path: error.path.clone(),
        line: None,
        column: None,
    }
}

trait TreeErrorKindName {
    fn kind_name(self) -> &'static str;
}

impl TreeErrorKindName for TreeErrorKind {
    fn kind_name(self) -> &'static str {
        match self {
            Self::BaseUnavailable => "base unavailable",
            Self::NotADirectory => "not a directory",
            Self::MissingSkillFile => "missing skill file",
            Self::NonUtf8Path => "non-UTF-8 path",
            Self::UnsafePath => "unsafe path",
            Self::InteriorSymlink => "interior symbolic link",
            Self::NotRegularFile => "not a regular file",
            Self::TooManyFiles => "too many files",
            Self::TreeTooLarge => "tree too large",
            Self::TreeTooDeep => "tree too deep",
            Self::ReadFailed => "read failed",
            Self::InvalidRelativePath => "invalid relative path",
            Self::ResourceNotFound => "resource not found",
            Self::BinaryNotReadable => "binary resource not readable",
            Self::ResourceTooLarge => "resource too large",
            Self::ContentChanged => "content changed",
            Self::ManifestPathMismatch => "manifest path mismatch",
        }
    }
}

fn diagnostic_finding(diagnostic: &engine_skills::Diagnostic) -> SkillFinding {
    let code = serde_json::to_value(diagnostic.kind)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "finding".to_owned());
    let kind = match diagnostic.kind {
        FindingKind::UnknownField
        | FindingKind::MetadataNotMapping
        | FindingKind::MetadataNonStringKey
        | FindingKind::MetadataNonStringValue
        | FindingKind::AllowedToolsUnsupported
        | FindingKind::NonStringFieldKey
        | FindingKind::InvocationHintInvalid => SkillFindingKind::Extension,
        FindingKind::BodyTooLarge => SkillFindingKind::Delivery,
        _ => SkillFindingKind::Spec,
    };
    let severity = match diagnostic.severity {
        engine_skills::Severity::Error => SkillFindingSeverity::Error,
        engine_skills::Severity::Warning => SkillFindingSeverity::Warning,
    };
    SkillFinding {
        kind,
        severity,
        code: code.clone(),
        message: format!("skill format finding: {code}"),
        path: Some(diagnostic.path.clone()),
        line: diagnostic.line,
        column: None,
    }
}

fn secret_finding_to_skill(path: &str, finding: &engine_secrets::SecretFinding) -> SkillFinding {
    SkillFinding {
        kind: SkillFindingKind::Secret,
        severity: SkillFindingSeverity::Error,
        code: finding.kind.code().to_owned(),
        message: format!("secret-scan finding: {}", finding.kind.label()),
        path: Some(path.to_owned()),
        line: Some(finding.line),
        column: Some(finding.column),
    }
}

fn scanner_finding(error: &engine_secrets::SecretError) -> SkillFinding {
    SkillFinding {
        kind: SkillFindingKind::Scanner,
        severity: SkillFindingSeverity::Error,
        code: "scanner_failed".to_owned(),
        message: format!("the secret scanner failed: {error}"),
        path: None,
        line: None,
        column: None,
    }
}

fn delivery_limit_finding() -> SkillFinding {
    SkillFinding {
        kind: SkillFindingKind::Delivery,
        severity: SkillFindingSeverity::Error,
        code: "delivery_limit_exceeded".to_owned(),
        message: "the complete activation envelope exceeds the delivery limit".to_owned(),
        path: None,
        line: None,
        column: None,
    }
}

fn path_finding(code: &str, message: &str) -> SkillFinding {
    SkillFinding {
        kind: SkillFindingKind::Path,
        severity: SkillFindingSeverity::Error,
        code: code.to_owned(),
        message: message.to_owned(),
        path: None,
        line: None,
        column: None,
    }
}

fn import_finding(code: &str, message: &str) -> SkillFinding {
    SkillFinding {
        kind: SkillFindingKind::Import,
        severity: SkillFindingSeverity::Error,
        code: code.to_owned(),
        message: message.to_owned(),
        path: None,
        line: None,
        column: None,
    }
}

fn skill_file_name(tree: &SkillTree) -> SkillFileName {
    if tree.skill_file == "skill.md" {
        SkillFileName::LowercaseSkillMd
    } else {
        SkillFileName::SkillMd
    }
}

fn file_name_for_fallback(directory: &Path) -> Option<(SkillFileName, Vec<u8>)> {
    for (name, file_name) in [
        ("SKILL.md", SkillFileName::SkillMd),
        ("skill.md", SkillFileName::LowercaseSkillMd),
    ] {
        let path = directory.join(name);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            continue;
        }
        if metadata.len() > engine_skills::MAX_SKILL_FILE_BYTES as u64 {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            return Some((file_name, bytes));
        }
    }
    None
}

fn has_skill_file(directory: &Path) -> bool {
    ["SKILL.md", "skill.md"]
        .iter()
        .any(|name| fs::symlink_metadata(directory.join(name)).is_ok())
}

fn normalize_display_name(directory_name: &str) -> String {
    let normalized = engine_skills::normalize_name(directory_name);
    if normalized.is_empty() {
        "skill".to_owned()
    } else {
        normalized
    }
}

struct TextRiskScan {
    secret_count: usize,
    scanner_failed: bool,
    hard_failure: bool,
    findings: Vec<SkillFinding>,
    external_urls: Vec<String>,
    commands: Vec<String>,
    tool_references: Vec<String>,
}

fn collect_urls(text: &str, urls: &mut Vec<String>) {
    let mut search = text;
    while let Some(index) = search.find("http://").or_else(|| search.find("https://")) {
        let rest = &search[index..];
        let end = rest
            .find(|character: char| {
                character.is_whitespace()
                    || matches!(character, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | '`')
            })
            .unwrap_or(rest.len());
        let candidate = rest[..end].trim_end_matches([',', '.', ';', ':']);
        if !candidate.is_empty()
            && urls.len() < 20
            && !urls.iter().any(|existing| existing == candidate)
        {
            urls.push(candidate.chars().take(300).collect());
        }
        search = &rest[end.max(1)..];
    }
}

fn collect_commands(text: &str, commands: &mut Vec<String>) {
    let mut in_shell_fence = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("```") {
            let language = rest.trim().to_ascii_lowercase();
            in_shell_fence = matches!(
                language.as_str(),
                "sh" | "bash" | "shell" | "zsh" | "console" | "powershell" | "ps1"
            );
            continue;
        }
        if commands.len() >= 20 {
            break;
        }
        let candidate = if let Some(command) = trimmed.strip_prefix("$ ") {
            Some(command.trim())
        } else if in_shell_fence && !trimmed.is_empty() && !trimmed.starts_with('#') {
            Some(trimmed)
        } else {
            None
        };
        if let Some(candidate) = candidate
            && !candidate.is_empty()
            && !commands.iter().any(|existing| existing == candidate)
        {
            commands.push(candidate.chars().take(200).collect());
        }
    }
}

fn collect_tool_references(text: &str, references: &mut Vec<String>) {
    const TOOLS: &[&str] = &[
        "read_source",
        "read_file",
        "write_file",
        "delete_file",
        "rename_file",
        "create_folder",
        "rename_folder",
        "delete_folder",
        "run_command",
        "search_project",
        "search",
        "read_payload",
        "open_external",
        "skill",
        "search_memory",
        "write_memory",
        "search_sessions",
        "read_session",
        "web_search",
        "api_request",
    ];
    for tool in TOOLS {
        if references.len() >= 20 {
            break;
        }
        if text.contains(tool) && !references.iter().any(|existing| existing == tool) {
            references.push((*tool).to_owned());
        }
    }
}

fn script_paths(tree: &SkillTree) -> Vec<String> {
    const EXTENSIONS: &[&str] = &[
        "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd", "py", "js", "mjs", "cjs", "ts", "tsx",
        "rb", "pl", "php", "lua", "go", "rs", "java", "kt",
    ];
    let mut paths = Vec::new();
    for file in tree.resources() {
        let under_scripts = file.path.split('/').any(|part| part == "scripts");
        let has_extension = Path::new(&file.path)
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str()));
        if (under_scripts || has_extension) && paths.len() < 50 {
            paths.push(file.path.clone());
        }
    }
    paths
}

fn scan_tree_text(tree: &SkillTree) -> TextRiskScan {
    let mut scan = TextRiskScan {
        secret_count: 0,
        scanner_failed: false,
        hard_failure: false,
        findings: Vec::new(),
        external_urls: Vec::new(),
        commands: Vec::new(),
        tool_references: Vec::new(),
    };
    for file in &tree.files {
        if file.kind == ResourceKind::Binary {
            continue;
        }
        let Some(expected) = tree.find(&file.path) else {
            scan.hard_failure = true;
            continue;
        };
        let verified =
            match read_verified_file(&tree.base, &file.path, Some(&expected.manifest_file())) {
                Ok(verified) => verified,
                Err(error) => {
                    scan.hard_failure = true;
                    scan.findings.push(tree_error_finding(&error));
                    continue;
                }
            };
        let text = match std::str::from_utf8(&verified.bytes) {
            Ok(text) => text,
            Err(_) => continue,
        };
        match scan_text(Some(&file.path), text) {
            Ok(findings) => {
                scan.secret_count += findings.len();
                scan.findings.extend(
                    findings
                        .iter()
                        .map(|finding| secret_finding_to_skill(&file.path, finding)),
                );
            }
            Err(error) => {
                scan.scanner_failed = true;
                scan.hard_failure = true;
                scan.findings.push(scanner_finding(&error));
                break;
            }
        }
        collect_urls(text, &mut scan.external_urls);
        collect_commands(text, &mut scan.commands);
        collect_tool_references(text, &mut scan.tool_references);
    }
    scan
}

fn invocation_info(invocation: &Invocation) -> SkillInvocationInfo {
    let mut restrictions = Vec::new();
    if !invocation.model_invocable {
        restrictions.push(if invocation.model_hint_malformed {
            "model invocation hint malformed (treated as hidden)".to_owned()
        } else {
            "model invocation disabled".to_owned()
        });
    }
    if !invocation.user_invocable {
        restrictions.push(if invocation.user_hint_malformed {
            "user invocation hint malformed (treated as hidden)".to_owned()
        } else {
            "user invocation hidden".to_owned()
        });
    }
    SkillInvocationInfo {
        model_invocable: invocation.model_invocable,
        user_invocable: invocation.user_invocable,
        restrictions,
    }
}

#[derive(Clone)]
struct RootState {
    id: String,
    root_scope: SkillRootScope,
    candidate_scope: SkillScope,
    project_root: Option<String>,
    root_id: Option<String>,
    kind: String,
    label: String,
    path_display: String,
    identity_root: String,
    abs_root: PathBuf,
    optional: bool,
    read_only: bool,
    available: bool,
    error: Option<String>,
    discovered: Vec<String>,
}

#[derive(Clone)]
struct ScannedSkill {
    root_uid: String,
    source: String,
    root_id: Option<String>,
    scope: SkillScope,
    project_root: Option<String>,
    relative_path: String,
    base_directory: String,
    base_path: PathBuf,
    key_input: SkillKeyInput,
    tree: Option<SkillTree>,
    inspection: Option<SkillInspection>,
    findings: Vec<SkillFinding>,
    scanner_failed: bool,
    hard_failure: bool,
    secret_findings: bool,
    spec_valid: bool,
    loadable: bool,
    body_digest: Option<String>,
    body_characters: usize,
    envelope_characters: Option<usize>,
    delivery_limit_exceeded: bool,
    resources: Vec<SkillResourceNode>,
    resource_count: usize,
    binary_resource_count: usize,
    risks: SkillRiskSummary,
    invocation: SkillInvocationInfo,
    display_name: String,
    description: String,
    license: Option<String>,
    compatibility: Option<String>,
    base_kind: Option<BaseDirectory>,
    key: String,
}

#[derive(Clone)]
struct Candidate {
    scanned: ScannedSkill,
    trusted: bool,
    pinned: bool,
    needs_review: bool,
    enabled: bool,
    winner: bool,
    shadowed: bool,
    shadowed_by_key: Option<String>,
    model_exposed: bool,
    user_selectable: bool,
    status: SkillCandidateStatus,
}

impl Candidate {
    fn dto(&self) -> SkillCandidate {
        let scanned = &self.scanned;
        let editable = scanned.scope == SkillScope::UserNative && scanned.tree.is_some();
        SkillCandidate {
            key: scanned.key.clone(),
            name: scanned.display_name.clone(),
            description: scanned.description.clone(),
            scope: scanned.scope,
            source: scanned.source.clone(),
            root_id: scanned.root_id.clone(),
            relative_path: scanned.relative_path.clone(),
            base_directory: scanned.base_directory.clone(),
            status: self.status,
            winner: self.winner,
            enabled: self.enabled,
            trusted: self.trusted,
            pinned: self.pinned,
            hard_failure: scanned.hard_failure,
            secret_findings: scanned.secret_findings,
            needs_review: self.needs_review,
            spec_valid: scanned.spec_valid,
            loadable: scanned.loadable,
            read_only: scanned.scope != SkillScope::UserNative,
            editable,
            deletable: scanned.scope == SkillScope::UserNative,
            model_exposed: self.model_exposed,
            user_selectable: self.user_selectable,
            delivery_limit_exceeded: scanned.delivery_limit_exceeded,
            shadowed: self.shadowed,
            shadowed_by_key: self.shadowed_by_key.clone(),
            manifest_digest: scanned
                .tree
                .as_ref()
                .map(|tree| tree.manifest.manifest_digest.clone()),
            body_digest: scanned.body_digest.clone(),
            license: scanned.license.clone(),
            compatibility: scanned.compatibility.clone(),
            invocation: scanned.invocation.clone(),
            risks: scanned.risks.clone(),
            findings: scanned.findings.clone(),
            resources: scanned.resources.clone(),
            resource_count: scanned.resource_count,
            binary_resource_count: scanned.binary_resource_count,
        }
    }

    fn enableable(&self) -> bool {
        let scanned = &self.scanned;
        scanned.tree.is_some()
            && scanned.inspection.is_some()
            && scanned.loadable
            && !scanned.hard_failure
            && !scanned.secret_findings
            && !scanned.scanner_failed
            && !scanned.delivery_limit_exceeded
    }
}

impl ScannedSkill {
    fn finalize_delivery(&mut self, key: &str) {
        self.key = key.to_owned();
        if self.base_kind.is_none() || self.tree.is_none() || self.inspection.is_none() {
            return;
        }
        let tree = self.tree.as_ref().expect("tree checked");
        let inspection = self.inspection.as_ref().expect("inspection checked");
        let base_kind = self.base_kind.as_ref().expect("base checked");
        let resources = tree.resource_summary_entries();
        let input = engine_skills::ActivationEnvelopeInput {
            skill_key: key,
            skill_name: &self.display_name,
            base_directory: base_kind,
            body: &inspection.body,
            resources: &resources,
        };
        match build_activation_envelope(input) {
            Ok(envelope) => {
                self.delivery_limit_exceeded = false;
                self.envelope_characters = Some(envelope.scalar_count);
            }
            Err(error) => {
                self.envelope_characters = None;
                self.delivery_limit_exceeded = true;
                self.findings.push(delivery_limit_finding());
                if matches!(
                    error,
                    engine_skills::DeliveryError::BaseOutsideProject
                        | engine_skills::DeliveryError::BaseEscapesProjectRoot
                        | engine_skills::DeliveryError::BaseIsProjectRoot
                        | engine_skills::DeliveryError::BaseNotAbsolute
                        | engine_skills::DeliveryError::BaseNotUtf8
                        | engine_skills::DeliveryError::BaseEmpty
                ) {
                    self.hard_failure = true;
                    self.loadable = false;
                    self.findings.push(path_finding(
                        "base_directory_unsafe",
                        "the skill base directory is not usable for this scope",
                    ));
                }
            }
        }
    }
}

fn apply_preference_state(
    scanned: &mut ScannedSkill,
    pref: Option<&SkillPreferenceRecord>,
) -> (bool, bool, bool, bool, bool) {
    let matching = pref.filter(|pref| {
        pref.scope == scanned.scope.store()
            && pref.project_root == scanned.project_root
            && pref.root_id == scanned.root_id
            && pref.relative_path == scanned.relative_path
    });
    let current_digest = scanned
        .tree
        .as_ref()
        .map(|tree| tree.manifest.manifest_digest.as_str());
    if scanned.scope.is_bundled() {
        let requested = matching.map(|pref| pref.enabled).unwrap_or(true);
        let eligible = scanned.tree.is_some()
            && scanned.loadable
            && !scanned.hard_failure
            && !scanned.secret_findings
            && !scanned.scanner_failed
            && !scanned.delivery_limit_exceeded;
        let trusted = true;
        let pinned = false;
        let needs_review = false;
        let enabled = requested && eligible;
        (requested, trusted, pinned, needs_review, enabled)
    } else {
        let requested = matching.map(|pref| pref.enabled).unwrap_or(false);
        let pinned = matching
            .and_then(|pref| pref.pinned_at_ms.map(|_| pref))
            .is_some_and(|pref| {
                pref.manifest_digest.as_deref().is_some()
                    && pref.manifest_digest.as_deref() == current_digest
            });
        let trusted = pinned;
        let needs_review = matching
            .and_then(|pref| pref.manifest_digest.as_deref())
            .is_some_and(|digest| Some(digest) != current_digest);
        let eligible = scanned.tree.is_some()
            && scanned.loadable
            && !scanned.hard_failure
            && !scanned.secret_findings
            && !scanned.scanner_failed
            && !scanned.delivery_limit_exceeded;
        let enabled = requested && pinned && eligible;
        (requested, trusted, pinned, needs_review, enabled)
    }
}

fn home_dir_from(
    home: Option<std::ffi::OsString>,
    user_profile: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    home.map(PathBuf::from)
        .or_else(|| user_profile.map(PathBuf::from))
        .filter(|path| path.is_absolute())
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    home_dir_from(std::env::var_os("HOME"), std::env::var_os("USERPROFILE"))
}

fn is_safe_project_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.contains('\0')
        && relative_components(Path::new(path)).as_deref() == Some(path)
}

fn is_safe_component(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return false;
    }
    let path = Path::new(name);
    let mut components = path.components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
}

fn relative_components(path: &Path) -> Option<String> {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?.to_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn infer_optional_kind(scope: SkillRootScope, path_display: &str) -> String {
    let lowered = path_display.to_ascii_lowercase();
    let candidates = ["claude", "codex", "dsh", "hermes", "agents"];
    for candidate in candidates {
        if lowered
            .split(['/', '\\'])
            .any(|part| part.trim_start_matches('.').eq_ignore_ascii_case(candidate))
        {
            return candidate.to_owned();
        }
    }
    let _ = scope;
    "custom".to_owned()
}

fn optional_label(scope: SkillRootScope, kind: &str, path_display: &str) -> String {
    match kind {
        "claude" => format!(
            "Claude {} skills",
            if scope == SkillRootScope::Project {
                "project"
            } else {
                "user"
            }
        ),
        "codex" => format!(
            "Codex {} skills",
            if scope == SkillRootScope::Project {
                "project"
            } else {
                "user"
            }
        ),
        "dsh" => format!(
            "Dsh {} skills",
            if scope == SkillRootScope::Project {
                "project"
            } else {
                "user"
            }
        ),
        "hermes" => "Hermes user skills".to_owned(),
        "agents" => "Optional .agents skills".to_owned(),
        _ => path_display.to_owned(),
    }
}

fn suggestion_id(scope: SkillRootScope, project_root: Option<&str>, path_display: &str) -> String {
    let material = format!(
        "elucid-skill-suggestion-v1\0{}\0{}\0{}",
        scope.as_str(),
        project_root.unwrap_or(""),
        path_display
    );
    let digest = sha256_hex(material.as_bytes());
    format!("sug_{}", &digest[..16])
}

struct SuggestionSpec {
    scope: SkillRootScope,
    kind: &'static str,
    label: &'static str,
    path_display: String,
    abs: PathBuf,
}

fn project_suggestion_specs(project_root: Option<&str>) -> Vec<SuggestionSpec> {
    let Some(project_root) = project_root else {
        return Vec::new();
    };
    let base = Path::new(project_root);
    [
        (".claude/skills", "claude", "Claude project skills"),
        (".dsh/skills", "dsh", "Dsh project skills"),
    ]
    .into_iter()
    .map(|(relative, kind, label)| SuggestionSpec {
        scope: SkillRootScope::Project,
        kind,
        label,
        path_display: relative.to_owned(),
        abs: base.join(relative),
    })
    .collect()
}

fn user_suggestion_specs(home: Option<&Path>) -> Vec<SuggestionSpec> {
    let Some(home) = home else {
        return Vec::new();
    };
    [
        (".claude/skills", "claude", "Claude user skills"),
        (".codex/skills", "codex", "Codex user skills"),
        (".dsh/skills", "dsh", "Dsh user skills"),
        (".hermes/skills", "hermes", "Hermes user skills"),
    ]
    .into_iter()
    .map(|(relative, kind, label)| SuggestionSpec {
        scope: SkillRootScope::User,
        kind,
        label,
        path_display: home.join(relative).to_string_lossy().into_owned(),
        abs: home.join(relative),
    })
    .collect()
}

#[derive(Default, Clone)]
struct SkillExclusions {
    entries: Vec<String>,
    project_root: Option<PathBuf>,
}

impl SkillExclusions {
    fn for_project(store: &Store, project_root: Option<&str>) -> Result<Self, SkillsError> {
        let Some(root) = project_root else {
            return Ok(Self::default());
        };
        let Some(project) = store.project(Path::new(root))? else {
            return Ok(Self {
                entries: Vec::new(),
                project_root: Some(fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root))),
            });
        };
        let mut entries = Vec::new();
        for entry in project.user_excluded {
            let replaced = entry.replace('\\', "/");
            let normalized = replaced
                .strip_prefix("./")
                .unwrap_or(&replaced)
                .trim_end_matches('/')
                .to_owned();
            if normalized.is_empty() {
                continue;
            }
            entries.push(normalized);
        }
        entries.sort();
        entries.dedup();
        Ok(Self {
            entries,
            project_root: Some(fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root))),
        })
    }

    fn is_excluded_project_path(&self, relative: &str) -> bool {
        let relative = relative.trim_matches('/');
        self.entries.iter().any(|entry| {
            relative == entry
                || (!relative.is_empty() && relative.starts_with(&format!("{entry}/")))
        })
    }

    fn extra_excluded_paths(&self, project_relative_dir: Option<&str>) -> Vec<String> {
        let Some(directory) = project_relative_dir else {
            return Vec::new();
        };
        let directory = directory.trim_matches('/');
        if directory.is_empty() {
            return self.entries.clone();
        }
        let prefix = format!("{directory}/");
        self.entries
            .iter()
            .filter_map(|entry| entry.strip_prefix(&prefix))
            .filter(|rest| !rest.is_empty())
            .map(str::to_owned)
            .collect()
    }

    fn scan_options(&self, project_relative_dir: Option<&str>) -> ScanOptions {
        ScanOptions {
            extra_excluded_names: Vec::new(),
            extra_excluded_paths: self.extra_excluded_paths(project_relative_dir),
        }
    }
}

struct Snapshot {
    master: bool,
    project_root: Option<String>,
    roots: Vec<SkillRootRecord>,
    root_suggestions: Vec<SkillRootSuggestion>,
    candidates: Vec<Candidate>,
    model_catalog: Vec<SkillModelCatalogEntry>,
    user_choices: Vec<SkillUserChoice>,
    warnings: Vec<String>,
}

pub struct SkillsService {
    store: Arc<Store>,
    app_root: PathBuf,
    home: Option<PathBuf>,
    bundled_root: Option<PathBuf>,
    tokens: Arc<SkillTokenRegistry>,
    selection: Arc<PathSelectionService>,
}

impl SkillsService {
    pub fn new(
        store: Arc<Store>,
        data_dir: impl Into<PathBuf>,
        bundled_root: Option<PathBuf>,
    ) -> Self {
        let data_dir = data_dir.into();
        let tokens = Arc::new(SkillTokenRegistry::new(&data_dir));
        let selection = Arc::new(PathSelectionService::new(&data_dir));
        Self::with_shared(store, data_dir, bundled_root, tokens, selection)
    }

    pub fn new_with_home(
        store: Arc<Store>,
        data_dir: impl Into<PathBuf>,
        bundled_root: Option<PathBuf>,
        home: Option<PathBuf>,
    ) -> Self {
        let data_dir = data_dir.into();
        let tokens = Arc::new(SkillTokenRegistry::new(&data_dir));
        let selection = Arc::new(PathSelectionService::new(&data_dir));
        Self::with_shared_home(store, data_dir, bundled_root, tokens, selection, home)
    }

    pub fn with_shared(
        store: Arc<Store>,
        data_dir: impl Into<PathBuf>,
        bundled_root: Option<PathBuf>,
        tokens: Arc<SkillTokenRegistry>,
        selection: Arc<PathSelectionService>,
    ) -> Self {
        Self::with_shared_home(store, data_dir, bundled_root, tokens, selection, home_dir())
    }

    pub fn with_shared_home(
        store: Arc<Store>,
        data_dir: impl Into<PathBuf>,
        bundled_root: Option<PathBuf>,
        tokens: Arc<SkillTokenRegistry>,
        selection: Arc<PathSelectionService>,
        home: Option<PathBuf>,
    ) -> Self {
        let data_dir = data_dir.into();
        let app_root = fs::canonicalize(&data_dir).unwrap_or_else(|_| data_dir.clone());
        Self {
            store,
            app_root,
            home,
            bundled_root,
            tokens,
            selection,
        }
    }

    pub fn path_selection(&self) -> Arc<PathSelectionService> {
        Arc::clone(&self.selection)
    }

    pub fn staging_tokens(&self) -> Arc<SkillTokenRegistry> {
        Arc::clone(&self.tokens)
    }

    fn master_enabled(&self) -> Result<bool, SkillsError> {
        Ok(!matches!(
            self.store.app_setting(MASTER_SETTING_KEY)?,
            Some(value) if value.trim().eq_ignore_ascii_case("false") || value.trim() == "0"
        ))
    }

    fn operation_log(&self) -> Vec<SkillOperationLogEntry> {
        self.store
            .app_setting(OPERATION_LOG_KEY)
            .ok()
            .flatten()
            .and_then(|raw| serde_json::from_str::<Vec<SkillOperationLogEntry>>(&raw).ok())
            .unwrap_or_default()
    }

    fn record_operation(
        &self,
        action: &str,
        outcome: SkillOperationOutcome,
        summary: &str,
        key: Option<&str>,
        now: i64,
    ) {
        let mut log = self.operation_log();
        log.insert(
            0,
            SkillOperationLogEntry {
                at_ms: now,
                action: action.to_owned(),
                outcome,
                summary: summary.to_owned(),
                key: key.map(str::to_owned),
            },
        );
        log.truncate(OPERATION_LOG_LIMIT);
        if let Ok(raw) = serde_json::to_string(&log) {
            let _ = self.store.set_app_setting(OPERATION_LOG_KEY, &raw);
        }
    }

    fn canonical_project_root(project_root: Option<&str>) -> Option<String> {
        let root = project_root?;
        if root.trim().is_empty() {
            return None;
        }
        Some(
            fs::canonicalize(root)
                .map(|path| path.to_string_lossy().into_owned())
                .unwrap_or_else(|_| root.to_owned()),
        )
    }

    fn build_roots(
        &self,
        project_root: Option<&str>,
        store_roots: &[StoreSkillRootRecord],
    ) -> Vec<RootState> {
        let mut roots = Vec::new();
        let mut push_default = |id: &str,
                                root_scope: SkillRootScope,
                                candidate_scope: SkillScope,
                                kind: &str,
                                label: &str,
                                path_display: String,
                                abs_root: PathBuf,
                                project_root: Option<&str>,
                                optional: bool,
                                read_only: bool| {
            roots.push(RootState {
                id: id.to_owned(),
                root_scope,
                candidate_scope,
                project_root: project_root.map(str::to_owned),
                root_id: if optional { Some(id.to_owned()) } else { None },
                kind: kind.to_owned(),
                label: label.to_owned(),
                path_display,
                identity_root: abs_root.to_string_lossy().into_owned(),
                abs_root,
                optional,
                read_only,
                available: false,
                error: None,
                discovered: Vec::new(),
            });
        };
        if let Some(project_root) = project_root {
            let base = Path::new(project_root);
            let native = base.join(".engine/skills");
            push_default(
                "default-project-native",
                SkillRootScope::Project,
                SkillScope::ProjectNative,
                "engine",
                "Project skills (.engine)",
                ".engine/skills".to_owned(),
                native,
                Some(project_root),
                false,
                true,
            );
            let cross = base.join(".agents/skills");
            push_default(
                "default-project-cross-client",
                SkillRootScope::Project,
                SkillScope::ProjectCrossClient,
                "agents",
                "Project .agents skills",
                ".agents/skills".to_owned(),
                cross,
                Some(project_root),
                false,
                true,
            );
        }
        let app_skills = self.app_root.join("skills");
        push_default(
            "default-user-native",
            SkillRootScope::User,
            SkillScope::UserNative,
            "user",
            "App-data user skills",
            app_skills.to_string_lossy().into_owned(),
            app_skills,
            None,
            false,
            false,
        );
        if let Some(home) = &self.home {
            let cross = home.join(".agents/skills");
            push_default(
                "default-user-cross-client",
                SkillRootScope::User,
                SkillScope::UserCrossClient,
                "agents",
                "User .agents skills",
                cross.to_string_lossy().into_owned(),
                cross,
                None,
                false,
                true,
            );
        }
        if let Some(bundled) = &self.bundled_root
            && fs::metadata(bundled).is_ok_and(|metadata| metadata.is_dir())
        {
            push_default(
                "default-bundled",
                SkillRootScope::User,
                SkillScope::Bundled,
                "bundled",
                "Bundled skills",
                bundled.to_string_lossy().into_owned(),
                bundled.clone(),
                None,
                false,
                true,
            );
        }
        for row in store_roots {
            let root_scope = SkillRootScope::from_store(row.scope);
            if root_scope == SkillRootScope::Project {
                let Some(project_root) = project_root else {
                    continue;
                };
                if row.project_root.as_deref() != Some(project_root) {
                    continue;
                }
                let base = Path::new(project_root);
                if !is_safe_component(&row.path)
                    && relative_components(Path::new(&row.path)).is_none()
                {
                    continue;
                }
                let candidate_scope = SkillScope::ProjectOptional;
                let (kind, label) = (
                    row.kind.clone(),
                    optional_label(root_scope, &row.kind, &row.path),
                );
                roots.push(RootState {
                    id: row.id.clone(),
                    root_scope,
                    candidate_scope,
                    project_root: Some(project_root.to_owned()),
                    root_id: Some(row.id.clone()),
                    kind,
                    label,
                    path_display: row.path.clone(),
                    identity_root: base.join(&row.path).to_string_lossy().into_owned(),
                    abs_root: base.join(&row.path),
                    optional: true,
                    read_only: true,
                    available: false,
                    error: None,
                    discovered: Vec::new(),
                });
            } else {
                if row.project_root.is_some() {
                    continue;
                }
                let candidate_scope = SkillScope::UserOptional;
                let abs = PathBuf::from(&row.path);
                let (kind, label) = (
                    row.kind.clone(),
                    optional_label(root_scope, &row.kind, &row.path),
                );
                roots.push(RootState {
                    id: row.id.clone(),
                    root_scope,
                    candidate_scope,
                    project_root: None,
                    root_id: Some(row.id.clone()),
                    kind,
                    label,
                    path_display: row.path.clone(),
                    identity_root: abs.to_string_lossy().into_owned(),
                    abs_root: abs,
                    optional: true,
                    read_only: true,
                    available: false,
                    error: None,
                    discovered: Vec::new(),
                });
            }
        }
        roots.sort_by(|left, right| {
            left.candidate_scope
                .rank()
                .cmp(&right.candidate_scope.rank())
                .then(left.identity_root.cmp(&right.identity_root))
                .then(left.root_scope.as_str().cmp(right.root_scope.as_str()))
                .then(left.id.cmp(&right.id))
        });
        for root in &mut roots {
            self.resolve_root_availability(root, project_root);
        }
        roots
    }

    fn resolve_root_availability(&self, root: &mut RootState, project_root: Option<&str>) {
        let metadata = match fs::metadata(&root.abs_root) {
            Ok(metadata) => metadata,
            Err(_) => {
                root.available = false;
                root.error = Some("root folder is not available".to_owned());
                return;
            }
        };
        if !metadata.is_dir() {
            root.available = false;
            root.error = Some("root path is not a folder".to_owned());
            return;
        }
        let canonical = match fs::canonicalize(&root.abs_root) {
            Ok(canonical) => canonical,
            Err(_) => {
                root.available = false;
                root.error = Some("root folder cannot be resolved".to_owned());
                return;
            }
        };
        if root.candidate_scope.is_project() {
            let Some(project_root) = project_root else {
                root.available = false;
                root.error = Some("no project is open".to_owned());
                return;
            };
            let project =
                fs::canonicalize(project_root).unwrap_or_else(|_| PathBuf::from(project_root));
            if !canonical.starts_with(&project) || canonical == project {
                root.available = false;
                root.error = Some("root resolves outside the project".to_owned());
                return;
            }
        }
        if root.candidate_scope == SkillScope::UserNative && !canonical.starts_with(&self.app_root)
        {
            root.available = false;
            root.error = Some("root resolves outside the application data directory".to_owned());
            return;
        }
        root.available = true;
        root.error = None;
    }

    fn root_suggestions(
        &self,
        project_root: Option<&str>,
        store_roots: &[StoreSkillRootRecord],
    ) -> Vec<SkillRootSuggestion> {
        let mut specs = project_suggestion_specs(project_root);
        specs.extend(user_suggestion_specs(self.home.as_deref()));
        let mut suggestions = Vec::new();
        for spec in specs {
            let available = if spec.scope == SkillRootScope::Project {
                let project = project_root
                    .and_then(|root| fs::canonicalize(root).ok())
                    .unwrap_or_else(|| PathBuf::from(project_root.unwrap_or("")));
                fs::canonicalize(&spec.abs)
                    .ok()
                    .filter(|canonical| canonical.starts_with(&project) && canonical != &project)
                    .is_some_and(|canonical| canonical.is_dir())
            } else {
                fs::canonicalize(&spec.abs)
                    .map(|canonical| canonical.is_dir())
                    .unwrap_or(false)
            };
            let added = store_roots.iter().any(|row| {
                let row_scope = SkillRootScope::from_store(row.scope);
                if row_scope != spec.scope {
                    return false;
                }
                match spec.scope {
                    SkillRootScope::Project => {
                        project_root.is_some()
                            && row.project_root.as_deref() == project_root
                            && (row.path == spec.path_display
                                || match (
                                    project_root.map(|root| {
                                        let path = Path::new(root).join(&row.path);
                                        fs::canonicalize(&path).unwrap_or(path)
                                    }),
                                    fs::canonicalize(&spec.abs),
                                ) {
                                    (Some(left), Ok(right)) => left == right,
                                    _ => false,
                                })
                    }
                    SkillRootScope::User => {
                        if row.project_root.is_some() {
                            return false;
                        }
                        if row.path == spec.path_display {
                            return true;
                        }
                        match (fs::canonicalize(&row.path), fs::canonicalize(&spec.abs)) {
                            (Ok(left), Ok(right)) => left == right,
                            _ => false,
                        }
                    }
                }
            });
            suggestions.push(SkillRootSuggestion {
                id: suggestion_id(spec.scope, project_root, &spec.path_display),
                scope: spec.scope,
                kind: spec.kind.to_owned(),
                label: spec.label.to_owned(),
                path: spec.path_display,
                available,
                added,
            });
        }
        suggestions
    }

    fn scan_candidates(
        &self,
        roots: &mut [RootState],
        project_root: Option<&str>,
        exclusions: &SkillExclusions,
    ) -> Result<Vec<ScannedSkill>, SkillsError> {
        let mut scanned = Vec::new();
        for root in roots.iter_mut() {
            if !root.available {
                continue;
            }
            let canonical_root = match fs::canonicalize(&root.abs_root) {
                Ok(path) => path,
                Err(_) => {
                    root.available = false;
                    root.error = Some("root folder cannot be resolved".to_owned());
                    continue;
                }
            };
            let read_dir = match fs::read_dir(&canonical_root) {
                Ok(read_dir) => read_dir,
                Err(_) => {
                    root.available = false;
                    root.error = Some("root folder could not be read".to_owned());
                    continue;
                }
            };
            let mut entries = Vec::new();
            for entry in read_dir {
                let Ok(entry) = entry else {
                    continue;
                };
                let name = entry.file_name();
                let Some(name) = name.to_str().map(str::to_owned) else {
                    continue;
                };
                entries.push((name, entry.path()));
            }
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            for (name, path) in entries {
                if DEFAULT_EXCLUDED_NAMES.contains(&name.as_str()) || is_reserved_temp_name(&name) {
                    continue;
                }
                if root.candidate_scope.is_project() {
                    let project_relative =
                        format!("{}/{}", root.path_display.trim_matches('/'), name);
                    if exclusions.is_excluded_project_path(&project_relative) {
                        continue;
                    }
                }
                let metadata = match fs::metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(_) => continue,
                };
                if !metadata.is_dir() || !has_skill_file(&path) {
                    continue;
                }
                root.discovered.push(name.clone());
                scanned.push(self.scan_one_skill(root, project_root, &path, &name, exclusions));
            }
        }
        Ok(scanned)
    }

    fn scan_one_skill(
        &self,
        root: &RootState,
        project_root: Option<&str>,
        directory: &Path,
        directory_name: &str,
        exclusions: &SkillExclusions,
    ) -> ScannedSkill {
        let candidate_project_root = if root.candidate_scope.is_project() {
            project_root
        } else {
            None
        };
        let identity = SkillKeyInput::new(
            root.candidate_scope.as_str(),
            candidate_project_root,
            &root.identity_root,
            directory_name,
        );
        let fallback_path = fs::canonicalize(directory).unwrap_or_else(|_| directory.to_path_buf());
        if root.candidate_scope.is_project() {
            let project = project_root.and_then(|root| fs::canonicalize(root).ok());
            let canonical = fs::canonicalize(directory).ok();
            let contained = match (&project, &canonical) {
                (Some(project), Some(canonical)) => {
                    canonical.starts_with(project) && canonical != project
                }
                _ => false,
            };
            if !contained {
                return failed_scanned_skill(
                    root,
                    project_root,
                    directory_name,
                    identity,
                    canonical.unwrap_or(fallback_path),
                    vec![path_finding(
                        "skill_directory_outside_project",
                        "the skill folder does not resolve inside the current project",
                    )],
                    None,
                );
            }
        }
        let project_relative_dir = if root.candidate_scope.is_project() {
            Some(format!(
                "{}/{}",
                root.path_display.trim_matches('/'),
                directory_name
            ))
        } else {
            None
        };
        let scan_options = if root.candidate_scope.is_project() {
            exclusions.scan_options(project_relative_dir.as_deref())
        } else {
            ScanOptions::default()
        };
        let tree = match scan_skill_tree(directory, &scan_options) {
            Ok(tree) => tree,
            Err(error) => {
                let mut findings = vec![tree_error_finding(&error)];
                let inspection = file_name_for_fallback(directory).map(|(file_name, bytes)| {
                    inspect_skill_file(&bytes, file_name, Some(directory_name))
                });
                if let Some(inspection) = &inspection {
                    findings.extend(inspection.findings.iter().map(diagnostic_finding));
                }
                return failed_scanned_skill(
                    root,
                    project_root,
                    directory_name,
                    identity,
                    fallback_path.clone(),
                    findings,
                    inspection,
                );
            }
        };
        let skill_file = match tree.read_skill_file() {
            Ok(file) => file,
            Err(error) => {
                return failed_scanned_skill(
                    root,
                    project_root,
                    directory_name,
                    identity,
                    fallback_path.clone(),
                    vec![tree_error_finding(&error)],
                    None,
                );
            }
        };
        let inspection = inspect_skill_file(
            &skill_file.bytes,
            skill_file_name(&tree),
            Some(directory_name),
        );
        let mut findings: Vec<SkillFinding> =
            inspection.findings.iter().map(diagnostic_finding).collect();
        let text_scan = scan_tree_text(&tree);
        findings.extend(text_scan.findings.iter().cloned());
        let secret_findings = text_scan.secret_count > 0;
        let scanner_failed = text_scan.scanner_failed;
        let tree_hard_failure = text_scan.hard_failure;
        let mut hard_failure =
            !inspection.loadable || secret_findings || scanner_failed || tree_hard_failure;
        let mut loadable =
            inspection.loadable && !secret_findings && !scanner_failed && !tree_hard_failure;
        let mut base_kind = None;
        {
            let base_result = if root.candidate_scope.is_project() {
                let project = project_root
                    .and_then(|root| fs::canonicalize(root).ok())
                    .unwrap_or_else(|| PathBuf::from(project_root.unwrap_or("")));
                BaseDirectory::project(&tree.base, &project)
            } else {
                BaseDirectory::absolute(&tree.base)
            };
            match base_result {
                Ok(kind) => base_kind = Some(kind),
                Err(_) => {
                    hard_failure = true;
                    loadable = false;
                    findings.push(path_finding(
                        "base_directory_unsafe",
                        "the skill base directory is not usable for this scope",
                    ));
                }
            }
        }
        let resource_entries: Vec<(String, ResourceKind, u64)> = tree
            .resources()
            .map(|file| (file.path.clone(), file.kind, file.size))
            .collect();
        let resources = build_resource_nodes(&resource_entries);
        let resource_count = resource_entries.len();
        let binary_resource_count = resource_entries
            .iter()
            .filter(|(_, kind, _)| *kind == ResourceKind::Binary)
            .count();
        let risks = build_risks(
            Some(&tree),
            Some(&inspection),
            Some(&text_scan),
            text_scan.secret_count,
        );
        let display_name = if inspection.fields.name.is_empty() {
            normalize_display_name(directory_name)
        } else {
            inspection.fields.name.clone()
        };
        let base_path = tree.base.clone();
        let base_display = base_kind
            .as_ref()
            .map(|kind| kind.display().to_owned())
            .unwrap_or_else(|| base_path.to_string_lossy().into_owned());
        ScannedSkill {
            root_uid: root.id.clone(),
            source: root.label.clone(),
            root_id: root.root_id.clone(),
            scope: root.candidate_scope,
            project_root: candidate_project_root.map(str::to_owned),
            relative_path: directory_name.to_owned(),
            base_directory: base_display,
            base_path,
            key_input: identity,
            tree: Some(tree),
            inspection: Some(inspection),
            findings,
            scanner_failed,
            hard_failure,
            secret_findings,
            spec_valid: false,
            loadable,
            body_digest: None,
            body_characters: 0,
            envelope_characters: None,
            delivery_limit_exceeded: false,
            resources,
            resource_count,
            binary_resource_count,
            risks,
            invocation: SkillInvocationInfo {
                model_invocable: true,
                user_invocable: true,
                restrictions: Vec::new(),
            },
            display_name,
            description: String::new(),
            license: None,
            compatibility: None,
            base_kind,
            key: String::new(),
        }
        .finish_parsed()
    }
}

fn failed_scanned_skill(
    root: &RootState,
    project_root: Option<&str>,
    directory_name: &str,
    identity: SkillKeyInput,
    base_path: PathBuf,
    findings: Vec<SkillFinding>,
    inspection: Option<SkillInspection>,
) -> ScannedSkill {
    let base_directory = if root.candidate_scope.is_project() {
        project_root
            .and_then(|root| fs::canonicalize(root).ok())
            .and_then(|project| {
                BaseDirectory::project(&base_path, &project)
                    .ok()
                    .map(|kind| kind.display().to_owned())
            })
            .unwrap_or_else(|| base_path.to_string_lossy().into_owned())
    } else {
        base_path.to_string_lossy().into_owned()
    };
    let display_name = inspection
        .as_ref()
        .map(|inspection| inspection.fields.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| normalize_display_name(directory_name));
    let description = inspection
        .as_ref()
        .map(|inspection| inspection.fields.description.clone())
        .unwrap_or_default();
    let invocation = inspection
        .as_ref()
        .map(|inspection| invocation_info(&inspection.invocation))
        .unwrap_or(SkillInvocationInfo {
            model_invocable: true,
            user_invocable: true,
            restrictions: Vec::new(),
        });
    let risks = build_risks(None, inspection.as_ref(), None, 0);
    ScannedSkill {
        root_uid: root.id.clone(),
        source: root.label.clone(),
        root_id: root.root_id.clone(),
        scope: root.candidate_scope,
        project_root: identity.project_root.clone(),
        relative_path: directory_name.to_owned(),
        base_directory,
        base_path,
        key_input: identity,
        tree: None,
        inspection,
        findings,
        scanner_failed: false,
        hard_failure: true,
        secret_findings: false,
        spec_valid: false,
        loadable: false,
        body_digest: None,
        body_characters: 0,
        envelope_characters: None,
        delivery_limit_exceeded: false,
        resources: Vec::new(),
        resource_count: 0,
        binary_resource_count: 0,
        risks,
        invocation,
        display_name,
        description,
        license: None,
        compatibility: None,
        base_kind: None,
        key: String::new(),
    }
}

impl ScannedSkill {
    fn finish_parsed(mut self) -> Self {
        if let Some(inspection) = &self.inspection {
            self.description = inspection.fields.description.clone();
            self.license = inspection.fields.license.clone();
            self.compatibility = inspection.fields.compatibility.clone();
            self.spec_valid = inspection.spec_valid;
            self.body_digest = Some(sha256_hex(inspection.body.as_bytes()));
            self.body_characters = inspection.body.chars().count();
            self.invocation = invocation_info(&inspection.invocation);
        }
        self
    }
}

fn build_risks(
    tree: Option<&SkillTree>,
    inspection: Option<&SkillInspection>,
    text_scan: Option<&TextRiskScan>,
    secret_count: usize,
) -> SkillRiskSummary {
    let scripts = tree.map(script_paths).unwrap_or_default();
    let external_urls = text_scan
        .map(|scan| scan.external_urls.clone())
        .unwrap_or_default();
    let commands = text_scan
        .map(|scan| scan.commands.clone())
        .unwrap_or_default();
    let tool_references = text_scan
        .map(|scan| scan.tool_references.clone())
        .unwrap_or_default();
    let unknown_extensions = inspection
        .map(|inspection| {
            inspection
                .fields
                .unknown
                .keys()
                .take(20)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let invocation = inspection.map(|inspection| invocation_info(&inspection.invocation));
    let invocation_restrictions = invocation
        .as_ref()
        .map(|info| info.restrictions.clone())
        .unwrap_or_default();
    let allowed_tools = inspection
        .and_then(|inspection| inspection.fields.allowed_tools_string())
        .map(|tools| {
            tools
                .split_whitespace()
                .take(50)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let binary_assets = tree
        .map(|tree| {
            tree.resources()
                .filter(|file| file.kind == ResourceKind::Binary)
                .count()
        })
        .unwrap_or(0);
    SkillRiskSummary {
        scripts,
        external_urls,
        commands,
        tool_references,
        unknown_extensions,
        invocation_restrictions,
        allowed_tools,
        secret_finding_count: secret_count,
        binary_assets,
    }
}

impl SkillsService {
    fn reconstruct_preference_identity(
        &self,
        pref: &SkillPreferenceRecord,
        roots_by_id: &HashMap<&str, &StoreSkillRootRecord>,
    ) -> Option<SkillKeyInput> {
        let project_root = pref.project_root.as_deref();
        let root_path = match pref.scope {
            StoreScope::ProjectNative => {
                let project = project_root?;
                Path::new(project).join(".engine/skills")
            }
            StoreScope::ProjectCrossClient => {
                let project = project_root?;
                Path::new(project).join(".agents/skills")
            }
            StoreScope::ProjectOptional => {
                let project = project_root?;
                let row = roots_by_id.get(pref.root_id.as_deref()?)?;
                if row.scope != StoreRootScope::Project
                    || row.project_root.as_deref() != Some(project)
                {
                    return None;
                }
                relative_components(Path::new(&row.path))?;
                Path::new(project).join(&row.path)
            }
            StoreScope::UserNative => {
                if project_root.is_some() {
                    return None;
                }
                self.app_root.join("skills")
            }
            StoreScope::UserCrossClient => {
                if project_root.is_some() {
                    return None;
                }
                self.home.as_ref()?.join(".agents/skills")
            }
            StoreScope::UserOptional => {
                if project_root.is_some() {
                    return None;
                }
                let row = roots_by_id.get(pref.root_id.as_deref()?)?;
                if row.scope != StoreRootScope::User || row.project_root.is_some() {
                    return None;
                }
                let path = PathBuf::from(&row.path);
                if !path.is_absolute() {
                    return None;
                }
                path
            }
            StoreScope::Bundled => {
                if project_root.is_some() {
                    return None;
                }
                self.bundled_root.clone()?
            }
        };
        let root_string = root_path.to_string_lossy().into_owned();
        Some(SkillKeyInput::new(
            pref.scope.as_str(),
            project_root,
            &root_string,
            &pref.relative_path,
        ))
    }

    fn reconcile_keys(
        &self,
        candidate_identities: &[SkillKeyInput],
        now: i64,
        write: bool,
    ) -> Result<HashMap<SkillKeyInput, String>, SkillsError> {
        let preferences = self.store.skill_preferences()?;
        let store_roots = self.store.skill_roots()?;
        let roots_by_id: HashMap<&str, &StoreSkillRootRecord> = store_roots
            .iter()
            .map(|root| (root.id.as_str(), root))
            .collect();
        let mut reserved = Vec::new();
        let mut rows = Vec::new();
        for preference in &preferences {
            match self.reconstruct_preference_identity(preference, &roots_by_id) {
                Some(identity) => {
                    if !is_skill_key(&preference.key)
                        || !skill_key_matches_identity(&identity, &preference.key)
                    {
                        // A malformed or inconsistent stored key is still owned by
                        // that row; never let a new candidate allocate it.
                        reserved.push(preference.key.clone());
                    }
                    rows.push((preference, identity));
                }
                None => reserved.push(preference.key.clone()),
            }
        }
        let mut inputs = Vec::with_capacity(candidate_identities.len() + rows.len());
        inputs.extend(candidate_identities.iter().cloned());
        inputs.extend(rows.iter().map(|(_, identity)| identity.clone()));
        let keys = skill_keys_with_reserved(&inputs, &reserved);
        let mut allocation: HashMap<SkillKeyInput, String> = HashMap::new();
        for (identity, key) in inputs.into_iter().zip(keys) {
            allocation.entry(identity).or_insert(key);
        }
        let mut assigned = allocation.clone();
        let mut updates = Vec::new();
        for (preference, identity) in rows {
            let Some(desired) = allocation.get(&identity) else {
                continue;
            };
            let stored = &preference.key;
            if stored == desired {
                assigned.insert(identity.clone(), stored.clone());
            } else if desired.starts_with(stored) && desired.len() > stored.len() {
                updates.push((stored.clone(), desired.clone()));
                assigned.insert(identity.clone(), desired.clone());
            } else if stored.starts_with(desired)
                && stored.len() > desired.len()
                && is_skill_key(stored)
                && skill_key_matches_identity(&identity, stored)
            {
                assigned.insert(identity.clone(), stored.clone());
            }
        }
        if write && !updates.is_empty() {
            self.store.reassign_skill_preference_keys(&updates, now)?;
        }
        Ok(assigned)
    }

    fn cleanup_stale_preferences(&self, roots: &[RootState]) -> Result<u64, SkillsError> {
        let preferences = self.store.skill_preferences()?;
        let mut removed = 0u64;
        for preference in preferences {
            let root = match preference.scope {
                StoreScope::ProjectNative => roots.iter().find(|root| {
                    root.candidate_scope == SkillScope::ProjectNative
                        && root.project_root.as_deref() == preference.project_root.as_deref()
                }),
                StoreScope::ProjectCrossClient => roots.iter().find(|root| {
                    root.candidate_scope == SkillScope::ProjectCrossClient
                        && root.project_root.as_deref() == preference.project_root.as_deref()
                }),
                StoreScope::ProjectOptional => roots.iter().find(|root| {
                    root.candidate_scope == SkillScope::ProjectOptional
                        && root.root_id.as_deref() == preference.root_id.as_deref()
                }),
                StoreScope::UserNative => roots
                    .iter()
                    .find(|root| root.candidate_scope == SkillScope::UserNative),
                StoreScope::UserCrossClient => roots
                    .iter()
                    .find(|root| root.candidate_scope == SkillScope::UserCrossClient),
                StoreScope::UserOptional => roots.iter().find(|root| {
                    root.candidate_scope == SkillScope::UserOptional
                        && root.root_id.as_deref() == preference.root_id.as_deref()
                }),
                StoreScope::Bundled => roots
                    .iter()
                    .find(|root| root.candidate_scope == SkillScope::Bundled),
            };
            let Some(root) = root else {
                continue;
            };
            if !root.available {
                continue;
            }
            if !root.discovered.contains(&preference.relative_path)
                && self.store.delete_skill_preference(&preference.key)?
            {
                removed = removed.saturating_add(1);
            }
        }
        Ok(removed)
    }

    fn build_snapshot(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<Snapshot, SkillsError> {
        self.build_snapshot_mode(project_root, now, true)
    }

    fn build_snapshot_read_only(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<Snapshot, SkillsError> {
        self.build_snapshot_mode(project_root, now, false)
    }

    fn build_snapshot_mode(
        &self,
        project_root: Option<&str>,
        now: i64,
        write: bool,
    ) -> Result<Snapshot, SkillsError> {
        let project_root = Self::canonical_project_root(project_root);
        let master = self.master_enabled()?;
        let exclusions = SkillExclusions::for_project(&self.store, project_root.as_deref())?;
        let store_roots = self.store.skill_roots()?;
        let mut roots = self.build_roots(project_root.as_deref(), &store_roots);
        let scanned = self.scan_candidates(&mut roots, project_root.as_deref(), &exclusions)?;
        if write {
            self.cleanup_stale_preferences(&roots)?;
        }
        let identities: Vec<SkillKeyInput> = scanned
            .iter()
            .map(|skill| skill.key_input.clone())
            .collect();
        let assigned = self.reconcile_keys(&identities, now, write)?;
        let preferences = self.store.skill_preferences()?;
        let mut candidates = Vec::with_capacity(scanned.len());
        for mut skill in scanned {
            let key = assigned
                .get(&skill.key_input)
                .cloned()
                .unwrap_or_else(|| skill_key(&skill.key_input));
            skill.finalize_delivery(&key);
            let preference = preferences.iter().find(|pref| pref.key == key);
            let (requested_enabled, trusted, pinned, needs_review, enabled) =
                apply_preference_state(&mut skill, preference);
            let _ = requested_enabled;
            candidates.push(Candidate {
                scanned: skill,
                trusted,
                pinned,
                needs_review,
                enabled,
                winner: false,
                shadowed: false,
                shadowed_by_key: None,
                model_exposed: false,
                user_selectable: false,
                status: SkillCandidateStatus::Disabled,
            });
        }
        let (model_catalog, user_choices) = resolve_candidates(&mut candidates, master);
        let root_suggestions = self.root_suggestions(project_root.as_deref(), &store_roots);
        let root_records = roots
            .iter()
            .map(|root| {
                let skills = candidates
                    .iter()
                    .filter(|candidate| candidate.scanned.root_uid == root.id);
                let skill_count = skills.clone().count();
                let trusted_skill_count = skills.filter(|candidate| candidate.trusted).count();
                SkillRootRecord {
                    id: root.id.clone(),
                    scope: root.root_scope,
                    project_root: root.project_root.clone(),
                    kind: root.kind.clone(),
                    label: root.label.clone(),
                    path: root.path_display.clone(),
                    read_only: root.read_only,
                    optional: root.optional,
                    available: root.available,
                    skill_count,
                    trusted_skill_count,
                    error: root.error.clone(),
                }
            })
            .collect();
        let mut warnings = vec![
            "Project .agents and .engine skill files remain ordinary project files for general tools; disabling a skill is not a read barrier.".to_owned(),
            "Skill scripts and commands are never executed by Elucid; run_command still requires Build mode and per-call approval.".to_owned(),
            "Enabled skill content and the model catalog are sent to the selected model provider during agent turns.".to_owned(),
            "Imported and discovered skills start disabled; enabling requires a digest-bound review.".to_owned(),
            "Optional roots are read-only; unadded client roots are not scanned.".to_owned(),
        ];
        if !master {
            warnings.push(
                "Agent skills are off for the model catalog, skill tool and user picker; existing pins, manager actions and files remain."
                    .to_owned(),
            );
        }
        Ok(Snapshot {
            master,
            project_root,
            roots: root_records,
            root_suggestions,
            candidates,
            model_catalog,
            user_choices,
            warnings,
        })
    }

    fn snapshot_for_key(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<(Candidate, Option<SkillPreferenceRecord>), SkillsError> {
        let snapshot = self.build_snapshot(project_root, now)?;
        let Some(candidate) = snapshot
            .candidates
            .into_iter()
            .find(|candidate| candidate.scanned.key == key)
        else {
            return Err(SkillsError::NotFound(
                "the skill is not present in the current roots".to_owned(),
            ));
        };
        let preferences = self.store.skill_preferences()?;
        let preference = preferences.into_iter().find(|pref| pref.key == key);
        if let Some(pref) = &preference
            && (pref.scope != candidate.scanned.scope.store()
                || pref.project_root != candidate.scanned.project_root
                || pref.root_id != candidate.scanned.root_id
                || pref.relative_path != candidate.scanned.relative_path)
        {
            return Err(SkillsError::Invalid(
                "the stored skill preference does not match the current candidate; review the skill again"
                    .to_owned(),
            ));
        }
        Ok((candidate, preference))
    }

    fn overview_from_snapshot(&self, snapshot: Snapshot) -> SkillsOverview {
        SkillsOverview {
            master: snapshot.master,
            project_root: snapshot.project_root,
            roots: snapshot.roots,
            root_suggestions: snapshot.root_suggestions,
            candidates: snapshot.candidates.iter().map(Candidate::dto).collect(),
            model_catalog: snapshot.model_catalog,
            user_choices: snapshot.user_choices,
            warnings: snapshot.warnings,
            operation_log: self.operation_log(),
            limits: skill_limits(),
        }
    }
}

fn skill_limits() -> SkillLimits {
    SkillLimits {
        max_catalog_skills: MAX_CATALOG_SKILLS,
        max_catalog_characters: MAX_CATALOG_SCALARS,
        max_body_characters: MAX_BODY_SCALARS,
        max_envelope_characters: MAX_DELIVERY_SCALARS,
        max_resource_entries: MAX_RESOURCE_SUMMARY_ENTRIES,
    }
}

fn resolve_candidates(
    candidates: &mut [Candidate],
    master: bool,
) -> (Vec<SkillModelCatalogEntry>, Vec<SkillUserChoice>) {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, candidate) in candidates.iter().enumerate() {
        groups
            .entry(candidate.scanned.display_name.clone())
            .or_default()
            .push(index);
    }
    let mut winner_for: HashMap<usize, usize> = HashMap::new();
    for indices in groups.values_mut() {
        indices.sort_by(|left, right| {
            let left = &candidates[*left];
            let right = &candidates[*right];
            left.scanned
                .scope
                .rank()
                .cmp(&right.scanned.scope.rank())
                .then(
                    left.scanned
                        .key_input
                        .root
                        .cmp(&right.scanned.key_input.root),
                )
                .then(left.scanned.relative_path.cmp(&right.scanned.relative_path))
                .then(left.scanned.key.cmp(&right.scanned.key))
        });
        if let Some(winner) = indices.iter().copied().find(|index| {
            let candidate = &candidates[*index];
            candidate.enabled && candidate.trusted && candidate.enableable()
        }) {
            winner_for.insert(winner, winner);
            for index in indices.iter().copied() {
                if index == winner {
                    continue;
                }
                let candidate = &mut candidates[index];
                if candidate.enabled && candidate.trusted && candidate.enableable() {
                    candidate.shadowed = true;
                }
            }
        }
    }
    for winner in winner_for.keys() {
        candidates[*winner].winner = true;
    }
    for index in 0..candidates.len() {
        if candidates[index].winner || !candidates[index].shadowed {
            continue;
        }
        let display_name = candidates[index].scanned.display_name.clone();
        let shadowed_by = candidates
            .iter()
            .find(|other| other.winner && other.scanned.display_name == display_name)
            .map(|other| other.scanned.key.clone());
        candidates[index].shadowed_by_key = shadowed_by;
    }
    let mut catalog_entries = Vec::new();
    if master {
        let catalog_skills: Vec<CatalogSkill> = candidates
            .iter()
            .filter(|candidate| {
                candidate.winner
                    && candidate.enabled
                    && candidate.trusted
                    && candidate.enableable()
                    && candidate.scanned.invocation.model_invocable
            })
            .map(|candidate| CatalogSkill {
                key: candidate.scanned.key.clone(),
                name: candidate.scanned.display_name.clone(),
                description: candidate.scanned.description.clone(),
            })
            .collect();
        let catalog = build_model_catalog(&catalog_skills);
        for entry in &catalog.entries {
            if let Some(candidate) = candidates
                .iter_mut()
                .find(|candidate| candidate.scanned.key == entry.key)
            {
                candidate.model_exposed = true;
                catalog_entries.push(SkillModelCatalogEntry {
                    key: entry.key.clone(),
                    name: entry.name.clone(),
                    description: entry.description.clone(),
                    scope: candidate.scanned.scope,
                    description_truncated: candidate.scanned.description.chars().count() > 500,
                });
            }
        }
    }
    let mut user_choices = Vec::new();
    if master {
        for candidate in candidates.iter_mut() {
            if candidate.winner
                && candidate.enabled
                && candidate.trusted
                && candidate.enableable()
                && candidate.scanned.invocation.user_invocable
            {
                candidate.user_selectable = true;
                user_choices.push(SkillUserChoice {
                    key: candidate.scanned.key.clone(),
                    name: candidate.scanned.display_name.clone(),
                    scope: candidate.scanned.scope,
                });
            }
        }
    }
    user_choices.sort_by(|left, right| left.name.cmp(&right.name).then(left.key.cmp(&right.key)));
    for candidate in candidates.iter_mut() {
        candidate.status = if candidate.scanned.hard_failure
            || candidate.scanned.secret_findings
            || candidate.scanned.scanner_failed
        {
            SkillCandidateStatus::HardFailure
        } else if candidate.needs_review {
            SkillCandidateStatus::NeedsReview
        } else if candidate.shadowed {
            SkillCandidateStatus::Shadowed
        } else if candidate.winner && candidate.enabled && candidate.trusted {
            if candidate.model_exposed || candidate.user_selectable {
                SkillCandidateStatus::Active
            } else {
                SkillCandidateStatus::Unexposed
            }
        } else {
            SkillCandidateStatus::Disabled
        };
    }
    (catalog_entries, user_choices)
}

impl SkillsService {
    /// Lazy staged-directory and token sweep.
    pub fn sweep(&self, now: i64) -> Result<u64, SkillsError> {
        Ok(self.tokens.sweep(now)?)
    }

    /// File-layer staging counts for the future agent-data usage command.
    pub fn staging_counts(&self) -> SkillStagingCounts {
        let (staged_previews, staged_tokens) = self.tokens.counts();
        SkillStagingCounts {
            staged_previews,
            staged_tokens,
        }
    }

    /// Remove every Task 4 staging preview/review token and the skill staging
    /// namespace. Picker tokens are process-lifetime state on the shared
    /// `PathSelectionService` and are cleared by the Engine's full-wipe hook.
    pub fn wipe_staging(&self) -> Result<u64, SkillsError> {
        Ok(self.tokens.wipe_all()?)
    }

    pub fn overview(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let _ = self.tokens.sweep(now);
        let _ = self.selection.sweep(now);
        let snapshot = self.build_snapshot(project_root, now)?;
        Ok(self.overview_from_snapshot(snapshot))
    }

    /// Immutable per-turn skill snapshot. Read-only previews use the same
    /// discovery and key allocation logic without reconciling preferences.
    pub(crate) fn agent_snapshot(
        &self,
        project_root: Option<&str>,
        now: i64,
        read_only: bool,
    ) -> Result<AgentSkillsSnapshot, SkillsError> {
        if !read_only {
            let _ = self.tokens.sweep(now);
            let _ = self.selection.sweep(now);
        }
        let snapshot = if read_only {
            self.build_snapshot_read_only(project_root, now)?
        } else {
            self.build_snapshot(project_root, now)?
        };
        let catalog = if snapshot.master {
            let catalog_skills = snapshot
                .candidates
                .iter()
                .filter(|candidate| {
                    candidate.winner
                        && candidate.enabled
                        && candidate.trusted
                        && candidate.enableable()
                        && candidate.scanned.invocation.model_invocable
                })
                .map(|candidate| CatalogSkill {
                    key: candidate.scanned.key.clone(),
                    name: candidate.scanned.display_name.clone(),
                    description: candidate.scanned.description.clone(),
                })
                .collect::<Vec<_>>();
            build_model_catalog(&catalog_skills)
        } else {
            ModelCatalog {
                entries: Vec::new(),
                omitted: Vec::new(),
                text: String::new(),
                scalar_count: 0,
            }
        };
        let overview = self.overview_from_snapshot(snapshot);
        Ok(AgentSkillsSnapshot { overview, catalog })
    }

    fn agent_candidate(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<Candidate, SkillsError> {
        let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
        if !candidate.winner || !candidate.enabled || !candidate.trusted || !candidate.enableable()
        {
            return Err(SkillsError::Invalid(
                "the skill is disabled, changed, removed, or no longer active; review it again"
                    .to_owned(),
            ));
        }
        Ok(candidate)
    }

    /// Revalidate a fresh manifest and read the exact bytes once for delivery.
    pub(crate) fn activate_for_agent(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<AgentSkillDelivery, SkillsError> {
        let candidate = self.agent_candidate(project_root, key, now)?;
        let scanned = &candidate.scanned;
        let tree = scanned
            .tree
            .as_ref()
            .ok_or_else(|| SkillsError::Invalid("the skill tree is not available".to_owned()))?;
        let verified = tree.read_skill_file().map_err(|error| {
            SkillsError::Invalid(format!(
                "the skill file changed or could not be read: {error}"
            ))
        })?;
        let inspection = inspect_skill(&verified.bytes);
        let body_digest = sha256_hex(inspection.body.as_bytes());
        if scanned.body_digest.as_deref() != Some(body_digest.as_str()) {
            return Err(SkillsError::Conflict(
                "the skill body changed since the turn snapshot; review the skill again".to_owned(),
            ));
        }
        let manifest_digest = tree.manifest.manifest_digest.clone();
        let base_kind = scanned.base_kind.clone().ok_or_else(|| {
            SkillsError::Invalid("the skill base directory is not available".to_owned())
        })?;
        let resources = tree.resource_summary_entries();
        let envelope = build_activation_envelope(engine_skills::ActivationEnvelopeInput {
            skill_key: key,
            skill_name: &scanned.display_name,
            base_directory: &base_kind,
            body: &inspection.body,
            resources: &resources,
        })
        .map_err(|error| SkillsError::Invalid(format!("skill delivery failed closed: {error}")))?;
        Ok(AgentSkillDelivery {
            key: key.to_owned(),
            name: scanned.display_name.clone(),
            manifest_digest,
            body_digest,
            base_directory: scanned.base_directory.clone(),
            envelope,
        })
    }

    /// Read and verify one manifest text resource, returning an exact scalar
    /// page and a complete fail-closed envelope.
    pub(crate) fn read_agent_resource(
        &self,
        project_root: Option<&str>,
        key: &str,
        resource: &str,
        offset: usize,
        now: i64,
    ) -> Result<AgentSkillResourceDelivery, SkillsError> {
        let candidate = self.agent_candidate(project_root, key, now)?;
        let scanned = &candidate.scanned;
        let tree = scanned
            .tree
            .as_ref()
            .ok_or_else(|| SkillsError::Invalid("the skill tree is not available".to_owned()))?;
        let manifest_file = tree
            .resources()
            .find(|file| file.path.as_str() == resource)
            .ok_or_else(|| {
                SkillsError::Invalid(
                    "the resource is not in the verified skill manifest resource set".to_owned(),
                )
            })?;
        if manifest_file.kind != ResourceKind::Text {
            return Err(SkillsError::Invalid(
                "binary and too-large resources are list-only; no text was returned".to_owned(),
            ));
        }
        let text = tree.read_resource(resource).map_err(|error| {
            SkillsError::Invalid(format!(
                "the skill resource changed or could not be read: {error}"
            ))
        })?;
        let page = resource_page(&text.text, offset)
            .map_err(|error| SkillsError::Invalid(format!("invalid resource page: {error}")))?;
        let base_kind = scanned.base_kind.clone().ok_or_else(|| {
            SkillsError::Invalid("the skill base directory is not available".to_owned())
        })?;
        let envelope = build_resource_envelope(engine_skills::ResourceEnvelopeInput {
            skill_key: key,
            skill_name: &scanned.display_name,
            base_directory: &base_kind,
            resource_path: resource,
            page: &page,
        })
        .map_err(|error| {
            SkillsError::Invalid(format!("skill resource delivery failed closed: {error}"))
        })?;
        Ok(AgentSkillResourceDelivery {
            key: key.to_owned(),
            name: scanned.display_name.clone(),
            manifest_digest: tree.manifest.manifest_digest.clone(),
            body_digest: scanned.body_digest.clone().unwrap_or_default(),
            base_directory: scanned.base_directory.clone(),
            resource_path: resource.to_owned(),
            page,
            envelope,
            digest: text.sha256,
            size: text.size,
        })
    }

    pub(crate) fn skill_root_paths(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<Vec<std::path::PathBuf>, SkillsError> {
        let snapshot = self.build_snapshot(project_root, now)?;
        let mut paths = snapshot
            .candidates
            .iter()
            .map(|candidate| candidate.scanned.base_path.clone())
            .collect::<Vec<_>>();
        paths.sort();
        paths.dedup();
        Ok(paths)
    }

    pub fn reload(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let _ = self.tokens.sweep(now);
        let _ = self.selection.sweep(now);
        let snapshot = self.build_snapshot(project_root, now)?;
        self.record_operation(
            "reload",
            SkillOperationOutcome::Ok,
            "Reloaded skill roots and candidates",
            None,
            now,
        );
        Ok(self.overview_from_snapshot(snapshot))
    }

    pub fn set_master(
        &self,
        enabled: bool,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        match self
            .store
            .set_app_setting(MASTER_SETTING_KEY, if enabled { "true" } else { "false" })
        {
            Ok(()) => {
                self.record_operation(
                    "set_master",
                    SkillOperationOutcome::Ok,
                    if enabled {
                        "Agent skills enabled for exposure"
                    } else {
                        "Agent skills disabled for exposure; pins remain"
                    },
                    None,
                    now,
                );
                self.overview(project_root, now)
            }
            Err(error) => {
                self.record_operation(
                    "set_master",
                    SkillOperationOutcome::Error,
                    "Master switch update failed",
                    None,
                    now,
                );
                Err(error.into())
            }
        }
    }

    pub fn detail(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<SkillDetail, SkillsError> {
        let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
        let Some(tree) = candidate.scanned.tree.as_ref() else {
            return Err(SkillsError::Invalid(
                "the skill tree is not verified and cannot be shown".to_owned(),
            ));
        };
        let skill_file = tree.read_skill_file().map_err(|error| {
            SkillsError::Invalid(format!("the skill file could not be verified: {error}"))
        })?;
        let skill_md = String::from_utf8_lossy(&skill_file.bytes).into_owned();
        let manifest = manifest_dto(tree);
        let dto = candidate.dto();
        Ok(SkillDetail {
            candidate: dto,
            skill_md,
            manifest,
            resources: candidate.scanned.resources.clone(),
            findings: candidate.scanned.findings.clone(),
            body_characters: candidate.scanned.body_characters,
            envelope_characters: candidate.scanned.envelope_characters,
        })
    }

    pub fn preview(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<SkillPreview, SkillsError> {
        let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
        let Some(tree) = candidate.scanned.tree.as_ref() else {
            return Err(SkillsError::Invalid(
                "the skill tree is not verified and cannot be previewed".to_owned(),
            ));
        };
        let manifest_digest = tree.manifest.manifest_digest.clone();
        let body_digest = candidate
            .scanned
            .body_digest
            .clone()
            .unwrap_or_else(|| sha256_hex(b""));
        Ok(SkillPreview {
            key: candidate.scanned.key.clone(),
            name: candidate.scanned.display_name.clone(),
            scope: candidate.scanned.scope,
            source: candidate.scanned.source.clone(),
            base_directory: candidate.scanned.base_directory.clone(),
            manifest_digest,
            body_digest,
            manifest: manifest_dto(tree),
            findings: candidate.scanned.findings.clone(),
            risks: candidate.scanned.risks.clone(),
            spec_valid: candidate.scanned.spec_valid,
            loadable: candidate.scanned.loadable,
            enableable: candidate.enableable(),
            delivery_limit_exceeded: candidate.scanned.delivery_limit_exceeded,
            body_characters: candidate.scanned.body_characters,
            envelope_characters: candidate.scanned.envelope_characters,
        })
    }

    pub fn set_enabled(
        &self,
        project_root: Option<&str>,
        key: &str,
        enabled: bool,
        expected_manifest_digest: Option<&str>,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let (candidate, preference) = self.snapshot_for_key(project_root, key, now)?;
        let scanned = &candidate.scanned;
        if enabled {
            let current_digest = scanned
                .tree
                .as_ref()
                .map(|tree| tree.manifest.manifest_digest.as_str());
            if current_digest.is_none() {
                self.record_operation(
                    "enable",
                    SkillOperationOutcome::Refused,
                    "The skill tree is not verified",
                    Some(key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the skill tree is not verified and cannot be enabled".to_owned(),
                ));
            }
            if expected_manifest_digest.is_none() || expected_manifest_digest != current_digest {
                self.record_operation(
                    "enable",
                    SkillOperationOutcome::Refused,
                    "Manifest digest did not match the current skill",
                    Some(key),
                    now,
                );
                return Err(SkillsError::Conflict(
                    "the skill changed since it was reviewed; preview the current manifest before enabling"
                        .to_owned(),
                ));
            }
            if !candidate.enableable() {
                let summary = if scanned.secret_findings || scanned.scanner_failed {
                    "The skill has secret-scan findings or a scanner failure"
                } else if scanned.delivery_limit_exceeded {
                    "The delivery envelope exceeds the limit"
                } else {
                    "The skill is not loadable"
                };
                self.record_operation(
                    "enable",
                    SkillOperationOutcome::Refused,
                    summary,
                    Some(key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the skill is not enableable until its findings, delivery limit or load state are resolved"
                        .to_owned(),
                ));
            }
            if scanned.scope.is_bundled() {
                if preference.is_some()
                    && let Err(error) = self.store.delete_skill_preference(key)
                {
                    self.record_operation(
                        "enable",
                        SkillOperationOutcome::Error,
                        "Removing the bundled skill preference failed",
                        Some(key),
                        now,
                    );
                    return Err(error.into());
                }
                self.record_operation(
                    "enable",
                    SkillOperationOutcome::Ok,
                    "Bundled skill enabled under package trust; no preference or pin is kept",
                    Some(key),
                    now,
                );
                return self.overview(project_root, now);
            }
            let tree = scanned.tree.as_ref().expect("tree checked");
            let manifest_digest = tree.manifest.manifest_digest.clone();
            let now_pinned = preference
                .as_ref()
                .filter(|pref| pref.manifest_digest.as_deref() == Some(manifest_digest.as_str()))
                .and_then(|pref| pref.pinned_at_ms)
                .unwrap_or(now);
            let record = SkillPreferenceRecord {
                key: scanned.key.clone(),
                scope: scanned.scope.store(),
                project_root: scanned.project_root.clone(),
                root_id: scanned.root_id.clone(),
                relative_path: scanned.relative_path.clone(),
                name: scanned.display_name.clone(),
                enabled: true,
                manifest_digest: Some(manifest_digest),
                manifest: stored_manifest_json(tree),
                pinned_at_ms: Some(now_pinned),
                reviewed_at_ms: Some(now),
                created_at_ms: preference
                    .as_ref()
                    .map(|pref| pref.created_at_ms)
                    .unwrap_or(now),
                updated_at_ms: now,
            };
            if let Err(error) = self.store.apply_skill_preferences(&[record], &[], now) {
                self.record_operation(
                    "enable",
                    SkillOperationOutcome::Error,
                    "Saving the skill pin failed",
                    Some(key),
                    now,
                );
                return Err(error.into());
            }
            self.record_operation(
                "enable",
                SkillOperationOutcome::Ok,
                "Enabled and pinned the reviewed manifest",
                Some(key),
                now,
            );
        } else if scanned.scope.is_bundled() {
            let record = SkillPreferenceRecord {
                key: scanned.key.clone(),
                scope: scanned.scope.store(),
                project_root: None,
                root_id: None,
                relative_path: scanned.relative_path.clone(),
                name: scanned.display_name.clone(),
                enabled: false,
                manifest_digest: None,
                manifest: "{}".to_owned(),
                pinned_at_ms: None,
                reviewed_at_ms: Some(now),
                created_at_ms: preference
                    .as_ref()
                    .map(|pref| pref.created_at_ms)
                    .unwrap_or(now),
                updated_at_ms: now,
            };
            if let Err(error) = self.store.apply_skill_preferences(&[record], &[], now) {
                self.record_operation(
                    "disable",
                    SkillOperationOutcome::Error,
                    "Updating the bundled skill preference failed",
                    Some(key),
                    now,
                );
                return Err(error.into());
            }
            self.record_operation(
                "disable",
                SkillOperationOutcome::Ok,
                "Disabled the bundled skill",
                Some(key),
                now,
            );
        } else if let Some(preference) = preference {
            let mut record = preference.clone();
            record.enabled = false;
            record.updated_at_ms = now;
            if let Err(error) = self.store.apply_skill_preferences(&[record], &[], now) {
                self.record_operation(
                    "disable",
                    SkillOperationOutcome::Error,
                    "Updating the skill preference failed",
                    Some(key),
                    now,
                );
                return Err(error.into());
            }
            self.record_operation(
                "disable",
                SkillOperationOutcome::Ok,
                "Disabled the skill; its pin remains for review",
                Some(key),
                now,
            );
        } else {
            self.record_operation(
                "disable",
                SkillOperationOutcome::Ok,
                "The skill was already disabled",
                Some(key),
                now,
            );
        }
        self.overview(project_root, now)
    }
}

impl SkillsService {
    pub fn roots(
        &self,
        project_root: Option<&str>,
        now: i64,
    ) -> Result<Vec<SkillRootRecord>, SkillsError> {
        Ok(self.build_snapshot(project_root, now)?.roots)
    }

    pub fn roots_update(
        &self,
        project_root: Option<&str>,
        request: SkillRootsUpdateRequest,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let project_root = Self::canonical_project_root(project_root);
        match request {
            SkillRootsUpdateRequest::Add {
                scope,
                selection_token,
                suggestion_id,
            } => {
                if selection_token.is_some() == suggestion_id.is_some() {
                    return Err(SkillsError::Invalid(
                        "adding a root requires exactly one selection token or suggestion id"
                            .to_owned(),
                    ));
                }
                let (abs_path, relative_project_path) = if let Some(token) = selection_token {
                    let selected = self.selection.consume_scoped(
                        &token,
                        PathSelectionPurpose::SkillRoot,
                        scope,
                        now,
                    );
                    let selected = match selected {
                        Ok(selected) => selected,
                        Err(error) => {
                            self.record_operation(
                                "root_add",
                                SkillOperationOutcome::Refused,
                                "The root selection token was refused",
                                None,
                                now,
                            );
                            return Err(error.into());
                        }
                    };
                    match scope {
                        SkillRootScope::Project => {
                            let Some(project) = project_root.as_deref() else {
                                return Err(SkillsError::Invalid(
                                    "project roots require an open project".to_owned(),
                                ));
                            };
                            let project_canonical = fs::canonicalize(project)
                                .unwrap_or_else(|_| PathBuf::from(project));
                            let relative = selected.path.strip_prefix(&project_canonical).ok();
                            let Some(relative) = relative.and_then(relative_components) else {
                                return Err(SkillsError::Invalid(
                                    "a project root must be a folder inside the current project"
                                        .to_owned(),
                                ));
                            };
                            (selected.path.clone(), Some(relative))
                        }
                        SkillRootScope::User => (selected.path.clone(), None),
                    }
                } else {
                    let suggestion_id = suggestion_id.expect("checked above");
                    let store_roots = self.store.skill_roots()?;
                    let suggestions = self.root_suggestions(project_root.as_deref(), &store_roots);
                    let Some(suggestion) = suggestions.into_iter().find(|suggestion| {
                        suggestion.id == suggestion_id && suggestion.scope == scope
                    }) else {
                        return Err(SkillsError::Invalid(
                            "the root suggestion is not valid for the current project and scope"
                                .to_owned(),
                        ));
                    };
                    if suggestion.added {
                        return Err(SkillsError::Conflict(
                            "that suggested root is already configured".to_owned(),
                        ));
                    }
                    if !suggestion.available {
                        return Err(SkillsError::Invalid(
                            "the suggested root is not available".to_owned(),
                        ));
                    }
                    match scope {
                        SkillRootScope::Project => {
                            let Some(project) = project_root.as_deref() else {
                                return Err(SkillsError::Invalid(
                                    "project roots require an open project".to_owned(),
                                ));
                            };
                            (
                                Path::new(project).join(&suggestion.path),
                                Some(suggestion.path.clone()),
                            )
                        }
                        SkillRootScope::User => (PathBuf::from(&suggestion.path), None),
                    }
                };
                let path_display = match scope {
                    SkillRootScope::Project => relative_project_path
                        .clone()
                        .expect("project relative path checked"),
                    SkillRootScope::User => abs_path.to_string_lossy().into_owned(),
                };
                let canonical_abs = fs::canonicalize(&abs_path).map_err(|_| {
                    SkillsError::Invalid("the selected skill root is not available".to_owned())
                })?;
                if scope == SkillRootScope::Project {
                    if !is_safe_project_relative(&path_display) {
                        return Err(SkillsError::Invalid(
                            "a project root must be a confined relative folder".to_owned(),
                        ));
                    }
                    let Some(project) = project_root.as_deref() else {
                        return Err(SkillsError::Invalid(
                            "project roots require an open project".to_owned(),
                        ));
                    };
                    let project_canonical =
                        fs::canonicalize(project).unwrap_or_else(|_| PathBuf::from(project));
                    if !canonical_abs.starts_with(&project_canonical)
                        || canonical_abs == project_canonical
                    {
                        return Err(SkillsError::Invalid(
                            "a project root must resolve inside the current project".to_owned(),
                        ));
                    }
                    for relative in [".engine/skills", ".agents/skills"] {
                        let default = project_canonical.join(relative);
                        let default = fs::canonicalize(&default).unwrap_or(default);
                        if paths_overlap(&canonical_abs, &default) {
                            return Err(SkillsError::Conflict(
                                "that folder overlaps a default project skill root".to_owned(),
                            ));
                        }
                    }
                } else {
                    let mut defaults = vec![self.app_root.join("skills")];
                    if let Some(home) = &self.home {
                        defaults.push(home.join(".agents/skills"));
                    }
                    for default in defaults {
                        let default = fs::canonicalize(&default).unwrap_or(default);
                        if paths_overlap(&canonical_abs, &default) {
                            return Err(SkillsError::Conflict(
                                "that folder overlaps a default user skill root".to_owned(),
                            ));
                        }
                    }
                }
                let store_roots = self.store.skill_roots()?;
                let project_canonical = project_root
                    .as_deref()
                    .and_then(|project| fs::canonicalize(project).ok());
                if store_roots.iter().any(|row| {
                    let row_scope = SkillRootScope::from_store(row.scope);
                    if row_scope != scope {
                        return false;
                    }
                    let row_path = match scope {
                        SkillRootScope::Project => {
                            if row.project_root.as_deref() != project_root.as_deref() {
                                return false;
                            }
                            let Some(project) = project_canonical.as_deref() else {
                                return false;
                            };
                            let candidate = project.join(&row.path);
                            fs::canonicalize(&candidate).unwrap_or(candidate)
                        }
                        SkillRootScope::User => {
                            if row.project_root.is_some() {
                                return false;
                            }
                            let candidate = PathBuf::from(&row.path);
                            fs::canonicalize(&candidate).unwrap_or(candidate)
                        }
                    };
                    paths_overlap(&canonical_abs, &row_path)
                }) {
                    return Err(SkillsError::Conflict(
                        "that optional skill root overlaps an existing optional root".to_owned(),
                    ));
                }
                let kind = infer_optional_kind(scope, &path_display);
                let root_id = format!("root_{}", Uuid::new_v4().simple());
                let candidate_scope = match scope {
                    SkillRootScope::Project => SkillScope::ProjectOptional,
                    SkillRootScope::User => SkillScope::UserOptional,
                };
                let identity_root = abs_path.to_string_lossy().into_owned();
                let mut extra_identities = Vec::new();
                if let Ok(entries) = fs::read_dir(&abs_path) {
                    let mut names = Vec::new();
                    for entry in entries.flatten() {
                        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                            continue;
                        };
                        if DEFAULT_EXCLUDED_NAMES.contains(&name.as_str())
                            || is_reserved_temp_name(&name)
                        {
                            continue;
                        }
                        if fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir())
                            && has_skill_file(&entry.path())
                        {
                            names.push(name);
                        }
                    }
                    names.sort();
                    for name in names {
                        extra_identities.push(SkillKeyInput::new(
                            candidate_scope.as_str(),
                            if candidate_scope.is_project() {
                                project_root.as_deref()
                            } else {
                                None
                            },
                            &identity_root,
                            &name,
                        ));
                    }
                }
                // Allocate/extend keys before adding the root so a preference
                // conflict leaves the root unadded (atomic conflict rollback).
                if let Err(error) = self.reconcile_keys(&extra_identities, now, true) {
                    self.record_operation(
                        "root_add",
                        SkillOperationOutcome::Refused,
                        "Key allocation conflicted while adding the root",
                        None,
                        now,
                    );
                    return Err(error);
                }
                let row = StoreSkillRootRecord {
                    id: root_id.clone(),
                    scope: scope.store(),
                    project_root: match scope {
                        SkillRootScope::Project => project_root.clone(),
                        SkillRootScope::User => None,
                    },
                    kind,
                    path: path_display,
                    read_only: true,
                    added_at_ms: now,
                    updated_at_ms: now,
                };
                if let Err(error) = self.store.add_skill_root(&row) {
                    self.record_operation(
                        "root_add",
                        SkillOperationOutcome::Error,
                        "Adding the optional root failed",
                        None,
                        now,
                    );
                    return Err(error.into());
                }
                match self.overview(project_root.as_deref(), now) {
                    Ok(overview) => {
                        self.record_operation(
                            "root_add",
                            SkillOperationOutcome::Ok,
                            "Added a read-only optional root; its skills start disabled",
                            None,
                            now,
                        );
                        Ok(SkillsOverview {
                            operation_log: self.operation_log(),
                            ..overview
                        })
                    }
                    Err(error) => {
                        let _ = self.store.remove_skill_root(
                            &root_id,
                            scope.store(),
                            row.project_root.as_deref(),
                        );
                        self.record_operation(
                            "root_add",
                            SkillOperationOutcome::Error,
                            "The optional root was rolled back after a rescan failure",
                            None,
                            now,
                        );
                        Err(error)
                    }
                }
            }
            SkillRootsUpdateRequest::Remove { root_id } => {
                let Some(row) = self.store.skill_root(&root_id)? else {
                    return Err(SkillsError::NotFound(
                        "the optional skill root was not found".to_owned(),
                    ));
                };
                let scope = SkillRootScope::from_store(row.scope);
                match scope {
                    SkillRootScope::Project => {
                        if project_root.is_none() || row.project_root != project_root {
                            return Err(SkillsError::Invalid(
                                "that project root is not bound to the current project".to_owned(),
                            ));
                        }
                    }
                    SkillRootScope::User => {
                        if row.project_root.is_some() {
                            return Err(SkillsError::Invalid(
                                "that root is not a user-global optional root".to_owned(),
                            ));
                        }
                    }
                }
                let removal = self.store.remove_skill_root(
                    &root_id,
                    row.scope,
                    row.project_root.as_deref(),
                )?;
                if !removal.root_removed {
                    return Err(SkillsError::NotFound(
                        "the optional skill root was not found".to_owned(),
                    ));
                }
                self.record_operation(
                    "root_remove",
                    SkillOperationOutcome::Ok,
                    "Removed the optional root and revoked its skill pins",
                    None,
                    now,
                );
                self.overview(project_root.as_deref(), now)
            }
        }
    }

    pub fn trust_current(
        &self,
        project_root: Option<&str>,
        entries: &[SkillTrustCurrentEntry],
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let snapshot = self.build_snapshot(project_root, now)?;
        let preferences = self.store.skill_preferences()?;
        let mut seen = BTreeSet::new();
        let mut updates = Vec::new();
        for entry in entries {
            if !seen.insert(entry.key.clone()) {
                self.record_operation(
                    "trust_current",
                    SkillOperationOutcome::Refused,
                    "The trust list contained a duplicate skill key",
                    Some(&entry.key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the trust list must not contain duplicate skill keys".to_owned(),
                ));
            }
            let Some(candidate) = snapshot
                .candidates
                .iter()
                .find(|candidate| candidate.scanned.key == entry.key)
            else {
                self.record_operation(
                    "trust_current",
                    SkillOperationOutcome::Refused,
                    "A trust entry did not match a current candidate",
                    Some(&entry.key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the trust list contains a skill that is not currently present".to_owned(),
                ));
            };
            let existing = preferences
                .iter()
                .find(|preference| preference.key == entry.key);
            if let Some(preference) = existing
                && (preference.scope != candidate.scanned.scope.store()
                    || preference.project_root != candidate.scanned.project_root
                    || preference.root_id != candidate.scanned.root_id
                    || preference.relative_path != candidate.scanned.relative_path)
            {
                self.record_operation(
                    "trust_current",
                    SkillOperationOutcome::Refused,
                    "A stored preference did not match the current candidate",
                    Some(&entry.key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "a stored skill preference does not match the current candidate; review the skill again"
                        .to_owned(),
                ));
            }
            let Some(tree) = candidate.scanned.tree.as_ref() else {
                return Err(SkillsError::Invalid(
                    "a trust entry has no verified skill tree".to_owned(),
                ));
            };
            if tree.manifest.manifest_digest != entry.manifest_digest {
                self.record_operation(
                    "trust_current",
                    SkillOperationOutcome::Refused,
                    "The trust list digest did not match the current manifest",
                    Some(&entry.key),
                    now,
                );
                return Err(SkillsError::Conflict(
                    "the trust list does not match the current skill manifests; reload and review again"
                        .to_owned(),
                ));
            }
            if !candidate.scanned.loadable
                || candidate.scanned.hard_failure
                || candidate.scanned.secret_findings
                || candidate.scanned.scanner_failed
            {
                return Err(SkillsError::Invalid(
                    "the trust list contains a skill that is not trustable".to_owned(),
                ));
            }
            if candidate.scanned.scope.is_bundled() {
                // Bundled content validates idempotently under package trust and
                // is never pinned individually.
                continue;
            }
            let manifest_digest = tree.manifest.manifest_digest.clone();
            let record = SkillPreferenceRecord {
                key: candidate.scanned.key.clone(),
                scope: candidate.scanned.scope.store(),
                project_root: candidate.scanned.project_root.clone(),
                root_id: candidate.scanned.root_id.clone(),
                relative_path: candidate.scanned.relative_path.clone(),
                name: candidate.scanned.display_name.clone(),
                enabled: existing.map(|pref| pref.enabled).unwrap_or(false),
                manifest_digest: Some(manifest_digest.clone()),
                manifest: stored_manifest_json(tree),
                pinned_at_ms: Some(
                    existing
                        .filter(|pref| {
                            pref.manifest_digest.as_deref() == Some(manifest_digest.as_str())
                        })
                        .and_then(|pref| pref.pinned_at_ms)
                        .unwrap_or(now),
                ),
                reviewed_at_ms: Some(now),
                created_at_ms: existing.map(|pref| pref.created_at_ms).unwrap_or(now),
                updated_at_ms: now,
            };
            updates.push(record);
        }
        if !updates.is_empty()
            && let Err(error) = self.store.apply_skill_preferences(&updates, &[], now)
        {
            self.record_operation(
                "trust_current",
                SkillOperationOutcome::Error,
                "Saving the current trust pins failed",
                None,
                now,
            );
            return Err(error.into());
        }
        self.record_operation(
            "trust_current",
            SkillOperationOutcome::Ok,
            "Validated the exact current trust list",
            None,
            now,
        );
        self.overview(project_root, now)
    }

    pub fn reveal(
        &self,
        project_root: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<PathBuf, SkillsError> {
        let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
        if candidate.scanned.scope.is_project() {
            let Some(project) = project_root else {
                return Err(SkillsError::Invalid(
                    "project skills require an open project to reveal".to_owned(),
                ));
            };
            let project = fs::canonicalize(project).map_err(|_| {
                SkillsError::Invalid("the current project folder is not available".to_owned())
            })?;
            let base = fs::canonicalize(&candidate.scanned.base_path).map_err(|_| {
                SkillsError::Invalid("the skill folder is not available".to_owned())
            })?;
            if !base.starts_with(&project) || base == project {
                return Err(SkillsError::Invalid(
                    "the skill folder resolves outside the current project".to_owned(),
                ));
            }
        }
        Ok(candidate.scanned.base_path.clone())
    }
}

fn ensure_nested_real_dir(root: &Path, components: &[&str]) -> Result<PathBuf, SkillsError> {
    let root_canonical = fs::canonicalize(root)?;
    let mut current = root_canonical.clone();
    for component in components {
        if !is_safe_component(component) {
            return Err(SkillsError::Invalid(
                "a managed skill path contains an unsafe component".to_owned(),
            ));
        }
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
                    return Err(SkillsError::Invalid(
                        "a managed skill directory is not a real folder".to_owned(),
                    ));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                fs::create_dir(&current)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    let canonical = fs::canonicalize(&current)?;
    if !canonical.starts_with(&root_canonical) {
        return Err(SkillsError::Invalid(
            "a managed skill directory resolves outside its allowed root".to_owned(),
        ));
    }
    Ok(canonical)
}

fn scan_skill_text(path: &str, text: &str) -> Result<(), SkillsError> {
    match scan_text(Some(path), text) {
        Ok(findings) if findings.is_empty() => Ok(()),
        Ok(findings) => {
            let details = findings
                .iter()
                .take(4)
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ");
            Err(SkillsError::Secret(details))
        }
        Err(error) => Err(SkillsError::Scanner(error.to_string())),
    }
}

fn scan_skill_resources(tree: &SkillTree) -> Result<(), SkillsError> {
    for file in tree.resources() {
        if file.kind == ResourceKind::Binary {
            continue;
        }
        let expected = tree.find(&file.path).ok_or_else(|| {
            SkillsError::Invalid("a skill resource is missing from the manifest".to_owned())
        })?;
        let verified = read_verified_file(&tree.base, &file.path, Some(&expected.manifest_file()))
            .map_err(|error| {
                SkillsError::Invalid(format!("a skill resource could not be verified: {error}"))
            })?;
        if let Ok(text) = std::str::from_utf8(&verified.bytes) {
            scan_skill_text(&file.path, text)?;
        }
    }
    Ok(())
}

fn validate_strict_content(
    content: &str,
    directory_name: &str,
) -> Result<SkillInspection, SkillsError> {
    let inspection = inspect_skill_in(content.as_bytes(), directory_name);
    if !inspection.strict_valid {
        let codes = inspection
            .findings
            .iter()
            .map(|finding| {
                serde_json::to_value(finding.kind)
                    .ok()
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_else(|| "finding".to_owned())
            })
            .take(4)
            .collect::<Vec<_>>()
            .join(", ");
        return Err(SkillsError::Invalid(format!(
            "the skill file is not strict-valid: {codes}"
        )));
    }
    Ok(inspection)
}

fn write_atomic_skill_file(
    directory: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<(), SkillsError> {
    let temp = directory.join(format!(
        ".elucid-skill-write-{}.tmp",
        Uuid::new_v4().simple()
    ));
    let result = (|| -> Result<(), SkillsError> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        drop(file);
        fs::rename(&temp, directory.join(file_name))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remove_created_dir(path: &Path) {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && metadata.file_type().is_dir()
        && !metadata.file_type().is_symlink()
    {
        let _ = fs::remove_dir_all(path);
    }
}

impl SkillsService {
    fn app_skills_root(&self, create: bool) -> Result<PathBuf, SkillsError> {
        if create {
            ensure_nested_real_dir(&self.app_root, &["skills"])
        } else {
            let path = self.app_root.join("skills");
            if !path.is_dir() {
                return Err(SkillsError::Invalid(
                    "the app-data skills folder is not available".to_owned(),
                ));
            }
            let canonical = fs::canonicalize(&path)?;
            if !canonical.starts_with(&self.app_root) {
                return Err(SkillsError::Invalid(
                    "the app-data skills folder resolves outside the application data directory"
                        .to_owned(),
                ));
            }
            Ok(canonical)
        }
    }

    fn managed_user_skill_path(
        &self,
        relative_path: &str,
        create_root: bool,
    ) -> Result<(PathBuf, PathBuf), SkillsError> {
        if !is_safe_component(relative_path) {
            return Err(SkillsError::Invalid(
                "the skill folder is not a confined app-data path".to_owned(),
            ));
        }
        let root = self.app_skills_root(create_root)?;
        let target = root.join(relative_path);
        Ok((root, target))
    }

    pub fn create(
        &self,
        project_root: Option<&str>,
        content: &str,
        enable: bool,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let preliminary = inspect_skill_file(content.as_bytes(), SkillFileName::SkillMd, None);
        let name = preliminary.fields.name.clone();
        if name.is_empty() || !is_safe_component(&name) {
            self.record_operation(
                "create",
                SkillOperationOutcome::Refused,
                "The new SKILL.md does not have a safe skill name",
                None,
                now,
            );
            return Err(SkillsError::Invalid(
                "creating a skill requires a valid lowercase skill name".to_owned(),
            ));
        }
        if let Err(error) = validate_strict_content(content, &name) {
            self.record_operation(
                "create",
                SkillOperationOutcome::Refused,
                "The new SKILL.md is not strict-valid",
                None,
                now,
            );
            return Err(error);
        }
        if let Err(error) = scan_skill_text("SKILL.md", content) {
            self.record_operation(
                "create",
                SkillOperationOutcome::Refused,
                "The new SKILL.md was blocked by the secret scanner",
                None,
                now,
            );
            return Err(error);
        }
        let (root, target) = self.managed_user_skill_path(&name, true)?;
        if fs::symlink_metadata(&target).is_ok() {
            self.record_operation(
                "create",
                SkillOperationOutcome::Refused,
                "A skill folder with that name already exists",
                None,
                now,
            );
            return Err(SkillsError::Conflict(
                "a skill folder with that name already exists".to_owned(),
            ));
        }
        let temp = root.join(format!(".elucid-create-{}", Uuid::new_v4().simple()));
        fs::create_dir(&temp)?;
        let write_result = (|| -> Result<(), SkillsError> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(temp.join("SKILL.md"))?;
            file.write_all(content.as_bytes())?;
            drop(file);
            fs::rename(&temp, &target)?;
            Ok(())
        })();
        if let Err(error) = write_result {
            remove_created_dir(&temp);
            self.record_operation(
                "create",
                SkillOperationOutcome::Error,
                "The new skill folder could not be written",
                None,
                now,
            );
            return Err(error);
        }
        let result = self.finish_user_skill_save(project_root, &name, enable, None, now, "create");
        if result.is_err() {
            remove_created_dir(&target);
        }
        result
    }

    fn finish_user_skill_save(
        &self,
        project_root: Option<&str>,
        name: &str,
        enable: bool,
        previous: Option<&SkillPreferenceRecord>,
        now: i64,
        action: &str,
    ) -> Result<SkillsOverview, SkillsError> {
        let snapshot = match self.build_snapshot_read_only(project_root, now) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.record_operation(
                    action,
                    SkillOperationOutcome::Error,
                    "The saved skill could not be rescanned",
                    None,
                    now,
                );
                return Err(error);
            }
        };
        let candidate = snapshot
            .candidates
            .iter()
            .find(|candidate| {
                candidate.scanned.scope == SkillScope::UserNative
                    && candidate.scanned.relative_path == name
            })
            .cloned();
        let Some(candidate) = candidate else {
            return Err(SkillsError::Conflict(
                "the saved skill was not discovered after writing".to_owned(),
            ));
        };
        let preferences = self.store.skill_preferences()?;
        let current_pref = preferences
            .iter()
            .find(|preference| preference.key == candidate.scanned.key);
        let previous_preference = current_pref.cloned();
        let mut applied_key = None;
        let mut record = None;
        if enable {
            if !candidate.enableable() {
                self.record_operation(
                    action,
                    SkillOperationOutcome::Refused,
                    "The saved skill is not enableable",
                    Some(&candidate.scanned.key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the saved skill is not enableable until its findings, delivery limit or load state are resolved"
                        .to_owned(),
                ));
            }
            let tree = candidate
                .scanned
                .tree
                .as_ref()
                .expect("enableable candidate has a tree");
            record = Some(SkillPreferenceRecord {
                key: candidate.scanned.key.clone(),
                scope: candidate.scanned.scope.store(),
                project_root: None,
                root_id: None,
                relative_path: candidate.scanned.relative_path.clone(),
                name: candidate.scanned.display_name.clone(),
                enabled: true,
                manifest_digest: Some(tree.manifest.manifest_digest.clone()),
                manifest: stored_manifest_json(tree),
                pinned_at_ms: Some(now),
                reviewed_at_ms: Some(now),
                created_at_ms: current_pref
                    .map(|pref| pref.created_at_ms)
                    .or(previous.map(|pref| pref.created_at_ms))
                    .unwrap_or(now),
                updated_at_ms: now,
            });
        } else if current_pref.is_some_and(|pref| pref.enabled) {
            let mut disabled = current_pref.expect("checked").clone();
            disabled.enabled = false;
            disabled.updated_at_ms = now;
            record = Some(disabled);
        }
        if let Some(record) = record {
            applied_key = Some(record.key.clone());
            if let Err(error) = self.store.apply_skill_preferences(&[record], &[], now) {
                self.record_operation(
                    action,
                    SkillOperationOutcome::Error,
                    "Saving the skill preference failed",
                    Some(&candidate.scanned.key),
                    now,
                );
                return Err(error.into());
            }
        }
        self.record_operation(
            action,
            SkillOperationOutcome::Ok,
            if enable {
                "Saved and enabled the user skill"
            } else {
                "Saved the user skill as disabled"
            },
            Some(&candidate.scanned.key),
            now,
        );
        let result = self
            .build_snapshot_read_only(project_root, now)
            .map(|snapshot| self.overview_from_snapshot(snapshot));
        match result {
            Ok(overview) => Ok(overview),
            Err(error) => {
                if applied_key.is_some() {
                    let rollback_result: Result<(), SkillsError> =
                        if let Some(previous) = previous_preference {
                            self.store
                                .apply_skill_preferences(&[previous], &[], now)
                                .map_err(|rollback_error| {
                                    SkillsError::Invalid(rollback_error.to_string())
                                })
                        } else if let Some(key) = applied_key {
                            self.store
                                .delete_skill_preference(&key)
                                .map(|_| ())
                                .map_err(|rollback_error| {
                                    SkillsError::Invalid(rollback_error.to_string())
                                })
                        } else {
                            Ok(())
                        };
                    if let Err(rollback_error) = rollback_result {
                        return Err(SkillsError::Invalid(format!(
                            "{error}; preference rollback failed: {rollback_error}"
                        )));
                    }
                }
                Err(error)
            }
        }
    }

    pub fn update(
        &self,
        project_root: Option<&str>,
        request: &SkillUpdateRequest,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let (candidate, _) = self.snapshot_for_key(project_root, &request.key, now)?;
        if candidate.scanned.scope != SkillScope::UserNative {
            self.record_operation(
                "update",
                SkillOperationOutcome::Refused,
                "Only user-managed app-data skills can be edited",
                Some(&request.key),
                now,
            );
            return Err(SkillsError::Invalid(
                "only user-managed app-data skills can be edited".to_owned(),
            ));
        }
        let Some(tree) = candidate.scanned.tree.as_ref() else {
            return Err(SkillsError::Invalid(
                "the skill tree is not verified and cannot be edited".to_owned(),
            ));
        };
        if tree.skill_file != "SKILL.md" {
            return Err(SkillsError::Invalid(
                "only an exact SKILL.md can be edited through the manager".to_owned(),
            ));
        }
        if tree.manifest.manifest_digest != request.expected_manifest_digest {
            self.record_operation(
                "update",
                SkillOperationOutcome::Refused,
                "The skill changed since it was opened",
                Some(&request.key),
                now,
            );
            return Err(SkillsError::Conflict(
                "the skill changed since it was opened; reload before saving".to_owned(),
            ));
        }
        validate_strict_content(&request.content, &candidate.scanned.relative_path)?;
        scan_skill_text("SKILL.md", &request.content)?;
        scan_skill_resources(tree)?;
        let (root, target) =
            self.managed_user_skill_path(&candidate.scanned.relative_path, false)?;
        if fs::canonicalize(&tree.base).ok().as_deref() != Some(target.as_path()) {
            return Err(SkillsError::Invalid(
                "the skill folder does not match the managed app-data root".to_owned(),
            ));
        }
        let metadata = fs::symlink_metadata(&target)?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
            return Err(SkillsError::Invalid(
                "the managed skill folder is not a real folder".to_owned(),
            ));
        }
        let skill_path = target.join("SKILL.md");
        let skill_metadata = fs::symlink_metadata(&skill_path)?;
        if skill_metadata.file_type().is_symlink() || !skill_metadata.file_type().is_file() {
            return Err(SkillsError::Invalid(
                "the managed SKILL.md is not a regular file".to_owned(),
            ));
        }
        let previous_root = root;
        let _ = previous_root;
        let old_bytes = fs::read(&skill_path)?;
        if let Err(error) = write_atomic_skill_file(&target, "SKILL.md", request.content.as_bytes())
        {
            self.record_operation(
                "update",
                SkillOperationOutcome::Error,
                "Writing SKILL.md failed",
                Some(&request.key),
                now,
            );
            return Err(error);
        }
        let result = self.finish_user_skill_save(
            project_root,
            &candidate.scanned.relative_path,
            request.enable,
            None,
            now,
            "update",
        );
        if result.is_err() {
            let _ = write_atomic_skill_file(&target, "SKILL.md", &old_bytes);
        }
        result
    }

    pub fn delete(
        &self,
        project_root: Option<&str>,
        request: &SkillDeleteRequest,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let (candidate, preference) = self.snapshot_for_key(project_root, &request.key, now)?;
        if candidate.scanned.scope != SkillScope::UserNative {
            self.record_operation(
                "delete",
                SkillOperationOutcome::Refused,
                "Only user-managed app-data skills can be deleted",
                Some(&request.key),
                now,
            );
            return Err(SkillsError::Invalid(
                "only user-managed app-data skills can be deleted".to_owned(),
            ));
        }
        let current_digest = candidate
            .scanned
            .tree
            .as_ref()
            .map(|tree| tree.manifest.manifest_digest.clone());
        if current_digest != request.expected_manifest_digest {
            self.record_operation(
                "delete",
                SkillOperationOutcome::Refused,
                "The skill changed since it was opened",
                Some(&request.key),
                now,
            );
            return Err(SkillsError::Conflict(
                "the skill changed since it was opened; reload before deleting".to_owned(),
            ));
        }
        if !is_safe_component(&candidate.scanned.relative_path) {
            return Err(SkillsError::Invalid(
                "the skill folder is not a confined app-data path".to_owned(),
            ));
        }
        let (root, target) =
            self.managed_user_skill_path(&candidate.scanned.relative_path, false)?;
        let base = fs::canonicalize(&candidate.scanned.base_path)?;
        if !base.starts_with(&root) || base == root {
            return Err(SkillsError::Invalid(
                "the skill folder resolves outside the managed app-data root".to_owned(),
            ));
        }
        let metadata = fs::symlink_metadata(&target)?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() {
            return Err(SkillsError::Invalid(
                "the managed skill folder is not a real folder".to_owned(),
            ));
        }
        fs::remove_dir_all(&target)?;
        if let Some(preference) = preference
            && let Err(error) = self.store.delete_skill_preference(&preference.key)
        {
            self.record_operation(
                "delete",
                SkillOperationOutcome::Error,
                "The skill folder was deleted but its preference cleanup failed",
                Some(&request.key),
                now,
            );
            return Err(error.into());
        }
        self.record_operation(
            "delete",
            SkillOperationOutcome::Ok,
            "Deleted the user-managed skill folder and its pin",
            Some(&request.key),
            now,
        );
        self.overview(project_root, now)
    }
}

struct ImportSourceSkill {
    source_dir: PathBuf,
    dir_name: String,
    relative_path: String,
    project_relative: Option<String>,
}

struct ImportDiscovery {
    skills: Vec<ImportSourceSkill>,
    nested_layouts: Vec<String>,
    limit_exceeded: bool,
    warnings: Vec<String>,
}

fn project_relative_child(base: Option<&str>, relative: &str) -> Option<String> {
    let base = base?;
    if relative.is_empty() {
        Some(base.to_owned())
    } else if base.is_empty() {
        Some(relative.to_owned())
    } else {
        Some(format!("{base}/{relative}"))
    }
}

fn discover_import_skills(
    source: &Path,
    exclusions: &SkillExclusions,
) -> Result<ImportDiscovery, SkillsError> {
    let source = fs::canonicalize(source)?;
    let source_name = source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("skill")
        .to_owned();
    let source_project_relative = exclusions.project_root.as_ref().and_then(|project| {
        let relative = source.strip_prefix(project).ok()?;
        let mut parts = Vec::new();
        for component in relative.components() {
            match component {
                std::path::Component::Normal(part) => {
                    parts.push(part.to_str()?.to_owned());
                }
                std::path::Component::CurDir => {}
                _ => return None,
            }
        }
        Some(parts.join("/"))
    });
    if source_project_relative
        .as_deref()
        .is_some_and(|relative| exclusions.is_excluded_project_path(relative))
    {
        return Ok(ImportDiscovery {
            skills: Vec::new(),
            nested_layouts: Vec::new(),
            limit_exceeded: false,
            warnings: vec![
                "The selected folder is excluded by the active project policy.".to_owned(),
            ],
        });
    }
    if has_skill_file(&source) {
        return Ok(ImportDiscovery {
            skills: vec![ImportSourceSkill {
                source_dir: source,
                dir_name: source_name,
                relative_path: ".".to_owned(),
                project_relative: source_project_relative,
            }],
            nested_layouts: Vec::new(),
            limit_exceeded: false,
            warnings: Vec::new(),
        });
    }
    let mut skills = Vec::new();
    let mut nested_layouts = Vec::new();
    let mut warnings = Vec::new();
    let mut limit_exceeded = false;
    let mut visited = 0usize;
    let mut stack: Vec<(PathBuf, String, usize)> = vec![(source, String::new(), 0)];
    while let Some((directory, relative, depth)) = stack.pop() {
        visited += 1;
        if visited > IMPORT_SCAN_DIR_LIMIT {
            limit_exceeded = true;
            break;
        }
        let read_dir = match fs::read_dir(&directory) {
            Ok(read_dir) => read_dir,
            Err(_) => {
                warnings.push("A folder in the import source could not be read.".to_owned());
                continue;
            }
        };
        let mut entries = Vec::new();
        for entry in read_dir.flatten() {
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            entries.push((name, entry.path()));
        }
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        let mut subdirectories = Vec::new();
        for (name, path) in entries {
            if DEFAULT_EXCLUDED_NAMES.contains(&name.as_str()) || is_reserved_temp_name(&name) {
                continue;
            }
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.file_type().is_symlink() {
                warnings.push(format!(
                    "Skipped a symbolic link in the selected source at {}.",
                    if relative.is_empty() {
                        name.clone()
                    } else {
                        format!("{relative}/{name}")
                    }
                ));
                continue;
            }
            if !metadata.file_type().is_dir() {
                continue;
            }
            let child_relative = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let child_project_relative =
                project_relative_child(source_project_relative.as_deref(), &child_relative);
            if child_project_relative
                .as_deref()
                .is_some_and(|relative| exclusions.is_excluded_project_path(relative))
            {
                continue;
            }
            if has_skill_file(&path) {
                if child_relative.contains('/') {
                    nested_layouts.push(child_relative.clone());
                }
                skills.push(ImportSourceSkill {
                    source_dir: path,
                    dir_name: name,
                    relative_path: child_relative,
                    project_relative: child_project_relative,
                });
            } else if depth + 1 < IMPORT_SCAN_DEPTH_LIMIT {
                subdirectories.push((path, child_relative, depth + 1));
            }
        }
        for subdirectory in subdirectories.into_iter().rev() {
            stack.push(subdirectory);
        }
    }
    skills.sort_by(|left, right| {
        left.relative_path
            .cmp(&right.relative_path)
            .then(left.dir_name.cmp(&right.dir_name))
    });
    nested_layouts.sort();
    Ok(ImportDiscovery {
        skills,
        nested_layouts,
        limit_exceeded,
        warnings,
    })
}

fn import_manifest_digest(
    destination: SkillImportDestination,
    candidates: &[StagedCandidate],
) -> String {
    let mut material = String::from("elucid-skill-import-v1\0");
    material.push_str(destination.as_str());
    material.push('\0');
    let mut sorted: Vec<&StagedCandidate> = candidates.iter().collect();
    sorted.sort_by(|left, right| {
        left.relative_path
            .cmp(&right.relative_path)
            .then(left.folder_name.cmp(&right.folder_name))
    });
    for candidate in sorted {
        material.push_str(&candidate.folder_name);
        material.push('\0');
        material.push_str(&candidate.relative_path);
        material.push('\0');
        material.push_str(&candidate.manifest_digest);
        material.push('\0');
        material.push_str(&candidate.skill_file);
        material.push('\0');
    }
    sha256_hex(material.as_bytes())
}

impl SkillsService {
    fn destination_paths(
        &self,
        project_root: Option<&str>,
        destination: SkillImportDestination,
        create: bool,
    ) -> Result<(PathBuf, SkillScope), SkillsError> {
        match destination {
            SkillImportDestination::User => {
                let root = if create {
                    ensure_nested_real_dir(&self.app_root, &["skills"])?
                } else {
                    self.app_root.join("skills")
                };
                Ok((root, SkillScope::UserNative))
            }
            SkillImportDestination::Project => {
                let Some(project_root) = project_root else {
                    return Err(SkillsError::Invalid(
                        "importing into the project requires an open project".to_owned(),
                    ));
                };
                let project =
                    fs::canonicalize(project_root).unwrap_or_else(|_| PathBuf::from(project_root));
                let root = if create {
                    ensure_nested_real_dir(&project, &[".agents", "skills"])?
                } else {
                    project.join(".agents").join("skills")
                };
                Ok((root, SkillScope::ProjectCrossClient))
            }
        }
    }

    /// Check that an existing destination component is a real directory, or
    /// missing. It never creates anything.
    fn check_destination_components(
        &self,
        project_root: Option<&str>,
        destination: SkillImportDestination,
    ) -> Result<PathBuf, SkillsError> {
        match destination {
            SkillImportDestination::User => {
                let root = self.app_root.join("skills");
                match fs::symlink_metadata(&root) {
                    Ok(metadata)
                        if metadata.file_type().is_symlink() || !metadata.file_type().is_dir() =>
                    {
                        return Err(SkillsError::Invalid(
                            "the app-data skills destination is not a real folder".to_owned(),
                        ));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error.into()),
                }
                Ok(root)
            }
            SkillImportDestination::Project => {
                let Some(project_root) = project_root else {
                    return Err(SkillsError::Invalid(
                        "importing into the project requires an open project".to_owned(),
                    ));
                };
                let project =
                    fs::canonicalize(project_root).unwrap_or_else(|_| PathBuf::from(project_root));
                let mut current = project.clone();
                for component in [".agents", "skills"] {
                    current.push(component);
                    match fs::symlink_metadata(&current) {
                        Ok(metadata)
                            if metadata.file_type().is_symlink()
                                || !metadata.file_type().is_dir() =>
                        {
                            return Err(SkillsError::Invalid(
                                "the project .agents/skills destination is not a real folder"
                                    .to_owned(),
                            ));
                        }
                        Ok(_) => {}
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            return Ok(project.join(".agents").join("skills"));
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
                Ok(current)
            }
        }
    }

    pub fn import_preview(
        &self,
        project_root: Option<&str>,
        source_token: &str,
        destination: SkillImportDestination,
        now: i64,
    ) -> Result<SkillImportPreview, SkillsError> {
        let project_root = Self::canonical_project_root(project_root);
        let selected =
            match self
                .selection
                .consume_at(source_token, PathSelectionPurpose::SkillImport, now)
            {
                Ok(selected) => selected,
                Err(error) => {
                    self.record_operation(
                        "import_preview",
                        SkillOperationOutcome::Refused,
                        "The import source selection was refused",
                        None,
                        now,
                    );
                    return Err(error.into());
                }
            };
        if destination == SkillImportDestination::Project && project_root.is_none() {
            self.record_operation(
                "import_preview",
                SkillOperationOutcome::Refused,
                "Project import preview requires an open project",
                None,
                now,
            );
            return Err(SkillsError::Invalid(
                "importing into the project requires an open project".to_owned(),
            ));
        }
        let exclusions = SkillExclusions::for_project(&self.store, project_root.as_deref())?;
        let discovery = discover_import_skills(&selected.path, &exclusions)?;
        let destination_root =
            self.check_destination_components(project_root.as_deref(), destination)?;
        let token = format!("imp_{}", Uuid::new_v4().simple());
        let staging_dir = self.tokens.prepare_import_staging(&token)?;
        let mut preview_candidates = Vec::new();
        let mut destination_names = Vec::new();
        let mut staged_candidates = Vec::new();
        let mut findings = Vec::new();
        let mut blocking_reasons = Vec::new();
        let mut warnings = discovery.warnings.clone();
        let mut resource_entries: Vec<(String, ResourceKind, u64)> = Vec::new();
        let mut resource_count = 0usize;
        let mut binary_count = 0usize;
        let mut source_material = String::from("elucid-skill-import-source-v1\0");
        let mut blocked_unsafe = 0usize;
        let mut blocked_not_strict = 0usize;
        let mut blocked_secret = 0usize;
        let mut blocked_unverified = 0usize;
        for skill in &discovery.skills {
            if !is_safe_component(&skill.dir_name) {
                blocked_unsafe += 1;
                let finding = import_finding(
                    "unsafe_skill_folder",
                    "a skill folder name is not a safe destination folder",
                );
                findings.push(finding.clone());
                destination_names.push(skill.dir_name.clone());
                preview_candidates.push(SkillImportCandidate {
                    name: normalize_display_name(&skill.dir_name),
                    relative_path: skill.relative_path.clone(),
                    manifest_digest: String::new(),
                    spec_valid: false,
                    loadable: false,
                    findings: vec![finding],
                    resource_count: 0,
                });
                continue;
            }
            let source_tree = match scan_skill_tree(
                &skill.source_dir,
                &exclusions.scan_options(skill.project_relative.as_deref()),
            ) {
                Ok(tree) => tree,
                Err(error) => {
                    blocked_unverified += 1;
                    let finding = tree_error_finding(&error);
                    findings.push(finding.clone());
                    destination_names.push(skill.dir_name.clone());
                    preview_candidates.push(SkillImportCandidate {
                        name: normalize_display_name(&skill.dir_name),
                        relative_path: skill.relative_path.clone(),
                        manifest_digest: String::new(),
                        spec_valid: false,
                        loadable: false,
                        findings: vec![finding],
                        resource_count: 0,
                    });
                    source_material.push_str(&skill.relative_path);
                    source_material.push_str("\0unavailable\0");
                    continue;
                }
            };
            source_material.push_str(&skill.relative_path);
            source_material.push('\0');
            source_material.push_str(&source_tree.manifest.manifest_digest);
            source_material.push('\0');
            destination_names.push(skill.dir_name.clone());
            let staged_index = staged_candidates.len();
            let staged_tree_dir = staging_dir.join("tree").join(staged_index.to_string());
            if copy_verified_tree_to_staging(&source_tree, &staged_tree_dir).is_err() {
                blocked_unverified += 1;
                let finding = import_finding(
                    "copy_failed",
                    "the selected skill folder could not be staged",
                );
                findings.push(finding.clone());
                destination_names.push(skill.dir_name.clone());
                preview_candidates.push(SkillImportCandidate {
                    name: normalize_display_name(&skill.dir_name),
                    relative_path: skill.relative_path.clone(),
                    manifest_digest: String::new(),
                    spec_valid: false,
                    loadable: false,
                    findings: vec![finding],
                    resource_count: 0,
                });
                continue;
            }
            let staged_tree =
                match scan_skill_tree(&staged_tree_dir, &engine_skills::ScanOptions::default()) {
                    Ok(tree) => tree,
                    Err(error) => {
                        blocked_unverified += 1;
                        let _ = fs::remove_dir_all(&staged_tree_dir);
                        let finding = tree_error_finding(&error);
                        findings.push(finding.clone());
                        destination_names.push(skill.dir_name.clone());
                        preview_candidates.push(SkillImportCandidate {
                            name: normalize_display_name(&skill.dir_name),
                            relative_path: skill.relative_path.clone(),
                            manifest_digest: String::new(),
                            spec_valid: false,
                            loadable: false,
                            findings: vec![finding],
                            resource_count: 0,
                        });
                        continue;
                    }
                };
            let skill_file = match staged_tree.read_skill_file() {
                Ok(file) => file,
                Err(error) => {
                    blocked_unverified += 1;
                    let finding = tree_error_finding(&error);
                    findings.push(finding.clone());
                    destination_names.push(skill.dir_name.clone());
                    preview_candidates.push(SkillImportCandidate {
                        name: normalize_display_name(&skill.dir_name),
                        relative_path: skill.relative_path.clone(),
                        manifest_digest: String::new(),
                        spec_valid: false,
                        loadable: false,
                        findings: vec![finding],
                        resource_count: 0,
                    });
                    continue;
                }
            };
            let inspection = inspect_skill_file(
                &skill_file.bytes,
                skill_file_name(&staged_tree),
                Some(&skill.dir_name),
            );
            let text_scan = scan_tree_text(&staged_tree);
            let mut candidate_findings: Vec<SkillFinding> =
                inspection.findings.iter().map(diagnostic_finding).collect();
            candidate_findings.extend(text_scan.findings.iter().cloned());
            let secret = text_scan.secret_count > 0;
            let scanner = text_scan.scanner_failed;
            let strict = inspection.strict_valid && !secret && !scanner && !text_scan.hard_failure;
            if secret {
                blocked_secret += 1;
            }
            if !strict {
                blocked_not_strict += 1;
            }
            let loadable = inspection.loadable && !secret && !scanner && !text_scan.hard_failure;
            if staged_tree.skill_file == "skill.md" {
                warnings.push(format!(
                    "{}: uses lowercase skill.md; strict import requires SKILL.md.",
                    skill.relative_path
                ));
            }
            let display_name = if inspection.fields.name.is_empty() {
                normalize_display_name(&skill.dir_name)
            } else {
                inspection.fields.name.clone()
            };
            findings.extend(candidate_findings.clone());
            let resources_here: Vec<(String, ResourceKind, u64)> = staged_tree
                .resources()
                .map(|file| {
                    let path = if skill.relative_path == "." {
                        file.path.clone()
                    } else {
                        format!("{}/{}", skill.relative_path, file.path)
                    };
                    (path, file.kind, file.size)
                })
                .collect();
            resource_count += resources_here.len();
            binary_count += resources_here
                .iter()
                .filter(|(_, kind, _)| *kind == ResourceKind::Binary)
                .count();
            resource_entries.extend(resources_here);
            let candidate_relative_path = skill.relative_path.clone();
            let folder_name = skill.dir_name.clone();
            let manifest_digest = staged_tree.manifest.manifest_digest.clone();
            let skill_file_name = staged_tree.skill_file.clone();
            let resource_count_here = staged_tree.resources().count();
            preview_candidates.push(SkillImportCandidate {
                name: display_name,
                relative_path: candidate_relative_path.clone(),
                manifest_digest: manifest_digest.clone(),
                spec_valid: inspection.spec_valid,
                loadable,
                findings: candidate_findings,
                resource_count: resource_count_here,
            });
            staged_candidates.push(StagedCandidate {
                folder_name,
                relative_path: candidate_relative_path,
                manifest_digest,
                staged_index,
                skill_file: skill_file_name,
            });
        }
        let source_digest = sha256_hex(source_material.as_bytes());
        let manifest_digest = import_manifest_digest(destination, &staged_candidates);
        if discovery.limit_exceeded {
            findings.push(import_finding(
                "scan_limit",
                "the nested import scan limit was reached",
            ));
            blocking_reasons.push(
                "the import scan limit was reached before all skill folders were visited"
                    .to_owned(),
            );
        }
        if discovery.skills.is_empty() {
            blocking_reasons.push("no skill folder with SKILL.md was found".to_owned());
        }
        if blocked_unsafe > 0 {
            blocking_reasons.push(format!(
                "{blocked_unsafe} skill candidate(s) have an unsafe folder name"
            ));
        }
        if blocked_unverified > 0 {
            blocking_reasons.push(format!(
                "{blocked_unverified} skill candidate(s) could not be staged or verified"
            ));
        }
        if blocked_not_strict > 0 {
            blocking_reasons.push(format!(
                "{blocked_not_strict} skill candidate(s) are not strict-valid for import"
            ));
        }
        if blocked_secret > 0 {
            blocking_reasons.push(format!(
                "{blocked_secret} skill candidate(s) contain secret-scan findings"
            ));
        }
        if binary_count > 0 {
            warnings.push(format!(
                "{binary_count} binary asset(s) are list-only and will be copied byte-for-byte without text scanning."
            ));
        }
        if !discovery.nested_layouts.is_empty() {
            warnings.push(format!(
                "{} nested skill folder(s) were found and are shown with their relative paths.",
                discovery.nested_layouts.len()
            ));
        }
        let conflicts = match self.import_conflicts(
            project_root.as_deref(),
            destination,
            &destination_root,
            &destination_names,
            &preview_candidates,
            now,
        ) {
            Ok(conflicts) => conflicts,
            Err(error) => {
                remove_staging_dir(&staging_dir);
                self.record_operation(
                    "import_preview",
                    SkillOperationOutcome::Error,
                    "The import preview could not check the destination",
                    None,
                    now,
                );
                return Err(error);
            }
        };
        let occupied_destination = !conflicts.is_empty();
        let can_import = blocking_reasons.is_empty()
            && conflicts.is_empty()
            && !staged_candidates.is_empty()
            && staged_candidates.len() == preview_candidates.len();
        let expires_at_ms = now.saturating_add(SKILL_TOKEN_TTL_MS);
        let record = ImportTokenRecord {
            token: token.clone(),
            expires_at_ms,
            staging_dir: staging_dir.clone(),
            source_label: selected.label.clone(),
            source_digest: source_digest.clone(),
            manifest_digest: manifest_digest.clone(),
            destination,
            project_root: if destination == SkillImportDestination::Project {
                project_root.clone()
            } else {
                None
            },
            candidates: staged_candidates,
            can_import,
            blocked_reason: blocking_reasons.first().cloned(),
        };
        if let Err(error) = self.tokens.register_import(record) {
            remove_staging_dir(&staging_dir);
            return Err(error.into());
        }
        self.record_operation(
            "import_preview",
            SkillOperationOutcome::Ok,
            if can_import {
                "Staged an import preview"
            } else {
                "Staged an import preview with blocking findings"
            },
            None,
            now,
        );
        Ok(SkillImportPreview {
            review_token: token,
            expires_at_ms,
            source_label: selected.label,
            source_digest,
            manifest_digest,
            destination,
            candidates: preview_candidates,
            findings,
            resources: build_resource_nodes(&resource_entries),
            resource_count,
            binary_count,
            conflicts,
            occupied_destination,
            can_import,
            blocking_reasons,
            warnings,
            nested_layouts: discovery.nested_layouts,
        })
    }

    fn import_conflicts(
        &self,
        project_root: Option<&str>,
        destination: SkillImportDestination,
        destination_root: &Path,
        folder_names: &[String],
        candidates: &[SkillImportCandidate],
        now: i64,
    ) -> Result<Vec<SkillImportConflict>, SkillsError> {
        let snapshot = self.build_snapshot(project_root, now)?;
        let scope = match destination {
            SkillImportDestination::User => SkillScope::UserNative,
            SkillImportDestination::Project => SkillScope::ProjectCrossClient,
        };
        let mut conflicts = Vec::new();
        let mut seen_names = BTreeSet::new();
        for (index, candidate) in candidates.iter().enumerate() {
            let folder_name = folder_names
                .get(index)
                .cloned()
                .unwrap_or_else(|| candidate.name.clone());
            let target = destination_root.join(&folder_name);
            let exists = fs::symlink_metadata(&target).is_ok();
            let existing_key = snapshot
                .candidates
                .iter()
                .find(|current| {
                    current.scanned.scope == scope
                        && current.scanned.relative_path == folder_name
                        && current.scanned.project_root.as_deref()
                            == if destination == SkillImportDestination::Project {
                                project_root
                            } else {
                                None
                            }
                })
                .map(|current| current.scanned.key.clone());
            let duplicate = !seen_names.insert(folder_name.clone());
            if exists {
                conflicts.push(SkillImportConflict {
                    name: candidate.name.clone(),
                    path: target.to_string_lossy().into_owned(),
                    existing_key,
                    reason: "the destination already contains this skill folder".to_owned(),
                });
            }
            if duplicate {
                conflicts.push(SkillImportConflict {
                    name: candidate.name.clone(),
                    path: target.to_string_lossy().into_owned(),
                    existing_key: None,
                    reason: "two selected skill folders have the same destination name".to_owned(),
                });
            }
        }
        Ok(conflicts)
    }

    pub fn import(
        &self,
        project_root: Option<&str>,
        review_token: &str,
        expected_digest: &str,
        destination: SkillImportDestination,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        let project_root = Self::canonical_project_root(project_root);
        let record = match self.tokens.take_import(review_token, now) {
            Ok(record) => record,
            Err(error) => {
                self.record_operation(
                    "import",
                    SkillOperationOutcome::Refused,
                    "The import review token was refused",
                    None,
                    now,
                );
                return Err(error.into());
            }
        };
        let result = self.perform_import(
            project_root.as_deref(),
            &record,
            expected_digest,
            destination,
            now,
        );
        if result.is_err() {
            self.tokens.remove_import_staging(&record);
        }
        result
    }

    fn perform_import(
        &self,
        project_root: Option<&str>,
        record: &ImportTokenRecord,
        expected_digest: &str,
        destination: SkillImportDestination,
        now: i64,
    ) -> Result<SkillsOverview, SkillsError> {
        if record.destination != destination {
            return Err(SkillsError::Invalid(
                "the import destination changed; start a fresh import preview".to_owned(),
            ));
        }
        if record.manifest_digest != expected_digest {
            return Err(SkillsError::Conflict(
                "the staged import changed; start a fresh import preview".to_owned(),
            ));
        }
        if !record.can_import {
            return Err(SkillsError::Invalid(
                record
                    .blocked_reason
                    .clone()
                    .unwrap_or_else(|| "the import preview is not importable".to_owned()),
            ));
        }
        if destination == SkillImportDestination::Project
            && (project_root.is_none() || record.project_root.as_deref() != project_root)
        {
            return Err(SkillsError::Invalid(
                "the project import destination changed; start a fresh import preview".to_owned(),
            ));
        }
        let mut validated = Vec::new();
        for staged in &record.candidates {
            if !is_safe_token(&record.token) || !is_safe_component(&staged.folder_name) {
                return Err(SkillsError::Invalid(
                    "the staged import contains an unsafe path".to_owned(),
                ));
            }
            let staged_dir = record
                .staging_dir
                .join("tree")
                .join(staged.staged_index.to_string());
            let tree = scan_skill_tree(&staged_dir, &engine_skills::ScanOptions::default())
                .map_err(|error| {
                    SkillsError::Conflict(format!("staged content could not be verified: {error}"))
                })?;
            if tree.manifest.manifest_digest != staged.manifest_digest {
                return Err(SkillsError::Conflict(
                    "staged content was changed after preview; start a fresh import preview"
                        .to_owned(),
                ));
            }
            if tree.skill_file != staged.skill_file {
                return Err(SkillsError::Conflict(
                    "the selected skill file changed after preview".to_owned(),
                ));
            }
            let skill_file = tree.read_skill_file().map_err(|error| {
                SkillsError::Conflict(format!(
                    "the staged skill file could not be verified: {error}"
                ))
            })?;
            let inspection = inspect_skill_file(
                &skill_file.bytes,
                skill_file_name(&tree),
                Some(&staged.folder_name),
            );
            if !inspection.strict_valid {
                return Err(SkillsError::Conflict(
                    "a staged skill is no longer strict-valid".to_owned(),
                ));
            }
            let text_scan = scan_tree_text(&tree);
            if text_scan.scanner_failed || text_scan.secret_count > 0 {
                return Err(SkillsError::Conflict(
                    "a staged skill has findings and requires a fresh preview".to_owned(),
                ));
            }
            validated.push((tree, staged.clone()));
        }
        let staged_records: Vec<StagedCandidate> = record.candidates.clone();
        let recomputed = import_manifest_digest(destination, &staged_records);
        if recomputed != record.manifest_digest {
            return Err(SkillsError::Conflict(
                "the staged import manifest changed; start a fresh import preview".to_owned(),
            ));
        }
        let (destination_root, _) = self.destination_paths(project_root, destination, false)?;
        for (_, staged) in &validated {
            let target = destination_root.join(&staged.folder_name);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(SkillsError::Conflict(
                    "the destination already contains a skill folder; no overwrite is allowed"
                        .to_owned(),
                ));
            }
        }
        let (root, _) = self.destination_paths(project_root, destination, true)?;
        let mut created = Vec::new();
        let mut promotion_error = None;
        for (tree, staged) in &validated {
            let target = root.join(&staged.folder_name);
            if fs::symlink_metadata(&target).is_ok() {
                promotion_error = Some(SkillsError::Conflict(
                    "the destination already contains a skill folder; no overwrite is allowed"
                        .to_owned(),
                ));
                break;
            }
            let temp = root.join(format!(".elucid-import-{}", Uuid::new_v4().simple()));
            if let Err(error) = fs::create_dir(&temp) {
                promotion_error = Some(error.into());
                break;
            }
            let copy_result = (|| -> Result<(), SkillsError> {
                for file in &tree.files {
                    let expected = tree.find(&file.path).ok_or_else(|| {
                        SkillsError::Invalid(
                            "a staged file is missing from its manifest".to_owned(),
                        )
                    })?;
                    let verified =
                        read_verified_file(&tree.base, &file.path, Some(&expected.manifest_file()))
                            .map_err(|error| {
                                SkillsError::Conflict(format!(
                                    "a staged file could not be verified: {error}"
                                ))
                            })?;
                    let destination_file = temp.join(&file.path);
                    if let Some(parent) = destination_file.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut output = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&destination_file)?;
                    output.write_all(&verified.bytes)?;
                }
                Ok(())
            })();
            if let Err(error) = copy_result {
                let _ = fs::remove_dir_all(&temp);
                promotion_error = Some(error);
                break;
            }
            if let Err(error) = fs::rename(&temp, &target) {
                let _ = fs::remove_dir_all(&temp);
                promotion_error = Some(error.into());
                break;
            }
            created.push(target);
        }
        if let Some(error) = promotion_error {
            for path in created {
                let _ = fs::remove_dir_all(path);
            }
            self.record_operation(
                "import",
                SkillOperationOutcome::Error,
                "The import could not be promoted; the preview was discarded",
                None,
                now,
            );
            return Err(error);
        }
        remove_staging_dir(&record.staging_dir);
        self.record_operation(
            "import",
            SkillOperationOutcome::Ok,
            "Imported skill folders as disabled; enable each skill separately",
            None,
            now,
        );
        let result = self
            .build_snapshot_read_only(project_root, now)
            .map(|snapshot| self.overview_from_snapshot(snapshot));
        match result {
            Ok(overview) => Ok(overview),
            Err(error) => {
                let mut rollback_errors = Vec::new();
                for path in created {
                    if let Err(rollback_error) = fs::remove_dir_all(&path)
                        && rollback_error.kind() != std::io::ErrorKind::NotFound
                    {
                        rollback_errors.push(format!("{}: {rollback_error}", path.display()));
                    }
                }
                if !rollback_errors.is_empty() {
                    return Err(SkillsError::Invalid(format!(
                        "{error}; folder rollback failed: {}",
                        rollback_errors.join("; ")
                    )));
                }
                Err(error)
            }
        }
    }
}

struct ExportSnapshot {
    base: PathBuf,
    files: Vec<ManifestFile>,
    digest: String,
    findings: Vec<SkillFinding>,
    binary_assets: Vec<String>,
}

fn walk_export_files(
    directory: &Path,
    prefix: &str,
    depth: usize,
    files: &mut Vec<(String, ResourceKind, u64, String)>,
    total_bytes: &mut u64,
) -> Result<(), SkillsError> {
    if depth > MAX_TREE_DEPTH {
        return Err(SkillsError::Invalid(
            "the skill folder is too deep to export safely".to_owned(),
        ));
    }
    let read_dir = fs::read_dir(directory)?;
    let mut entries = Vec::new();
    for entry in read_dir {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return Err(SkillsError::Invalid(
                "the skill folder contains a non-UTF-8 path and cannot be exported safely"
                    .to_owned(),
            ));
        };
        entries.push((name, entry.path()));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, path) in entries {
        if DEFAULT_EXCLUDED_NAMES.contains(&name.as_str()) || is_reserved_temp_name(&name) {
            continue;
        }
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.file_type().is_dir() {
            walk_export_files(&path, &relative, depth + 1, files, total_bytes)?;
        } else if metadata.file_type().is_file() {
            if files.len() >= MAX_TREE_FILES {
                return Err(SkillsError::Invalid(
                    "the skill folder has too many files to export safely".to_owned(),
                ));
            }
            let size = metadata.len();
            let next_total = total_bytes.saturating_add(size);
            if next_total > MAX_TREE_BYTES {
                return Err(SkillsError::Invalid(
                    "the skill folder is too large to export safely".to_owned(),
                ));
            }
            *total_bytes = next_total;
            let bytes = fs::read(&path)?;
            let kind = engine_skills::classify_resource(&bytes);
            files.push((relative, kind, bytes.len() as u64, sha256_hex(&bytes)));
        }
    }
    Ok(())
}

fn export_snapshot(candidate: &Candidate) -> Result<ExportSnapshot, SkillsError> {
    if candidate.scanned.scanner_failed {
        return Err(SkillsError::Scanner(
            "the secret scanner failed; export is blocked".to_owned(),
        ));
    }
    if let Some(tree) = candidate.scanned.tree.as_ref() {
        let files: Vec<ManifestFile> = tree
            .files
            .iter()
            .map(|file| ManifestFile {
                path: file.path.clone(),
                size: file.size,
                sha256: file.sha256.clone(),
            })
            .collect();
        let binary_assets = tree
            .resources()
            .filter(|file| file.kind == ResourceKind::Binary)
            .map(|file| file.path.clone())
            .collect::<Vec<_>>();
        return Ok(ExportSnapshot {
            base: tree.base.clone(),
            files,
            digest: tree.manifest.manifest_digest.clone(),
            findings: candidate.scanned.findings.clone(),
            binary_assets,
        });
    }
    if candidate.scanned.scope != SkillScope::UserNative {
        return Err(SkillsError::Invalid(
            "tree-less hard-failure export is limited to user-managed app-data skills".to_owned(),
        ));
    }
    let base = fs::canonicalize(&candidate.scanned.base_path).map_err(|_| {
        SkillsError::Invalid("the skill folder is not available for export".to_owned())
    })?;
    if !fs::metadata(&base).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(SkillsError::Invalid(
            "the skill folder is not available for export".to_owned(),
        ));
    }
    let mut walked = Vec::new();
    let mut total_bytes = 0u64;
    walk_export_files(&base, "", 0, &mut walked, &mut total_bytes)?;
    walked.sort_by(|left, right| left.0.cmp(&right.0));
    let mut findings = candidate.scanned.findings.clone();
    let mut binary_assets = Vec::new();
    let mut material = String::from("elucid-skill-export-snapshot-v1\0");
    for (path, kind, size, sha256) in &walked {
        material.push_str(path);
        material.push('\0');
        material.push_str(&size.to_string());
        material.push('\0');
        material.push_str(sha256);
        material.push('\0');
        if *kind == ResourceKind::Binary {
            binary_assets.push(path.clone());
            continue;
        }
        let bytes = fs::read(base.join(path)).map_err(|error| {
            SkillsError::Invalid(format!(
                "a skill file could not be read for export: {error}"
            ))
        })?;
        let Ok(text) = std::str::from_utf8(&bytes) else {
            continue;
        };
        match scan_text(Some(path), text) {
            Ok(secret_findings) => findings.extend(
                secret_findings
                    .iter()
                    .map(|finding| secret_finding_to_skill(path, finding)),
            ),
            Err(error) => {
                return Err(SkillsError::Scanner(scanner_finding(&error).message));
            }
        }
    }
    let digest = sha256_hex(material.as_bytes());
    let files = walked
        .iter()
        .map(|(path, _, size, sha256)| ManifestFile {
            path: path.clone(),
            size: *size,
            sha256: sha256.clone(),
        })
        .collect();
    Ok(ExportSnapshot {
        base,
        files,
        digest,
        findings,
        binary_assets,
    })
}

impl SkillsService {
    fn ensure_export_destination_safe(
        &self,
        project_root: Option<&str>,
        destination: &Path,
        source_base: &Path,
    ) -> Result<(), SkillsError> {
        let destination = fs::canonicalize(destination).map_err(|_| {
            SkillsError::Invalid("the selected export destination is not available".to_owned())
        })?;
        let source = fs::canonicalize(source_base).map_err(|_| {
            SkillsError::Invalid("the skill folder is not available for export".to_owned())
        })?;
        if destination == source || destination.starts_with(&source) {
            return Err(SkillsError::Conflict(
                "the export destination must not be the skill folder or a folder inside it"
                    .to_owned(),
            ));
        }
        let store_roots = self.store.skill_roots()?;
        let project_root = Self::canonical_project_root(project_root);
        if let Some(project) = project_root.as_deref() {
            let project = fs::canonicalize(project).unwrap_or_else(|_| PathBuf::from(project));
            for manager in [".engine", ".agents"] {
                let manager = project.join(manager);
                let Ok(manager_path) = fs::canonicalize(&manager) else {
                    continue;
                };
                if destination == manager_path || destination.starts_with(&manager_path) {
                    return Err(SkillsError::Conflict(
                        "the export destination must not be inside the project's read-only .engine or .agents folders"
                            .to_owned(),
                    ));
                }
            }
        }
        for root in self.build_roots(project_root.as_deref(), &store_roots) {
            if !root.available {
                continue;
            }
            let Ok(root_path) = fs::canonicalize(&root.abs_root) else {
                continue;
            };
            if destination == root_path || destination.starts_with(&root_path) {
                return Err(SkillsError::Conflict(
                    "the export destination must not be inside a skill root".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn export_review(
        &self,
        project_root: Option<&str>,
        destination: &Path,
        destination_label: &str,
        candidate: &Candidate,
        now: i64,
    ) -> Result<SkillExportResult, SkillsError> {
        let key = candidate.scanned.key.as_str();
        let source_base = candidate
            .scanned
            .tree
            .as_ref()
            .map(|tree| tree.base.clone())
            .unwrap_or_else(|| candidate.scanned.base_path.clone());
        self.ensure_export_destination_safe(project_root, destination, &source_base)?;
        let snapshot = export_snapshot(candidate)?;
        let folder_name = candidate.scanned.relative_path.clone();
        if !is_safe_component(&folder_name) {
            return Err(SkillsError::Invalid(
                "the skill folder is not a confined path".to_owned(),
            ));
        }
        let target = destination.join(&folder_name);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(SkillsError::Conflict(
                "the export destination already contains a folder with this skill name; no overwrite is allowed"
                    .to_owned(),
            ));
        }
        let findings = snapshot.findings.clone();
        let binary_assets = snapshot.binary_assets.clone();
        let requires_acknowledgement = !findings.is_empty() || !binary_assets.is_empty();
        let token = format!("exp_{}", Uuid::new_v4().simple());
        let expires_at_ms = now.saturating_add(SKILL_TOKEN_TTL_MS);
        let record = ExportTokenRecord {
            token: token.clone(),
            expires_at_ms,
            key: key.to_owned(),
            manifest_digest: snapshot.digest.clone(),
            destination: destination.to_path_buf(),
            destination_label: destination_label.to_owned(),
            folder_name,
            findings: findings.clone(),
            binary_assets: binary_assets.clone(),
            requires_acknowledgement,
        };
        self.tokens.register_export(record)?;
        Ok(SkillExportResult {
            status: SkillExportStatus::Review,
            key: key.to_owned(),
            destination_label: destination_label.to_owned(),
            findings,
            binary_count: binary_assets.len(),
            binary_assets,
            requires_acknowledgement,
            review_token: Some(token),
            expires_at_ms: Some(expires_at_ms),
            exported_files: 0,
            exported_bytes: 0,
            message: "Review the findings and binary assets, then acknowledge to export the folder unchanged."
                .to_owned(),
        })
    }

    pub fn export(
        &self,
        project_root: Option<&str>,
        request: &SkillExportRequest,
        now: i64,
    ) -> Result<SkillExportResult, SkillsError> {
        let key = request.key.as_str();
        if request.acknowledge {
            let Some(review_token) = request.review_token.as_deref() else {
                return Err(SkillsError::Invalid(
                    "acknowledging an export requires a review token".to_owned(),
                ));
            };
            let record = match self.tokens.take_export(review_token, now) {
                Ok(record) => record,
                Err(error) => {
                    self.record_operation(
                        "export",
                        SkillOperationOutcome::Refused,
                        "The export review token was refused",
                        Some(key),
                        now,
                    );
                    return Err(error.into());
                }
            };
            if record.key != key {
                self.record_operation(
                    "export",
                    SkillOperationOutcome::Refused,
                    "The export review token was for a different skill",
                    Some(key),
                    now,
                );
                return Err(SkillsError::Invalid(
                    "the export review token does not belong to this skill".to_owned(),
                ));
            }
            let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
            let source_base = candidate
                .scanned
                .tree
                .as_ref()
                .map(|tree| tree.base.clone())
                .unwrap_or_else(|| candidate.scanned.base_path.clone());
            if let Err(error) =
                self.ensure_export_destination_safe(project_root, &record.destination, &source_base)
            {
                self.record_operation(
                    "export",
                    SkillOperationOutcome::Refused,
                    "The export destination was refused",
                    Some(key),
                    now,
                );
                return Err(error);
            }
            let snapshot = export_snapshot(&candidate)?;
            if snapshot.digest != record.manifest_digest {
                self.record_operation(
                    "export",
                    SkillOperationOutcome::Refused,
                    "The skill changed after export review",
                    Some(key),
                    now,
                );
                return Err(SkillsError::Conflict(
                    "the skill changed after export review; start a fresh export".to_owned(),
                ));
            }
            let destination = match fs::canonicalize(&record.destination) {
                Ok(path) => path,
                Err(_) => {
                    return Err(SkillsError::Invalid(
                        "the selected export destination is no longer available".to_owned(),
                    ));
                }
            };
            if destination != record.destination {
                return Err(SkillsError::Invalid(
                    "the selected export destination changed; start a fresh export".to_owned(),
                ));
            }
            let target = destination.join(&record.folder_name);
            if fs::symlink_metadata(&target).is_ok() {
                return Err(SkillsError::Conflict(
                    "the export destination already contains this skill folder; no overwrite is allowed"
                        .to_owned(),
                ));
            }
            let copy_result = (|| -> Result<(usize, u64), SkillsError> {
                fs::create_dir(&target)?;
                let mut files = 0usize;
                let mut bytes = 0u64;
                for file in &snapshot.files {
                    let verified = read_verified_file(&snapshot.base, &file.path, Some(file))
                        .map_err(|error| {
                            SkillsError::Invalid(format!(
                                "a skill file could not be verified: {error}"
                            ))
                        })?;
                    let destination_file = target.join(&file.path);
                    if let Some(parent) = destination_file.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    let mut output = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&destination_file)?;
                    output.write_all(&verified.bytes)?;
                    files += 1;
                    bytes = bytes.saturating_add(verified.bytes.len() as u64);
                }
                Ok((files, bytes))
            })();
            let (exported_files, exported_bytes) = match copy_result {
                Ok(counts) => counts,
                Err(error) => {
                    let _ = fs::remove_dir_all(&target);
                    self.record_operation(
                        "export",
                        SkillOperationOutcome::Error,
                        "The export copy failed; no partial folder was kept",
                        Some(key),
                        now,
                    );
                    return Err(error);
                }
            };
            self.record_operation(
                "export",
                SkillOperationOutcome::Ok,
                "Exported the skill folder byte-for-byte",
                Some(key),
                now,
            );
            return Ok(SkillExportResult {
                status: SkillExportStatus::Exported,
                key: key.to_owned(),
                destination_label: record.destination_label,
                findings: record.findings,
                binary_count: record.binary_assets.len(),
                binary_assets: record.binary_assets,
                requires_acknowledgement: record.requires_acknowledgement,
                review_token: None,
                expires_at_ms: None,
                exported_files,
                exported_bytes,
                message: "Exported the skill folder without changing any file bytes.".to_owned(),
            });
        }
        if let Some(review_token) = request.review_token.as_deref() {
            if request.destination_token.is_some() {
                return Err(SkillsError::Invalid(
                    "an unacknowledged review token cannot be combined with a destination token"
                        .to_owned(),
                ));
            }
            let record = self.tokens.peek_export(review_token, now)?;
            if record.key != key {
                return Err(SkillsError::Invalid(
                    "the export review token does not belong to this skill".to_owned(),
                ));
            }
            return Ok(SkillExportResult {
                status: SkillExportStatus::Review,
                key: key.to_owned(),
                destination_label: record.destination_label,
                findings: record.findings,
                binary_count: record.binary_assets.len(),
                binary_assets: record.binary_assets,
                requires_acknowledgement: record.requires_acknowledgement,
                review_token: Some(record.token),
                expires_at_ms: Some(record.expires_at_ms),
                exported_files: 0,
                exported_bytes: 0,
                message: "The export is still awaiting acknowledgement; no files were copied."
                    .to_owned(),
            });
        }
        let Some(destination_token) = request.destination_token.as_deref() else {
            return Err(SkillsError::Invalid(
                "an export requires a destination token or a review token".to_owned(),
            ));
        };
        let selected = match self.selection.consume_at(
            destination_token,
            PathSelectionPurpose::SkillExport,
            now,
        ) {
            Ok(selected) => selected,
            Err(error) => {
                self.record_operation(
                    "export",
                    SkillOperationOutcome::Refused,
                    "The export destination selection was refused",
                    Some(key),
                    now,
                );
                return Err(error.into());
            }
        };
        let (candidate, _) = self.snapshot_for_key(project_root, key, now)?;
        let result = self.export_review(
            project_root,
            &selected.path,
            &selected.label,
            &candidate,
            now,
        )?;
        if let Some(review_token) = &result.review_token {
            let _ = review_token;
        }
        self.record_operation(
            "export_review",
            SkillOperationOutcome::Ok,
            "Prepared an export review without copying files",
            Some(key),
            now,
        );
        Ok(result)
    }
}

impl Engine {
    fn skills_service(&self) -> SkillsService {
        let home = self.skills_home();
        SkillsService::with_shared_home(
            self.retention_store(),
            self.retention_data_dir(),
            self.bundled_skills_root(),
            self.skill_tokens(),
            self.path_selection_service(),
            home,
        )
    }

    async fn skill_project_root(&self) -> Option<String> {
        self.active_project_root()
            .await
            .map(|root| root.to_string_lossy().into_owned())
    }

    pub(crate) async fn agent_skills_snapshot(
        &self,
        root: &std::path::Path,
        read_only: bool,
    ) -> Result<AgentSkillsSnapshot, EngineError> {
        let root = root.to_string_lossy().into_owned();
        Ok(self
            .skills_service()
            .agent_snapshot(Some(&root), now_ms(), read_only)?)
    }

    pub(crate) fn agent_skill_root_paths(
        &self,
        root: &std::path::Path,
    ) -> Result<Vec<PathBuf>, EngineError> {
        let root = root.to_string_lossy().into_owned();
        Ok(self
            .skills_service()
            .skill_root_paths(Some(&root), now_ms())?)
    }

    pub(crate) fn activate_agent_skill(
        &self,
        root: &std::path::Path,
        key: &str,
    ) -> Result<AgentSkillDelivery, EngineError> {
        let root = root.to_string_lossy().into_owned();
        Ok(self
            .skills_service()
            .activate_for_agent(Some(&root), key, now_ms())?)
    }

    pub(crate) fn read_agent_skill_resource(
        &self,
        root: &std::path::Path,
        key: &str,
        resource: &str,
        offset: usize,
    ) -> Result<AgentSkillResourceDelivery, EngineError> {
        let root = root.to_string_lossy().into_owned();
        Ok(self.skills_service().read_agent_resource(
            Some(&root),
            key,
            resource,
            offset,
            now_ms(),
        )?)
    }

    pub fn issue_skill_import_selection(
        &self,
        path: PathBuf,
    ) -> Result<PathSelectionToken, EngineError> {
        Ok(self
            .path_selection_service()
            .issue(PathSelectionPurpose::SkillImport, &path)?)
    }

    pub fn issue_skill_export_selection(
        &self,
        path: PathBuf,
    ) -> Result<PathSelectionToken, EngineError> {
        Ok(self
            .path_selection_service()
            .issue(PathSelectionPurpose::SkillExport, &path)?)
    }

    pub async fn issue_skill_root_selection(
        &self,
        scope: SkillRootScope,
        path: PathBuf,
    ) -> Result<PathSelectionToken, EngineError> {
        if scope == SkillRootScope::Project {
            let project = self
                .active_project_root()
                .await
                .ok_or(EngineError::ProjectNotOpen)?;
            let canonical = fs::canonicalize(&path).map_err(|_| SelectionError::PathUnavailable)?;
            if !canonical.starts_with(&project) || canonical == project {
                return Err(SkillsError::Invalid(
                    "a project root must be a folder inside the current project".to_owned(),
                )
                .into());
            }
        }
        Ok(self.path_selection_service().issue_scoped(
            PathSelectionPurpose::SkillRoot,
            &path,
            scope,
        )?)
    }

    pub async fn skills_overview(&self) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().overview(root.as_deref(), now_ms())?)
    }

    pub async fn skills_set_master(&self, enabled: bool) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .set_master(enabled, root.as_deref(), now_ms())?)
    }

    pub async fn skill_detail(&self, key: &str) -> Result<SkillDetail, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .detail(root.as_deref(), key, now_ms())?)
    }

    pub async fn skill_preview(&self, key: &str) -> Result<SkillPreview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .preview(root.as_deref(), key, now_ms())?)
    }

    pub async fn skill_set_enabled(
        &self,
        key: &str,
        enabled: bool,
        expected_manifest_digest: Option<&str>,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().set_enabled(
            root.as_deref(),
            key,
            enabled,
            expected_manifest_digest,
            now_ms(),
        )?)
    }

    pub async fn skill_reload(&self) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().reload(root.as_deref(), now_ms())?)
    }

    pub fn skill_staging_counts(&self) -> SkillStagingCounts {
        self.skills_service().staging_counts()
    }

    /// Task 7 P3-17 full-wipe hook: removes every skill import/export review
    /// token and staging directory plus every live skill picker token. It does
    /// not remove skill files, skill roots or app settings.
    pub fn wipe_skill_import_staging(&self) -> Result<u64, EngineError> {
        // Invalidate picker tokens first: even if cleaning the skill staging
        // namespace fails, no selection token may survive the wipe.
        let pickers = self.path_selection_service().wipe_all();
        let removed = self.skills_service().wipe_staging()?;
        Ok(removed.saturating_add(u64::try_from(pickers).unwrap_or(u64::MAX)))
    }

    pub async fn skill_import_preview(
        &self,
        source_token: &str,
        destination: SkillImportDestination,
    ) -> Result<SkillImportPreview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().import_preview(
            root.as_deref(),
            source_token,
            destination,
            now_ms(),
        )?)
    }

    pub async fn skill_import(
        &self,
        review_token: &str,
        expected_digest: &str,
        destination: SkillImportDestination,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().import(
            root.as_deref(),
            review_token,
            expected_digest,
            destination,
            now_ms(),
        )?)
    }

    pub async fn skill_export(
        &self,
        request: SkillExportRequest,
    ) -> Result<SkillExportResult, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .export(root.as_deref(), &request, now_ms())?)
    }

    pub async fn skill_create(
        &self,
        request: SkillCreateRequest,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().create(
            root.as_deref(),
            &request.content,
            request.enable,
            now_ms(),
        )?)
    }

    pub async fn skill_update(
        &self,
        request: SkillUpdateRequest,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .update(root.as_deref(), &request, now_ms())?)
    }

    pub async fn skill_delete(
        &self,
        request: SkillDeleteRequest,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .delete(root.as_deref(), &request, now_ms())?)
    }

    pub async fn skill_roots(&self) -> Result<Vec<SkillRootRecord>, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self.skills_service().roots(root.as_deref(), now_ms())?)
    }

    pub async fn skill_roots_update(
        &self,
        request: SkillRootsUpdateRequest,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .roots_update(root.as_deref(), request, now_ms())?)
    }

    pub async fn skill_trust_current(
        &self,
        entries: Vec<SkillTrustCurrentEntry>,
    ) -> Result<SkillsOverview, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .trust_current(root.as_deref(), &entries, now_ms())?)
    }

    pub async fn skill_reveal(&self, key: &str) -> Result<PathBuf, EngineError> {
        let root = self.skill_project_root().await;
        Ok(self
            .skills_service()
            .reveal(root.as_deref(), key, now_ms())?)
    }
}

#[cfg(test)]
mod home_dir_tests {
    use super::home_dir_from;
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn home_dir_uses_userprofile_fallback_and_rejects_relative_paths() {
        let absolute = PathBuf::from("/absolute/home");
        assert_eq!(
            home_dir_from(None, Some(OsString::from(&absolute))),
            Some(absolute.clone())
        );
        assert_eq!(
            home_dir_from(
                Some(OsString::from("relative/home")),
                Some(OsString::from(&absolute)),
            ),
            None
        );
        assert_eq!(
            home_dir_from(
                Some(OsString::from("relative/home")),
                Some(OsString::from("relative/profile")),
            ),
            None
        );
    }
}
