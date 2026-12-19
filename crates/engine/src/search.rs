use engine_search::{
    Embedder, EmbeddingGemma, EmbeddingInput, EmbeddingModelInfo, ModelAssetState,
    ModelAssetStatus, ModelConfig, ModelFiles, SearchError,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

const DEFAULT_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingJobStatus {
    pub running: bool,
    pub pending: bool,
    pub error: Option<String>,
    pub embedded: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchStatus {
    pub project_root: Option<String>,
    pub indexed: bool,
    pub indexing: bool,
    pub revision: Option<i64>,
    pub chunks: usize,
    pub embedded_chunks: usize,
    pub model: ModelAssetStatus,
    pub model_loaded: bool,
    pub embedding: EmbeddingJobStatus,
    pub message: Option<String>,
}

enum Backend {
    Gemma { files: Arc<ModelFiles> },
    Injected { info: EmbeddingModelInfo },
}

struct EmbedderSlot {
    gemma: Option<EmbeddingGemma>,
    injected: Option<Arc<dyn Embedder>>,
    last_used: Instant,
}

#[derive(Default)]
struct EmbeddingJob {
    running: bool,
    pending: bool,
    error: Option<String>,
}

pub(crate) struct SearchRuntime {
    backend: Backend,
    embedder: Mutex<EmbedderSlot>,
    idle_timeout: Mutex<Duration>,
    idle_running: AtomicBool,
    loaded: AtomicBool,
    pub(crate) idle_notify: Arc<Notify>,
    job: Mutex<EmbeddingJob>,
}

pub(crate) struct JobSnapshot {
    pub(crate) running: bool,
    pub(crate) pending: bool,
    pub(crate) error: Option<String>,
}

impl SearchRuntime {
    pub(crate) fn new_gemma(files: Arc<ModelFiles>) -> Self {
        Self {
            backend: Backend::Gemma { files },
            embedder: Mutex::new(EmbedderSlot {
                gemma: None,
                injected: None,
                last_used: Instant::now(),
            }),
            idle_timeout: Mutex::new(DEFAULT_IDLE_TIMEOUT),
            idle_running: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            idle_notify: Arc::new(Notify::new()),
            job: Mutex::new(EmbeddingJob::default()),
        }
    }

    pub(crate) fn new_injected(embedder: Arc<dyn Embedder>, info: EmbeddingModelInfo) -> Self {
        Self {
            backend: Backend::Injected { info },
            embedder: Mutex::new(EmbedderSlot {
                gemma: None,
                injected: Some(embedder),
                last_used: Instant::now(),
            }),
            idle_timeout: Mutex::new(DEFAULT_IDLE_TIMEOUT),
            idle_running: AtomicBool::new(false),
            loaded: AtomicBool::new(true),
            idle_notify: Arc::new(Notify::new()),
            job: Mutex::new(EmbeddingJob::default()),
        }
    }

    pub(crate) fn model_info(&self) -> EmbeddingModelInfo {
        match &self.backend {
            Backend::Gemma { files } => files.status().model,
            Backend::Injected { info } => info.clone(),
        }
    }

    pub(crate) fn model_status(&self) -> ModelAssetStatus {
        match &self.backend {
            Backend::Gemma { files } => files.status(),
            Backend::Injected { info } => ModelAssetStatus {
                state: ModelAssetState::Ready,
                bytes_downloaded: 0,
                total_bytes: 0,
                error: None,
                directory: None,
                model: info.clone(),
            },
        }
    }

    pub(crate) fn assets_ready(&self) -> bool {
        match &self.backend {
            Backend::Gemma { files } => files.status().state == ModelAssetState::Ready,
            Backend::Injected { .. } => true,
        }
    }

    pub(crate) fn model_loaded(&self) -> bool {
        self.loaded.load(Ordering::SeqCst)
    }

    pub(crate) fn model_dir(&self) -> Option<PathBuf> {
        match &self.backend {
            Backend::Gemma { files } => files.current_directory(),
            Backend::Injected { .. } => None,
        }
    }

    pub(crate) fn ensure_ready(&self) -> Result<(), SearchError> {
        match &self.backend {
            Backend::Gemma { files } => files.ensure_ready().map(|_| ()),
            Backend::Injected { .. } => Ok(()),
        }
    }

    pub(crate) fn use_directory(&self, directory: &Path) -> Result<(), SearchError> {
        match &self.backend {
            Backend::Gemma { files } => files.use_directory(directory),
            Backend::Injected { .. } => Err(SearchError::Embedding(
                "the model directory is controlled by an injected embedder".into(),
            )),
        }
    }

    pub(crate) fn unload(&self) {
        let mut slot = self
            .embedder
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.gemma = None;
        slot.last_used = Instant::now();
        self.loaded.store(false, Ordering::SeqCst);
        self.idle_notify.notify_waiters();
    }

    pub(crate) fn wake_idle(&self) {
        self.idle_notify.notify_waiters();
    }

    pub(crate) fn set_idle_timeout(&self, timeout: Duration) {
        *self
            .idle_timeout
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = timeout;
    }

    pub(crate) fn idle_timeout(&self) -> Duration {
        *self
            .idle_timeout
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn idle_elapsed(&self) -> Duration {
        let slot = self
            .embedder
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        slot.last_used.elapsed()
    }

    pub(crate) fn try_embed_query(&self, query: &str) -> Result<Option<Vec<f32>>, SearchError> {
        if !self.assets_ready() {
            return Ok(None);
        }
        let mut slot = match self.embedder.try_lock() {
            Ok(slot) => slot,
            Err(_) => return Ok(None),
        };
        self.ensure_loaded(&mut slot)?;
        let result = match &self.backend {
            Backend::Gemma { .. } => slot
                .gemma
                .as_mut()
                .ok_or_else(|| SearchError::Embedding("the model runtime is not loaded".into()))?
                .embed_query(query),
            Backend::Injected { .. } => {
                let embedder = slot.injected.as_mut().ok_or_else(|| {
                    SearchError::Embedding("the injected embedder is missing".into())
                })?;
                let embedder = Arc::get_mut(embedder).ok_or_else(|| {
                    SearchError::Embedding(
                        "the injected embedder is shared with another owner".into(),
                    )
                })?;
                embedder.embed_query(query)
            }
        };
        slot.last_used = Instant::now();
        result.map(Some)
    }

    pub(crate) fn embed_documents(
        &self,
        documents: &[EmbeddingInput<'_>],
    ) -> Result<Vec<Vec<f32>>, SearchError> {
        let mut slot = self
            .embedder
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.ensure_loaded(&mut slot)?;
        let result = match &self.backend {
            Backend::Gemma { .. } => slot
                .gemma
                .as_mut()
                .ok_or_else(|| SearchError::Embedding("the model runtime is not loaded".into()))?
                .embed_documents(documents),
            Backend::Injected { .. } => {
                let embedder = slot.injected.as_mut().ok_or_else(|| {
                    SearchError::Embedding("the injected embedder is missing".into())
                })?;
                let embedder = Arc::get_mut(embedder).ok_or_else(|| {
                    SearchError::Embedding(
                        "the injected embedder is shared with another owner".into(),
                    )
                })?;
                embedder.embed_documents(documents)
            }
        };
        slot.last_used = Instant::now();
        result
    }

    fn ensure_loaded(&self, slot: &mut EmbedderSlot) -> Result<(), SearchError> {
        match &self.backend {
            Backend::Gemma { files } => {
                if slot.gemma.is_none() {
                    let directory = files.current_directory().ok_or_else(|| {
                        SearchError::Embedding("model files are not ready".into())
                    })?;
                    slot.gemma = Some(EmbeddingGemma::load(&directory, ModelConfig::default())?);
                }
                self.loaded.store(true, Ordering::SeqCst);
            }
            Backend::Injected { .. } => {
                self.loaded.store(true, Ordering::SeqCst);
            }
        }
        Ok(())
    }

    pub(crate) fn begin_job(&self) -> bool {
        let mut job = self
            .job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if job.running {
            job.pending = true;
            return false;
        }
        job.running = true;
        job.pending = false;
        job.error = None;
        true
    }

    pub(crate) fn consume_pending(&self) -> bool {
        let mut job = self
            .job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if job.pending {
            job.pending = false;
            true
        } else {
            false
        }
    }

    pub(crate) fn finish_job(&self) -> bool {
        let mut job = self
            .job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if job.pending {
            job.pending = false;
            return true;
        }
        job.running = false;
        false
    }

    pub(crate) fn fail_job(&self, error: String) {
        let mut job = self
            .job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        job.running = false;
        job.pending = false;
        job.error = Some(error);
    }

    pub(crate) fn job_snapshot(&self) -> JobSnapshot {
        let job = self
            .job
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        JobSnapshot {
            running: job.running,
            pending: job.pending,
            error: job.error.clone(),
        }
    }

    pub(crate) fn idle_running(&self) -> bool {
        self.idle_running.load(Ordering::SeqCst)
    }

    pub(crate) fn mark_idle_running(&self, running: bool) {
        self.idle_running.store(running, Ordering::SeqCst);
    }
}
