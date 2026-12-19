use super::manifest::{
    MODEL_FILES, MODEL_REPOSITORY, MODEL_REVISION, ModelFile, verify_model_file, verify_model_files,
};
use super::runtime::embedding_model_info;
use crate::SearchError;
use crate::embedder::EmbeddingModelInfo;
use reqwest::blocking::Client;
use reqwest::redirect::Policy;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelAssetState {
    Missing,
    Downloading,
    Verifying,
    Ready,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAssetStatus {
    pub state: ModelAssetState,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
    pub directory: Option<PathBuf>,
    pub model: EmbeddingModelInfo,
}

#[derive(Clone, PartialEq, Eq)]
enum Source {
    Cache,
    Directory(PathBuf),
}

struct AssetState {
    state: ModelAssetState,
    bytes_downloaded: u64,
    error: Option<String>,
    directory: Option<PathBuf>,
    source: Source,
}

/// Owns the verified model asset state and the cache directory. Downloads are
/// explicit (`ensure_ready`) and always verify the manifest; construction never
/// touches the network.
pub struct ModelFiles {
    cache_dir: PathBuf,
    base_url: String,
    manifest: &'static [ModelFile],
    model: EmbeddingModelInfo,
    state: Mutex<AssetState>,
    operation: Mutex<()>,
}

impl ModelFiles {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self::with_manifest(
            cache_dir,
            format!("https://huggingface.co/{MODEL_REPOSITORY}/resolve/{MODEL_REVISION}"),
            MODEL_FILES,
            embedding_model_info(),
        )
    }

    /// Constructor for tests and explicit alternative download sources. The
    /// production path is `new`.
    pub fn with_manifest(
        cache_dir: PathBuf,
        base_url: String,
        manifest: &'static [ModelFile],
        model: EmbeddingModelInfo,
    ) -> Self {
        Self {
            cache_dir,
            base_url,
            manifest,
            model,
            state: Mutex::new(AssetState {
                state: ModelAssetState::Missing,
                bytes_downloaded: 0,
                error: None,
                directory: None,
                source: Source::Cache,
            }),
            operation: Mutex::new(()),
        }
    }

    /// Adopt an existing managed cache after a restart without touching the
    /// network. A missing cache stays `Missing`; an incomplete/corrupt cache is
    /// reported as `Failed` with an actionable error and can be retried.
    /// Externally selected directories are never replaced here.
    pub fn adopt_cache(&self) {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.state != ModelAssetState::Missing || !matches!(state.source, Source::Cache) {
                return;
            }
        }
        if !self.cache_dir.exists() {
            return;
        }
        match verify_model_files(&self.cache_dir, self.manifest) {
            Ok(()) => self.mark_ready(&self.cache_dir, &Source::Cache, false),
            Err(error) => self.mark_failed(&error),
        }
    }

    pub fn ensure_ready(&self) -> Result<PathBuf, SearchError> {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let source = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .source
            .clone();
        if let Source::Directory(directory) = source {
            return match verify_model_files(&directory, self.manifest) {
                Ok(()) => {
                    self.mark_ready(&directory, &Source::Directory(directory.clone()), false);
                    Ok(directory)
                }
                Err(error) => {
                    self.mark_failed(&error);
                    Err(error)
                }
            };
        }
        if verify_model_files(&self.cache_dir, self.manifest).is_ok() {
            self.mark_ready(&self.cache_dir, &Source::Cache, false);
            return Ok(self.cache_dir.clone());
        }
        self.download_all()
    }

    pub fn use_directory(&self, directory: &Path) -> Result<(), SearchError> {
        let _operation = self
            .operation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        verify_model_files(directory, self.manifest)?;
        self.mark_ready(directory, &Source::Directory(directory.to_path_buf()), true);
        Ok(())
    }

    pub fn current_directory(&self) -> Option<PathBuf> {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (state.state == ModelAssetState::Ready)
            .then(|| state.directory.clone())
            .flatten()
    }

    pub fn status(&self) -> ModelAssetStatus {
        let state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        ModelAssetStatus {
            state: state.state,
            bytes_downloaded: state.bytes_downloaded,
            total_bytes: self.total_bytes(),
            error: state.error.clone(),
            directory: state.directory.clone(),
            model: self.model.clone(),
        }
    }

    fn total_bytes(&self) -> u64 {
        self.manifest.iter().map(|file| file.bytes).sum()
    }

    fn mark_ready(&self, directory: &Path, source: &Source, external: bool) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.state = ModelAssetState::Ready;
        state.bytes_downloaded = self.total_bytes();
        state.error = None;
        state.directory = Some(directory.to_path_buf());
        if external {
            state.source = source.clone();
        }
    }

    fn mark_failed(&self, error: &SearchError) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.state = ModelAssetState::Failed;
        state.error = Some(error.to_string());
        state.directory = None;
    }

    fn download_all(&self) -> Result<PathBuf, SearchError> {
        fs::create_dir_all(&self.cache_dir).map_err(|error| {
            SearchError::Embedding(format!(
                "could not create the model cache {}: {error}",
                self.cache_dir.display()
            ))
        })?;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.state = ModelAssetState::Downloading;
            state.bytes_downloaded = 0;
            state.error = None;
            state.directory = None;
            state.source = Source::Cache;
        }
        let client = Client::builder()
            .redirect(Policy::custom(|attempt| {
                if attempt.previous().len() >= 8 {
                    attempt.stop()
                } else if attempt.url().scheme() == "https" {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .connect_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(30 * 60))
            .user_agent("Engine/0.1 (EmbeddingGemma model downloader)")
            .build()
            .map_err(|error| {
                let error =
                    SearchError::Embedding(format!("could not build the HTTP client: {error}"));
                self.mark_failed(&error);
                error
            })?;
        let mut completed = 0_u64;
        for file in self.manifest {
            let final_path = self.cache_dir.join(file.path);
            if verify_model_file(&final_path, file).is_ok() {
                completed = completed.saturating_add(file.bytes);
                self.update_bytes(completed);
                continue;
            }
            if let Err(error) = self.download_one(&client, file, completed) {
                self.mark_failed(&error);
                return Err(error);
            }
            completed = completed.saturating_add(file.bytes);
            self.update_bytes(completed);
        }
        if let Err(error) = verify_model_files(&self.cache_dir, self.manifest) {
            self.mark_failed(&error);
            return Err(error);
        }
        self.mark_ready(&self.cache_dir, &Source::Cache, false);
        Ok(self.cache_dir.clone())
    }

    fn download_one(
        &self,
        client: &Client,
        file: &ModelFile,
        completed: u64,
    ) -> Result<(), SearchError> {
        let final_path = self.cache_dir.join(file.path);
        let part_path = self.cache_dir.join(format!("{}.part", file.path));
        if let Some(parent) = part_path.parent()
            && let Err(error) = fs::create_dir_all(parent)
        {
            return Err(SearchError::Embedding(format!(
                "could not create the model directory {}: {error}",
                parent.display()
            )));
        }
        let url = format!("{}/{}", self.base_url.trim_end_matches('/'), file.path);
        let response = client.get(&url).send().map_err(|error| {
            SearchError::Embedding(format!("could not download {}: {error}", file.path))
        })?;
        if !response.status().is_success() {
            return Err(SearchError::Embedding(format!(
                "model file {} returned HTTP {}",
                file.path,
                response.status()
            )));
        }
        if let Some(length) = response.content_length()
            && length != file.bytes
        {
            return Err(SearchError::Embedding(format!(
                "model file {} has HTTP Content-Length {length}, expected {}",
                file.path, file.bytes
            )));
        }
        let mut handle = File::create(&part_path).map_err(|error| {
            SearchError::Embedding(format!(
                "could not create the partial model file {}: {error}",
                part_path.display()
            ))
        })?;
        let mut limited = response.take(file.bytes.saturating_add(1));
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut downloaded = 0_u64;
        loop {
            let read = limited.read(&mut buffer).map_err(|error| {
                SearchError::Embedding(format!("could not download {}: {error}", file.path))
            })?;
            if read == 0 {
                break;
            }
            downloaded = downloaded.saturating_add(read as u64);
            if downloaded > file.bytes {
                return Err(SearchError::Embedding(format!(
                    "model file {} returned more than the expected {} bytes",
                    file.path, file.bytes
                )));
            }
            handle.write_all(&buffer[..read]).map_err(|error| {
                SearchError::Embedding(format!(
                    "could not write the partial model file {}: {error}",
                    part_path.display()
                ))
            })?;
            self.update_bytes(completed.saturating_add(downloaded));
        }
        if downloaded != file.bytes {
            return Err(SearchError::Embedding(format!(
                "model file {} was truncated: expected {} bytes, received {downloaded}",
                file.path, file.bytes
            )));
        }
        drop(handle);
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.state = ModelAssetState::Verifying;
        }
        verify_model_file(&part_path, file)?;
        if let Some(parent) = final_path.parent()
            && let Err(error) = fs::create_dir_all(parent)
        {
            return Err(SearchError::Embedding(format!(
                "could not create the model directory {}: {error}",
                parent.display()
            )));
        }
        if let Err(error) = fs::rename(&part_path, &final_path) {
            return Err(SearchError::Embedding(format!(
                "could not move the verified model file {} into place: {error}",
                file.path
            )));
        }
        verify_model_file(&final_path, file)?;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.state = ModelAssetState::Downloading;
        }
        Ok(())
    }

    fn update_bytes(&self, bytes: u64) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        state.bytes_downloaded = bytes;
        state.state = ModelAssetState::Downloading;
    }
}
