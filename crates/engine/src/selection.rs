//! Opaque, one-use, exact-path picker tokens for skill operations.
//!
//! A picker command is the only place a host path enters the webview-facing
//! API. It issues an opaque token bound to the exact canonical directory and
//! purpose the user selected. Data commands accept only that token; they never
//! accept a path from the webview. Tokens live for 15 minutes in process
//! memory, are consumed once, and are swept on expiry.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Lifetime of picker, import-review and export-review tokens (15 minutes).
pub const SKILL_TOKEN_TTL_MS: i64 = 15 * 60 * 1_000;

/// Purpose a picker token is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathSelectionPurpose {
    SkillImport,
    SkillExport,
    SkillRoot,
    MemoryImport,
    MemoryExport,
}

impl PathSelectionPurpose {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SkillImport => "skill_import",
            Self::SkillExport => "skill_export",
            Self::SkillRoot => "skill_root",
            Self::MemoryImport => "memory_import",
            Self::MemoryExport => "memory_export",
        }
    }
}

/// Scope of an optional skill root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillRootScope {
    Project,
    User,
}

impl SkillRootScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::User => "user",
        }
    }

    pub const fn store(self) -> engine_store::SkillRootScope {
        match self {
            Self::Project => engine_store::SkillRootScope::Project,
            Self::User => engine_store::SkillRootScope::User,
        }
    }

    pub const fn from_store(scope: engine_store::SkillRootScope) -> Self {
        match scope {
            engine_store::SkillRootScope::Project => Self::Project,
            engine_store::SkillRootScope::User => Self::User,
        }
    }
}

/// Opaque token returned to the webview. It never contains the selected path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathSelectionToken {
    pub token: String,
    pub label: String,
    pub purpose: PathSelectionPurpose,
    pub expires_at_ms: i64,
}

/// A consumed selection: the exact canonical path, its purpose and optional
/// root scope. This type is engine-internal; commands act on the path directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedPath {
    pub path: PathBuf,
    pub purpose: PathSelectionPurpose,
    pub scope: Option<SkillRootScope>,
    pub label: String,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone)]
struct SelectionRecord {
    path: PathBuf,
    purpose: PathSelectionPurpose,
    scope: Option<SkillRootScope>,
    label: String,
    expires_at_ms: i64,
}

#[derive(Debug, thiserror::Error)]
pub enum SelectionError {
    #[error("the selected path token is not valid for this operation")]
    NotFound,
    #[error("the selected path token has expired or was already used")]
    Expired,
    #[error("the selected path token is bound to a different operation")]
    WrongPurpose,
    #[error("the selected path is not an available folder")]
    PathUnavailable,
    #[error("the selected path token is bound to a different root scope")]
    WrongScope,
}

/// Process-lifetime picker token store.
pub struct PathSelectionService {
    _data_dir: PathBuf,
    tokens: Mutex<HashMap<String, SelectionRecord>>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn canonical_folder(path: &Path) -> Result<PathBuf, SelectionError> {
    let canonical = fs::canonicalize(path).map_err(|_| SelectionError::PathUnavailable)?;
    let metadata = fs::metadata(&canonical).map_err(|_| SelectionError::PathUnavailable)?;
    if !metadata.is_dir() {
        return Err(SelectionError::PathUnavailable);
    }
    Ok(canonical)
}

impl PathSelectionService {
    /// The data directory is accepted for symmetry with the other services; a
    /// picker token is deliberately process-lifetime and never written to disk.
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            _data_dir: data_dir.into(),
            tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn default_in_memory() -> Self {
        Self::new(PathBuf::new())
    }

    /// Issue a token for a folder selected by the user.
    pub fn issue(
        &self,
        purpose: PathSelectionPurpose,
        path: &Path,
    ) -> Result<PathSelectionToken, SelectionError> {
        self.issue_at(purpose, path, now_ms())
    }

    pub fn issue_at(
        &self,
        purpose: PathSelectionPurpose,
        path: &Path,
        now: i64,
    ) -> Result<PathSelectionToken, SelectionError> {
        self.issue_record_at(purpose, path, None, now)
    }

    /// Issue a root token bound to the requested project/user scope.
    pub fn issue_scoped(
        &self,
        purpose: PathSelectionPurpose,
        path: &Path,
        scope: SkillRootScope,
    ) -> Result<PathSelectionToken, SelectionError> {
        self.issue_scoped_at(purpose, path, scope, now_ms())
    }

    pub fn issue_scoped_at(
        &self,
        purpose: PathSelectionPurpose,
        path: &Path,
        scope: SkillRootScope,
        now: i64,
    ) -> Result<PathSelectionToken, SelectionError> {
        self.issue_record_at(purpose, path, Some(scope), now)
    }

    fn issue_record_at(
        &self,
        purpose: PathSelectionPurpose,
        path: &Path,
        scope: Option<SkillRootScope>,
        now: i64,
    ) -> Result<PathSelectionToken, SelectionError> {
        if purpose != PathSelectionPurpose::SkillRoot && scope.is_some() {
            return Err(SelectionError::WrongScope);
        }
        let canonical = canonical_folder(path)?;
        let label = canonical.to_string_lossy().into_owned();
        let token = format!("sel_{}", Uuid::new_v4().simple());
        let expires_at_ms = now.saturating_add(SKILL_TOKEN_TTL_MS);
        let mut tokens = self.tokens.lock().map_err(|_| SelectionError::NotFound)?;
        tokens.insert(
            token.clone(),
            SelectionRecord {
                path: canonical,
                purpose,
                scope,
                label: label.clone(),
                expires_at_ms,
            },
        );
        Ok(PathSelectionToken {
            token,
            label,
            purpose,
            expires_at_ms,
        })
    }

    /// Consume a token exactly once for the expected purpose.
    pub fn consume(
        &self,
        token: &str,
        purpose: PathSelectionPurpose,
    ) -> Result<SelectedPath, SelectionError> {
        self.consume_at(token, purpose, now_ms())
    }

    pub fn consume_at(
        &self,
        token: &str,
        purpose: PathSelectionPurpose,
        now: i64,
    ) -> Result<SelectedPath, SelectionError> {
        let mut tokens = self.tokens.lock().map_err(|_| SelectionError::NotFound)?;
        let Some(record) = tokens.get(token).cloned() else {
            return Err(SelectionError::NotFound);
        };
        if record.purpose != purpose {
            return Err(SelectionError::WrongPurpose);
        }
        if now >= record.expires_at_ms {
            tokens.remove(token);
            return Err(SelectionError::Expired);
        }
        tokens.remove(token);
        drop(tokens);
        // The path must still resolve to the exact folder that was selected.
        let current = canonical_folder(&record.path)?;
        if current != record.path {
            return Err(SelectionError::PathUnavailable);
        }
        Ok(SelectedPath {
            path: record.path,
            purpose: record.purpose,
            scope: record.scope,
            label: record.label,
            expires_at_ms: record.expires_at_ms,
        })
    }

    /// Consume a token and require the exact root scope requested by the
    /// caller. A scope mismatch does not consume the token.
    pub fn consume_scoped(
        &self,
        token: &str,
        purpose: PathSelectionPurpose,
        scope: SkillRootScope,
        now: i64,
    ) -> Result<SelectedPath, SelectionError> {
        let mut tokens = self.tokens.lock().map_err(|_| SelectionError::NotFound)?;
        let Some(record) = tokens.get(token).cloned() else {
            return Err(SelectionError::NotFound);
        };
        if record.purpose != purpose {
            return Err(SelectionError::WrongPurpose);
        }
        if record.scope != Some(scope) {
            return Err(SelectionError::WrongScope);
        }
        if now >= record.expires_at_ms {
            tokens.remove(token);
            return Err(SelectionError::Expired);
        }
        tokens.remove(token);
        drop(tokens);
        let current = canonical_folder(&record.path)?;
        if current != record.path {
            return Err(SelectionError::PathUnavailable);
        }
        Ok(SelectedPath {
            path: record.path,
            purpose: record.purpose,
            scope: record.scope,
            label: record.label,
            expires_at_ms: record.expires_at_ms,
        })
    }

    /// Number of currently retained picker tokens (diagnostic/testing only).
    pub fn token_count(&self) -> usize {
        self.tokens.lock().map(|tokens| tokens.len()).unwrap_or(0)
    }

    /// Clear every live picker token. Used by the P3-17 full agent-data wipe
    /// so an outstanding skill import/export/root selection token cannot be
    /// used after the wipe. Returns how many tokens were removed.
    pub fn wipe_all(&self) -> usize {
        let Ok(mut tokens) = self.tokens.lock() else {
            return 0;
        };
        let removed = tokens.len();
        tokens.clear();
        removed
    }

    /// Remove expired tokens; returns how many were removed.
    pub fn sweep(&self, now: i64) -> usize {
        let Ok(mut tokens) = self.tokens.lock() else {
            return 0;
        };
        let expired: Vec<String> = tokens
            .iter()
            .filter(|(_, record)| now >= record.expires_at_ms)
            .map(|(token, _)| token.clone())
            .collect();
        for token in &expired {
            tokens.remove(token);
        }
        expired.len()
    }
}
