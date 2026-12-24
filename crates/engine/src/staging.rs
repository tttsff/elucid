//! Private skill import staging and process-lifetime one-use review tokens.
//!
//! Staged copies live under `<app data>/import-staging/skills/<token>/tree/<index>/`.
//! They are private files, are never indexed or exported, and are removed after
//! promotion, on any import failure, on token expiry and by the lazy and
//! startup sweepers. Review and export tokens are held in process memory only,
//! expire after 15 minutes and are consumed exactly once.

use crate::selection::SKILL_TOKEN_TTL_MS;
use crate::skills::{SkillFinding, SkillImportDestination};
use engine_skills::SkillTree;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A staged skill candidate inside an import preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedCandidate {
    /// Destination folder name (the strict source skill directory name).
    pub folder_name: String,
    /// Source-relative skill directory (for diagnostics and nested layouts).
    pub relative_path: String,
    /// Manifest digest of the staged tree (canonical base is the staging dir).
    pub manifest_digest: String,
    /// Staged tree index under `tree/<index>`.
    pub staged_index: usize,
    /// Exact skill file name selected in the staged tree.
    pub skill_file: String,
}

/// Import preview/review token record.
#[derive(Debug, Clone)]
pub struct ImportTokenRecord {
    pub token: String,
    pub expires_at_ms: i64,
    pub staging_dir: PathBuf,
    pub source_label: String,
    pub source_digest: String,
    pub manifest_digest: String,
    pub destination: SkillImportDestination,
    pub project_root: Option<String>,
    pub candidates: Vec<StagedCandidate>,
    pub can_import: bool,
    pub blocked_reason: Option<String>,
}

/// Export review token record.
#[derive(Debug, Clone)]
pub struct ExportTokenRecord {
    pub token: String,
    pub expires_at_ms: i64,
    pub key: String,
    pub manifest_digest: String,
    pub destination: PathBuf,
    pub destination_label: String,
    pub folder_name: String,
    pub findings: Vec<SkillFinding>,
    pub binary_assets: Vec<String>,
    pub requires_acknowledgement: bool,
}

enum RegisteredToken {
    Import(ImportTokenRecord),
    Export(ExportTokenRecord),
}

#[derive(Debug, thiserror::Error)]
pub enum StagingError {
    #[error("the import or export review token is not valid")]
    NotFound,
    #[error("the review token has expired")]
    Expired,
    #[error("staging failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("staged content could not be verified: {0}")]
    Invalid(String),
}

/// Process-lifetime skill review token store and private staging path helper.
pub struct SkillTokenRegistry {
    data_dir: PathBuf,
    tokens: Mutex<HashMap<String, RegisteredToken>>,
}

impl SkillTokenRegistry {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            tokens: Mutex::new(HashMap::new()),
        }
    }

    /// Shared file-layer namespace: `<app data>/import-staging/skills/`.
    /// Task 5's memory sweeper and the future admin wipe/counts use the same
    /// namespace; Task 4 owns these tokens and their cleanup.
    pub fn staging_base(&self) -> PathBuf {
        self.data_dir.join("import-staging").join("skills")
    }

    pub fn staging_dir(&self, token: &str) -> PathBuf {
        self.staging_base().join(token)
    }

    /// Return the skill staging base only when every namespace component below
    /// app data is a real directory. A symlinked, missing or special base is
    /// never followed by sweepers or counts.
    fn real_staging_base(&self) -> Option<PathBuf> {
        let mut base = self.data_dir.clone();
        for component in ["import-staging", "skills"] {
            base.push(component);
            if !is_real_directory(&base) {
                return None;
            }
        }
        Some(base)
    }

    /// Create the private staging namespace for one import preview.
    pub fn prepare_import_staging(&self, token: &str) -> Result<PathBuf, StagingError> {
        if !is_safe_token(token) {
            return Err(StagingError::Invalid(
                "the staging token is not a safe directory name".to_owned(),
            ));
        }
        let base = self.staging_base();
        fs::create_dir_all(&base)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));
        }
        let directory = base.join(token);
        if let Err(error) = fs::create_dir_all(directory.join("tree")) {
            remove_dir_if_present(&directory);
            return Err(error.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700));
        }
        Ok(directory)
    }

    pub fn register_import(&self, record: ImportTokenRecord) -> Result<(), StagingError> {
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
        tokens.insert(record.token.clone(), RegisteredToken::Import(record));
        Ok(())
    }

    pub fn register_export(&self, record: ExportTokenRecord) -> Result<(), StagingError> {
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
        tokens.insert(record.token.clone(), RegisteredToken::Export(record));
        Ok(())
    }

    /// Consume an import review token. A successful call removes the token but
    /// leaves the staged directory for the caller to validate and clean up.
    pub fn take_import(&self, token: &str, now: i64) -> Result<ImportTokenRecord, StagingError> {
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
        let Some(entry) = tokens.remove(token) else {
            return Err(StagingError::NotFound);
        };
        match entry {
            RegisteredToken::Import(record) => {
                if now >= record.expires_at_ms {
                    remove_dir_if_present(&record.staging_dir);
                    return Err(StagingError::Expired);
                }
                let real = fs::symlink_metadata(&record.staging_dir)
                    .map(|metadata| {
                        metadata.file_type().is_dir() && !metadata.file_type().is_symlink()
                    })
                    .unwrap_or(false);
                if !real {
                    remove_dir_if_present(&record.staging_dir);
                    return Err(StagingError::Invalid(
                        "the staged import folder is not a real directory".to_owned(),
                    ));
                }
                Ok(record)
            }
            RegisteredToken::Export(record) => {
                tokens.insert(token.to_owned(), RegisteredToken::Export(record));
                Err(StagingError::NotFound)
            }
        }
    }

    /// Peek at an export review token without consuming it.
    pub fn peek_export(&self, token: &str, now: i64) -> Result<ExportTokenRecord, StagingError> {
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
        let Some(entry) = tokens.get(token) else {
            return Err(StagingError::NotFound);
        };
        match entry {
            RegisteredToken::Export(record) => {
                if now >= record.expires_at_ms {
                    tokens.remove(token);
                    return Err(StagingError::Expired);
                }
                Ok(record.clone())
            }
            RegisteredToken::Import(_) => Err(StagingError::NotFound),
        }
    }

    /// Consume an export review token exactly once.
    pub fn take_export(&self, token: &str, now: i64) -> Result<ExportTokenRecord, StagingError> {
        let mut tokens = self
            .tokens
            .lock()
            .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
        let Some(entry) = tokens.remove(token) else {
            return Err(StagingError::NotFound);
        };
        match entry {
            RegisteredToken::Export(record) => {
                if now >= record.expires_at_ms {
                    return Err(StagingError::Expired);
                }
                Ok(record)
            }
            RegisteredToken::Import(record) => {
                tokens.insert(token.to_owned(), RegisteredToken::Import(record));
                Err(StagingError::NotFound)
            }
        }
    }

    /// Remove expired tokens and their staged directories, plus orphaned
    /// staging directories older than the TTL.
    pub fn sweep(&self, now: i64) -> Result<u64, StagingError> {
        let mut removed = 0u64;
        let mut expired_dirs = Vec::new();
        {
            let mut tokens = self
                .tokens
                .lock()
                .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
            let expired: Vec<String> = tokens
                .iter()
                .filter_map(|(token, entry)| match entry {
                    RegisteredToken::Import(record) if now >= record.expires_at_ms => {
                        Some(token.clone())
                    }
                    RegisteredToken::Export(record) if now >= record.expires_at_ms => {
                        Some(token.clone())
                    }
                    _ => None,
                })
                .collect();
            for token in expired {
                if let Some(RegisteredToken::Import(record)) = tokens.remove(&token) {
                    expired_dirs.push(record.staging_dir);
                }
                removed = removed.saturating_add(1);
            }
        }
        let real_base = self.real_staging_base();
        if real_base.is_some() {
            for dir in expired_dirs {
                remove_dir_if_present(&dir);
            }
        }
        if let Some(base) = real_base {
            removed = removed.saturating_add(sweep_orphan_dirs(&base, now)?);
        }
        Ok(removed)
    }

    /// Startup sweep: in a fresh process no staging directory can be owned by a
    /// live token, so every leftover directory is removed.
    pub fn sweep_startup(&self, now: i64) -> Result<u64, StagingError> {
        let mut removed = self.sweep(now)?;
        if let Some(base) = self.real_staging_base() {
            for entry in fs::read_dir(&base)? {
                let entry = entry?;
                if !entry.file_type()?.is_dir() {
                    continue;
                }
                remove_dir_if_present(&entry.path());
                removed = removed.saturating_add(1);
            }
        }
        Ok(removed)
    }

    pub fn remove_import_staging(&self, record: &ImportTokenRecord) {
        remove_dir_if_present(&record.staging_dir);
    }

    /// Clear every live skill review token and remove every entry in the
    /// Task 4-owned `<app data>/import-staging/skills` namespace. The base
    /// folder itself is kept; a symlinked or non-directory namespace is never
    /// followed. This is the Task 7 P3-17 full-wipe hook. It also makes any
    /// outstanding import/export review token unusable. Picker tokens live in
    /// `PathSelectionService` and are cleared separately by the Engine.
    pub fn wipe_all(&self) -> Result<u64, StagingError> {
        {
            let mut tokens = self
                .tokens
                .lock()
                .map_err(|_| StagingError::Invalid("token store is unavailable".to_owned()))?;
            tokens.clear();
        }
        let base = self.staging_base();
        let metadata = match fs::symlink_metadata(&base) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            // Never follow a symlinked/non-directory private staging base. The
            // entry itself belongs to our private namespace, so removing the
            // link (or stray file) is safe and leaves its target untouched.
            fs::remove_file(&base)?;
            return Ok(1);
        }
        let mut removed = 0u64;
        for entry in fs::read_dir(&base)? {
            let entry = entry?;
            let path = entry.path();
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
            removed = removed.saturating_add(1);
        }
        Ok(removed)
    }

    /// Live file-layer staging counts owned by Task 4. `staged_previews` counts
    /// active import preview directories/tokens; `staged_tokens` counts all
    /// live import and export review tokens.
    pub fn counts(&self) -> (u64, u64) {
        let total = match self.tokens.lock() {
            Ok(tokens) => tokens.len(),
            Err(_) => 0,
        };
        let mut previews = 0u64;
        if let Some(base) = self.real_staging_base()
            && let Ok(entries) = fs::read_dir(base)
        {
            for entry in entries.flatten() {
                if entry
                    .file_type()
                    .map(|kind| kind.is_dir() && !kind.is_symlink())
                    .unwrap_or(false)
                {
                    previews = previews.saturating_add(1);
                }
            }
        }
        (previews, u64::try_from(total).unwrap_or(u64::MAX))
    }
}

fn is_real_directory(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.file_type().is_dir() && !metadata.file_type().is_symlink())
}

fn remove_dir_if_present(path: &Path) {
    if let Ok(metadata) = fs::symlink_metadata(path)
        && metadata.file_type().is_dir()
        && !metadata.file_type().is_symlink()
        && fs::remove_dir_all(path).is_ok()
    {}
}

fn sweep_orphan_dirs(base: &Path, now: i64) -> Result<u64, StagingError> {
    let mut removed = 0u64;
    if !is_real_directory(base) {
        return Ok(0);
    }
    for entry in fs::read_dir(base)? {
        let entry = entry?;
        let metadata = fs::symlink_metadata(entry.path())?;
        if !metadata.file_type().is_dir() || metadata.file_type().is_symlink() {
            continue;
        }
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|duration| i64::try_from(duration.as_millis()).ok());
        let Some(modified) = modified else {
            continue;
        };
        if now.saturating_sub(modified) < SKILL_TOKEN_TTL_MS {
            continue;
        }
        remove_dir_if_present(&entry.path());
        removed = removed.saturating_add(1);
    }
    Ok(removed)
}

/// Copy all verified regular files of a scanned skill tree into a fresh
/// staging directory, using manifest-bound readers so the copied bytes are the
/// exact bytes that were verified.
pub fn copy_verified_tree_to_staging(
    tree: &SkillTree,
    destination: &Path,
) -> Result<(), StagingError> {
    if destination.exists() {
        return Err(StagingError::Invalid(
            "the staging destination already exists".to_owned(),
        ));
    }
    fs::create_dir_all(destination)?;
    for file in &tree.files {
        let expected = tree.find(&file.path).ok_or_else(|| {
            StagingError::Invalid("a staged file is missing from the manifest".to_owned())
        })?;
        let verified = engine_skills::read_verified_file(
            &tree.base,
            &file.path,
            Some(&expected.manifest_file()),
        )
        .map_err(|error| {
            StagingError::Invalid(format!("a skill file could not be verified: {error}"))
        })?;
        let target = destination.join(&file.path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)?;
        output.write_all(&verified.bytes)?;
    }
    Ok(())
}

/// Remove a staged import work tree.
pub fn remove_staging_dir(path: &Path) {
    remove_dir_if_present(path);
}

/// Validate an opaque generated token shape before using it as a directory
/// name. This is defense in depth; tokens are generated internally.
pub fn is_safe_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 128
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}
