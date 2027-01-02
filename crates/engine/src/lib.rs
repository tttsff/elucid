mod agent;
mod agent_command_rules;
mod agent_context;
mod agent_memory;
mod agent_sandbox;
mod agent_skills;
mod agent_story;
mod agent_usage;
mod agent_voice;
mod agent_workspace;
mod ai;
mod api;
mod attachments;
mod background;
mod code_completion;
mod computer;
#[cfg(unix)]
mod daemon;
#[cfg(not(unix))]
#[path = "daemon_windows.rs"]
mod daemon;
mod debug;
mod desktop;
mod editor_lsp;
mod engine;
mod error;
mod fast_voice;
mod git;
mod index;
mod local_data;
mod mcp;
mod media;
mod memory;
mod memory_import;
mod omni;
mod patching;
mod pipeline;
mod pty;
mod recall;
mod replace;
mod retention;
mod routines;
mod run;
mod schedule;
mod search;
mod selection;
mod shell_integration;
mod skills;
mod source_fallback;
mod staging;
mod story_export;
mod story_test;
mod structure;
mod testing;
mod tinyasr;
mod voice;
mod voice_id;
mod voice_live;
mod web;
mod workspace;

pub use agent::{
    AgentApprovalDecision, AgentFileChangeView, AgentMessageView, AgentMode, AgentSendRequest,
    AgentSessionCreateRequest, AgentSessionDetail, AgentSessionView, AgentStreamEvent,
};
pub use agent_command_rules::{RuleBlock, SessionCommandRule, describe_command};
pub use agent_context::{
    AgentContextItem, AgentContextPreview, AgentContextPreviewItem, AgentContextPreviewLimits,
};
pub use agent_sandbox::{SandboxStatus, sandbox_status};
pub use agent_usage::{AgentContextFill, AgentUsageView};
pub use ai::{
    AiAnswerView, AiExplainRequest, AiKeyStatus, AiPreview, AiPreviewRequest, AiProviderInput,
    AiProviderView, AiSource, AiStreamEvent, AiTarget, AiTurn,
};
pub use api::{
    ApiCheck, ApiCheckOperator, ApiCheckTarget, ApiCollection, ApiDestinationClass,
    ApiHistoryEntry, ApiImportReport, ApiOpenApiImport, ApiOriginGrant, ApiPrepareInput,
    ApiPreparedView, ApiRequestImport, ApiRequestInput, ApiRunInput, ApiRunResult, ApiSavedRequest,
    ApiSecretStatus, ApiSpecView, ApiVariable, ApiWorkspace, ApiWorkspaceSaveInput,
    ApiWorkspaceView,
};
pub use attachments::{
    AgentAttachmentRequest, AttachmentKind, AttachmentLimits, AttachmentRange, ResolvedAttachment,
};
pub use background::BackgroundRead;
pub use code_completion::{
    CodeCompletionRequest, CodeCompletionStatus, CodeCompletionView, is_secret_path,
};
pub use computer::{CameraCapture, CameraDevice, CameraLiveEvent, ComputerCapabilities};
pub use daemon::{DaemonClient, DaemonRequest, DaemonResponse, DaemonSubscription, SessionDaemon};
pub use debug::{DebugLaunch, DebugServiceEvent, DebugSubscription};
pub use desktop::VoiceControl;
pub use editor_lsp::{
    EditorLspDiagnosticSnapshot, EditorLspEventEnvelope, EditorLspService, EditorLspSubscription,
};
#[cfg(test)]
pub(crate) use engine::CommitGate;
pub use engine::{
    Engine, FileWriteRequest, LanguageServerUpdate, MAX_EDITABLE_FILE_BYTES, ManualStart,
    ProjectSummary, SavedFile, SavedFolder, SessionInfo, SourceContent,
};
pub use engine_adapter_api::{AdapterRegistry, AgentSummary, RuntimeCapability};
pub use engine_debug::{
    AdapterInfo, DebugBreakpoint, DebugFrame, DebugScope, DebugSnapshot, DebugStep, DebugVariable,
};
pub use engine_domain::Payload;
pub use engine_evidence::{RepeatedQuery, StoryComparison};
pub use engine_gateway::RecorderInjection;
pub use engine_http::{AddressClass, ApiHttpHeader, ApiHttpResponse};
pub use engine_languages::lsp::editor::{EditorSessionCommand, EditorSessionEvent};
pub use engine_languages::lsp::{LanguageServerState, LanguageServerStatus};
pub use engine_launch::{DetectionOutcome, RunPlan};
pub use engine_search::{
    EmbeddingModelInfo, ModelAssetStatus, SearchMode, SearchRequest, SearchResponse, SearchResult,
};
pub use engine_speech::LanguageMode;
pub use engine_store::{
    AgentDataUsage, AgentDeleteCounts, AgentProfileRecord, LspTrustDecision, MemoryCategory,
    MemoryEntryRecord, MemoryImportBatchStatus, MemoryImportUndoConflict,
    MemoryImportUndoConflictKind, MemoryImportUndoOutcome, MemoryOrigin, MemoryProposalAction,
    MemoryProposalRecord, MemoryScope, MemoryTarget, StoreEvidenceUsage as EvidenceUsage,
    StorePruneReport as PruneReport,
};
pub use engine_testing::{
    ProviderStatus as TestProviderStatus, TestCatalog, TestCatalogError, TestCatalogReport,
    TestCoverageSummary, TestItem, TestItemKind, TestLocation, TestProfile, TestProfileKind,
    TestResult, TestRoot, TestRunRequest, TestRunSummary, TestScope, TestStatus,
};
pub use engine_ucm::{ArchitectureGroup, RelatedNode, SymbolContext, UcmNode};
pub use engine_workspace::git::GitCommandOutput;
pub use engine_workspace::git_trust::{GitTrustPreview, GitTrustRecord};
pub use engine_workspace::git_write::{GitCommitResult, GitIdentity, GitWriteState};
pub use error::EngineError;
pub use fast_voice::{FastVoiceState, FastVoiceStatus};
pub use git::{EngineGitService, GitGutterView};
pub use index::{IndexReport, IndexRunState, IndexStage, IndexStatus, ProviderStatus};
pub use local_data::{
    LocalDataStatus, checkpoint_complete, redact_mutating_arguments, redact_mutating_tool_metadata,
};
pub use mcp::{McpSecretInput, McpServerInput, McpServerView, McpTestResult, McpToolChanges};
pub use media::MediaOpenResult;
pub use memory::{
    MemoryClear, MemoryClearReport, MemoryDeleteReport, MemoryEntryView, MemoryError, MemoryInput,
    MemoryOverview, MemoryPatch, MemoryReviewAction, MemoryReviewDecision, MemoryReviewOutcome,
    MemoryScopeOverview, MemoryService, MemorySweepReport,
};
pub use memory_import::{
    MEMORY_IMPORT_FORMAT, MEMORY_IMPORT_MAX_BYTES, MEMORY_IMPORT_MAX_ENTRIES,
    MEMORY_IMPORT_VERSION, MEMORY_TOKEN_TTL_MS, MemoryExportResult, MemoryImportBatchView,
    MemoryImportEffects, MemoryImportEntryPreview, MemoryImportOptions, MemoryImportPreview,
    MemoryImportProjectMapping, MemoryImportResult, MemoryImportScopeEffect, MemoryImportService,
    MemoryImportTargetMapping, MemoryProfileDiff, MemoryProfileDiffLine, MemoryProfileDiffLineKind,
    MemoryProjectRef, MemoryStagingCounts, MemoryTokenRegistry,
};
pub use omni::{
    OmniModelState, OmniModelStatus, OmniRuntimeSettings, OmniRuntimeStatus, ScreenCapture,
};
pub use patching::{
    AgentChangeSetDecision, AgentChangeSetDecisionOutcome, AgentChangeSetResult,
    AgentChangeSetView, ChangeHunkView, PatchFileRequest, TextEditInput,
};
pub use pty::{TerminalEvent, TerminalEventEnvelope, TerminalInfo, TerminalOpenRequest};
pub use recall::{
    MEMORY_CROSS_PROJECT_RECALL_SETTING_KEY, MemorySettings, MemorySettingsUpdate, RecallError,
    RecallService, SESSION_READ_LIMIT_DEFAULT, SESSION_READ_LIMIT_MAX,
    SESSION_READ_MESSAGE_MAX_CHARS, SESSION_SEARCH_LIMIT_DEFAULT, SESSION_SEARCH_LIMIT_MAX,
    SESSION_SEARCH_QUERY_MAX_CHARS, SESSION_SNIPPET_MAX_CHARS, SessionRead, SessionReadMessage,
    SessionSearchHit, SessionSearchResponse,
};
pub use replace::ReplacePrepareRequest;
pub use retention::RetentionPolicy;
pub use routines::VoiceRoutine;
pub use run::{
    Capabilities, Capability, LanguageServersCapability, PlanDiffEntry, ReadingCapability,
    RunPlanView, RunSessionState, SearchCapability, SessionNodeInfo, TerminalCommand,
    TerminalResult,
};
pub use schedule::{Schedule, ScheduleFired};
pub use search::{EmbeddingJobStatus, SearchStatus};
pub use selection::{
    PathSelectionPurpose, PathSelectionService, PathSelectionToken, SKILL_TOKEN_TTL_MS,
    SelectedPath, SelectionError, SkillRootScope,
};
pub use shell_integration::PreparedShellIntegration;
pub use skills::{
    SkillCandidate, SkillCandidateStatus, SkillCreateRequest, SkillCreateScope, SkillDeleteRequest,
    SkillDetail, SkillExportRequest, SkillExportResult, SkillExportStatus, SkillFinding,
    SkillFindingKind, SkillFindingSeverity, SkillImportCandidate, SkillImportConflict,
    SkillImportDestination, SkillImportPreview, SkillInvocationInfo, SkillLimits, SkillManifest,
    SkillManifestFile, SkillManifestFileKind, SkillModelCatalogEntry, SkillOperationLogEntry,
    SkillOperationOutcome, SkillPreview, SkillResourceKind, SkillResourceNode, SkillRiskSummary,
    SkillRootRecord, SkillRootSuggestion, SkillRootsUpdateRequest, SkillScope,
    SkillSetEnabledRequest, SkillStagingCounts, SkillTrustCurrentEntry, SkillUpdateRequest,
    SkillUserChoice, SkillsError, SkillsOverview, SkillsService,
};
pub use staging::{
    SkillTokenRegistry, StagedCandidate, StagingError, copy_verified_tree_to_staging,
    is_safe_token, remove_staging_dir,
};
pub use story_export::{
    StoryExportStatus, default_story_data_dir, run_story_cli, run_story_mcp_stdio,
    story_mcp_data_dir, story_mcp_project,
};
pub use story_test::{StoryTestPreview, StoryTestPreviewRequest, StoryTestSaveRequest};
pub use structure::{StructureFile, StructureOverview};
pub use testing::{
    TestCancelResult, TestCatalogPage, TestCatalogSnapshot, TestCommandPreview,
    TestDiscoveryCancelResult, TestDiscoveryHandle, TestDiscoveryId, TestOutputStream,
    TestPreviewRelease, TestRunId, TestRunInfo, TestRunOutput, TestRunPhase, TestRunPreview,
    TestRunRecord, TestRunStatus, TestServiceError, TestServiceEvent, TestServiceEventKind,
    TestWatchId, TestWatchInfo, TestWatchState, TestWatchStopResult, TestWatchTrigger,
};
pub use tinyasr::{TinyAsrPackStatus, TinyAsrState, TinyAsrStatus, TinyAsrTranscript};
pub use voice::{
    VoiceAudio, VoiceCaptureInfo, VoiceInputBackend, VoiceInputDevice, VoiceRecordingLevel,
    VoiceSettings, VoiceSpeakRequest, VoiceStatus, VoiceTranscript,
};
pub use voice_id::{VoiceIdEnrollment, VoiceIdModelState, VoiceIdStatus};
pub use voice_live::{VoiceLiveEvent, VoiceOutcome, VoicePhase};
pub use web::{WebSettings, WebStatus};
pub use workspace::{
    WorkspaceError, WorkspaceEvent, WorkspaceEventEnvelope, WorkspacePreferences,
    WorkspacePurgeReport, WorkspaceService,
};

/// AppImage runtimes export `PYTHONHOME` and `PYTHONPATH` pointing inside the
/// AppImage mount. The mount has no Python standard library, so child `python3`
/// processes (the voice bridge, Python instrumentation, terminal commands)
/// abort with `ModuleNotFoundError: No module named 'encodings'`. Remove such
/// values from a child command so the system Python is used instead.
pub fn strip_appimage_python_env(command: &mut std::process::Command) {
    let Some(appdir) = std::env::var_os("APPDIR") else {
        return;
    };
    let appdir = std::path::PathBuf::from(appdir);
    for name in ["PYTHONHOME", "PYTHONPATH"] {
        let Some(value) = std::env::var_os(name) else {
            continue;
        };
        if python_env_points_into(&appdir, &value) {
            command.env_remove(name);
        }
    }
}

fn python_env_points_into(appdir: &std::path::Path, value: &std::ffi::OsStr) -> bool {
    std::env::split_paths(value).any(|entry| entry.starts_with(appdir))
}

#[cfg(test)]
mod appimage_env_tests {
    use super::python_env_points_into;
    use std::ffi::OsStr;
    use std::path::Path;

    #[test]
    fn detects_appimage_polluted_python_env() {
        let appdir = Path::new("/tmp/.mount_ElucidXXXX");
        assert!(python_env_points_into(
            appdir,
            OsStr::new("/tmp/.mount_ElucidXXXX/usr/")
        ));
        assert!(python_env_points_into(
            appdir,
            OsStr::new("/tmp/.mount_ElucidXXXX/usr/share/pyshared/:")
        ));
        assert!(!python_env_points_into(
            appdir,
            OsStr::new("/usr/lib/python3.14")
        ));
        assert!(!python_env_points_into(
            appdir,
            OsStr::new("/tmp/elsewhere")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_code::FileState;
    use engine_domain::{ActionId, SessionId};
    use engine_languages::lsp::LspServerSetting;
    use engine_launch::{ProcessSpec, start_process};
    use engine_store::Store;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use tempfile::tempdir;

    const MANUAL_HTTP_SCRIPT: &str = r#"const http=require("node:http");http.createServer((request,response)=>{response.writeHead(200,{"content-type":"text/html"});response.end("<!doctype html><html><head></head><body>ok</body></html>");}).listen(Number(process.env.PORT),"127.0.0.1");"#;

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn write_project(root: &Path) {
        let path = root.join("web/src/App.tsx");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            path,
            "export function App() { return <button>Load order</button>; }\n",
        )
        .unwrap();
    }

    fn write_text(root: &Path, relative: &str, text: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, text).unwrap();
    }

    async fn wait_for_refresh(engine: &Engine, previous: Option<i64>) -> IndexStatus {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = engine.index_status();
            if status.state != IndexRunState::Running && status.indexed_at_ms != previous {
                return status;
            }
            if Instant::now() >= deadline {
                panic!("watcher did not produce a new index before the deadline: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn wait_for_index(engine: &Engine) -> IndexStatus {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let status = engine.index_status();
            if status.state != IndexRunState::Running {
                return status;
            }
            if Instant::now() >= deadline {
                panic!("index did not finish before the deadline: {status:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn lsp_test_server() -> std::path::PathBuf {
        let executable = std::env::current_exe().unwrap();
        let name = format!("engine-lsp-test-server{}", std::env::consts::EXE_SUFFIX);
        executable
            .ancestors()
            .skip(1)
            .map(|directory| directory.join(&name))
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| {
                panic!("build the test server first: cargo build -p engine-lsp-test-server")
            })
    }

    fn lsp_fixture_root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/lsp-provider")
            .canonicalize()
            .unwrap()
    }

    fn lsp_command(mode: &str, log: &Path) -> String {
        format!(
            "'{}' --mode {mode} --log-methods '{}'",
            lsp_test_server().display(),
            log.display()
        )
    }

    fn store_enabled_typescript(data_dir: &Path, command: String) {
        let store = Store::open(data_dir).unwrap();
        store
            .set_lsp_server_setting(&LspServerSetting {
                server_id: "typescript".into(),
                enabled: true,
                command: Some(command),
            })
            .unwrap();
    }

    async fn wait_for_log(path: &Path, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok(text) = fs::read_to_string(path)
                && text.contains(needle)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "test-server log {} never contained {needle:?}",
                path.display()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn lsp_update(enabled: bool, command: Option<String>) -> LanguageServerUpdate {
        LanguageServerUpdate {
            id: "typescript".into(),
            enabled,
            command,
        }
    }

    fn write_many_files(root: &Path, count: usize) {
        let directory = root.join("many");
        fs::create_dir_all(&directory).unwrap();
        for index in 0..count {
            fs::write(
                directory.join(format!("file-{index:05}.txt")),
                format!("plain text {index}\n"),
            )
            .unwrap();
        }
    }

    fn report_file<'a>(report: &'a IndexReport, path: &str) -> &'a engine_code::ProjectFileInfo {
        report
            .files
            .iter()
            .find(|file| file.relative_path == path)
            .unwrap_or_else(|| panic!("missing reported file {path}"))
    }

    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn engine_is_send_sync_static() {
        assert_send_sync::<Engine>();
    }

    #[tokio::test]
    async fn open_project_returns_summary_and_rejects_bad_roots() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        fs::create_dir_all(project_root.join("node_modules/pkg")).unwrap();
        fs::write(
            project_root.join("node_modules/pkg/index.js"),
            "export function ignored() {}\n",
        )
        .unwrap();
        let engine = Engine::new(&data_dir).unwrap();

        let summary = engine.open_project(&project_root).await.unwrap();
        let expected_root = project_root
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(summary.root, expected_root);
        assert_eq!(summary.files, 0);
        assert_eq!(summary.ucm_nodes, 0);

        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 2);
        assert!(status.ucm_nodes > 0);
        assert!(status.ucm_edges > 0);
        assert!(status.indexed_at_ms.is_some());
        let report = engine.index_report().await.unwrap();
        assert_eq!(report.root, expected_root);
        assert_eq!(report.files.len(), 2);
        assert_eq!(report.errors, Vec::new());
        assert!(report.providers.iter().any(|provider| {
            provider.id == "tree-sitter" && provider.nodes > 0 && provider.edges > 0
        }));

        let not_a_directory = project_root.join("web/src/App.tsx");
        assert!(engine.open_project(&not_a_directory).await.is_err());
    }

    #[tokio::test]
    async fn open_project_excludes_engine_data_inside_the_project() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("home");
        write_project(&project_root);
        let data_dir = project_root.join(".engine-data");
        let engine = Engine::new(&data_dir).unwrap();
        fs::write(data_dir.join("secret.txt"), "engine state").unwrap();

        let summary = engine.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 0);
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        engine.set_include_excluded(true).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        assert!(engine.read_source(".engine-data/secret.txt").await.is_err());
    }

    #[tokio::test]
    async fn read_source_rejects_traversal_absolute_and_symlink_escape() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let outside = dir.path().join("secret.txt");
        fs::write(&outside, "secret").unwrap();
        let link = project_root.join("leak.txt");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        let source = engine.read_source("web/src/App.tsx").await.unwrap();
        assert!(source.content.contains("Load order"));
        assert_eq!(source.file_hash.len(), 64);
        fs::write(project_root.join("web/src/App.tsx"), "changed\n").unwrap();
        let changed = engine.read_source("web/src/App.tsx").await.unwrap();
        assert_ne!(changed.file_hash, source.file_hash);

        assert!(engine.read_source("../secret.txt").await.is_err());
        assert!(engine.read_source(outside.to_str().unwrap()).await.is_err());
        #[cfg(unix)]
        assert!(engine.read_source("leak.txt").await.is_err());
        #[cfg(unix)]
        fs::remove_file(&link).unwrap();
    }

    #[tokio::test]
    async fn read_source_replaces_invalid_utf8() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        fs::write(project_root.join("bad.txt"), [0xff, b'a']).unwrap();
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        let source = engine.read_source("bad.txt").await.unwrap();
        assert_eq!(source.path, "bad.txt");
        assert!(source.content.contains('\u{fffd}'));
        assert!(source.content.ends_with('a'));
    }

    #[tokio::test]
    async fn start_manual_requires_project_and_valid_port() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();

        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["server.mjs".into()],
                    port: 3000,
                })
                .await,
            Err(EngineError::ProjectNotOpen)
        ));

        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;
        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["server.mjs".into()],
                    port: 0,
                })
                .await,
            Err(EngineError::InvalidPort)
        ));
    }

    #[tokio::test]
    async fn reopening_serves_the_persisted_index_before_refreshing() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);

        let first = Engine::new(&data_dir).unwrap();
        first.open_project(&project_root).await.unwrap();
        let first_status = wait_for_index(&first).await;
        assert_eq!(first_status.state, IndexRunState::Ready);
        assert_eq!(first_status.files, 1);
        drop(first);

        let second = Engine::new(&data_dir).unwrap();
        let summary = second.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 1);
        assert!(summary.ucm_nodes > 0);
        let status = wait_for_index(&second).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        let report = second.index_report().await.unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(
            report
                .providers
                .iter()
                .any(|provider| provider.id == "tree-sitter")
        );
    }

    #[tokio::test]
    async fn index_report_requires_an_open_project_and_cancel_is_idempotent() {
        let dir = tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        assert_eq!(engine.index_status().state, IndexRunState::Idle);
        assert!(engine.index_status().root.is_none());
        assert!(matches!(
            engine.index_report().await,
            Err(EngineError::ProjectNotOpen)
        ));
        engine.cancel_index().await.unwrap();
    }

    #[tokio::test]
    async fn cancelling_a_refresh_keeps_the_last_committed_snapshot() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let first = Engine::new(&data_dir).unwrap();
        first.open_project(&project_root).await.unwrap();
        wait_for_index(&first).await;
        drop(first);

        write_many_files(&project_root, 2_000);
        let second = Engine::new(&data_dir).unwrap();
        let summary = second.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 1);
        assert_eq!(second.index_status().state, IndexRunState::Running);
        second.cancel_index().await.unwrap();
        let cancelled = second.index_status();
        assert_eq!(cancelled.state, IndexRunState::Cancelled);
        assert_eq!(cancelled.files, 1);
        assert_eq!(second.index_report().await.unwrap().files.len(), 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(second.index_status().state, IndexRunState::Cancelled);
        assert_eq!(second.index_report().await.unwrap().files.len(), 1);
    }

    #[tokio::test]
    async fn switching_projects_ignores_an_older_running_job() {
        let dir = tempdir().unwrap();
        let first_root = dir.path().join("first");
        let second_root = dir.path().join("second");
        let data_dir = dir.path().join("data");
        write_project(&first_root);
        write_many_files(&first_root, 2_000);
        write_project(&second_root);
        let engine = Engine::new(&data_dir).unwrap();

        engine.open_project(&first_root).await.unwrap();
        assert_eq!(engine.index_status().state, IndexRunState::Running);
        engine.open_project(&second_root).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        let report = engine.index_report().await.unwrap();
        assert_eq!(
            report.root,
            second_root.canonicalize().unwrap().to_string_lossy()
        );
        assert_eq!(report.files.len(), 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let report = engine.index_report().await.unwrap();
        assert_eq!(
            report.root,
            second_root.canonicalize().unwrap().to_string_lossy()
        );
        assert_eq!(report.files.len(), 1);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_refresh_keeps_the_last_committed_snapshot() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let first = Engine::new(&data_dir).unwrap();
        first.open_project(&project_root).await.unwrap();
        wait_for_index(&first).await;
        drop(first);

        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o000)).unwrap();
        let unreadable_as_root = fs::read_dir(&project_root).is_ok();
        if unreadable_as_root {
            fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }

        let second = Engine::new(&data_dir).unwrap();
        let summary = second.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 1);
        let status = wait_for_index(&second).await;
        assert_eq!(status.state, IndexRunState::Error);
        assert!(status.error.is_some());
        assert_eq!(status.files, 1);
        assert_eq!(second.index_report().await.unwrap().files.len(), 1);
        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn index_controls_require_an_open_project() {
        let dir = tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();

        assert!(matches!(
            engine.rebuild_index().await,
            Err(EngineError::ProjectNotOpen)
        ));
        assert!(matches!(
            engine.delete_index().await,
            Err(EngineError::ProjectNotOpen)
        ));
        assert!(matches!(
            engine.set_include_excluded(true).await,
            Err(EngineError::ProjectNotOpen)
        ));
    }

    #[tokio::test]
    async fn rebuild_index_refreshes_after_file_changes() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;
        assert_eq!(engine.index_report().await.unwrap().files.len(), 1);

        fs::write(
            project_root.join("web/src/New.tsx"),
            "export function New() { return <main />; }\n",
        )
        .unwrap();
        engine.rebuild_index().await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 2);
        let report = engine.index_report().await.unwrap();
        assert_eq!(report.files.len(), 2);
        assert!(
            report
                .files
                .iter()
                .any(|file| file.relative_path == "web/src/New.tsx")
        );
    }

    #[tokio::test]
    async fn delete_index_clears_store_and_preserves_settings_until_rebuild() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let root = project_root.canonicalize().unwrap();
        {
            let store = Store::open(&data_dir).unwrap();
            store.ensure_project(&root, "project").unwrap();
            store.set_include_excluded(&root, true).unwrap();
            store
                .set_user_excluded(&root, &["generated".to_owned()])
                .unwrap();
        }

        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;
        let report = engine.index_report().await.unwrap();
        assert!(report.include_excluded);
        assert_eq!(report.files.len(), 1);

        engine.delete_index().await.unwrap();
        let status = engine.index_status();
        assert_eq!(status.state, IndexRunState::Idle);
        assert_eq!(status.files, 0);
        assert_eq!(status.ucm_nodes, 0);
        assert_eq!(status.indexed_at_ms, None);
        assert!(status.include_excluded);
        let report = engine.index_report().await.unwrap();
        assert!(report.files.is_empty());
        assert!(report.include_excluded);
        {
            let store = Store::open(&data_dir).unwrap();
            assert!(store.load_project_index(&root).unwrap().is_none());
            let project = store.project(&root).unwrap().unwrap();
            assert!(project.include_excluded);
            assert_eq!(project.user_excluded, vec!["generated".to_owned()]);
        }

        engine.rebuild_index().await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        assert_eq!(engine.index_report().await.unwrap().files.len(), 1);
        {
            let store = Store::open(&data_dir).unwrap();
            assert!(store.load_project_index(&root).unwrap().is_some());
        }

        engine.delete_index().await.unwrap();
        drop(engine);
        let second = Engine::new(&data_dir).unwrap();
        let summary = second.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 0);
        let status = wait_for_index(&second).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        let report = second.index_report().await.unwrap();
        assert!(report.include_excluded);
        let store = Store::open(&data_dir).unwrap();
        let project = store.project(&root).unwrap().unwrap();
        assert!(project.include_excluded);
        assert_eq!(project.user_excluded, vec!["generated".to_owned()]);
    }

    #[tokio::test]
    async fn delete_during_a_refresh_prevents_the_running_job_from_committing() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let first = Engine::new(&data_dir).unwrap();
        first.open_project(&project_root).await.unwrap();
        wait_for_index(&first).await;
        drop(first);

        write_many_files(&project_root, 2_000);
        let engine = Engine::new(&data_dir).unwrap();
        let summary = engine.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 1);
        assert_eq!(engine.index_status().state, IndexRunState::Running);
        engine.delete_index().await.unwrap();
        assert_eq!(engine.index_status().state, IndexRunState::Idle);
        assert!(engine.index_report().await.unwrap().files.is_empty());
        let root = project_root.canonicalize().unwrap();
        {
            let store = Store::open(&data_dir).unwrap();
            assert!(store.load_project_index(&root).unwrap().is_none());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(engine.index_status().state, IndexRunState::Idle);
        let store = Store::open(&data_dir).unwrap();
        assert!(store.load_project_index(&root).unwrap().is_none());
    }

    #[tokio::test]
    async fn include_excluded_reindexes_and_preserves_user_exclusions_across_restart() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        fs::create_dir_all(project_root.join("node_modules/pkg")).unwrap();
        fs::write(
            project_root.join("node_modules/pkg/index.js"),
            "export function ignored() {}\n",
        )
        .unwrap();
        let root = project_root.canonicalize().unwrap();
        {
            let store = Store::open(&data_dir).unwrap();
            store.ensure_project(&root, "project").unwrap();
            store
                .set_user_excluded(&root, &["generated".to_owned()])
                .unwrap();
        }

        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;
        let report = engine.index_report().await.unwrap();
        assert!(!report.include_excluded);
        assert_eq!(
            report_file(&report, "node_modules/pkg/index.js").state,
            FileState::Excluded
        );

        engine.set_include_excluded(true).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        let report = engine.index_report().await.unwrap();
        assert!(report.include_excluded);
        assert_eq!(
            report_file(&report, "node_modules/pkg/index.js").state,
            FileState::Parsed
        );
        {
            let store = Store::open(&data_dir).unwrap();
            let project = store.project(&root).unwrap().unwrap();
            assert!(project.include_excluded);
            assert_eq!(project.user_excluded, vec!["generated".to_owned()]);
        }

        drop(engine);
        let second = Engine::new(&data_dir).unwrap();
        let summary = second.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 2);
        let status = wait_for_index(&second).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        let report = second.index_report().await.unwrap();
        assert_eq!(
            report_file(&report, "node_modules/pkg/index.js").state,
            FileState::Parsed
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_rebuild_keeps_the_last_committed_index() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&project_root).is_ok() {
            fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        engine.rebuild_index().await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Error);
        assert!(status.error.is_some());
        assert_eq!(status.files, 1);
        assert_eq!(engine.index_report().await.unwrap().files.len(), 1);
        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[tokio::test]
    async fn watcher_event_after_an_error_starts_a_new_refresh() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read_dir(&project_root).is_ok() {
            fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
            return;
        }
        engine.rebuild_index().await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Error);

        fs::set_permissions(&project_root, fs::Permissions::from_mode(0o755)).unwrap();
        write_text(
            &project_root,
            "web/src/AfterError.tsx",
            "export function AfterError() { return <main />; }\n",
        );
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = engine.index_status();
            if status.state == IndexRunState::Ready && status.files == 2 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "watcher event after Error did not start a new refresh: {status:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .files
                .iter()
                .any(|file| file.relative_path == "web/src/AfterError.tsx")
        );
    }

    #[tokio::test]
    async fn watcher_event_during_a_commit_becomes_a_pending_refresh() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        let gate = std::sync::Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&project_root).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index job did not reach the commit gate");

        write_text(
            &project_root,
            "web/src/Pending.tsx",
            "export function Pending() { return <main />; }\n",
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while !engine.index_pending_watch() {
            assert!(
                Instant::now() < deadline,
                "watcher did not queue a pending refresh while the job was running"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        gate.release();

        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let status = engine.index_status();
            if status.state == IndexRunState::Ready && status.files == 2 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "pending refresh did not commit the new file: {status:?}"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let report = engine.index_report().await.unwrap();
        assert_eq!(report.files.len(), 2);
        assert!(
            report
                .files
                .iter()
                .any(|file| file.relative_path == "web/src/Pending.tsx")
        );
    }

    #[tokio::test]
    async fn watcher_refreshes_when_a_project_file_changes() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let previous = status.indexed_at_ms;

        fs::write(
            project_root.join("web/src/New.tsx"),
            "export function New() { return <main />; }\n",
        )
        .unwrap();
        let status = wait_for_refresh(&engine, previous).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 2);
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .files
                .iter()
                .any(|file| file.relative_path == "web/src/New.tsx")
        );
    }

    #[tokio::test]
    async fn engine_data_directory_does_not_trigger_watcher_loops() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        write_project(&project_root);
        let data_dir = project_root.join(".engine-data");
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 1);
        let indexed_at = status.indexed_at_ms;

        tokio::time::sleep(Duration::from_millis(800)).await;
        let status = engine.index_status();
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.indexed_at_ms, indexed_at);
        let report = engine.index_report().await.unwrap();
        assert_eq!(report.files.len(), 1);
        assert!(
            report
                .files
                .iter()
                .all(|file| !file.relative_path.starts_with(".engine-data/"))
        );
    }

    #[tokio::test]
    async fn delete_stops_automatic_refresh_until_rebuild_restarts_it() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;
        engine.delete_index().await.unwrap();
        assert_eq!(engine.index_status().state, IndexRunState::Idle);

        fs::write(
            project_root.join("web/src/AfterDelete.tsx"),
            "export function AfterDelete() { return <main />; }\n",
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(engine.index_status().state, IndexRunState::Idle);
        assert!(engine.index_report().await.unwrap().files.is_empty());

        engine.rebuild_index().await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 2);
        let previous = status.indexed_at_ms;
        fs::write(
            project_root.join("web/src/Second.tsx"),
            "export function Second() { return <main />; }\n",
        )
        .unwrap();
        let status = wait_for_refresh(&engine, previous).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.files, 3);
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .files
                .iter()
                .any(|file| file.relative_path == "web/src/Second.tsx")
        );
    }

    #[tokio::test]
    async fn switching_projects_ignores_events_from_the_old_watcher() {
        let dir = tempdir().unwrap();
        let first_root = dir.path().join("first");
        let second_root = dir.path().join("second");
        let data_dir = dir.path().join("data");
        write_project(&first_root);
        write_project(&second_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&first_root).await.unwrap();
        wait_for_index(&engine).await;
        engine.open_project(&second_root).await.unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let indexed_at = status.indexed_at_ms;
        let expected_root = second_root
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();

        fs::write(
            first_root.join("web/src/OldWatcher.tsx"),
            "export function OldWatcher() { return <main />; }\n",
        )
        .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        let status = engine.index_status();
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(status.indexed_at_ms, indexed_at);
        let report = engine.index_report().await.unwrap();
        assert_eq!(report.root, expected_root);
        assert_eq!(report.files.len(), 1);
    }

    #[tokio::test]
    async fn structure_overview_and_navigation_follow_the_active_index() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        write_text(
            &project_root,
            "server/order.py",
            "def handle_order():\n    return helper()\n\ndef helper():\n    return 1\n",
        );
        write_text(
            &project_root,
            "web/src/callers.ts",
            "export function run() { return App(); }\n",
        );
        write_text(
            &project_root,
            "web/src/broken.ts",
            "export function broken( {",
        );
        write_text(&project_root, "README.md", "# Engine\n");
        fs::write(project_root.join("image.png"), [0_u8, 1, 2, 3]).unwrap();
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        let overview = engine.structure_overview().await.unwrap();
        assert_eq!(
            overview.root,
            project_root
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        );
        let paths: Vec<_> = overview
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "README.md",
                "server/order.py",
                "web/src/App.tsx",
                "web/src/broken.ts",
                "web/src/callers.ts"
            ]
        );
        assert!(overview.total_symbols >= 4);
        assert!(overview.architecture.iter().any(|group| {
            group.key == "server" && group.language.as_deref() == Some("python") && group.files == 1
        }));
        assert!(overview.architecture.iter().any(|group| {
            group.key == "web"
                && group.language.as_deref() == Some("typescript")
                && group.files == 2
        }));
        assert!(
            overview
                .architecture
                .iter()
                .any(|group| { group.key == "." && group.language.as_deref() == Some("markdown") })
        );

        let outline = engine.file_outline("web/src/App.tsx").await.unwrap();
        let app = outline.iter().find(|node| node.name == "App").unwrap();
        let context = engine.symbol_context(&app.id.0).await.unwrap();
        assert_eq!(context.node.name, "App");
        assert!(context.definitions.iter().any(|node| node.id == app.id));
        assert!(
            context
                .callers
                .iter()
                .any(|related| related.node.name == "run")
        );
        assert!(
            engine
                .file_outline("web/src/broken.ts")
                .await
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            engine.file_outline("image.png").await,
            Err(EngineError::ProjectFileNotFound(_))
        ));
        assert!(matches!(
            engine.file_outline("../outside").await,
            Err(EngineError::ProjectFileNotFound(_))
        ));
        assert!(matches!(
            engine.symbol_context("missing-node").await,
            Err(EngineError::UcmNodeNotFound(_))
        ));

        engine.delete_index().await.unwrap();
        let empty = engine.structure_overview().await.unwrap();
        assert!(empty.files.is_empty());
        assert_eq!(empty.total_symbols, 0);
        assert!(empty.architecture.is_empty());
        assert!(matches!(
            engine.file_outline("web/src/App.tsx").await,
            Err(EngineError::ProjectFileNotFound(_))
        ));
        assert!(matches!(
            engine.symbol_context(&app.id.0).await,
            Err(EngineError::UcmNodeNotFound(_))
        ));
    }

    #[tokio::test]
    async fn symbol_navigation_does_not_leak_between_projects() {
        let dir = tempdir().unwrap();
        let first_root = dir.path().join("first");
        let second_root = dir.path().join("second");
        let data_dir = dir.path().join("data");
        write_project(&first_root);
        write_text(
            &second_root,
            "server/order.py",
            "def order():\n    return 1\n",
        );
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&first_root).await.unwrap();
        wait_for_index(&engine).await;
        let outline = engine.file_outline("web/src/App.tsx").await.unwrap();
        let app_id = outline
            .iter()
            .find(|node| node.name == "App")
            .unwrap()
            .id
            .clone();

        engine.open_project(&second_root).await.unwrap();
        wait_for_index(&engine).await;
        assert!(matches!(
            engine.symbol_context(&app_id.0).await,
            Err(EngineError::UcmNodeNotFound(_))
        ));
        assert!(matches!(
            engine.file_outline("web/src/App.tsx").await,
            Err(EngineError::ProjectFileNotFound(_))
        ));
    }

    #[tokio::test]
    async fn structure_queries_require_an_open_project() {
        let dir = tempdir().unwrap();
        let engine = Engine::new(&dir.path().join("data")).unwrap();
        assert!(matches!(
            engine.structure_overview().await,
            Err(EngineError::ProjectNotOpen)
        ));
        assert!(matches!(
            engine.file_outline("web/src/App.tsx").await,
            Err(EngineError::ProjectNotOpen)
        ));
        assert!(matches!(
            engine.symbol_context("node").await,
            Err(EngineError::ProjectNotOpen)
        ));
    }

    #[test]
    fn engine_new_cleans_stale_records() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        fs::create_dir_all(&data_dir).unwrap();
        let session_id = SessionId::generate();
        let running = start_process(
            &ProcessSpec {
                program: "sleep".into(),
                args: vec!["30".into()],
                cwd: data_dir.clone(),
                env: BTreeMap::new(),
            },
            &session_id,
            &data_dir,
        )
        .unwrap();
        let record = data_dir.join("sessions").join(format!("{session_id}.json"));
        assert!(record.exists());
        drop(running);

        let _engine = Engine::new(&data_dir).unwrap();
        assert!(!record.exists());
    }

    #[tokio::test]
    async fn start_manual_starts_and_stop_session_is_idempotent() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        wait_for_index(&engine).await;

        let failed = engine
            .start_manual(ManualStart {
                program: "engine-program-that-does-not-exist".into(),
                args: Vec::new(),
                port: 8787,
            })
            .await;
        assert!(
            matches!(failed, Err(EngineError::Launch(_))),
            "unexpected failed-start result: {failed:?}"
        );

        let info = engine
            .start_manual(ManualStart {
                program: "node".into(),
                args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
                port: free_port(),
            })
            .await
            .unwrap();
        assert!(info.preview_url.starts_with("http://127.0.0.1:"));
        assert!(info.preview_url.ends_with('/'));
        assert!(info.ingest_url.starts_with("http://127.0.0.1:"));
        assert!(!info.ingest_url.ends_with("/v1/traces"));

        assert!(matches!(
            engine
                .start_manual(ManualStart {
                    program: "node".into(),
                    args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
                    port: free_port(),
                })
                .await,
            Err(EngineError::SessionActive)
        ));
        assert!(matches!(
            engine.open_project(&project_root).await,
            Err(EngineError::SessionActive)
        ));
        assert!(engine.actions().unwrap().is_empty());
        assert!(engine.story(&ActionId::generate()).unwrap().is_none());

        let record = data_dir
            .join("sessions")
            .join(format!("{}-app.json", info.session_id));
        assert!(record.exists());
        assert!(info.nodes.iter().any(|node| node.id == "app"));
        assert_eq!(info.state, RunSessionState::Running);
        engine.stop_session().await.unwrap();
        assert!(!record.exists());
        engine.stop_session().await.unwrap();
    }
    #[tokio::test]
    async fn include_excluded_waits_for_an_in_flight_index_commit() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        write_text(
            &project_root,
            "node_modules/pkg/index.js",
            "export function ignored() {}\n",
        );
        let engine = Engine::new(&data_dir).unwrap();
        let gate = std::sync::Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&project_root).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index job did not reach the commit gate");

        let setting_engine = engine.clone();
        let setting = tokio::spawn(async move { setting_engine.set_include_excluded(true).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !setting.is_finished(),
            "an include-excluded decision completed while an older commit was in flight"
        );

        gate.release();
        tokio::time::timeout(Duration::from_secs(10), setting)
            .await
            .expect("include-excluded decision did not resume after the commit")
            .unwrap()
            .unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        let report = engine.index_report().await.unwrap();
        assert!(report.include_excluded);
        assert_eq!(
            report
                .files
                .iter()
                .find(|file| file.relative_path == "node_modules/pkg/index.js")
                .unwrap()
                .state,
            FileState::Parsed
        );
    }

    #[tokio::test]
    async fn project_switch_waits_for_an_in_flight_index_commit() {
        let dir = tempdir().unwrap();
        let first_root = dir.path().join("first");
        let second_root = dir.path().join("second");
        let data_dir = dir.path().join("data");
        write_project(&first_root);
        write_project(&second_root);
        let engine = Engine::new(&data_dir).unwrap();
        let gate = std::sync::Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&first_root).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index job did not reach the commit gate");

        let switch_engine = engine.clone();
        let switch_root = second_root.clone();
        let switching = tokio::spawn(async move { switch_engine.open_project(&switch_root).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !switching.is_finished(),
            "a project switch completed while an older commit was in flight"
        );

        gate.release();
        let summary = tokio::time::timeout(Duration::from_secs(10), switching)
            .await
            .expect("project switch did not resume after the commit")
            .unwrap()
            .unwrap();
        assert_eq!(summary.files, 0);
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert_eq!(
            engine.index_report().await.unwrap().root,
            second_root
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        );
    }

    #[tokio::test]
    async fn delete_waits_for_an_in_flight_index_commit() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();
        let gate = std::sync::Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&project_root).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index job did not reach the commit gate");

        let delete_engine = engine.clone();
        let deleting = tokio::spawn(async move { delete_engine.delete_index().await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !deleting.is_finished(),
            "delete completed while an older commit was in flight"
        );

        gate.release();
        tokio::time::timeout(Duration::from_secs(10), deleting)
            .await
            .expect("delete did not resume after the commit")
            .unwrap()
            .unwrap();
        assert_eq!(engine.index_status().state, IndexRunState::Idle);
        let root = project_root.canonicalize().unwrap();
        let store = Store::open(&data_dir).unwrap();
        assert!(store.load_project_index(&root).unwrap().is_none());
    }

    #[tokio::test]
    async fn session_started_before_the_first_commit_resolves_sources_once_ready() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        write_text(
            &project_root,
            "server.mjs",
            "export function start() { return true; }\n",
        );
        let engine = Engine::new(&data_dir).unwrap();
        let gate = std::sync::Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        let summary = engine.open_project(&project_root).await.unwrap();
        assert_eq!(summary.files, 0);
        assert_eq!(engine.index_status().state, IndexRunState::Running);

        let session = engine
            .start_manual(ManualStart {
                program: "node".into(),
                args: vec!["-e".into(), MANUAL_HTTP_SCRIPT.into()],
                port: free_port(),
            })
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index job did not reach the commit gate");
        gate.release();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let (ingest_token, recorder_token) = engine
            .session_tokens()
            .await
            .expect("session should expose its test tokens");

        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let trace = "0123456789abcdef0123456789abcdef";
        let root_span = "1111111111111111";
        let event = serde_json::json!({
            "type": "action_started",
            "trace_id": trace,
            "root_span_id": root_span,
            "label": "Click test",
            "timestamp_ms": 1_700_000_000_000_i64,
            "frames": []
        });
        let response = client
            .post(format!("{}_engine/events", session.preview_url))
            .header("x-engine-token", &recorder_token)
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&event).unwrap())
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());

        let action = {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if let Some(action) = engine.actions().unwrap().into_iter().next() {
                    break action;
                }
                assert!(
                    Instant::now() < deadline,
                    "browser evidence did not create an action"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };

        let otlp = serde_json::json!({
            "resourceSpans": [{
                "resource": {
                    "attributes": [{
                        "key": "service.name",
                        "value": {"stringValue": "engine-lifecycle-test"}
                    }]
                },
                "scopeSpans": [{
                    "spans": [{
                        "traceId": trace,
                        "spanId": "2222222222222222",
                        "parentSpanId": root_span,
                        "name": "GET /test",
                        "kind": 2,
                        "startTimeUnixNano": "1700000000000000000",
                        "endTimeUnixNano": "1700000000005000000",
                        "attributes": [
                            {"key": "code.filepath", "value": {"stringValue": "server.mjs"}},
                            {"key": "code.lineno", "value": {"intValue": "12"}}
                        ],
                        "status": {"code": 1}
                    }]
                }]
            }]
        });
        let response = client
            .post(format!("{}/v1/traces", session.ingest_url))
            .header("authorization", format!("Bearer {ingest_token}"))
            .header("content-type", "application/json")
            .body(serde_json::to_vec(&otlp).unwrap())
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success());

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(story) = engine.story(&action.id).unwrap()
                && let Some(item) = story
                    .steps
                    .iter()
                    .find(|item| item.step.name == "GET /test")
                && let Some(source) = item.step.source.as_ref()
            {
                assert_eq!(source.path, "server.mjs");
                assert_eq!(source.resolution, engine_domain::SourceResolution::Direct);
                break;
            }
            assert!(
                Instant::now() < deadline,
                "OTLP evidence did not resolve against the committed snapshot"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        engine.stop_session().await.unwrap();
    }
    #[tokio::test]
    async fn language_server_apis_require_a_project_and_known_catalog_ids() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_project(&project_root);
        let engine = Engine::new(&data_dir).unwrap();

        assert!(matches!(
            engine.language_servers().await,
            Err(EngineError::ProjectNotOpen)
        ));
        assert!(matches!(
            engine.set_language_server(lsp_update(true, None)).await,
            Err(EngineError::ProjectNotOpen)
        ));

        engine.open_project(&project_root).await.unwrap();
        let statuses = engine.language_servers().await.unwrap();
        assert_eq!(statuses.len(), 5);
        assert!(
            statuses
                .iter()
                .all(|status| status.state == LanguageServerState::Disabled)
        );
        let error = engine
            .set_language_server(LanguageServerUpdate {
                id: "not-a-catalog-server".into(),
                enabled: true,
                command: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(error, EngineError::LanguageServer(_)));
        wait_for_index(&engine).await;
    }

    #[tokio::test]
    async fn editor_lsp_requires_trust_and_invalidates_on_command_change() {
        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        let log = dir.path().join("methods.log");
        write_project(&project_root);
        store_enabled_typescript(&data_dir, lsp_command("full", &log));
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();

        let error = engine
            .editor_lsp_start("typescript".to_owned())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("approval required"));

        engine
            .editor_lsp_set_trust("typescript".to_owned(), LspTrustDecision::Granted)
            .await
            .unwrap();
        engine
            .editor_lsp_start("typescript".to_owned())
            .await
            .unwrap();
        engine
            .editor_lsp_stop("typescript".to_owned())
            .await
            .unwrap();

        engine
            .set_language_server(LanguageServerUpdate {
                id: "typescript".into(),
                enabled: true,
                command: Some(lsp_command("incremental", &log)),
            })
            .await
            .unwrap();
        let error = engine
            .editor_lsp_start("typescript".to_owned())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("approval required"));
    }

    #[tokio::test]
    async fn include_toggle_waits_for_commit_and_replaces_the_lsp_manager() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let log = dir.path().join("methods.log");
        store_enabled_typescript(&data_dir, lsp_command("full", &log));
        let engine = Engine::new(&data_dir).unwrap();
        let gate = Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&lsp_fixture_root()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial LSP index job did not reach the commit gate");
        assert!(!engine.language_servers().await.unwrap().is_empty());

        let setting_engine = engine.clone();
        let setting = tokio::spawn(async move { setting_engine.set_include_excluded(true).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !setting.is_finished(),
            "include-excluded completed while an older commit was in flight"
        );
        gate.release();
        tokio::time::timeout(Duration::from_secs(10), setting)
            .await
            .expect("include-excluded did not resume after the commit")
            .unwrap()
            .unwrap();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        assert!(status.include_excluded);
        let report = engine.index_report().await.unwrap();
        assert!(report.include_excluded);
        assert!(
            report
                .providers
                .iter()
                .any(|provider| provider.id == "lsp:typescript")
        );
        let status = engine
            .language_servers()
            .await
            .unwrap()
            .into_iter()
            .find(|status| status.id == "typescript")
            .unwrap();
        assert_eq!(status.state, LanguageServerState::Ready);
        wait_for_log(&log, "shutdown").await;
    }

    #[tokio::test]
    async fn language_server_update_waits_for_commit_and_removes_lsp_facts() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let log = dir.path().join("methods.log");
        store_enabled_typescript(&data_dir, lsp_command("full", &log));
        let engine = Engine::new(&data_dir).unwrap();
        let gate = Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&lsp_fixture_root()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial LSP index job did not reach the commit gate");

        let setting_engine = engine.clone();
        let setting = tokio::spawn(async move {
            setting_engine
                .set_language_server(lsp_update(false, None))
                .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !setting.is_finished(),
            "a settings update completed while an older commit was in flight"
        );
        gate.release();
        let statuses = tokio::time::timeout(Duration::from_secs(10), setting)
            .await
            .expect("settings update did not resume after the commit")
            .unwrap()
            .unwrap();
        assert!(
            statuses
                .iter()
                .find(|status| status.id == "typescript")
                .is_some_and(|status| !status.enabled)
        );
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .providers
                .iter()
                .all(|provider| provider.id != "lsp:typescript")
        );
        assert!(
            report
                .providers
                .iter()
                .any(|provider| provider.id == "tree-sitter")
        );
        let status = engine
            .language_servers()
            .await
            .unwrap()
            .into_iter()
            .find(|status| status.id == "typescript")
            .unwrap();
        assert_eq!(status.state, LanguageServerState::Disabled);
        wait_for_log(&log, "shutdown").await;
    }
    #[tokio::test]
    async fn language_server_update_supersedes_a_scan_paused_before_commit() {
        let dir = tempdir().unwrap();
        let data_dir = dir.path().join("data");
        let log = dir.path().join("methods.log");
        store_enabled_typescript(&data_dir, lsp_command("full", &log));
        let engine = Engine::new(&data_dir).unwrap();
        let gate = Arc::new(CommitGate::new());
        engine.install_scan_gate(gate.clone());
        engine.open_project(&lsp_fixture_root()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial LSP scan did not reach the scan gate");

        let statuses = tokio::time::timeout(
            Duration::from_secs(10),
            engine.set_language_server(lsp_update(false, None)),
        )
        .await
        .expect("a settings update must proceed while an old scan is only paused")
        .unwrap();
        assert!(
            statuses
                .iter()
                .find(|status| status.id == "typescript")
                .is_some_and(|status| !status.enabled)
        );
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .providers
                .iter()
                .all(|provider| provider.id != "lsp:typescript")
        );
        gate.release();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);
        let report = engine.index_report().await.unwrap();
        assert!(
            report
                .providers
                .iter()
                .all(|provider| provider.id != "lsp:typescript")
        );
        wait_for_log(&log, "shutdown").await;
    }

    #[tokio::test]
    async fn search_during_commit_uses_the_last_committed_snapshot() {
        use engine_search::{SearchMode, SearchRequest};

        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_text(
            &project_root,
            "web/src/cart.ts",
            "export function oldSymbol() { return 1; }\n",
        );
        write_text(
            &project_root,
            "web/src/orders.ts",
            "export function otherSymbol() { return 2; }\n",
        );
        let engine = Engine::new(&data_dir).unwrap();
        engine.open_project(&project_root).await.unwrap();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);

        write_text(
            &project_root,
            "web/src/cart.ts",
            "export function newSymbol() { return 3; }\n",
        );
        let gate = Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.rebuild_index().await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("rebuild did not reach the commit gate");

        let old = engine
            .search(SearchRequest {
                query: "oldSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(
            old.results
                .iter()
                .any(|result| result.path == "web/src/cart.ts")
        );
        let new = engine
            .search(SearchRequest {
                query: "newSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(new.results.is_empty());

        gate.release();
        assert_eq!(wait_for_index(&engine).await.state, IndexRunState::Ready);
        let old = engine
            .search(SearchRequest {
                query: "oldSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(old.results.is_empty());
        let new = engine
            .search(SearchRequest {
                query: "newSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(
            new.results
                .iter()
                .any(|result| result.path == "web/src/cart.ts")
        );
    }

    #[tokio::test]
    async fn changed_source_at_chunk_build_time_is_reported_not_chunked() {
        use engine_search::{SearchMode, SearchRequest};

        let dir = tempdir().unwrap();
        let project_root = dir.path().join("project");
        let data_dir = dir.path().join("data");
        write_text(
            &project_root,
            "web/src/cart.ts",
            "export function oldSymbol() { return 1; }\n",
        );
        write_text(
            &project_root,
            "web/src/orders.ts",
            "export function otherSymbol() { return 2; }\n",
        );
        let engine = Engine::new(&data_dir).unwrap();
        let gate = Arc::new(CommitGate::new());
        engine.install_commit_gate(gate.clone());
        engine.open_project(&project_root).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), gate.wait_entered())
            .await
            .expect("initial index did not reach the commit gate");
        write_text(
            &project_root,
            "web/src/cart.ts",
            "export function changedSymbol() { return 3; }\n",
        );
        gate.release();
        let status = wait_for_index(&engine).await;
        assert_eq!(status.state, IndexRunState::Ready);

        let old = engine
            .search(SearchRequest {
                query: "oldSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(old.results.is_empty());
        let changed = engine
            .search(SearchRequest {
                query: "changedSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(changed.results.is_empty());
        let other = engine
            .search(SearchRequest {
                query: "otherSymbol".into(),
                mode: SearchMode::Literal,
                limit: None,
            })
            .await
            .unwrap();
        assert!(
            other
                .results
                .iter()
                .any(|result| result.path == "web/src/orders.ts"),
            "unaffected files must keep their chunks"
        );

        let report = engine.index_report().await.unwrap();
        assert!(report.errors.iter().any(|error| {
            error
                .path
                .as_deref()
                .is_some_and(|path| path == "web/src/cart.ts")
                && error.message.contains("search chunk")
        }));
        assert!(
            other
                .warnings
                .iter()
                .any(|warning| warning.contains("search chunk"))
        );
    }
}
