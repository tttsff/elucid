use crate::engine::Engine;
use crate::error::EngineError;
use engine_workspace::git::{GitCommandOutput, GitService};
use engine_workspace::git_trust::{GitTrustPreview, GitTrustRecord, GitTrustStore};
use engine_workspace::git_write::{
    GitCommitResult, GitIdentity, GitUserHome, GitWriteError, GitWriteService, GitWriteState,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};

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
    write: Arc<GitWriteService>,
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
        let write = Arc::new(GitWriteService::new(
            data_dir,
            executable.clone(),
            empty_config.clone(),
            GitUserHome::from_env(),
        ));
        Self {
            trust,
            service,
            write,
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
            executable.clone(),
            self.empty_config.clone(),
        );
        self.write = Arc::new(GitWriteService::new(
            &self.data_dir,
            executable,
            self.empty_config.clone(),
            GitUserHome::from_env(),
        ));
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
            .write
            .revoke(&root)
            .map_err(|error| EngineError::Workspace(error.to_string()))?;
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

/// Staging and committing. These methods are reachable only through the desktop
/// commands behind the buttons in the Git view. Never expose them as an agent
/// tool, a daemon request or a plugin call.
impl Engine {
    pub async fn git_write_state(&self) -> Result<GitWriteState, EngineError> {
        self.git_write_task(|service, root| service.state(root))
            .await
    }

    pub async fn git_write_grant(&self) -> Result<(), EngineError> {
        self.git_write_task(|service, root| service.grant(root).map(drop))
            .await
    }

    pub async fn git_stage(&self, token: String, paths: Vec<String>) -> Result<(), EngineError> {
        self.git_write_task(move |service, root| service.stage(root, &token, &paths))
            .await
    }

    pub async fn git_unstage(&self, token: String, paths: Vec<String>) -> Result<(), EngineError> {
        self.git_write_task(move |service, root| service.unstage(root, &token, &paths))
            .await
    }

    pub async fn git_apply_hunk(
        &self,
        token: String,
        path: String,
        hunk: String,
        staged: bool,
    ) -> Result<(), EngineError> {
        self.git_write_task(move |service, root| {
            service.apply_hunk(root, &token, &path, &hunk, staged)
        })
        .await
    }

    pub async fn git_commit(
        &self,
        token: String,
        message: String,
        identity: GitIdentity,
    ) -> Result<GitCommitResult, EngineError> {
        let result = self
            .git_write_task(move |service, root| service.commit(root, &token, &message, &identity))
            .await?;
        // Gutter marks compare with HEAD, which just moved.
        self.inner.git.gutter_cache.lock().unwrap().clear();
        Ok(result)
    }

    async fn git_write_task<T: Send + 'static>(
        &self,
        task: impl FnOnce(&GitWriteService, &Path) -> Result<T, GitWriteError> + Send + 'static,
    ) -> Result<T, EngineError> {
        let (root, _) = self.workspace_active().await?;
        let service = self.inner.git.write.clone();
        tokio::task::spawn_blocking(move || task(&service, &root))
            .await
            .map_err(|error| EngineError::Workspace(error.to_string()))?
            .map_err(|error| EngineError::Workspace(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_agent_and_daemon_cannot_reach_git_writes() {
        for (file, source) in [
            ("agent.rs", include_str!("agent.rs")),
            ("agent_voice.rs", include_str!("agent_voice.rs")),
            ("agent_skills.rs", include_str!("agent_skills.rs")),
            ("voice_live.rs", include_str!("voice_live.rs")),
            ("routines.rs", include_str!("routines.rs")),
            ("daemon.rs", include_str!("daemon.rs")),
        ] {
            for method in [
                "git_write_grant",
                "git_stage",
                "git_unstage",
                "git_apply_hunk",
                "git_commit",
            ] {
                assert!(!source.contains(method), "{file} mentions {method}");
            }
        }
    }
}
