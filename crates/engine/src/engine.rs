use crate::agent::AgentRuntime;
use crate::ai::AiRuntime;
use crate::api::ApiRuntime;
use crate::attachments::AttachmentCache;
#[cfg(unix)]
use crate::daemon::DaemonClient;
use crate::debug::DebugService;
use crate::editor_lsp::EditorLspService;
use crate::error::EngineError;
use crate::git::EngineGitService;
use crate::index::{
    IndexReport, IndexRunState, IndexRuntime, IndexStage, IndexStatus, JobObserver, RunningJob,
    build_index_report,
};
use crate::omni::OmniRuntime;
use crate::patching::{PatchProposal, PendingApply};
use crate::pipeline::run_pipeline;
use crate::pty::{TerminalEvent, TerminalInfo, TerminalManager, TerminalOpenRequest};
use crate::replace::{EngineReplacePlan, PendingReplace};
use crate::run::{
    Capabilities, Capability, LanguageServersCapability, RUN_SESSION_FAILED, RUN_SESSION_RUNNING,
    RUN_SESSION_STOPPED, ReadingCapability, RunPlanView, RunSessionState, SearchCapability,
    SessionNodeInfo, TerminalCommand, TerminalResult, detect_project, manual_plan, plan_diff,
    plan_is_confirmed, select_diff_candidate, upgrade_legacy_manual_plan,
};
use crate::search::{EmbeddingJobStatus, SearchRuntime, SearchStatus};
use crate::structure::{
    StructureOverview, build_file_outline, build_structure_overview, build_symbol_context,
};
use crate::testing::{
    TestCancelResult, TestCatalogPage, TestCatalogSnapshot, TestDiscoveryCancelResult,
    TestDiscoveryHandle, TestPreviewRelease, TestRunId, TestRunInfo, TestRunPreview, TestRunRecord,
    TestService, TestServiceEvent, TestWatchId, TestWatchInfo, TestWatchStopResult,
};
use crate::tinyasr::TinyAsrRuntime;
use crate::voice::VoiceRuntime;
use crate::workspace::{
    WorkspaceEventEnvelope, WorkspacePreferences, WorkspacePurgeReport, WorkspaceService,
};
use engine_adapter_api::{
    AdapterRegistry, AgentSummary, CapabilityContext, DetectionContext, GatewayEndpoints,
    InstrumentContext, RuntimeCapability,
};
use engine_code::{
    CodeError, DEFAULT_MAX_TEXT_BYTES, EDITOR_SCRATCH_PREFIX, ProjectFiles, ProjectWatcher,
    ScanCache, ScanError, ScanPolicy, read_indexed_sources_detailed, scan_project_cached_with_lsp,
};
use engine_domain::{
    Action, ActionId, ActionKind, ActionProvenance, ActionSource, ActionStatus, Payload,
    RawEvidence, SessionId, SourceResolution, SpanId, Stage, Step, StepKind, StepStatus, Story,
    TraceId,
};
use engine_evidence::{
    ActionAssembler, ProjectFilesHandle, RepeatedQuery, ReqwestFetcher, ScriptFetcher,
    SourceMapResolver, StoryComparison, build_story, redact_action, redact_step_evidence,
    redact_text,
};
use engine_gateway::{
    GatewayConfig, GatewayHandle, PreviewScript, RecorderInjection, start_gateway,
};
use engine_languages::lsp::{
    LanguageServerState, LanguageServerStatus, LspLimits, LspManager, LspServerSetting,
    LspTimeouts, descriptor, parse_command_line, resolve_program,
};
use engine_launch::{
    LaunchError, NodeSnapshot, ProcessSpec, RUN_PLAN_SCHEMA_VERSION, RunPlan, SupervisedSession,
    cleanup_stale_session, cleanup_stale_sessions, plan_fingerprint, start_node_process,
    validate_plan,
};
use engine_search::{
    DEFAULT_SEARCH_LIMIT, Embedder, EmbeddingInput, ExactVectorIndex, LexicalCandidate,
    MAX_SEARCH_LIMIT, ModelAssetState, ModelFiles, SearchChunk, SearchError, SearchFile,
    SearchMode, SearchRequest, SearchResponse, SemanticCandidate, VectorIndex, build_chunks,
    exact_results, fts_query, fuse_hybrid, resolve_mode,
};
use engine_store::{
    LspProjectServerSetting, LspTrustDecision, RunSessionRecord, SearchCoverage, Store, StoreError,
};
use engine_testing::{TestCatalogReport, TestRunRequest};
use engine_ucm::{SymbolContext, UcmNode};
use engine_workspace::media::MediaRegistry;
use engine_workspace::snapshot::{SnapshotId, WorkspaceSnapshotSummary, WorkspaceSnapshotV1};
use engine_workspace::write_guard::{DirtyProbe, DirtyProbeResponse, PathSet, ProjectGeneration};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use url::Url;
use uuid::Uuid;

const CHANNEL_CAPACITY: usize = 256;
const PROCESS_STOP_GRACE: Duration = Duration::from_secs(5);
const TERMINAL_COMMAND_TIMEOUT: Duration = Duration::from_secs(600);
const PIPELINE_STOP_TIMEOUT: Duration = Duration::from_secs(5);
const WATCHER_DEBOUNCE: Duration = Duration::from_millis(250);
const SEARCH_MODEL_DIRECTORY_SETTING: &str = "search_model_directory";
const EMBEDDING_BATCH_SIZE: usize = 16;
const EMBEDDING_WAIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Largest file the in-app editor reads or writes (UTF-8 text only).
pub const MAX_EDITABLE_FILE_BYTES: u64 = 2 * 1024 * 1024;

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
    pub preview_path: Option<String>,
    pub ingest_url: String,
    pub state: RunSessionState,
    pub plan_fingerprint: String,
    pub nodes: Vec<SessionNodeInfo>,
    /// Bounded tail of preparation commands that already completed.
    pub prep_logs: Vec<String>,
    pub capabilities: Capabilities,
    pub recorder_injection: Option<RecorderInjection>,
    pub values_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub root: String,
    pub files: usize,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
    pub workspace_generation: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceContent {
    pub path: String,
    pub content: String,
    pub file_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileWriteRequest {
    pub path: String,
    pub content: String,
    pub expected_hash: Option<String>,
    pub create: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFile {
    pub path: String,
    pub file_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFolder {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageServerUpdate {
    pub id: String,
    pub enabled: bool,
    pub command: Option<String>,
}

#[derive(Clone)]
pub struct Engine {
    pub(crate) inner: Arc<EngineInner>,
}

pub(crate) struct EngineInner {
    _instance_lock: std::fs::File,
    pub(crate) store: Arc<Store>,
    pub(crate) data_dir: PathBuf,
    test_service: Arc<TestService>,
    editor_lsp: Arc<EditorLspService>,
    debug: Arc<DebugService>,
    pub(crate) state: Mutex<EngineState>,
    index: Arc<StdMutex<IndexRuntime>>,
    search: Arc<SearchRuntime>,
    ai: Arc<AiRuntime>,
    pub(crate) code_completion: Arc<crate::code_completion::CodeCompletionRuntime>,
    terminals: TerminalManager,
    #[cfg(unix)]
    daemon: StdMutex<Option<DaemonClient>>,
    agent: Arc<AgentRuntime>,
    voice: Arc<VoiceRuntime>,
    pub(crate) voice_live: Arc<crate::voice_live::VoiceLive>,
    pub(crate) camera_live: Arc<crate::computer::CameraLive>,
    pub(crate) fast_voice: Arc<crate::fast_voice::FastVoice>,
    pub(crate) omni: Arc<OmniRuntime>,
    pub(crate) tinyasr: Arc<TinyAsrRuntime>,
    pub(crate) voice_id: Arc<crate::voice_id::VoiceIdRuntime>,
    pub(crate) schedule_lock: StdMutex<()>,
    pub(crate) agent_tasks_lock: StdMutex<()>,
    api: Arc<ApiRuntime>,
    pub(crate) mcp: Arc<crate::mcp::McpRuntime>,
    pub(crate) messaging: Arc<crate::messaging::MessagingRuntime>,
    pub(crate) local_models: Arc<crate::local_models::LocalModelsRuntime>,
    commit_lock: tokio::sync::Mutex<()>,
    adapters: Arc<AdapterRegistry>,
    node_tracing: StdMutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    python_tracing: StdMutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    pub(crate) story_export: Arc<crate::story_export::StoryExportRuntime>,
    skill_tokens: Arc<crate::staging::SkillTokenRegistry>,
    memory_tokens: Arc<crate::memory_import::MemoryTokenRegistry>,
    path_selection: Arc<crate::selection::PathSelectionService>,
    pub(crate) workspace: Arc<WorkspaceService>,
    pub(crate) command_rules: crate::agent_command_rules::SharedRuleBook,
    pub(crate) attachments: Arc<AttachmentCache>,
    pub(crate) media: Arc<MediaRegistry>,
    pub(crate) git: Arc<EngineGitService>,
    pub(crate) replace_plans: StdMutex<BTreeMap<String, EngineReplacePlan>>,
    pub(crate) pending_replaces: StdMutex<BTreeMap<String, PendingReplace>>,
    pub(crate) replace_sequence: AtomicU64,
    pub(crate) patch_proposals: StdMutex<BTreeMap<String, PatchProposal>>,
    pub(crate) pending_applies: StdMutex<BTreeMap<String, PendingApply>>,
    pub(crate) patch_sequence: AtomicU64,
    workspace_generation: AtomicU64,
    bundled_skills_root: StdMutex<Option<PathBuf>>,
    skills_home: StdMutex<Option<PathBuf>>,
    #[cfg(test)]
    commit_gate: StdMutex<Option<Arc<CommitGate>>>,
    #[cfg(test)]
    scan_gate: StdMutex<Option<Arc<CommitGate>>>,
}

struct SessionSnapshot {
    session_id: SessionId,
    preview_url: String,
    preview_path: Option<String>,
    ingest_url: String,
    plan_fingerprint: String,
    nodes: Vec<SessionNodeInfo>,
    prep_logs: Vec<String>,
    recorder_injection: Option<RecorderInjection>,
}

struct TerminalOutcome {
    exit_code: Option<i32>,
    output: Vec<String>,
    error: Option<String>,
}

struct SessionCapabilityData {
    has_preview: bool,
    recorder: Option<RecorderInjection>,
    has_session: bool,
    agents: Vec<AgentSummary>,
}

fn plan_without_session_secrets(plan: &RunPlan) -> RunPlan {
    let mut sanitized = plan.clone();
    for node in &mut sanitized.nodes {
        node.env.remove("ENGINE_AGENT_TOKEN");
        node.env.remove("OTEL_EXPORTER_OTLP_TRACES_HEADERS");
        node.env.remove("OTEL_EXPORTER_OTLP_HEADERS");
    }
    sanitized
}

fn recorder_capability(
    has_session: bool,
    has_preview: bool,
    injection: Option<RecorderInjection>,
) -> Capability {
    if !has_session || !has_preview {
        return Capability::unavailable("no active preview");
    }
    match injection {
        None => Capability::state("pending", Some("waiting for the preview page".to_owned())),
        Some(RecorderInjection::Injected) => {
            Capability::available("recorder injected into HTML preview responses")
        }
        Some(RecorderInjection::MissingHead) => Capability::state(
            "degraded",
            Some("recorder injected without a head element".to_owned()),
        ),
        Some(RecorderInjection::NonHtml) => {
            Capability::unavailable("the preview response is not HTML")
        }
        Some(RecorderInjection::Failed) => Capability::state(
            "failed",
            Some("the preview could not reach the target application".to_owned()),
        ),
    }
}

pub(crate) struct EngineState {
    pub(crate) project: Option<ActiveProject>,
    session: Option<ActiveSession>,
}

pub(crate) struct ActiveProject {
    pub(crate) files: Arc<ProjectFiles>,
    snapshot: ProjectFilesHandle,
    include_excluded: bool,
    user_excluded: BTreeSet<String>,
    indexed_at_ms: Option<i64>,
    lsp: Arc<LspManager>,
    lsp_settings: Vec<LspServerSetting>,
    generation: u64,
}

impl ActiveProject {
    fn scan_policy(&self, data_dir: &Path) -> ScanPolicy {
        ScanPolicy {
            include_excluded: self.include_excluded,
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            user_excluded: self.user_excluded.clone(),
            excluded_roots: vec![data_dir.to_path_buf()],
        }
    }

    fn summary(&self) -> ProjectSummary {
        ProjectSummary {
            root: self.files.root.to_string_lossy().into_owned(),
            files: self.files.files.len(),
            ucm_nodes: self.files.ucm.nodes.len(),
            ucm_edges: self.files.ucm.edges.len(),
            workspace_generation: self.generation,
        }
    }
}

#[cfg(test)]
pub(crate) struct CommitGate {
    armed: std::sync::atomic::AtomicBool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
}

#[cfg(test)]
impl CommitGate {
    pub(crate) fn new() -> Self {
        Self {
            armed: std::sync::atomic::AtomicBool::new(true),
            entered: tokio::sync::Notify::new(),
            release: tokio::sync::Notify::new(),
        }
    }

    pub(crate) async fn wait_entered(&self) {
        self.entered.notified().await;
    }

    pub(crate) fn release(&self) {
        self.release.notify_one();
    }

    fn take(&self) -> bool {
        self.armed.swap(false, Ordering::SeqCst)
    }
}

impl Drop for EngineInner {
    fn drop(&mut self) {
        self.search.wake_idle();
        self.test_service.signal_shutdown();
        let _ = self.debug.stop();
        self.story_export.signal_shutdown();
    }
}

enum SessionSupervisor {
    Local(SupervisedSession),
    #[cfg(unix)]
    Daemon {
        client: DaemonClient,
        session_id: SessionId,
        preview_target: Option<(u16, String)>,
    },
}

impl SessionSupervisor {
    fn preview_target(&self) -> Option<(u16, String)> {
        match self {
            Self::Local(session) => session.preview_target(),
            #[cfg(unix)]
            Self::Daemon { preview_target, .. } => preview_target.clone(),
        }
    }

    fn refresh(&mut self) -> Vec<NodeSnapshot> {
        match self {
            Self::Local(session) => session.refresh(),
            #[cfg(unix)]
            Self::Daemon {
                client, session_id, ..
            } => client
                .request(
                    "runSessionSnapshots",
                    Some(serde_json::json!({ "sessionId": session_id.to_string() })),
                )
                .ok()
                .filter(|response| response.ok)
                .and_then(|response| serde_json::from_value(response.result).ok())
                .unwrap_or_default(),
        }
    }

    fn prep_logs(&self) -> Vec<String> {
        match self {
            Self::Local(session) => session.prep_logs(),
            #[cfg(unix)]
            Self::Daemon { .. } => Vec::new(),
        }
    }

    fn stop(&mut self, grace: Duration) -> Result<(), LaunchError> {
        match self {
            Self::Local(session) => session.stop(grace),
            #[cfg(unix)]
            Self::Daemon {
                client, session_id, ..
            } => {
                let _ = grace;
                let response = client
                    .request(
                        "stopRunSession",
                        Some(serde_json::json!({ "sessionId": session_id.to_string() })),
                    )
                    .map_err(|error| LaunchError::Record(error.to_string()))?;
                if response.ok {
                    Ok(())
                } else {
                    Err(LaunchError::Record(
                        response
                            .error
                            .unwrap_or_else(|| "daemon stop failed".into()),
                    ))
                }
            }
        }
    }

    fn restart_node(&mut self, node_id: &str) -> Result<(), LaunchError> {
        match self {
            Self::Local(session) => session.restart_node(node_id),
            #[cfg(unix)]
            Self::Daemon {
                client, session_id, ..
            } => {
                let response = client
                    .request(
                        "restartRunNode",
                        Some(serde_json::json!({
                            "sessionId": session_id.to_string(),
                            "nodeId": node_id,
                        })),
                    )
                    .map_err(|error| LaunchError::Record(error.to_string()))?;
                if response.ok {
                    Ok(())
                } else {
                    Err(LaunchError::Node {
                        node: node_id.to_owned(),
                        message: response
                            .error
                            .unwrap_or_else(|| "daemon restart failed".into()),
                    })
                }
            }
        }
    }

    fn logs(&self, node_id: &str) -> Vec<String> {
        match self {
            Self::Local(session) => session.logs(node_id),
            #[cfg(unix)]
            Self::Daemon {
                client, session_id, ..
            } => client
                .request(
                    "runSessionLogs",
                    Some(serde_json::json!({
                        "sessionId": session_id.to_string(),
                        "nodeId": node_id,
                    })),
                )
                .ok()
                .filter(|response| response.ok)
                .and_then(|response| response.result.get("logs").cloned())
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default(),
        }
    }
}

struct ActiveSession {
    session_id: SessionId,
    agents: Arc<StdMutex<Vec<AgentSummary>>>,
    plan_fingerprint: String,
    supervisor: SessionSupervisor,
    gateway: GatewayHandle,
    pipeline: JoinHandle<()>,
    preview_url: String,
    preview_path: Option<String>,
    ingest_url: String,
    extra_env: BTreeMap<String, String>,
    values_mode: Arc<AtomicBool>,
    #[cfg(test)]
    ingest_token: String,
    #[cfg(test)]
    recorder_token: String,
}

impl Engine {
    pub fn new(data_dir: &Path) -> Result<Self, EngineError> {
        std::fs::create_dir_all(data_dir)?;
        let instance_lock = acquire_instance_lock(data_dir)?;
        let store = Arc::new(Store::open(data_dir)?);
        let files = Arc::new(ModelFiles::new(
            data_dir.join("models").join("embeddinggemma-2"),
        ));
        if let Some(directory) = store.search_setting(SEARCH_MODEL_DIRECTORY_SETTING)?
            && let Err(error) = files.use_directory(Path::new(&directory))
        {
            eprintln!("engine: persisted search model directory {directory} is invalid: {error}");
        }
        files.adopt_cache();
        let search = Arc::new(SearchRuntime::new_gemma(files));
        Self::from_store(
            data_dir,
            store,
            search,
            instance_lock,
            Arc::new(AdapterRegistry::default()),
        )
    }

    pub fn new_with_adapters(
        data_dir: &Path,
        adapters: Arc<AdapterRegistry>,
    ) -> Result<Self, EngineError> {
        std::fs::create_dir_all(data_dir)?;
        let instance_lock = acquire_instance_lock(data_dir)?;
        let store = Arc::new(Store::open(data_dir)?);
        let files = Arc::new(ModelFiles::new(
            data_dir.join("models").join("embeddinggemma-2"),
        ));
        if let Some(directory) = store.search_setting(SEARCH_MODEL_DIRECTORY_SETTING)?
            && let Err(error) = files.use_directory(Path::new(&directory))
        {
            eprintln!("engine: persisted search model directory {directory} is invalid: {error}");
        }
        files.adopt_cache();
        let search = Arc::new(SearchRuntime::new_gemma(files));
        Self::from_store(data_dir, store, search, instance_lock, adapters)
    }

    pub fn new_with_embedder(
        data_dir: &Path,
        embedder: Arc<dyn Embedder>,
    ) -> Result<Self, EngineError> {
        std::fs::create_dir_all(data_dir)?;
        let instance_lock = acquire_instance_lock(data_dir)?;
        let store = Arc::new(Store::open(data_dir)?);
        let info = embedder.info();
        let search = Arc::new(SearchRuntime::new_injected(embedder, info));
        Self::from_store(
            data_dir,
            store,
            search,
            instance_lock,
            Arc::new(AdapterRegistry::default()),
        )
    }

    fn from_store(
        data_dir: &Path,
        store: Arc<Store>,
        search: Arc<SearchRuntime>,
        instance_lock: std::fs::File,
        adapters: Arc<AdapterRegistry>,
    ) -> Result<Self, EngineError> {
        let report = cleanup_stale_sessions(data_dir);
        if !report.removed.is_empty() || !report.skipped.is_empty() {
            eprintln!(
                "engine: stale session cleanup removed {} and skipped {}",
                report.removed.len(),
                report.skipped.len()
            );
        }
        if let Err(error) = store
            .interrupt_running_sessions(now_ms(), "Elucid stopped before the run session finished")
        {
            eprintln!("engine: could not mark interrupted run sessions: {error}");
        }
        let ai = Arc::new(AiRuntime::new(Arc::clone(&store)));
        let test_service = TestService::new(Arc::clone(&store), data_dir.to_path_buf());
        if let Err(error) =
            crate::memory::MemoryService::new(Arc::clone(&store), data_dir.to_path_buf())
                .sweep(now_ms())
        {
            eprintln!("engine: memory startup sweep failed: {error}");
        }
        let skill_tokens = Arc::new(crate::staging::SkillTokenRegistry::new(data_dir));
        if let Err(error) = skill_tokens.sweep_startup(now_ms()) {
            eprintln!("engine: skill startup sweep failed: {error}");
        }
        let memory_tokens = Arc::new(crate::memory_import::MemoryTokenRegistry::new(data_dir));
        if let Err(error) = memory_tokens.sweep_startup(now_ms()) {
            eprintln!("engine: memory import startup sweep failed: {error}");
        }
        let path_selection = Arc::new(crate::selection::PathSelectionService::new(data_dir));
        let _ = path_selection.sweep(now_ms());
        let omni = Arc::new(OmniRuntime::new(data_dir, Arc::clone(&store)));
        let tinyasr = Arc::new(TinyAsrRuntime::new(data_dir));
        let local_models = Arc::new(crate::local_models::LocalModelsRuntime::new(
            data_dir,
            Arc::clone(&store),
        ));
        Ok(Self {
            inner: Arc::new(EngineInner {
                _instance_lock: instance_lock,
                store,
                data_dir: data_dir.to_path_buf(),
                test_service,
                editor_lsp: Arc::new(EditorLspService::new()),
                debug: Arc::new(DebugService::new(data_dir.to_path_buf())),
                state: Mutex::new(EngineState {
                    project: None,
                    session: None,
                }),
                index: Arc::new(StdMutex::new(IndexRuntime::new())),
                search,
                ai,
                code_completion: Arc::new(crate::code_completion::CodeCompletionRuntime::default()),
                terminals: TerminalManager::default(),
                #[cfg(unix)]
                daemon: StdMutex::new(None),
                agent: Arc::new(AgentRuntime::default()),
                voice: Arc::new(VoiceRuntime::default()),
                voice_live: Arc::new(crate::voice_live::VoiceLive::default()),
                camera_live: Arc::new(crate::computer::CameraLive::default()),
                fast_voice: Arc::new(crate::fast_voice::FastVoice::new(data_dir)),
                omni,
                tinyasr,
                voice_id: Arc::new(crate::voice_id::VoiceIdRuntime::new(data_dir)),
                schedule_lock: StdMutex::new(()),
                agent_tasks_lock: StdMutex::new(()),
                api: Arc::new(ApiRuntime::default()),
                mcp: Arc::new(crate::mcp::McpRuntime::default()),
                messaging: Arc::new(crate::messaging::MessagingRuntime::new(data_dir)),
                local_models,
                commit_lock: tokio::sync::Mutex::new(()),
                adapters,
                node_tracing: StdMutex::new(None),
                python_tracing: StdMutex::new(None),
                story_export: Arc::new(crate::story_export::StoryExportRuntime::new()),
                skill_tokens,
                memory_tokens,
                path_selection,
                attachments: Arc::new(AttachmentCache::default()),
                media: Arc::new(MediaRegistry::default()),
                git: Arc::new(EngineGitService::new(data_dir, default_git_executable())),
                replace_plans: StdMutex::new(BTreeMap::new()),
                pending_replaces: StdMutex::new(BTreeMap::new()),
                replace_sequence: AtomicU64::new(0),
                patch_proposals: StdMutex::new(BTreeMap::new()),
                pending_applies: StdMutex::new(BTreeMap::new()),
                patch_sequence: AtomicU64::new(0),
                workspace: Arc::new(
                    WorkspaceService::new(data_dir)
                        .map_err(|error| EngineError::Workspace(error.to_string()))?,
                ),
                command_rules: Arc::new(crate::agent_command_rules::SessionRuleBook::default()),
                workspace_generation: AtomicU64::new(0),
                bundled_skills_root: StdMutex::new(None),
                skills_home: StdMutex::new(crate::skills::home_dir()),
                #[cfg(test)]
                commit_gate: StdMutex::new(None),
                #[cfg(test)]
                scan_gate: StdMutex::new(None),
            }),
        })
    }

    /// Connect the Node adapter's per-project tracing switch. The desktop
    /// shell calls this with the switch of the adapter it registered.
    pub fn set_node_tracing_switch(&self, switch: Arc<std::sync::atomic::AtomicBool>) {
        *self
            .inner
            .node_tracing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(switch);
    }

    fn node_tracing_switch(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.inner
            .node_tracing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn node_tracing_setting(&self, root: &Path) -> Result<bool, EngineError> {
        let key = format!("tracing.node:{}", root.display());
        Ok(self.inner.store.app_setting(&key)?.as_deref() != Some("off"))
    }

    /// Whether automatic Node.js tracing is on for the open project. Tracing
    /// is on unless the project turned it off.
    pub async fn node_tracing_enabled(&self) -> Result<bool, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        self.node_tracing_setting(&active.files.root)
    }

    /// Turn automatic Node.js tracing on or off for the open project. The
    /// change applies from the next launch; a running session keeps its
    /// current tracing until it is restarted.
    pub async fn set_node_tracing_enabled(&self, enabled: bool) -> Result<bool, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let key = format!("tracing.node:{}", active.files.root.display());
        self.inner
            .store
            .set_app_setting(&key, if enabled { "on" } else { "off" })?;
        if let Some(switch) = self.node_tracing_switch() {
            switch.store(enabled, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(enabled)
    }

    /// Connect the Python adapter's per-project tracing switch. The desktop
    /// shell calls this with the switch of the adapter it registered.
    pub fn set_python_tracing_switch(&self, switch: Arc<std::sync::atomic::AtomicBool>) {
        *self
            .inner
            .python_tracing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(switch);
    }

    fn python_tracing_switch(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.inner
            .python_tracing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn python_tracing_setting(&self, root: &Path) -> Result<bool, EngineError> {
        let key = format!("tracing.python:{}", root.display());
        Ok(self.inner.store.app_setting(&key)?.as_deref() != Some("off"))
    }

    /// Whether automatic Python tracing is on for the open project. Tracing
    /// is on unless the project turned it off.
    pub async fn python_tracing_enabled(&self) -> Result<bool, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        self.python_tracing_setting(&active.files.root)
    }

    /// Turn automatic Python tracing on or off for the open project. The
    /// change applies from the next launch; a running session keeps its
    /// current tracing until it is restarted.
    pub async fn set_python_tracing_enabled(&self, enabled: bool) -> Result<bool, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let key = format!("tracing.python:{}", active.files.root.display());
        self.inner
            .store
            .set_app_setting(&key, if enabled { "on" } else { "off" })?;
        if let Some(switch) = self.python_tracing_switch() {
            switch.store(enabled, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(enabled)
    }

    #[cfg(unix)]
    pub fn set_daemon_client(&self, client: Option<DaemonClient>) {
        if let Ok(mut daemon) = self.inner.daemon.lock() {
            *daemon = client;
        }
    }

    #[cfg(not(unix))]
    pub fn set_daemon_client(&self, _client: Option<crate::daemon::DaemonClient>) {}

    pub(crate) fn retention_store(&self) -> Arc<Store> {
        Arc::clone(&self.inner.store)
    }

    pub(crate) fn skill_tokens(&self) -> Arc<crate::staging::SkillTokenRegistry> {
        Arc::clone(&self.inner.skill_tokens)
    }

    pub(crate) fn path_selection_service(&self) -> Arc<crate::selection::PathSelectionService> {
        Arc::clone(&self.inner.path_selection)
    }

    pub(crate) fn memory_tokens(&self) -> Arc<crate::memory_import::MemoryTokenRegistry> {
        Arc::clone(&self.inner.memory_tokens)
    }

    pub(crate) fn bundled_skills_root(&self) -> Option<PathBuf> {
        self.inner
            .bundled_skills_root
            .lock()
            .ok()
            .and_then(|root| root.clone())
    }

    /// Configure the packaged skills resource root. The desktop shell sets this
    /// to `<resource_dir>/skills`; tests can point it at a synthetic fixture.
    pub fn set_bundled_skills_root(&self, root: Option<PathBuf>) {
        if let Ok(mut slot) = self.inner.bundled_skills_root.lock() {
            *slot = root;
        }
    }

    #[doc(hidden)]
    pub fn set_skills_home_for_tests(&self, home: Option<PathBuf>) {
        if let Ok(mut slot) = self.inner.skills_home.lock() {
            *slot = home;
        }
    }

    pub(crate) fn skills_home(&self) -> Option<PathBuf> {
        self.inner
            .skills_home
            .lock()
            .ok()
            .and_then(|home| home.clone())
    }

    pub(crate) fn retention_data_dir(&self) -> PathBuf {
        self.inner.data_dir.clone()
    }

    pub(crate) async fn retention_context(&self) -> (Option<String>, bool) {
        let state = self.inner.state.lock().await;
        (
            state
                .project
                .as_ref()
                .map(|project| project.files.root.display().to_string()),
            state.session.is_some(),
        )
    }

    pub(crate) fn ai_runtime(&self) -> Arc<AiRuntime> {
        Arc::clone(&self.inner.ai)
    }

    pub(crate) fn agent_runtime(&self) -> Arc<AgentRuntime> {
        Arc::clone(&self.inner.agent)
    }

    pub(crate) fn inner_voice_runtime(&self) -> Arc<VoiceRuntime> {
        Arc::clone(&self.inner.voice)
    }

    pub(crate) fn inner_api_runtime(&self) -> Arc<ApiRuntime> {
        Arc::clone(&self.inner.api)
    }

    pub async fn active_project_root(&self) -> Option<PathBuf> {
        self.inner
            .state
            .lock()
            .await
            .project
            .as_ref()
            .map(|project| project.files.root.clone())
    }

    pub fn agent_cancel(&self) {
        self.inner.agent.cancel();
    }

    pub fn agent_cancel_session(&self, session_id: &str) {
        self.inner.agent.cancel_session(session_id);
    }

    pub(crate) async fn ai_project_files(&self) -> Option<Arc<ProjectFiles>> {
        self.inner
            .state
            .lock()
            .await
            .project
            .as_ref()
            .map(|project| Arc::clone(&project.files))
    }

    pub(crate) async fn ai_values_mode(&self) -> bool {
        self.inner
            .state
            .lock()
            .await
            .session
            .as_ref()
            .is_some_and(|session| session.values_mode.load(Ordering::SeqCst))
    }

    #[cfg(test)]
    pub(crate) fn install_commit_gate(&self, gate: Arc<CommitGate>) {
        *self
            .inner
            .commit_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(gate);
    }

    #[cfg(test)]
    pub(crate) fn install_scan_gate(&self, gate: Arc<CommitGate>) {
        *self
            .inner
            .scan_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(gate);
    }

    #[cfg(test)]
    pub(crate) fn index_pending_watch(&self) -> bool {
        lock_index(&self.inner.index).pending_watch
    }

    #[cfg(test)]
    pub(crate) async fn session_tokens(&self) -> Option<(String, String)> {
        let state = self.inner.state.lock().await;
        state
            .session
            .as_ref()
            .map(|session| (session.ingest_token.clone(), session.recorder_token.clone()))
    }

    pub async fn open_project(&self, root: &Path) -> Result<ProjectSummary, EngineError> {
        let _commit = self.inner.commit_lock.lock().await;
        {
            let state = self.inner.state.lock().await;
            if state.session.is_some() {
                return Err(EngineError::SessionActive);
            }
        }

        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(CodeError::NotDirectory(root).into());
        }

        let store = Arc::clone(&self.inner.store);
        let load_root = root.clone();
        let name = project_name(&root);
        let (record, loaded, lsp_settings) = tokio::task::spawn_blocking(move || {
            let record = store.ensure_project(&load_root, &name)?;
            // The index is derived data: a corrupt snapshot must not make the project
            // impossible to open. Drop it and let the normal scan rebuild it.
            let loaded = match store.load_project_index(&load_root) {
                Ok(loaded) => loaded,
                Err(StoreError::CorruptIndex(_)) => {
                    store.delete_project_index(&load_root)?;
                    None
                }
                Err(error) => return Err(error),
            };
            let lsp_settings = store.lsp_server_settings()?;
            Ok::<_, StoreError>((record, loaded, lsp_settings))
        })
        .await??;

        let (files, indexed_at_ms) = match loaded {
            Some(stored) => {
                if stored.index.root != root {
                    return Err(StoreError::Conversion(format!(
                        "stored index belongs to {} instead of {}",
                        stored.index.root.display(),
                        root.display()
                    ))
                    .into());
                }
                (Arc::new(stored.index), record.indexed_at_ms)
            }
            None => (Arc::new(empty_project(&root)), None),
        };
        let snapshot = ProjectFilesHandle::new(Arc::clone(&files));
        let lsp = new_lsp_manager(&root, &lsp_settings);
        let generation = self
            .inner
            .workspace_generation
            .fetch_add(1, Ordering::SeqCst)
            + 1;
        let active = ActiveProject {
            files,
            snapshot,
            include_excluded: record.include_excluded,
            user_excluded: record.user_excluded.into_iter().collect(),
            indexed_at_ms,
            lsp: Arc::clone(&lsp),
            lsp_settings,
            generation,
        };
        let data_dir = policy_data_dir(&self.inner);
        let policy = active.scan_policy(&data_dir);
        let summary = active.summary();
        let now = now_ms();

        let mut state = self.inner.state.lock().await;
        if state.session.is_some() {
            return Err(EngineError::SessionActive);
        }
        // Test runs/watches are project-scoped. Stop and reap them before the
        // validated replacement root is installed; a failed cleanup aborts the
        // switch before the active project or service state changes. Holding
        // the engine state lock across shutdown keeps a session from starting
        // between the check and the cleanup.
        self.shutdown_test_service().await?;
        let old_lsp = state.project.as_ref().map(|active| Arc::clone(&active.lsp));
        let (job, cache) = {
            let mut runtime = lock_index(&self.inner.index);
            let job = runtime.begin(true);
            let cache = new_scan_cache();
            runtime.cache = Some(Arc::clone(&cache));
            runtime.status = running_index_status(
                &root,
                &active.files,
                active.include_excluded,
                active.indexed_at_ms,
                now,
                None,
            );
            (job, cache)
        };
        self.inner.attachments.clear();
        self.inner.media.revoke_project(&root);
        self.inner.workspace.switch_project(generation);
        state.project = Some(active);
        self.inner.editor_lsp.bind_project(root.clone());
        let _ = self.inner.debug.stop();
        self.inner.terminals.close_all();
        self.inner.agent.cancel();
        drop(state);
        self.inner.test_service.bind_project(&root)?;
        if let Some(old_lsp) = old_lsp {
            retire_lsp_manager(old_lsp);
        }
        self.ensure_watcher().await;
        spawn_index_worker(Arc::clone(&self.inner), job, root, policy, cache, lsp);
        if let Err(error) = self.sync_story_export().await {
            eprintln!("engine: story export did not start: {error}");
        }
        Ok(summary)
    }

    pub async fn rebuild_index(&self) -> Result<(), EngineError> {
        let _commit = self.inner.commit_lock.lock().await;
        let mut state = self.inner.state.lock().await;
        let active = state.project.as_mut().ok_or(EngineError::ProjectNotOpen)?;
        let root = active.files.root.clone();
        let lsp = new_lsp_manager(&root, &active.lsp_settings);
        let old_lsp = std::mem::replace(&mut active.lsp, Arc::clone(&lsp));
        let policy = active.scan_policy(&policy_data_dir(&self.inner));
        let now = now_ms();
        let (job, cache) = {
            let mut runtime = lock_index(&self.inner.index);
            let watcher_error = runtime.status.watcher_error.clone();
            let job = runtime.begin(false);
            let cache = new_scan_cache();
            runtime.cache = Some(Arc::clone(&cache));
            runtime.status = running_index_status(
                &root,
                &active.files,
                active.include_excluded,
                active.indexed_at_ms,
                now,
                watcher_error,
            );
            (job, cache)
        };
        drop(state);
        retire_lsp_manager(old_lsp);
        self.ensure_watcher().await;
        spawn_index_worker(Arc::clone(&self.inner), job, root, policy, cache, lsp);
        Ok(())
    }

    pub async fn set_include_excluded(&self, include_excluded: bool) -> Result<(), EngineError> {
        let _commit = self.inner.commit_lock.lock().await;
        let mut state = self.inner.state.lock().await;
        let root = state
            .project
            .as_ref()
            .ok_or(EngineError::ProjectNotOpen)?
            .files
            .root
            .clone();
        let store = Arc::clone(&self.inner.store);
        let update_root = root.clone();
        tokio::task::spawn_blocking(move || {
            store.set_include_excluded(&update_root, include_excluded)
        })
        .await??;
        let active = state.project.as_mut().ok_or(EngineError::ProjectNotOpen)?;
        active.include_excluded = include_excluded;
        let lsp = new_lsp_manager(&root, &active.lsp_settings);
        let old_lsp = std::mem::replace(&mut active.lsp, Arc::clone(&lsp));
        let policy = active.scan_policy(&policy_data_dir(&self.inner));
        let now = now_ms();
        let (job, cache) = {
            let mut runtime = lock_index(&self.inner.index);
            let watcher_error = runtime.status.watcher_error.clone();
            let job = runtime.begin(false);
            let cache = new_scan_cache();
            runtime.cache = Some(Arc::clone(&cache));
            runtime.status = running_index_status(
                &root,
                &active.files,
                active.include_excluded,
                active.indexed_at_ms,
                now,
                watcher_error,
            );
            (job, cache)
        };
        drop(state);
        retire_lsp_manager(old_lsp);
        self.ensure_watcher().await;
        spawn_index_worker(Arc::clone(&self.inner), job, root, policy, cache, lsp);
        Ok(())
    }

    pub async fn editor_lsp_start(&self, server_id: String) -> Result<(), EngineError> {
        let (root, settings, service, store) = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            (
                active.files.root.clone(),
                active.lsp_settings.clone(),
                Arc::clone(&self.inner.editor_lsp),
                Arc::clone(&self.inner.store),
            )
        };
        let descriptor = descriptor(&server_id).ok_or_else(|| {
            EngineError::LanguageServer(format!("unknown language server id: {server_id}"))
        })?;
        let setting = settings
            .iter()
            .find(|setting| setting.server_id == server_id)
            .ok_or_else(|| EngineError::LanguageServer("server is not configured".to_owned()))?;
        if !setting.enabled {
            return Err(EngineError::LanguageServer(format!(
                "language server {server_id} is disabled"
            )));
        }
        let raw_command = setting
            .command
            .clone()
            .unwrap_or_else(|| descriptor.default_command.to_owned());
        let command = parse_command_line(&raw_command)
            .map_err(|error| EngineError::LanguageServer(error.to_string()))?;
        let fingerprint = lsp_command_fingerprint(&root, &command)?;
        let trust_store = Arc::clone(&store);
        let trust_root = root.clone();
        let trust_server = server_id.clone();
        let trust = tokio::task::spawn_blocking(move || {
            trust_store.lsp_project_trust(&trust_root, &trust_server)
        })
        .await
        .map_err(EngineError::Task)?
        .map_err(|error| EngineError::LanguageServer(error.to_string()))?;
        match trust {
            Some(trust)
                if trust.decision == LspTrustDecision::Granted
                    && trust.command_fingerprint == fingerprint => {}
            Some(trust) if trust.decision == LspTrustDecision::Declined => {
                return Err(EngineError::LanguageServer(format!(
                    "language server {server_id} approval was declined"
                )));
            }
            _ => {
                return Err(EngineError::LanguageServer(format!(
                    "approval required for language server {server_id}"
                )));
            }
        }
        tokio::task::spawn_blocking(move || service.start(server_id, command))
            .await
            .map_err(EngineError::Task)?
            .map_err(EngineError::LanguageServer)?;
        Ok(())
    }

    pub async fn editor_lsp_set_trust(
        &self,
        server_id: String,
        decision: LspTrustDecision,
    ) -> Result<(), EngineError> {
        let (root, settings, store) = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            (
                active.files.root.clone(),
                active.lsp_settings.clone(),
                Arc::clone(&self.inner.store),
            )
        };
        let descriptor = descriptor(&server_id).ok_or_else(|| {
            EngineError::LanguageServer(format!("unknown language server id: {server_id}"))
        })?;
        let setting = settings
            .iter()
            .find(|setting| setting.server_id == server_id)
            .ok_or_else(|| EngineError::LanguageServer("server is not configured".to_owned()))?;
        let raw_command = setting
            .command
            .clone()
            .unwrap_or_else(|| descriptor.default_command.to_owned());
        let command = parse_command_line(&raw_command)
            .map_err(|error| EngineError::LanguageServer(error.to_string()))?;
        let fingerprint = lsp_command_fingerprint(&root, &command)?;
        let project_setting = LspProjectServerSetting {
            project_root: root.to_string_lossy().into_owned(),
            server_id: server_id.clone(),
            enabled: setting.enabled,
            command: setting.command.clone(),
        };
        tokio::task::spawn_blocking(move || {
            store.set_lsp_project_server_setting(&project_setting)?;
            store.set_lsp_project_trust(&root, &server_id, decision, &fingerprint)
        })
        .await
        .map_err(EngineError::Task)?
        .map_err(|error| EngineError::LanguageServer(error.to_string()))?;
        Ok(())
    }

    pub async fn editor_lsp_send(
        &self,
        server_id: String,
        command: engine_languages::lsp::editor::EditorSessionCommand,
    ) -> Result<(), EngineError> {
        let service = Arc::clone(&self.inner.editor_lsp);
        tokio::task::spawn_blocking(move || service.send(&server_id, command))
            .await
            .map_err(EngineError::Task)?
            .map_err(EngineError::LanguageServer)?;
        Ok(())
    }

    pub async fn editor_lsp_stop(&self, server_id: String) -> Result<(), EngineError> {
        let service = Arc::clone(&self.inner.editor_lsp);
        tokio::task::spawn_blocking(move || service.stop(&server_id))
            .await
            .map_err(EngineError::Task)?;
        Ok(())
    }

    pub fn editor_lsp_diagnostics(
        &self,
        server_id: Option<String>,
    ) -> Vec<crate::editor_lsp::EditorLspDiagnosticSnapshot> {
        self.inner
            .editor_lsp
            .diagnostics_snapshot(server_id.as_deref())
    }

    pub fn editor_lsp_subscribe(&self) -> crate::editor_lsp::EditorLspSubscription {
        self.inner.editor_lsp.subscribe()
    }

    pub async fn language_servers(&self) -> Result<Vec<LanguageServerStatus>, EngineError> {
        let lsp = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            Arc::clone(&active.lsp)
        };
        Ok(lsp.statuses())
    }

    pub async fn set_language_server(
        &self,
        update: LanguageServerUpdate,
    ) -> Result<Vec<LanguageServerStatus>, EngineError> {
        if descriptor(&update.id).is_none() {
            return Err(EngineError::LanguageServer(format!(
                "unknown language server id: {}",
                update.id
            )));
        }
        let _commit = self.inner.commit_lock.lock().await;
        let root = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            active.files.root.clone()
        };
        let setting = LspServerSetting {
            server_id: update.id.clone(),
            enabled: update.enabled,
            command: update.command,
        };
        if !update.enabled {
            self.inner.editor_lsp.stop(&update.id);
        }
        let store = Arc::clone(&self.inner.store);
        let lsp_settings = tokio::task::spawn_blocking(move || {
            store.set_lsp_server_setting(&setting)?;
            store.lsp_server_settings()
        })
        .await??;

        let lsp = new_lsp_manager(&root, &lsp_settings);
        let mut state = self.inner.state.lock().await;
        let active = state.project.as_mut().ok_or(EngineError::ProjectNotOpen)?;
        active.lsp_settings = lsp_settings;
        let old_lsp = std::mem::replace(&mut active.lsp, Arc::clone(&lsp));
        let policy = active.scan_policy(&policy_data_dir(&self.inner));
        let now = now_ms();
        let (job, cache) = {
            let mut runtime = lock_index(&self.inner.index);
            let watcher_error = runtime.status.watcher_error.clone();
            let job = runtime.begin(false);
            let cache = new_scan_cache();
            runtime.cache = Some(Arc::clone(&cache));
            runtime.status = running_index_status(
                &root,
                &active.files,
                active.include_excluded,
                active.indexed_at_ms,
                now,
                watcher_error,
            );
            (job, cache)
        };
        drop(state);
        retire_lsp_manager(old_lsp);
        self.ensure_watcher().await;
        spawn_index_worker(
            Arc::clone(&self.inner),
            job,
            root,
            policy,
            cache,
            Arc::clone(&lsp),
        );
        Ok(lsp.statuses())
    }

    pub async fn delete_index(&self) -> Result<(), EngineError> {
        let _commit = self.inner.commit_lock.lock().await;
        let mut state = self.inner.state.lock().await;
        let root = state
            .project
            .as_ref()
            .ok_or(EngineError::ProjectNotOpen)?
            .files
            .root
            .clone();
        let previous_watcher = {
            let mut runtime = lock_index(&self.inner.index);
            if let Some(job) = runtime.running.take() {
                job.cancel.store(true, Ordering::SeqCst);
            }
            runtime.pending_watch = false;
            runtime.epoch = runtime.epoch.wrapping_add(1);
            runtime.cache = None;
            runtime.status.watcher_error = None;
            runtime.watcher.take()
        };
        drop(previous_watcher);
        let store = Arc::clone(&self.inner.store);
        let delete_root = root.clone();
        let deleted = tokio::task::spawn_blocking(move || {
            store.clear_search_index(&delete_root)?;
            store.delete_project_index(&delete_root)
        })
        .await;
        match deleted {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                let message = format!("could not delete the index: {error}");
                let mut runtime = lock_index(&self.inner.index);
                runtime.running = None;
                runtime.status.state = IndexRunState::Error;
                runtime.status.stage = None;
                runtime.status.finished_at_ms = Some(now_ms());
                runtime.status.error = Some(message);
                return Err(error.into());
            }
            Err(error) => {
                let message = format!("index delete task failed: {error}");
                let mut runtime = lock_index(&self.inner.index);
                runtime.running = None;
                runtime.status.state = IndexRunState::Error;
                runtime.status.stage = None;
                runtime.status.finished_at_ms = Some(now_ms());
                runtime.status.error = Some(message);
                return Err(EngineError::Task(error));
            }
        }
        let active = state.project.as_mut().ok_or(EngineError::ProjectNotOpen)?;
        let lsp = new_lsp_manager(&root, &active.lsp_settings);
        let old_lsp = std::mem::replace(&mut active.lsp, lsp);
        let empty = Arc::new(empty_project(&root));
        active.files = Arc::clone(&empty);
        active.snapshot.replace(empty);
        active.indexed_at_ms = None;
        let include_excluded = active.include_excluded;
        {
            let mut runtime = lock_index(&self.inner.index);
            runtime.running = None;
            runtime.status = IndexStatus {
                root: Some(root.to_string_lossy().into_owned()),
                state: IndexRunState::Idle,
                stage: None,
                completed: 0,
                total: 0,
                files: 0,
                ucm_nodes: 0,
                ucm_edges: 0,
                indexed_at_ms: None,
                started_at_ms: None,
                finished_at_ms: Some(now_ms()),
                error: None,
                watcher_error: None,
                include_excluded,
            };
        }
        drop(state);
        retire_lsp_manager(old_lsp);
        Ok(())
    }

    pub async fn structure_overview(&self) -> Result<StructureOverview, EngineError> {
        let files = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            Arc::clone(&active.files)
        };
        Ok(build_structure_overview(&files))
    }

    pub async fn file_outline(&self, path: &str) -> Result<Vec<UcmNode>, EngineError> {
        let files = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            Arc::clone(&active.files)
        };
        build_file_outline(&files, path)
    }

    pub async fn symbol_context(&self, node_id: &str) -> Result<SymbolContext, EngineError> {
        let files = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            Arc::clone(&active.files)
        };
        build_symbol_context(&files, node_id)
    }

    async fn ensure_watcher(&self) {
        let (root, epoch) = {
            let state = self.inner.state.lock().await;
            let Some(active) = state.project.as_ref() else {
                return;
            };
            let runtime = lock_index(&self.inner.index);
            if runtime.watcher.is_some() {
                return;
            }
            (active.files.root.clone(), runtime.epoch)
        };
        let data_dir = policy_data_dir(&self.inner);
        let weak = Arc::downgrade(&self.inner);
        let handle = tokio::runtime::Handle::current();
        let callback = move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            handle.spawn(async move {
                schedule_watch(inner, epoch).await;
            });
        };
        let watcher = ProjectWatcher::new(&root, &[data_dir], WATCHER_DEBOUNCE, callback);
        let mut runtime = lock_index(&self.inner.index);
        if runtime.epoch != epoch {
            return;
        }
        match watcher {
            Ok(watcher) => {
                if runtime.watcher.is_none() {
                    runtime.watcher = Some(watcher);
                    runtime.status.watcher_error = None;
                }
            }
            Err(error) => {
                if runtime.watcher.is_none() {
                    runtime.status.watcher_error = Some(error.to_string());
                }
            }
        }
    }

    fn detect_current(&self, root: &Path, files: &ProjectFiles) -> engine_launch::DetectionOutcome {
        let mut detection = detect_project(files, root);
        let adapter_plans = self
            .inner
            .adapters
            .plan_candidates(&DetectionContext { root, files });
        if adapter_plans.is_empty() {
            return detection;
        }
        let fingerprint = combined_detection_fingerprint(&detection.fingerprint, &adapter_plans);
        detection.candidates.extend(adapter_plans);
        for candidate in &mut detection.candidates {
            candidate.detected_fingerprint = Some(fingerprint.clone());
        }
        detection.fingerprint = fingerprint;
        detection
    }

    async fn run_plan_context(&self) -> Result<(PathBuf, Arc<ProjectFiles>), EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        Ok((active.files.root.clone(), Arc::clone(&active.files)))
    }

    fn load_saved_plan(&self, root: &Path) -> Result<Option<RunPlan>, EngineError> {
        let Some(json) = self.inner.store.load_run_plan(root)? else {
            return Ok(None);
        };
        let mut plan: RunPlan = serde_json::from_str(&json)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        if upgrade_legacy_manual_plan(&mut plan) {
            plan.updated_at_ms = now_ms();
            let json = serde_json::to_string(&plan)
                .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
            self.inner.store.save_run_plan(root, &json)?;
        }
        Ok(Some(plan))
    }

    pub async fn run_plan_view(&self) -> Result<RunPlanView, EngineError> {
        let (root, files) = self.run_plan_context().await?;
        let saved = self.load_saved_plan(&root)?;
        let detection = self.detect_current(&root, &files);
        let changed = saved.as_ref().is_some_and(|plan| {
            plan.detected_fingerprint
                .as_deref()
                .is_some_and(|fingerprint| fingerprint != detection.fingerprint)
        });
        let confirmation_required = saved
            .as_ref()
            .is_none_or(|plan| !plan_is_confirmed(plan) || changed);
        let diff = if changed {
            saved
                .as_ref()
                .and_then(|plan| {
                    select_diff_candidate(plan, &detection)
                        .map(|candidate| plan_diff(plan, candidate))
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(RunPlanView {
            saved,
            detected: Some(detection),
            changed,
            confirmation_required,
            diff,
        })
    }

    pub async fn save_run_plan(&self, mut plan: RunPlan) -> Result<RunPlanView, EngineError> {
        let (root, _) = self.run_plan_context().await?;
        validate_plan(&plan).map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        let previous = self.load_saved_plan(&root)?;
        let previous_fingerprint = previous.as_ref().map(plan_fingerprint);
        let new_fingerprint = plan_fingerprint(&plan);
        plan.schema_version = RUN_PLAN_SCHEMA_VERSION;
        plan.confirmed_fingerprint = previous
            .as_ref()
            .filter(|old| {
                plan_is_confirmed(old)
                    && previous_fingerprint.as_deref() == Some(new_fingerprint.as_str())
            })
            .map(|_| new_fingerprint);
        plan.updated_at_ms = now_ms();
        if plan.created_at_ms <= 0 {
            plan.created_at_ms = plan.updated_at_ms;
        }
        let json = serde_json::to_string(&plan)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        self.inner.store.save_run_plan(&root, &json)?;
        self.run_plan_view().await
    }

    pub async fn confirm_run_plan(&self) -> Result<RunPlanView, EngineError> {
        let (root, files) = self.run_plan_context().await?;
        let detection = self.detect_current(&root, &files);
        let mut plan = self
            .load_saved_plan(&root)?
            .ok_or(EngineError::RunPlanMissing)?;
        validate_plan(&plan).map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        if plan.detected_fingerprint.is_some() {
            // Confirmation is renewed against the detection the user just saw.
            plan.detected_fingerprint = Some(detection.fingerprint);
        }
        plan.confirmed_fingerprint = Some(plan_fingerprint(&plan));
        plan.updated_at_ms = now_ms();
        let json = serde_json::to_string(&plan)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        self.inner.store.save_run_plan(&root, &json)?;
        self.run_plan_view().await
    }

    pub async fn start_plan(&self) -> Result<SessionInfo, EngineError> {
        let mut state = self.inner.state.lock().await;
        if state.session.is_some() {
            return Err(EngineError::SessionActive);
        }
        let (project_root, snapshot, files) = state
            .project
            .as_ref()
            .map(|active| {
                (
                    active.files.root.clone(),
                    active.snapshot.clone(),
                    Arc::clone(&active.files),
                )
            })
            .ok_or(EngineError::ProjectNotOpen)?;
        let plan = self
            .load_saved_plan(&project_root)?
            .ok_or(EngineError::RunPlanMissing)?;
        if !plan_is_confirmed(&plan) {
            return Err(EngineError::RunPlanUnconfirmed);
        }
        if plan.detected_fingerprint.is_some() {
            let detection = self.detect_current(&project_root, &files);
            if plan.detected_fingerprint.as_deref() != Some(detection.fingerprint.as_str()) {
                return Err(EngineError::RunPlanChanged);
            }
        }
        validate_plan(&plan).map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        self.start_session(&mut state, plan, project_root, snapshot, files)
            .await?;
        drop(state);
        self.session_status()
            .await?
            .ok_or(EngineError::SessionNotActive)
    }

    pub async fn start_manual(&self, request: ManualStart) -> Result<SessionInfo, EngineError> {
        let mut state = self.inner.state.lock().await;
        if state.session.is_some() {
            return Err(EngineError::SessionActive);
        }
        let (project_root, snapshot, files) = state
            .project
            .as_ref()
            .map(|active| {
                (
                    active.files.root.clone(),
                    active.snapshot.clone(),
                    std::sync::Arc::clone(&active.files),
                )
            })
            .ok_or(EngineError::ProjectNotOpen)?;
        if request.port == 0 {
            return Err(EngineError::InvalidPort);
        }
        let plan = manual_plan(request.program, request.args, request.port, now_ms());
        let json = serde_json::to_string(&plan)
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        self.inner.store.save_run_plan(&project_root, &json)?;
        self.start_session(&mut state, plan, project_root, snapshot, files)
            .await?;
        drop(state);
        self.session_status()
            .await?
            .ok_or(EngineError::SessionNotActive)
    }

    async fn start_session(
        &self,
        state: &mut EngineState,
        plan: RunPlan,
        project_root: PathBuf,
        snapshot: ProjectFilesHandle,
        files: std::sync::Arc<engine_code::ProjectFiles>,
    ) -> Result<(), EngineError> {
        let session_id = SessionId::generate();
        let ingest_token = Uuid::new_v4().simple().to_string();
        let recorder_token = Uuid::new_v4().simple().to_string();
        let values_mode = Arc::new(AtomicBool::new(false));
        let fetcher = ReqwestFetcher::new()?;
        let browser_scripts = self
            .inner
            .adapters
            .browser_scripts(&DetectionContext {
                root: &project_root,
                files: &files,
            })
            .into_iter()
            .map(|script| PreviewScript {
                id: script.id,
                version: script.version,
                source: script.source.to_owned(),
            })
            .collect();
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let gateway = start_gateway(
            GatewayConfig {
                ingest_token: ingest_token.clone(),
                recorder_token: recorder_token.clone(),
                preview_target: "http://127.0.0.1:1".to_owned(),
                values_mode: Arc::clone(&values_mode),
                adapter_scripts: browser_scripts,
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
        let resolver = SourceMapResolver::with_handle(preview_origin, snapshot.clone(), fetcher);
        let assembler = ActionAssembler::with_values_mode(
            Arc::clone(&self.inner.store),
            session_id.clone(),
            Arc::clone(&values_mode),
        )
        .with_mapping(Arc::clone(&self.inner.adapters), snapshot.clone());
        let agents = Arc::new(StdMutex::new(Vec::new()));
        let pipeline = tokio::spawn(run_pipeline(
            rx,
            snapshot,
            resolver,
            assembler,
            Arc::clone(&agents),
            Arc::clone(&self.inner.adapters),
        ));

        let extra_env = BTreeMap::from([
            ("ENGINE_SESSION_ID".to_owned(), session_id.to_string()),
            (
                "ENGINE_OTLP_ENDPOINT".to_owned(),
                format!("{ingest_url}/v1/traces"),
            ),
            ("ENGINE_OTLP_TOKEN".to_owned(), ingest_token.clone()),
            (
                "ENGINE_OTLP_GRPC_ENDPOINT".to_owned(),
                gateway.otlp_grpc_url.clone(),
            ),
            (
                "ENGINE_AGENT_ENDPOINT".to_owned(),
                format!("{ingest_url}/v1/agent/hello"),
            ),
            ("ENGINE_AGENT_TOKEN".to_owned(), ingest_token.clone()),
        ]);
        let session_extra_env = extra_env.clone();
        let mut runtime_plan = plan.clone();
        if let Some(switch) = self.node_tracing_switch() {
            switch.store(
                self.node_tracing_setting(&project_root)?,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        if let Some(switch) = self.python_tracing_switch() {
            switch.store(
                self.python_tracing_setting(&project_root)?,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
        let instrument_report = self.inner.adapters.instrument(
            &mut runtime_plan,
            &InstrumentContext {
                project_root: &project_root,
                session_id: &session_id,
                gateway: GatewayEndpoints {
                    otlp_http_endpoint: format!("{ingest_url}/v1/traces"),
                    otlp_grpc_endpoint: gateway.otlp_grpc_url.clone(),
                    ingest_token: ingest_token.clone(),
                    agent_endpoint: format!("{ingest_url}/v1/agent/hello"),
                },
            },
        );
        for error in &instrument_report.errors {
            eprintln!("engine: adapter instrumentation skipped: {error}");
        }
        let plan_for_start = runtime_plan;
        let root_for_start = project_root.clone();
        let data_dir = self.inner.data_dir.clone();
        let session_for_start = session_id.clone();
        #[cfg(unix)]
        let daemon_client = self
            .inner
            .daemon
            .lock()
            .ok()
            .and_then(|daemon| daemon.clone());

        let started: Result<SessionSupervisor, EngineError> = {
            #[cfg(unix)]
            if let Some(client) = daemon_client {
                let request_client = client.clone();
                let plan_for_start = plan_for_start.clone();
                let root_for_start = root_for_start.clone();
                let session_for_start = session_for_start.clone();
                let extra_env_for_start = extra_env.clone();
                let session_id_for_response = session_for_start.clone();
                tokio::task::spawn_blocking(move || {
                    request_client.request(
                        "startRunSession",
                        Some(serde_json::json!({
                            "plan": plan_for_start,
                            "root": root_for_start,
                            "sessionId": session_for_start.to_string(),
                            "extraEnv": extra_env_for_start,
                        })),
                    )
                })
                .await
                .map_err(EngineError::Task)
                .and_then(|response| {
                    let response = response?;
                    if !response.ok {
                        return Err(EngineError::Daemon(
                            response
                                .error
                                .unwrap_or_else(|| "daemon session start failed".into()),
                        ));
                    }
                    let preview_target = response
                        .result
                        .get("previewTarget")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    let preview_target =
                        serde_json::from_value::<Option<(u16, String)>>(preview_target)
                            .unwrap_or(None);
                    Ok(SessionSupervisor::Daemon {
                        client,
                        session_id: session_id_for_response,
                        preview_target,
                    })
                })
            } else {
                tokio::task::spawn_blocking(move || {
                    SupervisedSession::start(
                        &plan_for_start,
                        &root_for_start,
                        &session_for_start,
                        &data_dir,
                        extra_env,
                    )
                })
                .await
                .map_err(EngineError::Task)
                .and_then(|result| {
                    result
                        .map(SessionSupervisor::Local)
                        .map_err(EngineError::Launch)
                })
            }
            #[cfg(not(unix))]
            {
                tokio::task::spawn_blocking(move || {
                    SupervisedSession::start(
                        &plan_for_start,
                        &root_for_start,
                        &session_for_start,
                        &data_dir,
                        extra_env,
                    )
                })
                .await
                .map_err(EngineError::Task)
                .and_then(|result| {
                    result
                        .map(SessionSupervisor::Local)
                        .map_err(EngineError::Launch)
                })
            }
        };
        let mut supervisor = match started {
            Ok(supervisor) => supervisor,
            Err(error) => {
                if let Err(shutdown_error) = gateway.shutdown().await {
                    eprintln!(
                        "engine: gateway shutdown after failed plan start failed: {shutdown_error}"
                    );
                }
                if let Err(pipeline_error) = finish_pipeline(pipeline).await {
                    eprintln!(
                        "engine: pipeline shutdown after failed plan start failed: {pipeline_error}"
                    );
                }
                return Err(error);
            }
        };

        let preview_target = supervisor.preview_target();
        if let Some((port, _path)) = &preview_target
            && let Err(error) = gateway.set_preview_target(&format!("http://127.0.0.1:{port}"))
        {
            let _ = tokio::task::spawn_blocking(move || supervisor.stop(PROCESS_STOP_GRACE)).await;
            if let Err(shutdown_error) = gateway.shutdown().await {
                eprintln!(
                    "engine: gateway shutdown after preview target failure failed: {shutdown_error}"
                );
            }
            if let Err(pipeline_error) = finish_pipeline(pipeline).await {
                eprintln!(
                    "engine: pipeline shutdown after preview target failure failed: {pipeline_error}"
                );
            }
            return Err(EngineError::Gateway(error));
        }

        let fingerprint = plan_fingerprint(&plan);
        let preview_path = preview_target.map(|(_, path)| path);
        let started_at_ms = now_ms();
        let session_text = session_id.to_string();
        let plan_json = serde_json::to_string(&plan_without_session_secrets(&plan))
            .map_err(|error| EngineError::RunPlanInvalid(error.to_string()))?;
        let record = RunSessionRecord {
            session_id: session_text.clone(),
            project_root: project_root.to_string_lossy().into_owned(),
            plan_json,
            state: RUN_SESSION_RUNNING.to_owned(),
            started_at_ms,
            finished_at_ms: None,
            error: None,
        };
        if let Err(error) = self.inner.store.save_run_session(&record) {
            let _ = tokio::task::spawn_blocking(move || supervisor.stop(PROCESS_STOP_GRACE)).await;
            if let Err(shutdown_error) = gateway.shutdown().await {
                eprintln!(
                    "engine: gateway shutdown after session history failure failed: {shutdown_error}"
                );
            }
            if let Err(pipeline_error) = finish_pipeline(pipeline).await {
                eprintln!(
                    "engine: pipeline shutdown after session history failure failed: {pipeline_error}"
                );
            }
            return Err(EngineError::Store(error));
        }

        state.session = Some(ActiveSession {
            session_id,
            agents,
            plan_fingerprint: fingerprint,
            supervisor,
            gateway,
            pipeline,
            preview_url,
            preview_path,
            ingest_url,
            extra_env: session_extra_env,
            values_mode,
            #[cfg(test)]
            ingest_token,
            #[cfg(test)]
            recorder_token,
        });
        Ok(())
    }

    pub async fn session_status(&self) -> Result<Option<SessionInfo>, EngineError> {
        let snapshot = {
            let mut state = self.inner.state.lock().await;
            let Some(session) = state.session.as_mut() else {
                return Ok(None);
            };
            SessionSnapshot {
                session_id: session.session_id.clone(),
                preview_url: session.preview_url.clone(),
                preview_path: session.preview_path.clone(),
                ingest_url: session.ingest_url.clone(),
                plan_fingerprint: session.plan_fingerprint.clone(),
                nodes: session
                    .supervisor
                    .refresh()
                    .into_iter()
                    .map(SessionNodeInfo::from)
                    .collect(),
                prep_logs: session
                    .supervisor
                    .prep_logs()
                    .into_iter()
                    .map(|line| redact_text(&line).0)
                    .collect(),
                recorder_injection: session.gateway.recorder_injection(),
            }
        };
        let capabilities = self.capabilities().await;
        Ok(Some(SessionInfo {
            session_id: snapshot.session_id,
            preview_url: snapshot.preview_url,
            preview_path: snapshot.preview_path,
            ingest_url: snapshot.ingest_url,
            state: RunSessionState::Running,
            plan_fingerprint: snapshot.plan_fingerprint,
            nodes: snapshot.nodes,
            prep_logs: snapshot.prep_logs,
            capabilities,
            recorder_injection: snapshot.recorder_injection,
            values_mode: self
                .inner
                .state
                .lock()
                .await
                .session
                .as_ref()
                .is_some_and(|session| session.values_mode.load(Ordering::SeqCst)),
        }))
    }

    pub async fn capabilities(&self) -> Capabilities {
        let (project_open, project_root, project_files, lsp_statuses, session_data) = {
            let state = self.inner.state.lock().await;
            let project_open = state.project.is_some();
            let project_root = state
                .project
                .as_ref()
                .map(|active| active.files.root.clone());
            let project_files = state
                .project
                .as_ref()
                .map(|active| Arc::clone(&active.files));
            let lsp_statuses = state
                .project
                .as_ref()
                .map(|active| active.lsp.statuses())
                .unwrap_or_default();
            let session_data = state.session.as_ref().map(|session| {
                let agents = session
                    .agents
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                SessionCapabilityData {
                    has_preview: session.preview_path.is_some(),
                    recorder: session.gateway.recorder_injection(),
                    has_session: true,
                    agents,
                }
            });
            (
                project_open,
                project_root,
                project_files,
                lsp_statuses,
                session_data,
            )
        };
        let active_agents = session_data
            .as_ref()
            .map(|data| data.agents.clone())
            .unwrap_or_default();
        let browser_adapters = match (project_root.as_deref(), project_files.as_deref()) {
            (Some(root), Some(files)) => self
                .inner
                .adapters
                .browser_capabilities(&DetectionContext { root, files }),
            _ => Vec::new(),
        };
        let mut runtime_adapters = self
            .inner
            .adapters
            .runtime_capabilities(&CapabilityContext {
                root: project_root.as_deref(),
                files: project_files.as_deref(),
                active_agents: &active_agents,
            });
        if runtime_adapters.is_empty() {
            runtime_adapters.push(RuntimeCapability::unavailable(
                "none",
                "no runtime adapter is registered",
            ));
        }

        let index = self.index_status();
        let reading = if !project_open {
            ReadingCapability {
                state: "unavailable".to_owned(),
                reason: Some("no project open".to_owned()),
                files: 0,
                ucm_nodes: 0,
                ucm_edges: 0,
            }
        } else {
            let (state, reason) = match index.state {
                IndexRunState::Ready => ("ready", None),
                IndexRunState::Running => ("indexing", None),
                IndexRunState::Error => (
                    "unavailable",
                    Some(
                        index
                            .error
                            .clone()
                            .unwrap_or_else(|| "index failed".to_owned()),
                    ),
                ),
                IndexRunState::Cancelled => ("unavailable", Some("index was cancelled".to_owned())),
                IndexRunState::Idle => {
                    ("unavailable", Some("index has not started yet".to_owned()))
                }
            };
            ReadingCapability {
                state: state.to_owned(),
                reason,
                files: index.files,
                ucm_nodes: index.ucm_nodes,
                ucm_edges: index.ucm_edges,
            }
        };

        let search = if !project_open {
            SearchCapability {
                state: "unavailable".to_owned(),
                reason: Some("no project open".to_owned()),
                chunks: 0,
                embedded_chunks: 0,
                model_state: "missing".to_owned(),
                model_loaded: false,
            }
        } else {
            match self.search_status().await {
                Ok(status) => {
                    let model_state = serde_json::to_value(status.model.state)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .unwrap_or_else(|| "unknown".to_owned());
                    let semantic_ready = status.indexed
                        && status.model.state == ModelAssetState::Ready
                        && status.embedded_chunks >= status.chunks;
                    let (state, reason) = if !status.indexed {
                        (
                            "unavailable",
                            Some("search index has not been built yet".to_owned()),
                        )
                    } else if semantic_ready {
                        ("available", Some("BM25 and semantic search".to_owned()))
                    } else {
                        (
                            "lexical_only",
                            Some(format!(
                                "semantic model is {}; BM25 remains available",
                                model_state
                            )),
                        )
                    };
                    SearchCapability {
                        state: state.to_owned(),
                        reason,
                        chunks: status.chunks,
                        embedded_chunks: status.embedded_chunks,
                        model_state,
                        model_loaded: status.model_loaded,
                    }
                }
                Err(error) => SearchCapability {
                    state: "unavailable".to_owned(),
                    reason: Some(error.to_string()),
                    chunks: 0,
                    embedded_chunks: 0,
                    model_state: "missing".to_owned(),
                    model_loaded: false,
                },
            }
        };

        let language_servers = if !project_open {
            LanguageServersCapability {
                state: "unavailable".to_owned(),
                reason: Some("no project open".to_owned()),
                enabled: 0,
                ready: 0,
                total: 0,
            }
        } else {
            let total = lsp_statuses.len();
            let enabled = lsp_statuses.iter().filter(|server| server.enabled).count();
            let ready = lsp_statuses
                .iter()
                .filter(|server| server.enabled && server.state == LanguageServerState::Ready)
                .count();
            let (state, reason) = if total == 0 {
                (
                    "unavailable",
                    Some("no language servers are available".to_owned()),
                )
            } else if ready > 0 {
                (
                    "available",
                    Some(format!("{ready} language server(s) ready")),
                )
            } else if enabled > 0 {
                (
                    "degraded",
                    Some(
                        "enabled language servers are not ready; syntax fallback is active"
                            .to_owned(),
                    ),
                )
            } else {
                (
                    "syntax_only",
                    Some("no language servers enabled; grammar/text facts only".to_owned()),
                )
            };
            LanguageServersCapability {
                state: state.to_owned(),
                reason,
                enabled,
                ready,
                total,
            }
        };

        let launch = if !project_open {
            Capability::unavailable("no project open")
        } else {
            match self.run_plan_view().await {
                Ok(view) => {
                    if let Some(plan) = view.saved {
                        let state = match plan.source {
                            engine_launch::PlanSource::Manual => "manual",
                            engine_launch::PlanSource::GenericLauncher
                            | engine_launch::PlanSource::Compose
                            | engine_launch::PlanSource::Adapter => "detected",
                        };
                        Capability::state(
                            state,
                            Some(if plan_is_confirmed(&plan) {
                                "saved plan is confirmed".to_owned()
                            } else {
                                "saved plan awaits confirmation".to_owned()
                            }),
                        )
                    } else if view
                        .detected
                        .as_ref()
                        .is_some_and(|detected| !detected.candidates.is_empty())
                    {
                        Capability::state(
                            "detected",
                            Some("detected commands await review and confirmation".to_owned()),
                        )
                    } else {
                        Capability::unavailable("no runnable commands were detected")
                    }
                }
                Err(error) => Capability::unavailable(error.to_string()),
            }
        };

        let has_session = session_data.as_ref().is_some_and(|data| data.has_session);
        let has_preview = session_data.as_ref().is_some_and(|data| data.has_preview);
        let recorder_injection = session_data.as_ref().and_then(|data| data.recorder);
        let preview = if has_session && has_preview {
            Capability::available("loopback preview proxy")
        } else if has_session {
            Capability::unavailable("the plan has no preview target")
        } else {
            Capability::unavailable("no active session")
        };
        let recorder = recorder_capability(has_session, has_preview, recorder_injection);
        let otlp = if has_session {
            Capability::available("loopback OTLP JSON/protobuf and gRPC endpoints")
        } else {
            Capability::unavailable("no active session")
        };
        let correlation = if has_session {
            Capability::available("OTLP/HTTP and browser evidence")
        } else {
            Capability::unavailable("no active session")
        };

        Capabilities {
            reading,
            search,
            language_servers,
            launch,
            preview,
            recorder,
            external_fallback: has_session,
            otlp,
            runtime_adapters,
            browser_adapters,
            agents: active_agents,
            correlation,
            ai: {
                let providers = self.inner.ai.provider_count();
                if providers == 0 {
                    Capability::state(
                        "not_configured",
                        Some("no AI provider is configured; add one in AI settings".to_owned()),
                    )
                } else {
                    Capability::available(format!(
                        "{providers} AI provider{} configured",
                        if providers == 1 { "" } else { "s" }
                    ))
                }
            },
        }
    }

    pub async fn restart_node(&self, node_id: &str) -> Result<(), EngineError> {
        let mut state = self.inner.state.lock().await;
        let session = state
            .session
            .as_mut()
            .ok_or(EngineError::SessionNotActive)?;
        session.supervisor.restart_node(node_id)?;
        Ok(())
    }

    pub async fn session_logs(&self, node_id: &str) -> Result<Vec<String>, EngineError> {
        let state = self.inner.state.lock().await;
        let session = state
            .session
            .as_ref()
            .ok_or(EngineError::SessionNotActive)?;
        Ok(session.supervisor.logs(node_id))
    }

    /// Run a user-typed terminal command with the active session environment
    /// and record it as a command/process Action. Program and arguments stay
    /// separate all the way to `Command::new`, so no shell parses user input.
    pub async fn run_terminal_command(
        &self,
        request: TerminalCommand,
    ) -> Result<TerminalResult, EngineError> {
        let program = request.program.trim().to_owned();
        if program.is_empty() {
            return Err(EngineError::InvalidTerminalCommand(
                "program must not be empty".to_owned(),
            ));
        }
        let (session_id, project_root, extra_env, data_dir) = {
            let state = self.inner.state.lock().await;
            let session = state
                .session
                .as_ref()
                .ok_or(EngineError::SessionNotActive)?;
            let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            (
                session.session_id.clone(),
                project.files.root.clone(),
                session.extra_env.clone(),
                self.inner.data_dir.clone(),
            )
        };
        let display = if request.args.is_empty() {
            program.clone()
        } else {
            format!("{} {}", program, request.args.join(" "))
        };
        let redacted_display = redact_text(&display).0;
        let redacted_program = redact_text(&program).0;
        let redacted_args = request
            .args
            .iter()
            .map(|argument| redact_text(argument).0)
            .collect::<Vec<_>>();
        let trace_string = Uuid::new_v4().simple().to_string();
        let trace_id = TraceId::parse(&trace_string)
            .map_err(|error| EngineError::InvalidTerminalCommand(error.to_string()))?;
        let root_span_id = SpanId::parse(&trace_string[..16])
            .map_err(|error| EngineError::InvalidTerminalCommand(error.to_string()))?;
        let started_at_ms = now_ms();
        let spec = ProcessSpec {
            program: program.clone(),
            args: request.args.clone(),
            cwd: project_root,
            env: extra_env,
        };
        let data = data_dir.clone();
        let session_for_process = session_id.clone();
        let node_id = format!("terminal-{}", root_span_id.0);
        let outcome = tokio::task::spawn_blocking(move || {
            let mut process =
                match start_node_process(&spec, &session_for_process, Some(&node_id), &data) {
                    Ok(process) => process,
                    Err(error) => {
                        return TerminalOutcome {
                            exit_code: None,
                            output: Vec::new(),
                            error: Some(error.to_string()),
                        };
                    }
                };
            let started = Instant::now();
            loop {
                match process.is_running() {
                    Ok(true) if started.elapsed() >= TERMINAL_COMMAND_TIMEOUT => {
                        let _ = process.stop(Duration::from_millis(500));
                        return TerminalOutcome {
                            exit_code: None,
                            output: process.logs(),
                            error: Some(format!(
                                "terminal command timed out after {} seconds",
                                TERMINAL_COMMAND_TIMEOUT.as_secs()
                            )),
                        };
                    }
                    Ok(true) => thread::sleep(Duration::from_millis(20)),
                    Ok(false) => break,
                    Err(error) => {
                        let _ = process.stop(Duration::from_millis(200));
                        return TerminalOutcome {
                            exit_code: None,
                            output: process.logs(),
                            error: Some(error.to_string()),
                        };
                    }
                }
            }
            let exit_code = process.exit_code().ok().flatten();
            let _ = process.stop(Duration::from_millis(500));
            let output = process.logs();
            TerminalOutcome {
                exit_code,
                output,
                error: if exit_code == Some(0) {
                    None
                } else {
                    Some(format!("process exited with status {exit_code:?}"))
                },
            }
        })
        .await
        .map_err(EngineError::Task)?;
        let ended_at_ms = now_ms();
        let duration_ms = u64::try_from((ended_at_ms - started_at_ms).max(0)).unwrap_or_default();
        let success = outcome.error.is_none() && outcome.exit_code == Some(0);
        let action_id = ActionId::generate();
        let mut action = Action {
            id: action_id.clone(),
            session_id,
            kind: ActionKind::Command,
            label: format!("Terminal: {redacted_display}"),
            trigger: Some(redacted_display.clone()),
            root_trace_ids: vec![trace_id.clone()],
            started_at_ms,
            ended_at_ms: Some(ended_at_ms),
            duration_ms: Some(duration_ms),
            status: if success {
                ActionStatus::Completed
            } else {
                ActionStatus::Failed
            },
            source_refs: Vec::new(),
            root_provenance: Some(ActionProvenance {
                source: ActionSource::Command,
                adapter: None,
            }),
        };
        let mut step = Step {
            id: root_span_id,
            trace_id,
            action_id: Some(action_id.clone()),
            parent_id: None,
            kind: StepKind::Process,
            stage: Stage::Process,
            name: format!("Run {}", redacted_display),
            service: None,
            status: if success {
                StepStatus::Ok
            } else {
                StepStatus::Error
            },
            error: outcome.error.clone(),
            started_at_ms,
            duration_ms,
            attributes: serde_json::json!({
                "engine.terminal": true,
                "process.command": redacted_program,
                "process.args": redacted_args,
                "process.exit_code": outcome.exit_code,
                "process.output": outcome.output.join("\n"),
            }),
            source: None,
            source_resolution: SourceResolution::Unknown,
            call_site: None,
            frames: Vec::new(),
            links: Vec::new(),
            language: None,
            process_id: None,
            adapter: None,
            raw_evidence: Some(RawEvidence::bounded(
                "engine",
                now_ms(),
                serde_json::json!({
                    "type": "terminal_command",
                    "program": redacted_program,
                    "args": redacted_args,
                    "exitCode": outcome.exit_code,
                    "output": outcome.output,
                }),
            )),
            values: Vec::new(),
        };
        redact_action(&mut action);
        redact_step_evidence(&mut step);
        self.inner.store.insert_action(&action)?;
        self.inner.store.insert_step(&step)?;
        Ok(TerminalResult {
            action_id,
            exit_code: outcome.exit_code,
            output: outcome
                .output
                .iter()
                .map(|line| redact_text(line).0)
                .collect(),
            duration_ms,
            status: action.status,
            error: outcome.error,
        })
    }

    pub async fn read_payload(&self, hash: &str) -> Result<Option<Payload>, EngineError> {
        if hash.len() != 64
            || !hash
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Ok(None);
        }
        Ok(self.inner.store.load_payload(hash)?)
    }

    pub async fn set_values_mode(&self, enabled: bool) -> Result<SessionInfo, EngineError> {
        {
            let state = self.inner.state.lock().await;
            let session = state
                .session
                .as_ref()
                .ok_or(EngineError::SessionNotActive)?;
            session.values_mode.store(enabled, Ordering::SeqCst);
        }
        self.session_status()
            .await?
            .ok_or(EngineError::SessionNotActive)
    }

    pub async fn stop_session(&self) -> Result<(), EngineError> {
        let mut state = self.inner.state.lock().await;
        let Some(session) = state.session.take() else {
            return Ok(());
        };
        let ActiveSession {
            session_id,
            mut supervisor,
            gateway,
            pipeline,
            ..
        } = session;
        let data_dir = self.inner.data_dir.clone();
        let mut first_error = None;

        match tokio::task::spawn_blocking(move || supervisor.stop(PROCESS_STOP_GRACE)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                eprintln!("engine: session {session_id} supervisor stop failed: {error}");
                first_error = Some(EngineError::Launch(error));
            }
            Err(error) => {
                eprintln!("engine: session {session_id} supervisor stop task failed: {error}");
                first_error = Some(EngineError::Task(error));
            }
        }

        // A terminal command is not a supervised plan node. Its session
        // record is still Engine-owned; clean any verified records that
        // remain after the supervisor has stopped its own nodes.
        let cleanup_session = session_id.clone();
        match tokio::task::spawn_blocking(move || {
            cleanup_stale_session(&data_dir, &cleanup_session)
        })
        .await
        {
            Ok(report) => {
                if !report.removed.is_empty() {
                    eprintln!(
                        "engine: cleaned {} session-owned record(s) after stop",
                        report.removed.len()
                    );
                }
            }
            Err(error) => {
                eprintln!("engine: post-stop session-record cleanup task failed: {error}");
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

        let history_state = if first_error.is_some() {
            RUN_SESSION_FAILED
        } else {
            RUN_SESSION_STOPPED
        };
        let history_error = first_error.as_ref().map(ToString::to_string);
        if let Err(error) = self.inner.store.finish_run_session(
            &session_id.to_string(),
            history_state,
            now_ms(),
            history_error.as_deref(),
        ) {
            eprintln!("engine: session {session_id} history update failed: {error}");
        }

        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Hold the project-switch serialization lock while an agent tool or
    /// restore acts on the project it started with. Project switches acquire
    /// the same lock, so a file operation cannot silently resolve against the
    /// newly opened project after the session was pinned to another root.
    pub(crate) async fn agent_project_guard<'a>(
        &'a self,
        expected_root: &Path,
    ) -> Result<tokio::sync::MutexGuard<'a, ()>, EngineError> {
        let guard = self.inner.commit_lock.lock().await;
        let current = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .map(|project| project.files.root.clone())
        };
        let Some(current) = current else {
            return Err(EngineError::Agent(
                "the active project changed while the agent was working; the tool call was refused"
                    .to_owned(),
            ));
        };
        if current != expected_root && !self.workspace_is_registered(&current, expected_root) {
            return Err(EngineError::Agent(
                "the active project changed while the agent was working; the tool call was refused"
                    .to_owned(),
            ));
        }
        Ok(guard)
    }

    /// Open an interactive shell in the active project. The event callback is
    /// called from the terminal reader thread until the shell exits or the
    /// terminal is closed. A terminal does not require a running session.
    pub async fn open_terminal<F>(
        &self,
        request: TerminalOpenRequest,
        on_event: F,
    ) -> Result<TerminalInfo, EngineError>
    where
        F: Fn(TerminalEvent) + Send + 'static,
    {
        let state = self.inner.state.lock().await;
        let root = state
            .project
            .as_ref()
            .ok_or(EngineError::ProjectNotOpen)?
            .files
            .root
            .clone();
        self.inner
            .terminals
            .open(&root, &self.inner.data_dir, request, on_event)
    }

    pub async fn write_terminal(&self, terminal_id: &str, data: &str) -> Result<(), EngineError> {
        self.inner.terminals.write(terminal_id, data)
    }

    pub async fn resize_terminal(
        &self,
        terminal_id: &str,
        cols: u16,
        rows: u16,
    ) -> Result<(), EngineError> {
        self.inner.terminals.resize(terminal_id, cols, rows)
    }

    pub async fn close_terminal(&self, terminal_id: &str) -> Result<(), EngineError> {
        self.inner.terminals.close(terminal_id)
    }

    pub fn close_all_terminals(&self) {
        self.inner.terminals.close_all();
    }

    pub fn actions(&self) -> Result<Vec<Action>, EngineError> {
        Ok(self.inner.store.list_actions()?)
    }

    /// Evidence captured while the currently open project was active. With no
    /// project open there is no project evidence to show, even if older data
    /// remains in the store.
    pub async fn project_actions(&self) -> Result<Vec<Action>, EngineError> {
        let project_root = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .map(|project| project.files.root.clone())
        };
        let Some(project_root) = project_root else {
            return Ok(Vec::new());
        };
        Ok(self.inner.store.list_actions_for_project(&project_root)?)
    }

    pub fn story(&self, action_id: &ActionId) -> Result<Option<Story>, EngineError> {
        let Some(action) = self.inner.store.get_action(action_id)? else {
            return Ok(None);
        };
        let steps = self.inner.store.steps_for_action(action_id)?;
        Ok(Some(build_story(&action, &steps)))
    }

    /// Story for the UI, with static source fallback for browser evidence that
    /// has no runtime frames or React fiber data.
    pub async fn story_with_source_fallback(
        &self,
        action_id: &ActionId,
    ) -> Result<Option<Story>, EngineError> {
        let Some(action) = self.inner.store.get_action(action_id)? else {
            return Ok(None);
        };
        let steps = self.inner.store.steps_for_action(action_id)?;
        let mut story = build_story(&action, &steps);
        let project = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .map(|project| Arc::clone(&project.files))
        };
        if let Some(project) = project {
            crate::source_fallback::enrich_story_sources(&mut story, &project, &self.inner.store);
        }
        Ok(Some(story))
    }

    /// Queries that ran many times in one Story. Empty for an unknown action.
    pub async fn repeated_queries(
        &self,
        action_id: &ActionId,
    ) -> Result<Vec<RepeatedQuery>, EngineError> {
        Ok(self
            .story_with_source_fallback(action_id)
            .await?
            .as_ref()
            .map(engine_evidence::repeated_queries)
            .unwrap_or_default())
    }

    /// Compare two Stories. `None` when either is no longer stored.
    pub async fn compare_stories(
        &self,
        before: &ActionId,
        after: &ActionId,
    ) -> Result<Option<StoryComparison>, EngineError> {
        let before = self.story_with_source_fallback(before).await?;
        let after = self.story_with_source_fallback(after).await?;
        Ok(before
            .zip(after)
            .map(|(before, after)| engine_evidence::compare_stories(&before, &after)))
    }

    pub async fn cancel_index(&self) -> Result<(), EngineError> {
        let _commit = self.inner.commit_lock.lock().await;
        let mut runtime = lock_index(&self.inner.index);
        let Some(job) = runtime.running.take() else {
            return Ok(());
        };
        job.cancel.store(true, Ordering::SeqCst);
        runtime.pending_watch = false;
        runtime.status.state = IndexRunState::Cancelled;
        runtime.status.stage = None;
        runtime.status.finished_at_ms = Some(now_ms());
        runtime.status.error = None;
        Ok(())
    }

    pub fn index_status(&self) -> IndexStatus {
        lock_index(&self.inner.index).status.clone()
    }

    pub async fn index_report(&self) -> Result<IndexReport, EngineError> {
        let (files, include_excluded, indexed_at_ms, root, policy) = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            (
                Arc::clone(&active.files),
                active.include_excluded,
                active.indexed_at_ms,
                active.files.root.clone(),
                active.scan_policy(&self.inner.data_dir),
            )
        };
        let directories = tokio::task::spawn_blocking(move || {
            engine_code::list_project_directories(&root, &policy)
        })
        .await??;
        Ok(build_index_report(
            &files,
            include_excluded,
            indexed_at_ms,
            directories,
        ))
    }

    pub async fn search(&self, request: SearchRequest) -> Result<SearchResponse, EngineError> {
        let started = Instant::now();
        let (root, diagnostics, file_hashes) = {
            let state = self.inner.state.lock().await;
            let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
            let file_hashes = active
                .files
                .files
                .iter()
                .filter_map(|file| {
                    file.file_hash
                        .as_ref()
                        .map(|hash| (file.relative_path.clone(), hash.clone()))
                })
                .collect::<HashMap<_, _>>();
            (
                active.files.root.clone(),
                active
                    .files
                    .errors
                    .iter()
                    .filter(|error| error.message.starts_with("search chunk"))
                    .map(|error| error.message.clone())
                    .collect::<Vec<_>>(),
                file_hashes,
            )
        };
        let raw_query = request.query.trim().to_owned();
        if raw_query.is_empty() {
            return Err(EngineError::Search("search query is empty".into()));
        }
        let limit = request
            .limit
            .unwrap_or(DEFAULT_SEARCH_LIMIT)
            .min(MAX_SEARCH_LIMIT);
        let (effective, normalized) = resolve_mode(&raw_query, request.mode)
            .map_err(|error| EngineError::Search(error.to_string()))?;
        let store = Arc::clone(&self.inner.store);
        let search = Arc::clone(&self.inner.search);
        let mut response = tokio::task::spawn_blocking(move || {
            let mut warnings = Vec::new();
            let (mut results, semantic_used) = match effective {
                SearchMode::Hybrid => {
                    let lexical = match fts_query(&normalized) {
                        Some(query) => store
                            .search_lexical(
                                &root,
                                &query,
                                limit
                                    .saturating_mul(4)
                                    .max(limit)
                                    .min(MAX_SEARCH_LIMIT.saturating_mul(4)),
                            )?
                            .into_iter()
                            .map(|hit| LexicalCandidate {
                                chunk: hit.chunk,
                                score: hit.score,
                            })
                            .collect::<Vec<_>>(),
                        None => Vec::new(),
                    };
                    let semantic = if !search.assets_ready() {
                        warnings.push(
                            "semantic search is unavailable: the search model is not ready; showing BM25 results"
                                .to_owned(),
                        );
                        (Vec::new(), false)
                    } else {
                        match search.try_embed_query(&normalized) {
                            Ok(Some(query_vector)) => {
                                let info = search.model_info();
                                let chunks = store.load_search_chunks(&root)?;
                                let records = store.load_search_vectors(&root, &info)?;
                                let chunks_by_id = chunks
                                    .into_iter()
                                    .map(|chunk| (chunk.id.clone(), chunk))
                                    .collect::<HashMap<_, _>>();
                                let current = records
                                    .into_iter()
                                    .filter(|record| {
                                        chunks_by_id.get(&record.chunk_id).is_some_and(|chunk| {
                                            chunk.content_hash == record.content_hash
                                        })
                                    })
                                    .collect::<Vec<_>>();
                                let index = ExactVectorIndex::new(current);
                                let semantic = index
                                    .search(
                                        &query_vector,
                                        limit
                                            .saturating_mul(4)
                                            .max(limit)
                                            .min(MAX_SEARCH_LIMIT.saturating_mul(4)),
                                    )
                                    .into_iter()
                                    .filter_map(|(chunk_id, score)| {
                                        chunks_by_id.get(&chunk_id).map(|chunk| SemanticCandidate {
                                            chunk: chunk.clone(),
                                            score,
                                        })
                                    })
                                    .collect::<Vec<_>>();
                                (semantic, true)
                            }
                            Ok(None) => {
                                warnings.push(
                                    "semantic search is busy embedding chunks; showing BM25 results"
                                        .to_owned(),
                                );
                                (Vec::new(), false)
                            }
                            Err(error) => {
                                warnings.push(format!(
                                    "semantic query embedding failed: {error}; showing BM25 results"
                                ));
                                (Vec::new(), false)
                            }
                        }
                    };
                    let results = fuse_hybrid(&normalized, &lexical, &semantic.0, limit);
                    (results, semantic.1)
                }
                SearchMode::Literal | SearchMode::Regex => {
                    let chunks = store.load_search_chunks(&root)?;
                    let results = exact_results(&raw_query, effective, &chunks, limit)
                        .map_err(search_error)?;
                    (results, false)
                }
            };
            for result in &mut results {
                result.file_hash = file_hashes.get(&result.path).cloned();
            }
            warnings.extend(diagnostics);
            Ok::<_, EngineError>(SearchResponse {
                query: raw_query.clone(),
                requested_mode: request.mode,
                effective_mode: effective,
                total: results.len(),
                results,
                took_ms: 0,
                semantic_used,
                warnings,
            })
        })
        .await??;
        response.took_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        ensure_idle_task(&self.inner);
        Ok(response)
    }

    pub async fn search_status(&self) -> Result<SearchStatus, EngineError> {
        let (root, indexed, revision) = {
            let state = self.inner.state.lock().await;
            match state.project.as_ref() {
                Some(active) => (
                    Some(active.files.root.clone()),
                    active.indexed_at_ms.is_some(),
                    active.indexed_at_ms,
                ),
                None => (None, false, None),
            }
        };
        let indexing = self.index_status().state == IndexRunState::Running;
        let model = self.inner.search.model_status();
        let model_loaded = self.inner.search.model_loaded();
        let job = self.inner.search.job_snapshot();
        let info = self.inner.search.model_info();
        let coverage = if let Some(root) = &root {
            let store = Arc::clone(&self.inner.store);
            let root = root.clone();
            tokio::task::spawn_blocking(move || store.search_coverage(&root, &info)).await??
        } else {
            SearchCoverage {
                total_chunks: 0,
                embedded_chunks: 0,
            }
        };
        let message = search_status_message(
            &model,
            job.running,
            job.error.as_deref(),
            model_loaded,
            root.is_some(),
        );
        Ok(SearchStatus {
            project_root: root.map(|path| path.to_string_lossy().into_owned()),
            indexed,
            indexing,
            revision,
            chunks: coverage.total_chunks,
            embedded_chunks: coverage.embedded_chunks,
            model,
            model_loaded,
            embedding: EmbeddingJobStatus {
                running: job.running,
                pending: job.pending,
                error: job.error,
                embedded: coverage.embedded_chunks,
                total: coverage.total_chunks,
            },
            message,
        })
    }

    pub async fn prepare_search_model(&self) -> Result<SearchStatus, EngineError> {
        let search = Arc::clone(&self.inner.search);
        tokio::task::spawn_blocking(move || search.ensure_ready())
            .await?
            .map_err(search_error)?;
        schedule_embedding_job(Arc::clone(&self.inner));
        self.wait_for_embedding().await?;
        self.search_status().await
    }

    pub async fn use_search_model_directory(
        &self,
        directory: &Path,
    ) -> Result<SearchStatus, EngineError> {
        let search = Arc::clone(&self.inner.search);
        let directory = directory.to_path_buf();
        let verify_directory = directory.clone();
        tokio::task::spawn_blocking(move || search.use_directory(&verify_directory))
            .await?
            .map_err(search_error)?;
        self.inner.search.unload();
        let store = Arc::clone(&self.inner.store);
        let setting = directory.to_string_lossy().into_owned();
        tokio::task::spawn_blocking(move || {
            store.set_search_setting(SEARCH_MODEL_DIRECTORY_SETTING, Some(&setting))
        })
        .await??;
        schedule_embedding_job(Arc::clone(&self.inner));
        self.search_status().await
    }

    pub fn search_model_dir(&self) -> Option<PathBuf> {
        self.inner.search.model_dir()
    }

    pub async fn unload_search_model(&self) -> Result<(), EngineError> {
        self.inner.search.unload();
        Ok(())
    }

    pub fn set_search_idle_timeout(&self, timeout: Duration) {
        self.inner.search.set_idle_timeout(timeout);
    }

    async fn wait_for_embedding(&self) -> Result<(), EngineError> {
        let deadline = Instant::now() + EMBEDDING_WAIT_TIMEOUT;
        loop {
            let status = self.search_status().await?;
            if !status.embedding.running
                && !status.embedding.pending
                && (status.embedding.error.is_some() || status.embedded_chunks >= status.chunks)
            {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(EngineError::Search(
                    "timed out waiting for search embeddings".into(),
                ));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    pub async fn read_source(&self, relative_path: &str) -> Result<SourceContent, EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let project = &active.files;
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
        let file_hash = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(SourceContent {
            path: relative_path.to_owned(),
            content: String::from_utf8_lossy(&bytes).into_owned(),
            file_hash,
        })
    }

    /// Read a UTF-8 editor buffer from inside the active project. Unlike
    /// `read_source`, this does not require the file to be in the index, so
    /// newly created files remain readable while the watcher catches up.
    pub async fn read_file(&self, relative_path: &str) -> Result<SourceContent, EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(relative_path)?;
        let candidate = root.join(&relative);
        let canonical = candidate
            .canonicalize()
            .map_err(|error| map_edit_io(error, relative_path))?;
        ensure_editable_location(&canonical, &root, &data_dir, relative_path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(relative_path.to_owned()));
        }
        if metadata.len() > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(relative_path.to_owned()));
        }
        let bytes = std::fs::read(&canonical)?;
        if bytes.len() as u64 > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(relative_path.to_owned()));
        }
        if bytes.contains(&0) {
            return Err(EngineError::FileNotText(relative_path.to_owned()));
        }
        let file_hash = file_content_hash(&bytes);
        let content = String::from_utf8(bytes)
            .map_err(|_| EngineError::FileNotText(relative_path.to_owned()))?;
        Ok(SourceContent {
            path: normalized_relative_path(&relative),
            content,
            file_hash,
        })
    }

    /// Create or overwrite a UTF-8 file inside the active project. Overwrites
    /// require the hash of the version being replaced; a mismatch is rejected
    /// instead of silently discarding an external edit.
    pub async fn write_file(&self, request: FileWriteRequest) -> Result<SavedFile, EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(&request.path)?;
        let content_bytes = request.content.as_bytes();
        if content_bytes.contains(&0) {
            return Err(EngineError::FileNotText(request.path));
        }
        if u64::try_from(content_bytes.len()).unwrap_or(u64::MAX) > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(request.path));
        }
        let normalized = normalized_relative_path(&relative);
        let candidate = root.join(&relative);
        let file_hash = file_content_hash(content_bytes);

        if request.create {
            let file_name = relative
                .file_name()
                .ok_or_else(|| EngineError::FilePathNotRelative(request.path.clone()))?;
            let parent = candidate
                .parent()
                .ok_or_else(|| EngineError::FilePathNotRelative(request.path.clone()))?;
            let parent = parent
                .canonicalize()
                .map_err(|error| map_edit_io(error, &request.path))?;
            ensure_editable_location(&parent, &root, &data_dir, &request.path)?;
            let destination = parent.join(file_name);
            ensure_editable_location(&destination, &root, &data_dir, &request.path)?;
            let staged = stage_editor_file(&parent, content_bytes, &request.path)?;
            let latest_parent = parent
                .canonicalize()
                .map_err(|_| EngineError::PathChanged(request.path.clone()))?;
            if latest_parent != parent {
                return Err(EngineError::PathChanged(request.path));
            }
            staged.commit_create(&destination, &request.path)?;
            return Ok(SavedFile {
                path: normalized,
                file_hash,
            });
        }

        let canonical = candidate
            .canonicalize()
            .map_err(|error| map_edit_io(error, &request.path))?;
        ensure_editable_location(&canonical, &root, &data_dir, &request.path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(request.path));
        }
        if metadata.len() > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(request.path));
        }
        if has_multiple_hard_links(&metadata) {
            return Err(EngineError::FileHardLinked(request.path));
        }
        let Some(expected_hash) = request.expected_hash.as_deref() else {
            return Err(EngineError::FileExpectedHashRequired(request.path));
        };
        let current = std::fs::read(&canonical)?;
        if current.len() as u64 > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(request.path));
        }
        if !file_content_hash(&current).eq_ignore_ascii_case(expected_hash) {
            return Err(EngineError::FileChanged(request.path));
        }

        let parent = canonical
            .parent()
            .ok_or_else(|| EngineError::FilePathNotRelative(request.path.clone()))?;
        let staged = stage_editor_file(parent, content_bytes, &request.path)?;
        let latest_canonical = candidate
            .canonicalize()
            .map_err(|_| EngineError::FileChanged(request.path.clone()))?;
        if latest_canonical != canonical {
            return Err(EngineError::FileChanged(request.path));
        }
        let latest_metadata = std::fs::metadata(&latest_canonical)?;
        if !latest_metadata.is_file() {
            return Err(EngineError::FileNotRegular(request.path));
        }
        if latest_metadata.len() > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(request.path));
        }
        if has_multiple_hard_links(&latest_metadata) {
            return Err(EngineError::FileHardLinked(request.path));
        }
        let latest = std::fs::read(&latest_canonical)?;
        if latest.len() as u64 > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(request.path));
        }
        if !file_content_hash(&latest).eq_ignore_ascii_case(expected_hash) {
            return Err(EngineError::FileChanged(request.path));
        }
        staged.set_ownership(&latest_metadata, &request.path)?;
        staged.set_permissions(editor_file_permissions(&latest_metadata), &request.path)?;
        staged.commit_replace(&canonical, &request.path)?;
        Ok(SavedFile {
            path: normalized,
            file_hash,
        })
    }

    /// Delete a text file from the active project after checking that it is
    /// still the version the caller expects. The path protection rules are the
    /// same as for reads and writes.
    pub async fn delete_file(
        &self,
        relative_path: &str,
        expected_hash: &str,
    ) -> Result<(), EngineError> {
        if expected_hash.is_empty() {
            return Err(EngineError::FileExpectedHashRequired(
                relative_path.to_owned(),
            ));
        }
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(relative_path)?;
        let candidate = root.join(&relative);
        if std::fs::symlink_metadata(&candidate)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(relative_path.to_owned()));
        }
        let canonical = candidate
            .canonicalize()
            .map_err(|error| map_edit_io(error, relative_path))?;
        ensure_editable_location(&canonical, &root, &data_dir, relative_path)?;
        let metadata = std::fs::metadata(&canonical)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(relative_path.to_owned()));
        }
        let current = std::fs::read(&canonical)?;
        if current.len() as u64 > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(relative_path.to_owned()));
        }
        if !file_content_hash(&current).eq_ignore_ascii_case(expected_hash) {
            return Err(EngineError::FileChanged(relative_path.to_owned()));
        }
        std::fs::remove_file(&canonical)?;
        Ok(())
    }

    /// Rename a text file inside the active project after checking that it is
    /// still the version the caller expects and that the destination is not
    /// already occupied. Parent directories must already exist.
    pub async fn rename_file(
        &self,
        from: &str,
        to: &str,
        expected_hash: &str,
    ) -> Result<SavedFile, EngineError> {
        if expected_hash.is_empty() {
            return Err(EngineError::FileExpectedHashRequired(from.to_owned()));
        }
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let from_relative = normalize_edit_relative_path(from)?;
        let to_relative = normalize_edit_relative_path(to)?;
        let source = root.join(&from_relative);
        if std::fs::symlink_metadata(&source)
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
        {
            return Err(EngineError::FilePathSymlink(from.to_owned()));
        }
        let source = source
            .canonicalize()
            .map_err(|error| map_edit_io(error, from))?;
        ensure_editable_location(&source, &root, &data_dir, from)?;
        let metadata = std::fs::metadata(&source)?;
        if !metadata.is_file() {
            return Err(EngineError::FileNotRegular(from.to_owned()));
        }
        let current = std::fs::read(&source)?;
        if current.len() as u64 > MAX_EDITABLE_FILE_BYTES {
            return Err(EngineError::FileTooLarge(from.to_owned()));
        }
        let file_hash = file_content_hash(&current);
        if !file_hash.eq_ignore_ascii_case(expected_hash) {
            return Err(EngineError::FileChanged(from.to_owned()));
        }

        let target_name = to_relative
            .file_name()
            .ok_or_else(|| EngineError::FilePathNotRelative(to.to_owned()))?;
        let target_parent = root.join(&to_relative);
        let target_parent = target_parent
            .parent()
            .ok_or_else(|| EngineError::FilePathNotRelative(to.to_owned()))?;
        let target_parent = target_parent
            .canonicalize()
            .map_err(|error| map_edit_io(error, to))?;
        ensure_editable_location(&target_parent, &root, &data_dir, to)?;
        let destination = target_parent.join(target_name);
        ensure_editable_location(&destination, &root, &data_dir, to)?;
        match std::fs::symlink_metadata(&destination) {
            Ok(_) => return Err(EngineError::FileAlreadyExists(to.to_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        rename_no_replace(&source, &destination).map_err(|error| map_edit_io(error, to))?;
        Ok(SavedFile {
            path: normalized_relative_path(&to_relative),
            file_hash,
        })
    }

    /// Create a project-relative folder. Its parent must already exist and
    /// the destination must not exist. Protected VCS paths and the active
    /// Engine data directory are refused by the shared path policy.
    pub async fn create_folder(&self, relative_path: &str) -> Result<SavedFolder, EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(relative_path)?;
        let target = root.join(&relative);
        let target_name = target
            .file_name()
            .ok_or_else(|| EngineError::FilePathNotRelative(relative_path.to_owned()))?;
        let parent = target
            .parent()
            .ok_or_else(|| EngineError::FilePathNotRelative(relative_path.to_owned()))?
            .canonicalize()
            .map_err(|error| map_edit_io(error, relative_path))?;
        ensure_editable_location(&parent, &root, &data_dir, relative_path)?;
        let destination = parent.join(target_name);
        ensure_editable_location(&destination, &root, &data_dir, relative_path)?;
        match std::fs::symlink_metadata(&destination) {
            Ok(_) => return Err(EngineError::PathAlreadyExists(relative_path.to_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        std::fs::create_dir(&destination).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                EngineError::PathAlreadyExists(relative_path.to_owned())
            } else {
                map_edit_io(error, relative_path)
            }
        })?;
        Ok(SavedFolder {
            path: normalized_relative_path(&relative),
        })
    }

    /// Rename a project folder without overwriting an existing target. The
    /// source tree must not contain VCS metadata or the active Engine data
    /// directory, and a folder cannot be moved below itself.
    pub async fn rename_folder(&self, from: &str, to: &str) -> Result<SavedFolder, EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let from_relative = normalize_edit_relative_path(from)?;
        let to_relative = normalize_edit_relative_path(to)?;
        let source = root.join(&from_relative);
        let source_metadata = match std::fs::symlink_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(EngineError::FolderNotFound(from.to_owned()));
            }
            Err(error) => return Err(error.into()),
        };
        if source_metadata.file_type().is_symlink() {
            return Err(EngineError::FilePathSymlink(from.to_owned()));
        }
        if !source_metadata.is_dir() {
            return Err(EngineError::NotAFolder(from.to_owned()));
        }
        let canonical_source = source
            .canonicalize()
            .map_err(|error| map_edit_io(error, from))?;
        ensure_editable_location(&canonical_source, &root, &data_dir, from)?;

        let target = root.join(&to_relative);
        let target_name = target
            .file_name()
            .ok_or_else(|| EngineError::FilePathNotRelative(to.to_owned()))?;
        let target_parent = target
            .parent()
            .ok_or_else(|| EngineError::FilePathNotRelative(to.to_owned()))?
            .canonicalize()
            .map_err(|error| map_edit_io(error, to))?;
        ensure_editable_location(&target_parent, &root, &data_dir, to)?;
        let destination = target_parent.join(target_name);
        ensure_editable_location(&destination, &root, &data_dir, to)?;
        if target_parent == canonical_source || target_parent.starts_with(&canonical_source) {
            return Err(EngineError::FolderMoveIntoSelf(to.to_owned()));
        }
        match std::fs::symlink_metadata(&destination) {
            Ok(_) => return Err(EngineError::PathAlreadyExists(to.to_owned())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        ensure_folder_tree_safe(&canonical_source, &root, &data_dir, from)?;
        rename_no_replace(&canonical_source, &destination)
            .map_err(|error| map_edit_io(error, to))?;
        Ok(SavedFolder {
            path: normalized_relative_path(&to_relative),
        })
    }

    /// Delete a project folder and its contents. The source tree must not
    /// contain VCS metadata or the active Engine data directory. Symlinks
    /// inside the tree are removed as links and are never followed.
    pub async fn delete_folder(&self, relative_path: &str) -> Result<(), EngineError> {
        let state = self.inner.state.lock().await;
        let project = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        let root = project.files.root.canonicalize()?;
        let data_dir = policy_data_dir(&self.inner);
        let relative = normalize_edit_relative_path(relative_path)?;
        let source = root.join(&relative);
        let source_metadata = match std::fs::symlink_metadata(&source) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(EngineError::FolderNotFound(relative_path.to_owned()));
            }
            Err(error) => return Err(error.into()),
        };
        if source_metadata.file_type().is_symlink() {
            return Err(EngineError::FilePathSymlink(relative_path.to_owned()));
        }
        if !source_metadata.is_dir() {
            return Err(EngineError::NotAFolder(relative_path.to_owned()));
        }
        let canonical = source
            .canonicalize()
            .map_err(|error| map_edit_io(error, relative_path))?;
        ensure_editable_location(&canonical, &root, &data_dir, relative_path)?;
        ensure_folder_tree_safe(&canonical, &root, &data_dir, relative_path)?;
        std::fs::remove_dir_all(&canonical).map_err(|error| map_edit_io(error, relative_path))?;
        Ok(())
    }
}

pub(crate) fn normalize_edit_relative_path(raw: &str) -> Result<PathBuf, EngineError> {
    let path = Path::new(raw);
    if raw.is_empty() || path.is_absolute() {
        return Err(EngineError::FilePathNotRelative(raw.to_owned()));
    }
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => normalized.push(part),
            Component::CurDir => {}
            _ => return Err(EngineError::FilePathNotRelative(raw.to_owned())),
        }
    }
    if normalized.as_os_str().is_empty() {
        return Err(EngineError::FilePathNotRelative(raw.to_owned()));
    }
    if has_protected_path_component(&normalized) {
        return Err(EngineError::FilePathProtected(raw.to_owned()));
    }
    Ok(normalized)
}

fn has_protected_path_component(path: &Path) -> bool {
    path.components().any(|component| match component {
        Component::Normal(name) => matches!(name.to_str(), Some(".git" | ".hg" | ".svn")),
        _ => false,
    })
}

fn normalized_relative_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// A temporary file in the destination directory. Dropping it without a
/// successful commit removes it, so failed saves never leave partial files.
struct StagedFile {
    path: PathBuf,
    committed: bool,
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl StagedFile {
    fn set_permissions(
        &self,
        permissions: std::fs::Permissions,
        raw_path: &str,
    ) -> Result<(), EngineError> {
        std::fs::set_permissions(&self.path, permissions)
            .map_err(|error| map_edit_io(error, raw_path))
    }

    #[cfg(unix)]
    fn set_ownership(
        &self,
        metadata: &std::fs::Metadata,
        raw_path: &str,
    ) -> Result<(), EngineError> {
        use std::os::unix::fs::MetadataExt;
        let current =
            std::fs::metadata(&self.path).map_err(|error| map_edit_io(error, raw_path))?;
        if current.uid() == metadata.uid() && current.gid() == metadata.gid() {
            return Ok(());
        }
        rustix::fs::chown(
            &self.path,
            Some(rustix::fs::Uid::from_raw(metadata.uid())),
            Some(rustix::fs::Gid::from_raw(metadata.gid())),
        )
        .map_err(|_| EngineError::FileOwnership(raw_path.to_owned()))
    }

    #[cfg(not(unix))]
    fn set_ownership(
        &self,
        _metadata: &std::fs::Metadata,
        _raw_path: &str,
    ) -> Result<(), EngineError> {
        Ok(())
    }

    fn commit_replace(mut self, destination: &Path, raw_path: &str) -> Result<(), EngineError> {
        std::fs::rename(&self.path, destination).map_err(|error| map_edit_io(error, raw_path))?;
        self.committed = true;
        if let Some(parent) = destination.parent() {
            let _ = sync_directory(parent);
        }
        Ok(())
    }

    fn commit_create(mut self, destination: &Path, raw_path: &str) -> Result<(), EngineError> {
        rename_no_replace(&self.path, destination).map_err(|error| map_edit_io(error, raw_path))?;
        self.committed = true;
        if let Some(parent) = destination.parent() {
            let _ = sync_directory(parent);
        }
        Ok(())
    }
}

fn stage_editor_file(
    parent: &Path,
    bytes: &[u8],
    raw_path: &str,
) -> Result<StagedFile, EngineError> {
    for _ in 0..8 {
        let path = parent.join(format!(
            "{EDITOR_SCRATCH_PREFIX}{}.tmp",
            Uuid::new_v4().simple()
        ));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let staged = StagedFile {
                    path,
                    committed: false,
                };
                file.write_all(bytes)
                    .map_err(|error| map_edit_io(error, raw_path))?;
                file.sync_all()
                    .map_err(|error| map_edit_io(error, raw_path))?;
                drop(file);
                return Ok(staged);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(EngineError::DirectoryWriteRequired(raw_path.to_owned()));
            }
            Err(error) => return Err(map_edit_io(error, raw_path)),
        }
    }
    Err(EngineError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate a unique editor temporary file",
    )))
}

pub(crate) fn has_multiple_hard_links(metadata: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.nlink() > 1
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

fn editor_file_permissions(metadata: &std::fs::Metadata) -> std::fs::Permissions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        std::fs::Permissions::from_mode(metadata.mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        metadata.permissions()
    }
}

fn sync_directory(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "android", target_os = "macos"))]
fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    rustix::fs::renameat_with(
        rustix::fs::CWD,
        source,
        rustix::fs::CWD,
        destination,
        rustix::fs::RenameFlags::NOREPLACE,
    )
    .map_err(std::io::Error::from)
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_os = "macos")))]
fn rename_no_replace(source: &Path, destination: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(destination).is_ok() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "destination already exists",
        ));
    }
    std::fs::rename(source, destination)
}

fn ensure_folder_tree_safe(
    canonical: &Path,
    root: &Path,
    data_dir: &Path,
    raw_path: &str,
) -> Result<(), EngineError> {
    if canonical.starts_with(data_dir) {
        return Err(EngineError::FolderProtected(raw_path.to_owned()));
    }
    let mut pending = vec![canonical.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let entries = std::fs::read_dir(&directory)?;
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if path.starts_with(data_dir) {
                return Err(EngineError::FolderProtected(raw_path.to_owned()));
            }
            if let Ok(relative) = path.strip_prefix(root)
                && has_protected_path_component(relative)
            {
                return Err(EngineError::FolderProtected(raw_path.to_owned()));
            }
            let metadata = std::fs::symlink_metadata(&path)?;
            if metadata.file_type().is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

pub(crate) fn ensure_editable_location(
    canonical: &Path,
    root: &Path,
    data_dir: &Path,
    raw_path: &str,
) -> Result<(), EngineError> {
    if !canonical.starts_with(root) {
        return Err(EngineError::FileOutsideProject(raw_path.to_owned()));
    }
    if canonical.starts_with(data_dir) {
        return Err(EngineError::FilePathProtected(raw_path.to_owned()));
    }
    if let Ok(relative) = canonical.strip_prefix(root)
        && has_protected_path_component(relative)
    {
        return Err(EngineError::FilePathProtected(raw_path.to_owned()));
    }
    Ok(())
}

fn map_edit_io(error: std::io::Error, raw_path: &str) -> EngineError {
    match error.kind() {
        std::io::ErrorKind::NotFound => EngineError::FileNotFound(raw_path.to_owned()),
        std::io::ErrorKind::AlreadyExists => EngineError::FileAlreadyExists(raw_path.to_owned()),
        _ => EngineError::Io(error),
    }
}

pub(crate) fn file_content_hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) fn policy_data_dir(inner: &EngineInner) -> PathBuf {
    inner
        .data_dir
        .canonicalize()
        .unwrap_or_else(|_| inner.data_dir.clone())
}

fn running_index_status(
    root: &Path,
    files: &ProjectFiles,
    include_excluded: bool,
    indexed_at_ms: Option<i64>,
    started_at_ms: i64,
    watcher_error: Option<String>,
) -> IndexStatus {
    IndexStatus {
        root: Some(root.to_string_lossy().into_owned()),
        state: IndexRunState::Running,
        stage: None,
        completed: 0,
        total: 0,
        files: files.files.len(),
        ucm_nodes: files.ucm.nodes.len(),
        ucm_edges: files.ucm.edges.len(),
        indexed_at_ms,
        started_at_ms: Some(started_at_ms),
        finished_at_ms: None,
        error: None,
        watcher_error,
        include_excluded,
    }
}

fn new_scan_cache() -> Arc<StdMutex<ScanCache>> {
    Arc::new(StdMutex::new(ScanCache::default()))
}

fn lsp_command_fingerprint(root: &Path, command: &[String]) -> Result<String, EngineError> {
    let program = command.first().ok_or_else(|| {
        EngineError::LanguageServer("language server command is empty".to_owned())
    })?;
    let resolved = resolve_program(program, Some(root), None)
        .map_err(|error| EngineError::LanguageServer(error.to_string()))?;
    let mut hasher = Sha256::new();
    for part in std::iter::once(resolved.as_os_str().as_encoded_bytes())
        .chain(command[1..].iter().map(|arg| arg.as_bytes()))
    {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    Ok(Sha256::finalize(hasher)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn new_lsp_manager(root: &Path, settings: &[LspServerSetting]) -> Arc<LspManager> {
    Arc::new(LspManager::new(
        root,
        settings.to_vec(),
        LspTimeouts::default(),
        LspLimits::default(),
    ))
}

/// Close a replaced manager off the command/index path. `close` is idempotent
/// and prevents a stale job holding this Arc from restarting any server.
fn retire_lsp_manager(manager: Arc<LspManager>) {
    // Detach the close task; dropping the JoinHandle does not cancel it.
    drop(tokio::task::spawn_blocking(move || manager.close()));
}

fn project_name(root: &Path) -> String {
    root.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| root.to_string_lossy().into_owned())
}

fn build_search_snapshot(mut project: ProjectFiles) -> (ProjectFiles, Vec<SearchChunk>) {
    match read_indexed_sources_detailed(&project) {
        Ok(report) => {
            let chunks = {
                let files = report
                    .sources
                    .iter()
                    .map(|source| SearchFile {
                        relative_path: &source.relative_path,
                        language: source.language.as_deref(),
                        text: &source.text,
                    })
                    .collect::<Vec<_>>();
                build_chunks(&project.ucm, &files)
            };
            for diagnostic in report.diagnostics {
                project.errors.push(ScanError {
                    path: Some(diagnostic.relative_path),
                    message: format!("search chunk source unavailable: {}", diagnostic.message),
                });
            }
            (project, chunks)
        }
        Err(error) => {
            project.errors.push(ScanError {
                path: None,
                message: format!("search chunk source scan failed: {error}"),
            });
            (project, Vec::new())
        }
    }
}

fn search_error(error: SearchError) -> EngineError {
    EngineError::Search(error.to_string())
}

fn empty_project(root: &Path) -> ProjectFiles {
    ProjectFiles {
        root: root.to_path_buf(),
        files: Vec::new(),
        ucm: Default::default(),
        providers: Vec::new(),
        errors: Vec::new(),
    }
}

fn default_git_executable() -> PathBuf {
    for candidate in ["/usr/bin/git", "/bin/git", "/usr/local/bin/git"] {
        if Path::new(candidate).is_file() {
            return PathBuf::from(candidate);
        }
    }
    PathBuf::from("/usr/bin/git")
}

fn acquire_instance_lock(data_dir: &Path) -> Result<std::fs::File, EngineError> {
    use std::fs::OpenOptions;
    let path = data_dir.join("engine.lock");
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(EngineError::AlreadyRunning),
        Err(std::fs::TryLockError::Error(error)) => Err(EngineError::Io(error)),
    }
}

impl Engine {
    pub(crate) async fn workspace_active(
        &self,
    ) -> Result<(PathBuf, ProjectGeneration), EngineError> {
        let state = self.inner.state.lock().await;
        let active = state.project.as_ref().ok_or(EngineError::ProjectNotOpen)?;
        Ok((active.files.root.clone(), active.generation))
    }

    fn workspace_error(error: impl std::fmt::Display) -> EngineError {
        EngineError::Workspace(error.to_string())
    }

    fn validate_workspace_snapshot_paths(
        &self,
        root: &Path,
        snapshot: &WorkspaceSnapshotV1,
    ) -> Result<(), EngineError> {
        let data_dir = policy_data_dir(&self.inner);
        for tab in &snapshot.tabs {
            let relative = normalize_edit_relative_path(&tab.path)?;
            let candidate = root.join(relative);
            let canonical = candidate
                .canonicalize()
                .unwrap_or_else(|_| candidate.clone());
            ensure_editable_location(&canonical, root, &data_dir, &tab.path)?;
            if std::fs::symlink_metadata(&candidate)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
            {
                return Err(EngineError::FilePathSymlink(tab.path.clone()));
            }
            if canonical.is_file() {
                let metadata = std::fs::metadata(&canonical)?;
                if has_multiple_hard_links(&metadata) {
                    return Err(EngineError::FileHardLinked(tab.path.clone()));
                }
            }
        }
        for folder in &snapshot.expanded_folders {
            let relative = normalize_edit_relative_path(folder)?;
            let candidate = root.join(relative);
            let canonical = candidate
                .canonicalize()
                .unwrap_or_else(|_| candidate.clone());
            ensure_editable_location(&canonical, root, &data_dir, folder)?;
            if std::fs::symlink_metadata(&candidate)
                .is_ok_and(|metadata| metadata.file_type().is_symlink())
            {
                return Err(EngineError::FilePathSymlink(folder.clone()));
            }
            if canonical.is_dir() {
                ensure_folder_tree_safe(&canonical, root, &data_dir, folder)?;
            } else if canonical.exists() {
                return Err(EngineError::FileNotRegular(folder.clone()));
            }
        }
        Ok(())
    }

    pub async fn workspace_snapshot_list(
        &self,
    ) -> Result<Vec<WorkspaceSnapshotSummary>, EngineError> {
        let root = self
            .inner
            .state
            .lock()
            .await
            .project
            .as_ref()
            .map(|active| active.files.root.clone());
        self.inner
            .workspace
            .list_snapshots(root.as_deref())
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_snapshot_load(
        &self,
        id: SnapshotId,
        generation: ProjectGeneration,
    ) -> Result<WorkspaceSnapshotV1, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        let snapshot = self
            .inner
            .workspace
            .load_snapshot(&root, generation, &id)
            .map_err(Self::workspace_error)?;
        self.validate_workspace_snapshot_paths(&root, &snapshot)?;
        Ok(snapshot)
    }

    pub async fn workspace_snapshot_save(
        &self,
        generation: ProjectGeneration,
        snapshot: WorkspaceSnapshotV1,
    ) -> Result<SnapshotId, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        self.validate_workspace_snapshot_paths(&root, &snapshot)?;
        self.inner
            .workspace
            .save_snapshot(&root, generation, snapshot)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_snapshot_forget(
        &self,
        id: SnapshotId,
        generation: ProjectGeneration,
    ) -> Result<bool, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        self.inner
            .workspace
            .forget_snapshot(&root, generation, &id)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_snapshot_forget_global(
        &self,
        id: SnapshotId,
    ) -> Result<bool, EngineError> {
        self.inner
            .workspace
            .forget_snapshot_global(&id)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_snapshot_purge(
        &self,
        generation: ProjectGeneration,
    ) -> Result<usize, EngineError> {
        let (root, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        self.inner
            .workspace
            .purge_snapshots(&root, generation)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_report_dirty(
        &self,
        generation: ProjectGeneration,
        dirty_paths: PathSet,
    ) -> Result<(), EngineError> {
        let (_, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        self.inner
            .workspace
            .report_dirty(generation, dirty_paths)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_begin_dirty_probe(
        &self,
        generation: ProjectGeneration,
        paths: PathSet,
    ) -> Result<DirtyProbe, EngineError> {
        let (_, active_generation) = self.workspace_active().await?;
        if generation != active_generation {
            return Err(EngineError::Workspace("stale workspace generation".into()));
        }
        self.inner
            .workspace
            .begin_dirty_probe(generation, paths)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_dirty_probe_response(
        &self,
        response: DirtyProbeResponse,
    ) -> Result<(), EngineError> {
        let (_, active_generation) = self.workspace_active().await?;
        if response.generation != active_generation {
            return Err(EngineError::Workspace(
                "stale dirty probe generation".into(),
            ));
        }
        self.inner
            .workspace
            .answer_dirty_probe(response)
            .map_err(Self::workspace_error)
    }

    pub async fn workspace_expire_dirty_probe(
        &self,
        request_id: String,
    ) -> Result<(), EngineError> {
        self.workspace_active().await?;
        self.inner
            .workspace
            .expire_dirty_probe(&request_id)
            .map_err(Self::workspace_error)
    }

    pub fn workspace_preferences(&self) -> WorkspacePreferences {
        self.inner.workspace.preferences()
    }

    pub fn workspace_set_preferences(
        &self,
        preferences: WorkspacePreferences,
    ) -> Result<WorkspacePurgeReport, EngineError> {
        let keep_raw = preferences.keep_raw_file_checkpoints;
        let mut report = self
            .inner
            .workspace
            .set_preferences(preferences)
            .map_err(Self::workspace_error)?;
        if !keep_raw {
            report.checkpoints = Some(self.purge_raw_checkpoints()?);
        }
        Ok(report)
    }

    pub fn workspace_subscribe(&self) -> tokio::sync::broadcast::Receiver<WorkspaceEventEnvelope> {
        self.inner.workspace.subscribe()
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn lock_index(runtime: &StdMutex<IndexRuntime>) -> std::sync::MutexGuard<'_, IndexRuntime> {
    runtime
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn fail_index_job(inner: &EngineInner, job: &RunningJob, message: String) {
    let mut runtime = lock_index(&inner.index);
    if !runtime.is_current(job) {
        return;
    }
    runtime.running = None;
    runtime.pending_watch = false;
    runtime.status.state = IndexRunState::Error;
    runtime.status.stage = None;
    runtime.status.finished_at_ms = Some(now_ms());
    runtime.status.error = Some(message);
}

fn settle_cancelled_if_current(inner: &EngineInner, job: &RunningJob) {
    let mut runtime = lock_index(&inner.index);
    if !runtime.is_current(job) {
        return;
    }
    runtime.running = None;
    runtime.pending_watch = false;
    runtime.status.state = IndexRunState::Cancelled;
    runtime.status.stage = None;
    runtime.status.finished_at_ms = Some(now_ms());
    runtime.status.error = None;
}

async fn schedule_watch(inner: Arc<EngineInner>, epoch: u64) {
    let state = inner.state.lock().await;
    let Some(active) = state.project.as_ref() else {
        return;
    };
    let root = active.files.root.clone();
    let lsp = Arc::clone(&active.lsp);
    let policy = active.scan_policy(&policy_data_dir(&inner));
    let now = now_ms();
    let (job, cache) = {
        let mut runtime = lock_index(&inner.index);
        if runtime.epoch != epoch || runtime.watcher.is_none() {
            return;
        }
        if runtime.running.is_some() {
            runtime.pending_watch = true;
            return;
        }
        let watcher_error = runtime.status.watcher_error.clone();
        let cache = match runtime.cache.clone() {
            Some(cache) => cache,
            None => {
                let cache = new_scan_cache();
                runtime.cache = Some(Arc::clone(&cache));
                cache
            }
        };
        let job = runtime.begin(false);
        runtime.pending_watch = false;
        runtime.status = running_index_status(
            &root,
            &active.files,
            active.include_excluded,
            active.indexed_at_ms,
            now,
            watcher_error,
        );
        (job, cache)
    };
    drop(state);
    spawn_index_worker(inner, job, root, policy, cache, lsp);
}

fn spawn_index_worker(
    inner: Arc<EngineInner>,
    job: RunningJob,
    root: PathBuf,
    policy: ScanPolicy,
    cache: Arc<StdMutex<ScanCache>>,
    lsp: Arc<LspManager>,
) {
    tokio::spawn(run_index_job(inner, job, root, policy, cache, lsp));
}

async fn run_index_job(
    inner: Arc<EngineInner>,
    job: RunningJob,
    root: PathBuf,
    policy: ScanPolicy,
    cache: Arc<StdMutex<ScanCache>>,
    lsp: Arc<LspManager>,
) {
    let observer = JobObserver::new(Arc::clone(&inner.index), job.clone());
    let scan_root = root.clone();
    let scan_policy = policy.clone();
    let scan_cache = Arc::clone(&cache);
    let scan = tokio::task::spawn_blocking(move || {
        let mut cache = scan_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        scan_project_cached_with_lsp(&scan_root, &scan_policy, &observer, &mut cache, Some(&lsp))
    })
    .await;
    let project = match scan {
        Ok(Ok(project)) => project,
        Ok(Err(CodeError::Cancelled)) => {
            settle_cancelled_if_current(&inner, &job);
            return;
        }
        Ok(Err(error)) => {
            fail_index_job(&inner, &job, format!("project scan failed: {error}"));
            return;
        }
        Err(error) => {
            fail_index_job(&inner, &job, format!("project scan task failed: {error}"));
            return;
        }
    };

    #[cfg(test)]
    {
        let gate = inner
            .scan_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(gate) = gate
            && gate.take()
        {
            gate.entered.notify_one();
            gate.release.notified().await;
        }
    }

    {
        let mut runtime = lock_index(&inner.index);
        if !runtime.is_current(&job) {
            return;
        }
        runtime.status.stage = Some(IndexStage::Persisting);
    }

    let commit_guard = inner.commit_lock.lock().await;
    {
        let runtime = lock_index(&inner.index);
        if !runtime.is_current(&job) {
            return;
        }
    }

    #[cfg(test)]
    {
        let gate = inner
            .commit_gate
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(gate) = gate
            && gate.take()
        {
            gate.entered.notify_one();
            gate.release.notified().await;
        }
    }

    let indexed_at_ms = now_ms();
    let store = Arc::clone(&inner.store);
    let saved = tokio::task::spawn_blocking(move || {
        let (project, chunks) = build_search_snapshot(project);
        store.save_project_index_with_search(&project, &chunks, indexed_at_ms)?;
        Ok::<_, StoreError>(project)
    })
    .await;
    let project = match saved {
        Ok(Ok(project)) => Arc::new(project),
        Ok(Err(error)) => {
            fail_index_job(&inner, &job, format!("could not save the index: {error}"));
            return;
        }
        Err(error) => {
            fail_index_job(&inner, &job, format!("index save task failed: {error}"));
            return;
        }
    };

    let mut state = inner.state.lock().await;
    let mut runtime = lock_index(&inner.index);
    if !runtime.is_current(&job) {
        return;
    }
    let Some(active) = state.project.as_mut() else {
        runtime.running = None;
        runtime.pending_watch = false;
        runtime.status.state = IndexRunState::Error;
        runtime.status.stage = None;
        runtime.status.finished_at_ms = Some(now_ms());
        runtime.status.error = Some("the active project changed while committing".to_owned());
        return;
    };
    if active.files.root != project.root {
        runtime.running = None;
        runtime.pending_watch = false;
        runtime.status.state = IndexRunState::Error;
        runtime.status.stage = None;
        runtime.status.finished_at_ms = Some(now_ms());
        runtime.status.error = Some("the active project changed while committing".to_owned());
        return;
    }
    active.files = Arc::clone(&project);
    active.snapshot.replace(Arc::clone(&project));
    active.indexed_at_ms = Some(indexed_at_ms);
    let files = project.files.len();
    runtime.running = None;
    runtime.status.state = IndexRunState::Ready;
    runtime.status.stage = None;
    runtime.status.completed = files;
    runtime.status.total = files;
    runtime.status.files = files;
    runtime.status.ucm_nodes = project.ucm.nodes.len();
    runtime.status.ucm_edges = project.ucm.edges.len();
    runtime.status.indexed_at_ms = Some(indexed_at_ms);
    runtime.status.finished_at_ms = Some(now_ms());
    runtime.status.error = None;
    runtime.status.root = Some(project.root.to_string_lossy().into_owned());
    runtime.status.include_excluded = active.include_excluded;
    let next = if runtime.pending_watch {
        runtime.pending_watch = false;
        let watcher_error = runtime.status.watcher_error.clone();
        let next_job = runtime.begin(false);
        let next_policy = active.scan_policy(&policy_data_dir(&inner));
        let next_lsp = Arc::clone(&active.lsp);
        runtime.cache = Some(Arc::clone(&cache));
        runtime.status = running_index_status(
            &root,
            &active.files,
            active.include_excluded,
            active.indexed_at_ms,
            now_ms(),
            watcher_error,
        );
        Some((next_job, next_policy, next_lsp))
    } else {
        None
    };
    drop(runtime);
    drop(state);
    drop(commit_guard);
    schedule_embedding_job(Arc::clone(&inner));
    if let Some((next_job, next_policy, next_lsp)) = next {
        spawn_index_worker(
            Arc::clone(&inner),
            next_job,
            root,
            next_policy,
            cache,
            next_lsp,
        );
    }
}

fn search_status_message(
    model: &engine_search::ModelAssetStatus,
    running: bool,
    error: Option<&str>,
    loaded: bool,
    has_project: bool,
) -> Option<String> {
    if let Some(error) = error {
        return Some(format!("embedding failed: {error}"));
    }
    match model.state {
        ModelAssetState::Missing => {
            Some("the search model is not prepared; hybrid search uses BM25 only".into())
        }
        ModelAssetState::Failed => Some(
            model
                .error
                .clone()
                .unwrap_or_else(|| "the search model failed to prepare".into()),
        ),
        ModelAssetState::Downloading | ModelAssetState::Verifying => {
            Some("the search model is being prepared".into())
        }
        ModelAssetState::Ready => {
            if running {
                Some("embedding search chunks".into())
            } else if loaded {
                Some("search model loaded".into())
            } else if !has_project {
                Some("Search model ready; open a project to embed chunks".into())
            } else {
                Some("Search model ready; it loads on demand".into())
            }
        }
    }
}

fn ensure_idle_task(inner: &Arc<EngineInner>) {
    if !inner.search.model_loaded() || inner.search.idle_running() {
        return;
    }
    inner.search.mark_idle_running(true);
    let weak = Arc::downgrade(inner);
    let notify = Arc::clone(&inner.search.idle_notify);
    tokio::spawn(async move {
        loop {
            let wait = {
                let Some(inner) = weak.upgrade() else {
                    break;
                };
                if !inner.search.model_loaded() {
                    break;
                }
                let timeout = inner.search.idle_timeout();
                let elapsed = inner.search.idle_elapsed();
                if elapsed >= timeout {
                    inner.search.unload();
                    break;
                }
                timeout - elapsed
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = notify.notified() => {}
            }
        }
        if let Some(inner) = weak.upgrade() {
            inner.search.mark_idle_running(false);
        }
    });
}

fn schedule_embedding_job(inner: Arc<EngineInner>) {
    if !inner.search.assets_ready() {
        return;
    }
    if inner.search.begin_job() {
        tokio::spawn(run_embedding_job(inner));
    }
}

async fn run_embedding_job(inner: Arc<EngineInner>) {
    loop {
        // Hearing somebody comes before reading ahead: leave the processor alone
        // between batches while a conversation goes on.
        if inner.voice_live.is_active() {
            tokio::time::sleep(Duration::from_millis(1_500)).await;
        }
        if !inner.search.assets_ready() {
            if inner.search.finish_job() {
                continue;
            }
            break;
        }
        let root = {
            let state = inner.state.lock().await;
            match state.project.as_ref() {
                Some(active) => active.files.root.clone(),
                None => {
                    if inner.search.finish_job() {
                        continue;
                    }
                    break;
                }
            }
        };
        let info = inner.search.model_info();
        let store = Arc::clone(&inner.store);
        let query_root = root.clone();
        let missing = match tokio::task::spawn_blocking(move || {
            store.chunks_missing_vectors(&query_root, &info, EMBEDDING_BATCH_SIZE)
        })
        .await
        {
            Ok(Ok(missing)) => missing,
            Ok(Err(error)) => {
                inner
                    .search
                    .fail_job(format!("could not read chunks missing vectors: {error}"));
                break;
            }
            Err(error) => {
                inner
                    .search
                    .fail_job(format!("embedding lookup task failed: {error}"));
                break;
            }
        };
        if missing.is_empty() {
            if inner.search.finish_job() {
                continue;
            }
            break;
        }
        let batch = missing;
        let chunk_ids = batch
            .iter()
            .map(|chunk| chunk.id.clone())
            .collect::<Vec<_>>();
        let content_hashes = batch
            .iter()
            .map(|chunk| (chunk.id.clone(), chunk.content_hash.clone()))
            .collect::<Vec<_>>();
        let search = Arc::clone(&inner.search);
        let vectors = match tokio::task::spawn_blocking(move || {
            let inputs = batch
                .iter()
                .map(|chunk| EmbeddingInput {
                    title: &chunk.title,
                    text: &chunk.document,
                })
                .collect::<Vec<_>>();
            search.embed_documents(&inputs)
        })
        .await
        {
            Ok(Ok(vectors)) => vectors,
            Ok(Err(error)) => {
                inner
                    .search
                    .fail_job(format!("embedding search chunks failed: {error}"));
                break;
            }
            Err(error) => {
                inner
                    .search
                    .fail_job(format!("embedding task failed: {error}"));
                break;
            }
        };
        let active_root = {
            let state = inner.state.lock().await;
            state
                .project
                .as_ref()
                .map(|active| active.files.root.clone())
        };
        if active_root.as_deref() != Some(root.as_path()) {
            continue;
        }
        let records = chunk_ids.into_iter().zip(vectors).collect::<Vec<_>>();
        let save_root = root.clone();
        let save_store = Arc::clone(&inner.store);
        let save_info = inner.search.model_info();
        match tokio::task::spawn_blocking(move || {
            save_store.save_search_vectors(&save_root, &save_info, &records, &content_hashes)
        })
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                inner
                    .search
                    .fail_job(format!("could not store search vectors: {error}"));
                break;
            }
            Err(error) => {
                inner
                    .search
                    .fail_job(format!("vector store task failed: {error}"));
                break;
            }
        }
        if inner.search.consume_pending() {
            continue;
        }
    }
    ensure_idle_task(&inner);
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

fn combined_detection_fingerprint(generic: &str, adapter_plans: &[RunPlan]) -> String {
    if adapter_plans.is_empty() {
        return generic.to_owned();
    }
    let mut hasher = Sha256::new();
    hasher.update(generic.as_bytes());
    hasher.update(b"engine-adapter-plans-v1");
    for plan in adapter_plans {
        hasher.update(plan.title.as_bytes());
        hasher.update(plan_fingerprint(plan).as_bytes());
        let evidence = plan
            .nodes
            .iter()
            .flat_map(|node| node.evidence.iter())
            .collect::<Vec<_>>();
        if let Ok(bytes) = serde_json::to_vec(&evidence) {
            hasher.update(bytes);
        }
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// ---------------------------------------------------------------------------
// Engine Test Service public surface (Task 5 / Task 9 seam)
// ---------------------------------------------------------------------------

impl Engine {
    pub async fn discover_tests(&self, refresh: bool) -> Result<TestCatalogReport, EngineError> {
        let handle = self.inner.test_service.start_test_discovery(refresh)?;
        self.inner
            .test_service
            .wait_test_discovery(&handle)
            .await
            .map_err(EngineError::from)
    }

    pub async fn test_catalog_snapshot(&self) -> Result<TestCatalogSnapshot, EngineError> {
        self.inner
            .test_service
            .catalog_snapshot()
            .map_err(EngineError::from)
    }

    pub async fn test_catalog_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<TestCatalogPage, EngineError> {
        self.inner
            .test_service
            .catalog_page(offset, limit)
            .map_err(EngineError::from)
    }

    pub async fn preview_test_run(
        &self,
        request: &TestRunRequest,
    ) -> Result<TestRunPreview, EngineError> {
        self.inner
            .test_service
            .preview_test_run(request)
            .map_err(EngineError::from)
    }

    pub async fn release_test_preview(
        &self,
        preview_id: &str,
    ) -> Result<TestPreviewRelease, EngineError> {
        self.inner
            .test_service
            .release_test_preview(preview_id)
            .map_err(EngineError::from)
    }

    pub async fn start_test_run(
        &self,
        request: TestRunRequest,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestRunInfo, EngineError> {
        self.inner
            .test_service
            .start_test_run(request, on_event)
            .map_err(EngineError::from)
    }

    pub async fn start_previewed_test_run(
        &self,
        preview_id: &str,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestRunInfo, EngineError> {
        self.inner
            .test_service
            .start_previewed_test_run(preview_id, on_event)
            .map_err(EngineError::from)
    }

    pub async fn cancel_test_run(
        &self,
        run_id: &TestRunId,
    ) -> Result<TestCancelResult, EngineError> {
        self.inner
            .test_service
            .cancel_test_run(run_id)
            .map_err(EngineError::from)
    }

    pub async fn start_test_discovery(
        &self,
        refresh: bool,
    ) -> Result<TestDiscoveryHandle, EngineError> {
        self.inner
            .test_service
            .start_test_discovery(refresh)
            .map_err(EngineError::from)
    }

    pub async fn join_test_discovery(&self) -> Result<Option<TestDiscoveryHandle>, EngineError> {
        self.inner
            .test_service
            .join_test_discovery()
            .map_err(EngineError::from)
    }

    pub async fn wait_test_discovery(
        &self,
        handle: &TestDiscoveryHandle,
    ) -> Result<TestCatalogReport, EngineError> {
        self.inner
            .test_service
            .wait_test_discovery(handle)
            .await
            .map_err(EngineError::from)
    }

    pub async fn cancel_test_discovery(
        &self,
        handle: &TestDiscoveryHandle,
    ) -> Result<TestDiscoveryCancelResult, EngineError> {
        self.inner
            .test_service
            .cancel_test_discovery(handle)
            .await
            .map_err(EngineError::from)
    }

    pub async fn recent_test_runs(&self) -> Result<Vec<TestRunInfo>, EngineError> {
        self.inner
            .test_service
            .recent_test_runs()
            .map_err(EngineError::from)
    }

    pub async fn get_test_results(
        &self,
        run_id: Option<&TestRunId>,
    ) -> Result<Option<TestRunRecord>, EngineError> {
        self.inner
            .test_service
            .get_test_results(run_id)
            .map_err(EngineError::from)
    }

    pub async fn start_test_watch(
        &self,
        request: TestRunRequest,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestWatchInfo, EngineError> {
        self.inner
            .test_service
            .start_test_watch(request, on_event)
            .map_err(EngineError::from)
    }

    pub async fn stop_test_watch(
        &self,
        watch_id: &TestWatchId,
    ) -> Result<TestWatchStopResult, EngineError> {
        let service = Arc::clone(&self.inner.test_service);
        let watch_id = watch_id.clone();
        tokio::task::spawn_blocking(move || service.stop_test_watch(&watch_id))
            .await?
            .map_err(EngineError::from)
    }

    pub async fn shutdown_test_service(&self) -> Result<(), EngineError> {
        let service = Arc::clone(&self.inner.test_service);
        tokio::task::spawn_blocking(move || service.shutdown()).await??;
        Ok(())
    }
}

impl Engine {
    pub fn debug_adapter(&self) -> engine_debug::AdapterInfo {
        self.inner.debug.adapter()
    }

    pub async fn debug_install_adapter(&self) -> Result<engine_debug::AdapterInfo, EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.install())
            .await?
            .map_err(EngineError::Debug)
    }

    pub fn debug_subscribe(&self) -> crate::debug::DebugSubscription {
        self.inner.debug.subscribe()
    }

    pub fn debug_snapshot(&self) -> Option<engine_debug::DebugSnapshot> {
        self.inner.debug.snapshot()
    }

    pub fn debug_output(&self) -> Vec<String> {
        self.inner.debug.output()
    }

    pub async fn debug_start(
        &self,
        launch: crate::debug::DebugLaunch,
        breakpoints: Vec<engine_debug::DebugBreakpoint>,
    ) -> Result<engine_debug::DebugSnapshot, EngineError> {
        let root = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .ok_or(EngineError::ProjectNotOpen)?
                .files
                .root
                .clone()
        };
        let test_command = if let crate::debug::DebugLaunch::Test { request } = &launch {
            let service = Arc::clone(&self.inner.test_service);
            let request = request.clone();
            let (command, label) =
                tokio::task::spawn_blocking(move || service.plan_debug_command(&request))
                    .await?
                    .map_err(EngineError::from)?;
            let program = PathBuf::from(command.program);
            let args = command
                .args
                .into_iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            Some((program, args, command.cwd, label))
        } else {
            None
        };
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.start(&root, launch, breakpoints, test_command))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_set_breakpoints(
        &self,
        breakpoints: Vec<engine_debug::DebugBreakpoint>,
    ) -> Result<(), EngineError> {
        let root = {
            let state = self.inner.state.lock().await;
            state
                .project
                .as_ref()
                .ok_or(EngineError::ProjectNotOpen)?
                .files
                .root
                .clone()
        };
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.set_breakpoints(&root, breakpoints))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_continue(&self) -> Result<(), EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.continue_())
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_pause(&self) -> Result<(), EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.pause())
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_step(&self, step: engine_debug::DebugStep) -> Result<(), EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.step(step))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_stack(
        &self,
        thread_id: String,
    ) -> Result<Vec<engine_debug::DebugFrame>, EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.stack(&thread_id))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_scopes(
        &self,
        frame_id: String,
    ) -> Result<Vec<engine_debug::DebugScope>, EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.scopes(&frame_id))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_variables(
        &self,
        reference: String,
    ) -> Result<Vec<engine_debug::DebugVariable>, EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.variables(&reference))
            .await?
            .map_err(EngineError::Debug)
    }

    pub async fn debug_stop(&self) -> Result<(), EngineError> {
        let debug = Arc::clone(&self.inner.debug);
        tokio::task::spawn_blocking(move || debug.stop())
            .await?
            .map_err(EngineError::Debug)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_search::HashingEmbedder;
    use tempfile::tempdir;

    #[test]
    fn no_replace_rename_refuses_an_existing_destination() {
        let dir = tempdir().unwrap();
        let source = dir.path().join("source.txt");
        let destination = dir.path().join("destination.txt");
        std::fs::write(&source, "source\n").unwrap();
        std::fs::write(&destination, "destination\n").unwrap();

        let error = rename_no_replace(&source, &destination).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "source\n");
        assert_eq!(
            std::fs::read_to_string(&destination).unwrap(),
            "destination\n"
        );

        std::fs::remove_file(&destination).unwrap();
        rename_no_replace(&source, &destination).unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "source\n");
    }

    #[tokio::test]
    async fn embedding_job_clears_running_when_pending_and_no_project() {
        let dir = tempdir().unwrap();
        let engine =
            Engine::new_with_embedder(dir.path(), Arc::new(HashingEmbedder::new())).unwrap();
        let inner = Arc::clone(&engine.inner);
        assert!(inner.search.assets_ready());

        assert!(inner.search.begin_job());
        assert!(!inner.search.begin_job());
        assert!(inner.search.job_snapshot().pending);

        run_embedding_job(Arc::clone(&inner)).await;

        let job = inner.search.job_snapshot();
        assert!(
            !job.running,
            "embedding job stayed running without a project"
        );
        assert!(!job.pending, "pending request was not consumed");
    }

    #[tokio::test]
    async fn embedding_job_early_exit_clears_running_after_pending() {
        let dir = tempdir().unwrap();
        let engine = Engine::new(dir.path()).unwrap();
        let inner = Arc::clone(&engine.inner);

        assert!(inner.search.begin_job());
        assert!(inner.search.job_snapshot().running);
        assert!(!inner.search.begin_job());
        assert!(inner.search.job_snapshot().pending);

        run_embedding_job(Arc::clone(&inner)).await;

        let job = inner.search.job_snapshot();
        assert!(
            !job.running,
            "embedding job stayed running after its early-exit path"
        );
        assert!(!job.pending, "pending request was not consumed");
    }
}
