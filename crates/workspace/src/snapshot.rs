use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const SNAPSHOT_SCHEMA: u32 = 1;
pub const MAX_WORKSPACE_TABS: usize = 50;
pub const MAX_METADATA_BYTES: usize = 1024 * 1024;
pub const MAX_RECORD_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_PROJECTS: usize = 25;
pub const PROJECT_RETENTION_MS: i64 = 90 * 24 * 60 * 60 * 1000;
pub const MAX_HISTORY_BYTES_PER_TAB: usize = 128 * 1024;
pub const MAX_HISTORY_BYTES_PER_PROJECT: usize = 1024 * 1024;
pub const HISTORY_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid snapshot JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported snapshot schema {0}")]
    UnknownSchema(u32),
    #[error("snapshot validation failed: {0}")]
    Validation(String),
    #[error("snapshot exceeds {0}")]
    TooLarge(&'static str),
    #[error("snapshot not found: {0}")]
    NotFound(String),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SnapshotId(pub String);

impl SnapshotId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn parse(value: &str) -> Result<Self, SnapshotError> {
        validate_opaque(value, 128, "snapshot id")?;
        Ok(Self(value.to_owned()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TabKind {
    Text,
    Preview,
    Image,
    GitDiff,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceTab {
    pub id: TabId,
    pub kind: TabKind,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspacePosition {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceSelection {
    pub anchor: WorkspacePosition,
    pub head: WorkspacePosition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SavedDocumentPosition {
    pub line: u32,
    pub column: u32,
    pub scroll_top_line: u32,
    pub scroll_top_line_offset_px: u32,
    pub scroll_left_px: u32,
    #[serde(default)]
    pub selections: Vec<WorkspaceSelection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LiveTerminalRef {
    pub daemon_id: String,
    pub daemon_generation: u64,
    pub terminal_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalHistorySnapshot {
    pub data: String,
    pub saved_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TerminalTabSnapshot {
    pub id: TabId,
    pub title: String,
    pub cwd: PathBuf,
    pub history: Option<TerminalHistorySnapshot>,
    pub live: Option<LiveTerminalRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceSnapshotV1 {
    pub schema: u32,
    pub project_root: PathBuf,
    pub saved_at_ms: i64,
    pub tabs: Vec<WorkspaceTab>,
    pub active_resource_id: Option<TabId>,
    pub positions: BTreeMap<TabId, SavedDocumentPosition>,
    pub sidebar_view_id: String,
    pub expanded_folders: Vec<String>,
    pub active_code_pane_tab: String,
    pub last_agent_session_id: Option<String>,
    pub last_story_action_id: Option<String>,
    pub terminal_tabs: Vec<TerminalTabSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSnapshotSummary {
    pub id: SnapshotId,
    pub project_root: PathBuf,
    pub saved_at_ms: i64,
    pub tab_count: usize,
    pub has_history: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PruneReport {
    pub removed_projects: usize,
    pub removed_history: usize,
    pub remaining_projects: usize,
}

pub struct SnapshotStore {
    root: PathBuf,
}

impl SnapshotStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn with_clock<F>(root: impl Into<PathBuf>, _now: F) -> Self
    where
        F: Fn() -> i64 + Send + Sync + 'static,
    {
        Self { root: root.into() }
    }

    fn snapshots_dir(&self) -> PathBuf {
        self.root.join("workspace-snapshots")
    }

    pub fn save(&self, snapshot: &WorkspaceSnapshotV1) -> Result<SnapshotId, SnapshotError> {
        validate_snapshot(snapshot)?;
        let bytes = serde_json::to_vec(snapshot)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(SnapshotError::TooLarge("2 MiB snapshot record"));
        }
        let mut metadata = snapshot.clone();
        for terminal in &mut metadata.terminal_tabs {
            terminal.history = None;
        }
        if serde_json::to_vec(&metadata)?.len() > MAX_METADATA_BYTES {
            return Err(SnapshotError::TooLarge("1 MiB snapshot metadata"));
        }
        let id = snapshot_id(snapshot, &bytes);
        let path = self.snapshot_path(&id);
        if path.exists() && fs::read(&path)? == bytes {
            return Ok(id);
        }
        self.ensure_directory()?;
        // Enforce only the project-count bound here. Age and history retention
        // belong to the explicit `prune` operation.
        self.enforce_project_limit()?;
        atomic_write(&path, &bytes)?;
        // The new record can be the 26th project; enforce the count bound
        // after the atomic commit as well as before it.
        self.enforce_project_limit()?;
        Ok(id)
    }

    /// Replace an existing record without changing its opaque ID. This is
    /// used for history/preference pruning, where the snapshot identity must
    /// remain stable.
    pub fn replace(
        &self,
        id: &SnapshotId,
        snapshot: &WorkspaceSnapshotV1,
    ) -> Result<(), SnapshotError> {
        let id = SnapshotId::parse(id.as_str())?;
        validate_snapshot(snapshot)?;
        let bytes = serde_json::to_vec(snapshot)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(SnapshotError::TooLarge("2 MiB snapshot record"));
        }
        atomic_write(&self.snapshot_path(&id), &bytes)?;
        Ok(())
    }

    pub fn load(&self, id: &SnapshotId) -> Result<WorkspaceSnapshotV1, SnapshotError> {
        let id = SnapshotId::parse(id.as_str())?;
        let path = self.snapshot_path(&id);
        let bytes = fs::read(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                SnapshotError::NotFound(id.0.clone())
            } else {
                SnapshotError::Io(error)
            }
        })?;
        let snapshot: WorkspaceSnapshotV1 = serde_json::from_slice(&bytes)?;
        if snapshot.schema != SNAPSHOT_SCHEMA {
            return Err(SnapshotError::UnknownSchema(snapshot.schema));
        }
        validate_snapshot(&snapshot)?;
        Ok(snapshot)
    }

    pub fn list_metadata(&self) -> Result<Vec<WorkspaceSnapshotSummary>, SnapshotError> {
        let directory = self.snapshots_dir();
        if !directory.exists() {
            return Ok(Vec::new());
        }
        let mut summaries = Vec::new();
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) != Some("json") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|value| value.to_str())
                .ok_or_else(|| {
                    SnapshotError::Validation("snapshot filename is not UTF-8".into())
                })?;
            let snapshot = self.load(&SnapshotId::parse(id)?)?;
            summaries.push(WorkspaceSnapshotSummary {
                id: SnapshotId::parse(id)?,
                project_root: snapshot.project_root,
                saved_at_ms: snapshot.saved_at_ms,
                tab_count: snapshot.tabs.len() + snapshot.terminal_tabs.len(),
                has_history: snapshot
                    .terminal_tabs
                    .iter()
                    .any(|terminal| terminal.history.is_some()),
            });
        }
        summaries.sort_by(|left, right| {
            right
                .saved_at_ms
                .cmp(&left.saved_at_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok(summaries)
    }

    pub fn forget(&self, id: &SnapshotId) -> Result<bool, SnapshotError> {
        let id = SnapshotId::parse(id.as_str())?;
        let path = self.snapshot_path(&id);
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(SnapshotError::Io(error)),
        }
    }

    pub fn purge_all(&self) -> Result<usize, SnapshotError> {
        let directory = self.snapshots_dir();
        if !directory.exists() {
            return Ok(0);
        }
        let mut removed = 0;
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_file() {
                fs::remove_file(path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub fn prune(&self, now_ms: i64) -> Result<PruneReport, SnapshotError> {
        let mut removed_history = 0;
        for summary in self.list_metadata()? {
            let id = summary.id;
            let mut snapshot = self.load(&id)?;
            let mut changed = false;
            for terminal in &mut snapshot.terminal_tabs {
                if terminal.history.as_ref().is_some_and(|history| {
                    history.saved_at_ms < now_ms.saturating_sub(HISTORY_RETENTION_MS)
                }) {
                    terminal.history = None;
                    removed_history += 1;
                    changed = true;
                }
            }
            if changed {
                let bytes = serde_json::to_vec(&snapshot)?;
                atomic_write(&self.snapshot_path(&id), &bytes)?;
            }
        }

        let mut summaries = self.list_metadata()?;
        summaries.sort_by(|left, right| {
            right
                .saved_at_ms
                .cmp(&left.saved_at_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        let cutoff = now_ms.saturating_sub(PROJECT_RETENTION_MS);
        let mut removed_projects = 0;
        for (index, summary) in summaries.iter().enumerate() {
            if (index >= MAX_PROJECTS || summary.saved_at_ms < cutoff)
                && self.forget(&summary.id)?
            {
                removed_projects += 1;
            }
        }
        Ok(PruneReport {
            removed_projects,
            removed_history,
            remaining_projects: summaries.len().saturating_sub(removed_projects),
        })
    }

    fn enforce_project_limit(&self) -> Result<(), SnapshotError> {
        let mut summaries = self.list_metadata()?;
        summaries.sort_by(|left, right| {
            right
                .saved_at_ms
                .cmp(&left.saved_at_ms)
                .then_with(|| left.id.cmp(&right.id))
        });
        for summary in summaries.iter().skip(MAX_PROJECTS) {
            self.forget(&summary.id)?;
        }
        Ok(())
    }

    fn snapshot_path(&self, id: &SnapshotId) -> PathBuf {
        self.snapshots_dir().join(format!("{}.json", id.as_str()))
    }

    fn ensure_directory(&self) -> Result<(), SnapshotError> {
        let directory = self.snapshots_dir();
        fs::create_dir_all(&directory)?;
        set_permissions(&directory, 0o700)?;
        Ok(())
    }
}

fn snapshot_id(snapshot: &WorkspaceSnapshotV1, bytes: &[u8]) -> SnapshotId {
    let mut hash = Sha256::new();
    hash.update(
        snapshot
            .project_root
            .as_os_str()
            .to_string_lossy()
            .as_bytes(),
    );
    hash.update(snapshot.saved_at_ms.to_le_bytes());
    hash.update(bytes);
    SnapshotId(
        hash.finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

fn validate_snapshot(snapshot: &WorkspaceSnapshotV1) -> Result<(), SnapshotError> {
    if snapshot.schema != SNAPSHOT_SCHEMA {
        return Err(SnapshotError::UnknownSchema(snapshot.schema));
    }
    if !is_absolute_without_nul(&snapshot.project_root) {
        return Err(SnapshotError::Validation(
            "project_root must be an absolute path without NUL".into(),
        ));
    }
    if snapshot.tabs.len() + snapshot.terminal_tabs.len() > MAX_WORKSPACE_TABS {
        return Err(SnapshotError::TooLarge("50 workspace tabs"));
    }
    let mut ids = std::collections::BTreeSet::new();
    for tab in &snapshot.tabs {
        validate_opaque(&tab.id.0, 128, "tab id")?;
        if !ids.insert(&tab.id.0) {
            return Err(SnapshotError::Validation("duplicate tab id".into()));
        }
        validate_relative_path(&tab.path, "tab path")?;
    }
    for terminal in &snapshot.terminal_tabs {
        validate_opaque(&terminal.id.0, 128, "terminal tab id")?;
        if !ids.insert(&terminal.id.0) {
            return Err(SnapshotError::Validation(
                "duplicate terminal tab id".into(),
            ));
        }
        if terminal.title.is_empty() || terminal.title.len() > 256 {
            return Err(SnapshotError::Validation(
                "terminal title must contain 1..=256 bytes".into(),
            ));
        }
        if !is_absolute_without_nul(&terminal.cwd) {
            return Err(SnapshotError::Validation(
                "terminal cwd must be absolute and NUL-free".into(),
            ));
        }
        if let Some(live) = &terminal.live {
            validate_opaque(&live.daemon_id, 128, "daemon id")?;
            validate_opaque(&live.terminal_id, 128, "terminal id")?;
            if live.daemon_generation == 0 {
                return Err(SnapshotError::Validation(
                    "daemon generation must be positive".into(),
                ));
            }
        }
        if let Some(history) = &terminal.history
            && history.data.len() > MAX_HISTORY_BYTES_PER_TAB
        {
            return Err(SnapshotError::TooLarge("128 KiB terminal history per tab"));
        }
    }
    let history_bytes: usize = snapshot
        .terminal_tabs
        .iter()
        .filter_map(|terminal| terminal.history.as_ref())
        .map(|history| history.data.len())
        .sum();
    if history_bytes > MAX_HISTORY_BYTES_PER_PROJECT {
        return Err(SnapshotError::TooLarge(
            "1 MiB terminal history per project",
        ));
    }
    if let Some(active) = &snapshot.active_resource_id
        && !ids.contains(&active.0)
    {
        return Err(SnapshotError::Validation(
            "active_resource_id does not reference a tab".into(),
        ));
    }
    for (id, position) in &snapshot.positions {
        if !snapshot.tabs.iter().any(|tab| &tab.id == id) {
            return Err(SnapshotError::Validation(
                "position references an unknown text tab".into(),
            ));
        }
        if position.line == 0 || position.column == 0 {
            return Err(SnapshotError::Validation(
                "document positions are 1-based".into(),
            ));
        }
        if position.selections.iter().any(|selection| {
            selection.anchor.line == 0
                || selection.anchor.column == 0
                || selection.head.line == 0
                || selection.head.column == 0
        }) {
            return Err(SnapshotError::Validation(
                "selection positions are 1-based".into(),
            ));
        }
    }
    validate_opaque(&snapshot.sidebar_view_id, 64, "sidebar view id")?;
    validate_opaque(&snapshot.active_code_pane_tab, 64, "active Code pane tab")?;
    for folder in &snapshot.expanded_folders {
        validate_relative_path(folder, "expanded folder")?;
    }
    if let Some(id) = &snapshot.last_agent_session_id {
        validate_opaque(id, 128, "agent session id")?;
    }
    if let Some(id) = &snapshot.last_story_action_id {
        validate_opaque(id, 128, "story action id")?;
    }
    Ok(())
}

fn validate_relative_path(value: &str, label: &str) -> Result<(), SnapshotError> {
    if value.is_empty()
        || value.starts_with('/')
        || value.starts_with('\\')
        || value.contains('\\')
        || value.contains('\0')
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(SnapshotError::Validation(format!(
            "{label} must be a canonical project-relative path"
        )));
    }
    Ok(())
}

fn validate_opaque(value: &str, max_bytes: usize, label: &str) -> Result<(), SnapshotError> {
    if value.is_empty()
        || value.len() > max_bytes
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        return Err(SnapshotError::Validation(format!(
            "{label} must be a bounded opaque identifier"
        )));
    }
    Ok(())
}

fn is_absolute_without_nul(path: &Path) -> bool {
    path.is_absolute() && !path.as_os_str().to_string_lossy().contains('\0')
}

#[cfg(unix)]
pub(crate) fn set_permissions(path: &Path, mode: u32) -> Result<(), SnapshotError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn set_permissions(_path: &Path, _mode: u32) -> Result<(), SnapshotError> {
    Ok(())
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), SnapshotError> {
    let parent = path
        .parent()
        .ok_or_else(|| SnapshotError::Validation("snapshot path has no parent directory".into()))?;
    fs::create_dir_all(parent)?;
    set_permissions(parent, 0o700)?;
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| SnapshotError::Validation("snapshot filename is not UTF-8".into()))?;
    let temporary = parent.join(format!(
        ".{file_name}.tmp-{}-{sequence}",
        std::process::id()
    ));
    let result = (|| -> Result<(), SnapshotError> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        set_permissions(&temporary, 0o600)?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}
