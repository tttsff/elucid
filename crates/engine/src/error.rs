use crate::memory::MemoryError;
use crate::recall::RecallError;
use crate::selection::SelectionError;
use crate::skills::SkillsError;
use crate::testing::TestServiceError;
use engine_code::CodeError;
use engine_evidence::EvidenceError;
use engine_gateway::GatewayError;
use engine_launch::LaunchError;
use engine_store::StoreError;
use std::io;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("no project is open")]
    ProjectNotOpen,
    #[error("a session is already active")]
    SessionActive,
    #[error("no session is active")]
    SessionNotActive,
    #[error("another Elucid instance is already using this data directory")]
    AlreadyRunning,
    #[error("no run plan has been saved for this project")]
    RunPlanMissing,
    #[error("run plan is invalid: {0}")]
    RunPlanInvalid(String),
    #[error(
        "detection inputs changed since this run plan was confirmed; review the diff and confirm it again"
    )]
    RunPlanChanged,
    #[error("invalid terminal command: {0}")]
    InvalidTerminalCommand(String),
    #[error("the run plan has not been confirmed; review and confirm it before starting")]
    RunPlanUnconfirmed,
    #[error("port must be greater than zero")]
    InvalidPort,
    #[error("source path must be relative and stay inside the project: {0}")]
    SourcePathNotRelative(String),
    #[error("source path resolves outside the project: {0}")]
    SourceOutsideProject(String),
    #[error("source path is not an accounted project file: {0}")]
    SourceNotAccounted(String),
    #[error("project file is not present in the active index: {0}")]
    ProjectFileNotFound(String),
    #[error("file path must be relative and stay inside the project: {0}")]
    FilePathNotRelative(String),
    #[error("file path resolves outside the project: {0}")]
    FileOutsideProject(String),
    #[error("file path is protected and cannot be edited: {0}")]
    FilePathProtected(String),
    #[error("symbolic link paths cannot be modified here: {0}")]
    FilePathSymlink(String),
    #[error("file is not editable UTF-8 text: {0}")]
    FileNotText(String),
    #[error("file is not a regular file: {0}")]
    FileNotRegular(String),
    #[error("file is too large to edit: {0}")]
    FileTooLarge(String),
    #[error("saving this file requires the hash of the version it replaces: {0}")]
    FileExpectedHashRequired(String),
    #[error("the file changed since it was opened: {0}")]
    FileChanged(String),
    #[error("the project path changed while the editor was saving: {0}")]
    PathChanged(String),
    #[error("file does not exist: {0}")]
    FileNotFound(String),
    #[error("file has multiple hard links and cannot be modified safely: {0}")]
    FileHardLinked(String),
    #[error("the file owner or group could not be preserved for an atomic save: {0}")]
    FileOwnership(String),
    #[error("saving this file requires write access to its folder: {0}")]
    DirectoryWriteRequired(String),
    #[error("restore blocked because this file changed after its session checkpoint: {0}")]
    AgentRestoreConflict(String),
    #[error("file already exists: {0}")]
    FileAlreadyExists(String),
    #[error("path already exists: {0}")]
    PathAlreadyExists(String),
    #[error("folder does not exist: {0}")]
    FolderNotFound(String),
    #[error("path is not a folder: {0}")]
    NotAFolder(String),
    #[error("folder contains protected content: {0}")]
    FolderProtected(String),
    #[error("a folder cannot be moved into itself: {0}")]
    FolderMoveIntoSelf(String),
    #[error("terminal session is not open: {0}")]
    TerminalNotFound(String),
    #[error("terminal failed: {0}")]
    Terminal(String),
    #[error("session daemon: {0}")]
    Daemon(String),
    #[error("agent: {0}")]
    Agent(String),
    #[error("messaging: {0}")]
    Messaging(String),
    #[error("local model: {0}")]
    LocalModels(String),
    #[error("project config: {0}")]
    ProjectConfig(String),
    #[error("story export: {0}")]
    StoryExport(String),
    #[error("memory: {0}")]
    Memory(#[from] MemoryError),
    #[error("session recall: {0}")]
    Recall(#[from] RecallError),
    #[error("skills: {0}")]
    Skills(#[from] SkillsError),
    #[error("skill path selection: {0}")]
    Selection(#[from] SelectionError),
    #[error("UCM node is not present in the active index: {0}")]
    UcmNodeNotFound(String),
    #[error("i/o failed: {0}")]
    Io(#[from] io::Error),
    #[error("project failed: {0}")]
    Code(#[from] CodeError),
    #[error("process launch failed: {0}")]
    Launch(#[from] LaunchError),
    #[error("gateway failed: {0}")]
    Gateway(#[from] GatewayError),
    #[error("evidence failed: {0}")]
    Evidence(#[from] EvidenceError),
    #[error("store failed: {0}")]
    Store(#[from] StoreError),
    #[error("invalid url: {0}")]
    Url(#[from] url::ParseError),
    #[error("background task failed: {0}")]
    Task(#[from] tokio::task::JoinError),
    #[error("the evidence pipeline did not stop in time")]
    PipelineTimeout,
    #[error("language server error: {0}")]
    LanguageServer(String),
    #[error("{0}")]
    Debug(String),
    #[error("workspace failed: {0}")]
    Workspace(String),
    #[error("search failed: {0}")]
    Search(String),
    #[error("AI: {0}")]
    Ai(String),
    #[error("no AI provider is configured")]
    AiNotConfigured,
    #[error("remote AI use requires explicit consent")]
    AiConsentRequired,
    #[error("AI provider has no API key")]
    AiNoKey,
    #[error("invalid retention policy: {0}")]
    InvalidRetention(String),
    #[error("web access: {0}")]
    Web(String),
    #[error("MCP: {0}")]
    Mcp(String),
    #[error("voice: {0}")]
    Voice(String),
    #[error("{0}")]
    Omni(String),
    #[error("TinyASR speech model: {0}")]
    TinyAsr(String),
    #[error("API workspace: {0}")]
    Api(String),
    #[error("speech failed: {0}")]
    Speech(#[from] engine_speech::SpeechError),
    #[error("test service: {0}")]
    TestService(#[from] TestServiceError),
    #[error("{0}")]
    StoryTest(String),
}
