use crate::engine::Engine;
use crate::error::EngineError;
use engine_workspace::git::{GitCommandOutput, GitService};
use engine_workspace::git_trust::{GitTrustPreview, GitTrustRecord, GitTrustStore};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex as StdMutex;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitGutterView {
    pub path: String,
    pub document_version: u64,
    pub saved_hash: String,
    pub output: GitCommandOutput,
    pub suppressed: bool,
    pub reason: Option<String>,
}

pub struct EngineGitService {
    pub trust: GitTrustStore,
    pub service: GitService,
    pub executable: PathBuf,
    pub empty_config: PathBuf,
    pub data_dir: PathBuf,
    pub gutter_cache: StdMutex<BTreeMap<String, (u64, String, GitCommandOutput)>>,
}

impl EngineGitService {
    pub fn new(data_dir: &Path, executable: PathBuf) -> Self {
        let empty_config = data_dir.join("git-empty");
        let _ = std::fs::create_dir_all(&empty_config);
        let trust = GitTrustStore::new(data_dir);
        let service = GitService::new(
            GitTrustStore::new(data_dir),
            executable.clone(),
            empty_config.clone(),
        );
        Self {
            trust,
            service,
            executable,
            empty_config: empty_config.clone(),
            data_dir: data_dir.to_path_buf(),
            gutter_cache: StdMutex::new(BTreeMap::new()),
        }
    }

    pub fn set_executable_for_tests(&mut self, executable: PathBuf) {
        self.executable = executable.clone();
        self.service = GitService::new(
            GitTrustStore::new(self.data_dir.clone()),
            executable,
            self.empty_config.clone(),
        );
    }
}

impl Engine {
    pub async fn git_trust_preview(&self) -> Result<GitTrustPreview, EngineError> {
        let (root, _) = self.workspace_active().await?;
        self.inner
            .git
            .trust
            .preview(&root, &self.inner.git.executable)
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }

    pub fn git_trust_grant(&self, preview: GitTrustPreview) -> Result<GitTrustRecord, EngineError> {
        self.inner
            .git
            .trust
            .grant(&preview)
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }

    pub async fn git_trust_revoke(&self) -> Result<bool, EngineError> {
        let (root, _) = self.workspace_active().await?;
        self.inner.git.gutter_cache.lock().unwrap().clear();
        self.inner
            .git
            .trust
            .revoke(&root)
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }

    pub async fn git_status(&self) -> Result<GitCommandOutput, EngineError> {
        let (root, _) = self.workspace_active().await?;
        self.inner
            .git
            .service
            .status(&root)
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }

    pub async fn git_diff(
        &self,
        path: &str,
        cached: bool,
    ) -> Result<GitCommandOutput, EngineError> {
        let (root, _) = self.workspace_active().await?;
        self.inner
            .git
            .service
            .diff(&root, path, cached)
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }

    pub async fn git_gutter(
        &self,
        path: &str,
        document_version: u64,
        saved_hash: &str,
    ) -> Result<GitGutterView, EngineError> {
        let (root, _) = self.workspace_active().await?;
        let current = self.read_file(path).await?;
        if current.file_hash != saved_hash {
            return Ok(GitGutterView {
                path: path.to_owned(),
                document_version,
                saved_hash: saved_hash.to_owned(),
                output: GitCommandOutput {
                    stdout: String::new(),
                    stderr: String::new(),
                    code: 0,
                },
                suppressed: true,
                reason: Some("saved-file changes; save and Refresh Git".to_owned()),
            });
        }
        let cache_key = format!("{}:{path}:{document_version}:{saved_hash}", root.display());
        if let Some((_, _, output)) = self
            .inner
            .git
            .gutter_cache
            .lock()
            .unwrap()
            .get(&cache_key)
            .cloned()
        {
            return Ok(GitGutterView {
                path: path.to_owned(),
                document_version,
                saved_hash: saved_hash.to_owned(),
                output,
                suppressed: false,
                reason: None,
            });
        }
        let output = self
            .inner
            .git
            .service
            .gutter(&root, path)
            .map_err(|error| EngineError::Workspace(error.to_string()))?;
        self.inner.git.gutter_cache.lock().unwrap().insert(
            cache_key,
            (document_version, saved_hash.to_owned(), output.clone()),
        );
        Ok(GitGutterView {
            path: path.to_owned(),
            document_version,
            saved_hash: saved_hash.to_owned(),
            output,
            suppressed: false,
            reason: None,
        })
    }
}
