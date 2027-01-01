use crate::snapshot::{atomic_write, set_permissions};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum GitTrustError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid trust JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsafe Git path: {0}")]
    UnsafePath(String),
    #[error("Git trust record not found")]
    NotFound,
    #[error("Git trust validation failed: {0}")]
    Validation(String),
    #[error("snapshot store error: {0}")]
    Snapshot(#[from] crate::snapshot::SnapshotError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitTrustPreview {
    pub project_root: PathBuf,
    pub executable: PathBuf,
    pub argv_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GitTrustRecord {
    pub project_root: PathBuf,
    pub executable: PathBuf,
    pub argv_digest: String,
    pub granted_at_ms: i64,
}

const READ_ONLY_DIGEST: &str = "git-readonly-v1";
const WRITE_DIGEST: &str = "git-write-v1";

pub struct GitTrustStore {
    root: PathBuf,
    directory: &'static str,
    digest: &'static str,
}

impl GitTrustStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            directory: "git-trust",
            digest: READ_ONLY_DIGEST,
        }
    }

    /// Grants for staging and committing. They live apart from the read-only
    /// grants so that an existing read-only grant never authorizes a write.
    pub fn for_writes(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            directory: "git-write-trust",
            digest: WRITE_DIGEST,
        }
    }

    fn directory(&self) -> PathBuf {
        self.root.join(self.directory)
    }

    fn record_path(&self, project_root: &Path) -> PathBuf {
        let mut hash = Sha256::new();
        hash.update(project_root.as_os_str().to_string_lossy().as_bytes());
        let digest = hash
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        self.directory().join(format!("{digest}.json"))
    }

    pub fn preview(
        &self,
        project_root: &Path,
        executable: &Path,
    ) -> Result<GitTrustPreview, GitTrustError> {
        validate_trust_paths(project_root, executable, &self.root)?;
        Ok(GitTrustPreview {
            project_root: project_root.to_path_buf(),
            executable: executable.to_path_buf(),
            argv_digest: self.argv_digest(),
        })
    }

    pub fn grant(&self, preview: &GitTrustPreview) -> Result<GitTrustRecord, GitTrustError> {
        validate_trust_paths(&preview.project_root, &preview.executable, &self.root)?;
        let record = GitTrustRecord {
            project_root: preview.project_root.clone(),
            executable: preview.executable.clone(),
            argv_digest: preview.argv_digest.clone(),
            granted_at_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64,
        };
        let directory = self.directory();
        fs::create_dir_all(&directory)?;
        set_permissions(&directory, 0o700)?;
        let bytes = serde_json::to_vec(&record)?;
        atomic_write(&self.record_path(&record.project_root), &bytes)?;
        Ok(record)
    }

    pub fn revoke(&self, project_root: &Path) -> Result<bool, GitTrustError> {
        match fs::remove_file(self.record_path(project_root)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(GitTrustError::Io(error)),
        }
    }

    pub fn is_trusted(
        &self,
        project_root: &Path,
        executable: &Path,
    ) -> Result<bool, GitTrustError> {
        let path = self.record_path(project_root);
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(error) => return Err(GitTrustError::Io(error)),
        };
        let record: GitTrustRecord = serde_json::from_slice(&bytes)?;
        validate_trust_paths(&record.project_root, &record.executable, &self.root)?;
        Ok(record.project_root == project_root
            && record.executable == executable
            && record.argv_digest == self.argv_digest())
    }

    // The fixed adapter argv is versioned here so a trust grant cannot silently
    // authorize a different command surface after an adapter change.
    fn argv_digest(&self) -> String {
        self.digest.to_owned()
    }
}

fn validate_trust_paths(
    project_root: &Path,
    executable: &Path,
    app_data: &Path,
) -> Result<(), GitTrustError> {
    if !project_root.is_absolute() || !executable.is_absolute() {
        return Err(GitTrustError::UnsafePath(
            "project root and executable must be absolute".into(),
        ));
    }
    let project = project_root.canonicalize().map_err(GitTrustError::Io)?;
    let executable = executable.canonicalize().map_err(GitTrustError::Io)?;
    let app_data = app_data
        .canonicalize()
        .unwrap_or_else(|_| app_data.to_path_buf());
    if executable.starts_with(&project) || executable.starts_with(&app_data) {
        return Err(GitTrustError::UnsafePath(
            "Git executable must be outside the project and app data".into(),
        ));
    }
    if !executable.is_file() {
        return Err(GitTrustError::UnsafePath(
            "Git executable is not a regular file".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::metadata(executable)?.permissions().mode() & 0o111 == 0 {
            return Err(GitTrustError::UnsafePath(
                "Git executable is not executable".into(),
            ));
        }
    }
    Ok(())
}
