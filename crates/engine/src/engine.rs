use crate::error::EngineError;
use crate::pipeline::run_pipeline;
use engine_code::{ProjectFiles, ScanPolicy, scan_project};
use engine_domain::{Action, ActionId, SessionId, Story};
use engine_evidence::{
    ActionAssembler, ReqwestFetcher, ScriptFetcher, SourceMapResolver, build_story,
};
use engine_gateway::{GatewayConfig, GatewayHandle, start_gateway};
use engine_launch::{ProcessSpec, RunningProcess, cleanup_stale_sessions, start_process};
use engine_store::Store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use url::Url;
use uuid::Uuid;

const CHANNEL_CAPACITY: usize = 256;
const PROCESS_STOP_GRACE: Duration = Duration::from_secs(5);
const PIPELINE_STOP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualStart {
    pub program: String,
    pub args: Vec<String>,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInfo {
    pub session_id: SessionId,
    pub preview_url: String,
    pub ingest_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub root: String,
    pub files: usize,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceContent {
    pub path: String,
    pub content: String,
}

#[derive(Clone)]
pub struct Engine {
    inner: Arc<EngineInner>,
}

struct EngineInner {
    store: Arc<Store>,
    data_dir: PathBuf,
    state: Mutex<EngineState>,
}

struct EngineState {
    project: Option<Arc<ProjectFiles>>,
    session: Option<ActiveSession>,
}

struct ActiveSession {
    session_id: SessionId,
    process: RunningProcess,
    gateway: GatewayHandle,
    pipeline: JoinHandle<()>,
}

impl Engine {
    pub fn new(data_dir: &Path) -> Result<Self, EngineError> {
        std::fs::create_dir_all(data_dir)?;
        let store = Arc::new(Store::open(data_dir)?);
        let report = cleanup_stale_sessions(data_dir);
        if !report.removed.is_empty() || !report.skipped.is_empty() {
            eprintln!(
                "engine: stale session cleanup removed {} and skipped {}",
                report.removed.len(),
                report.skipped.len()
            );
        }

        Ok(Self {
            inner: Arc::new(EngineInner {
                store,
                data_dir: data_dir.to_path_buf(),
                state: Mutex::new(EngineState {
                    project: None,
                    session: None,
                }),
            }),
        })
    }

    pub async fn open_project(&self, root: &Path) -> Result<ProjectSummary, EngineError> {
        let mut state = self.inner.state.lock().await;
        if state.session.is_some() {
            return Err(EngineError::SessionActive);
        }

        let data_dir = self
            .inner
            .data_dir
            .canonicalize()
            .unwrap_or_else(|_| self.inner.data_dir.clone());
        let policy = ScanPolicy {
            excluded_roots: vec![data_dir],
            ..ScanPolicy::default()
        };
        let files = Arc::new(scan_project(root, &policy)?);
        let summary = ProjectSummary {
            root: files.root.to_string_lossy().into_owned(),
            files: files.files.len(),
            ucm_nodes: files.ucm.nodes.len(),
            ucm_edges: files.ucm.edges.len(),
        };
        state.project = Some(files);
        Ok(summary)
    }

    pub async fn start_manual(&self, request: ManualStart) -> Result<SessionInfo, EngineError> {
        let mut state = self.inner.state.lock().await;
        if state.session.is_some() {
            return Err(EngineError::SessionActive);
        }
        let project = state.project.clone().ok_or(EngineError::ProjectNotOpen)?;
        if request.port == 0 {
            return Err(EngineError::InvalidPort);
        }

        let session_id = SessionId::generate();
        let ingest_token = Uuid::new_v4().simple().to_string();
        let recorder_token = Uuid::new_v4().simple().to_string();
        let fetcher = ReqwestFetcher::new()?;

        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let gateway = start_gateway(
            GatewayConfig {
                ingest_token: ingest_token.clone(),
                recorder_token,
                preview_target: format!("http://127.0.0.1:{}", request.port),
            },
            tx.clone(),
        )
        .await?;
        drop(tx);

        let preview_origin = match Url::parse(&gateway.preview_url) {
            Ok(url) => url,
            Err(error) => {
                if let Err(shutdown_error) = gateway.shutdown().await {
                    eprintln!(
                        "engine: gateway shutdown after invalid preview URL failed: {shutdown_error}"
                    );
                }
                return Err(error.into());
            }
        };
        let preview_url = gateway.preview_url.clone();
        let ingest_url = gateway.ingest_url.clone();
        let fetcher: Arc<dyn ScriptFetcher> = Arc::new(fetcher);
        let resolver = SourceMapResolver::new(preview_origin, Arc::clone(&project), fetcher);
        let assembler = ActionAssembler::new(Arc::clone(&self.inner.store), session_id.clone());
        let pipeline = tokio::spawn(run_pipeline(rx, Arc::clone(&project), resolver, assembler));

        let mut env = BTreeMap::new();
        env.insert("PORT".to_owned(), request.port.to_string());
        env.insert("ENGINE_SESSION_ID".to_owned(), session_id.to_string());
        env.insert(
            "ENGINE_OTLP_ENDPOINT".to_owned(),
            format!("{ingest_url}/v1/traces"),
        );
        env.insert("ENGINE_OTLP_TOKEN".to_owned(), ingest_token);
        let spec = ProcessSpec {
            program: request.program,
            args: request.args,
            cwd: project.root.clone(),
            env,
        };

        let process = match start_process(&spec, &session_id, &self.inner.data_dir) {
            Ok(process) => process,
            Err(error) => {
                if let Err(shutdown_error) = gateway.shutdown().await {
                    eprintln!(
                        "engine: gateway shutdown after failed process start failed: {shutdown_error}"
                    );
                }
                if let Err(pipeline_error) = finish_pipeline(pipeline).await {
                    eprintln!(
                        "engine: pipeline shutdown after failed process start failed: {pipeline_error}"
                    );
                }
                return Err(EngineError::from(error));
            }
        };

        state.session = Some(ActiveSession {
            session_id: session_id.clone(),
            process,
            gateway,
            pipeline,
        });
        Ok(SessionInfo {
            session_id,
            preview_url,
            ingest_url,
        })
    }

    pub async fn stop_session(&self) -> Result<(), EngineError> {
        let mut state = self.inner.state.lock().await;
        let Some(session) = state.session.take() else {
            return Ok(());
        };
        let ActiveSession {
            session_id,
            mut process,
            gateway,
            pipeline,
        } = session;
        let mut first_error = None;

        match tokio::task::spawn_blocking(move || process.stop(PROCESS_STOP_GRACE)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                eprintln!("engine: session {session_id} process stop failed: {error}");
                first_error = Some(EngineError::from(error));
            }
            Err(error) => {
                eprintln!("engine: session {session_id} process stop task failed: {error}");
                first_error = Some(EngineError::Task(error));
            }
        }

        if let Err(error) = gateway.shutdown().await {
            eprintln!("engine: session {session_id} gateway shutdown failed: {error}");
            if first_error.is_none() {
                first_error = Some(EngineError::from(error));
            }
        }

        if let Err(error) = finish_pipeline(pipeline).await {
            eprintln!("engine: session {session_id} pipeline shutdown failed: {error}");
            if first_error.is_none() {
                first_error = Some(error);
            }
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn actions(&self) -> Result<Vec<Action>, EngineError> {
        Ok(self.inner.store.list_actions()?)
    }

    pub fn story(&self, action_id: &ActionId) -> Result<Option<Story>, EngineError> {
        let Some(action) = self.inner.store.get_action(action_id)? else {
            return Ok(None);
        };
        let steps = self.inner.store.steps_for_action(action_id)?;
        Ok(Some(build_story(&action, &steps)))
    }

    pub async fn read_source(&self, relative_path: &str) -> Result<SourceContent, EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let relative = Path::new(relative_path);
        if relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    Component::Prefix(_) | Component::RootDir | Component::ParentDir
                )
            })
        {
            return Err(EngineError::SourcePathNotRelative(relative_path.to_owned()));
        }

        if project.find_any(relative_path).is_none() {
            return Err(EngineError::SourceNotAccounted(relative_path.to_owned()));
        }
        let candidate = project.root.join(relative);
        let canonical = candidate.canonicalize()?;
        if !canonical.starts_with(&project.root) {
            return Err(EngineError::SourceOutsideProject(relative_path.to_owned()));
        }
        let bytes = std::fs::read(&canonical)?;
        Ok(SourceContent {
            path: relative_path.to_owned(),
            content: String::from_utf8_lossy(&bytes).into_owned(),
        })
    }
}

async fn finish_pipeline(mut pipeline: JoinHandle<()>) -> Result<(), EngineError> {
    match timeout(PIPELINE_STOP_TIMEOUT, &mut pipeline).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(EngineError::Task(error)),
        Err(_) => {
            pipeline.abort();
            let _ = pipeline.await;
            Err(EngineError::PipelineTimeout)
        }
    }
}
