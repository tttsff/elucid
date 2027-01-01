//! Project-scoped Engine Test Service.
//!
//! The service owns discovery/caching, concurrent test runs, watch
//! subscriptions, bounded output, cancellation and durable Action/evidence
//! recording. It requires an open project but never an active preview
//! session, never creates a `run_sessions` row or session node, and never
//! injects the active session environment or OTLP variables into commands.
//! Provider parsing stays in `engine-testing`; this module owns lifecycle,
//! sequence numbers, bounds, watch and evidence.

use engine_code::ProjectWatcher;
use engine_domain::{
    Action, ActionId, ActionKind, ActionProvenance, ActionSource, ActionStatus, RawEvidence,
    SessionId, SourceResolution, SpanId, Stage, Step, StepKind, StepStatus, TraceId,
};
use engine_evidence::{redact_action, redact_step_evidence, redact_text};
use engine_store::{Store, StoreError};
use engine_testing::{
    CancelToken, CommandOutput, CommandRunner, ProcessRunner, ProcessStream, ProviderStatus,
    TestArtifacts, TestCatalog, TestCatalogError, TestCatalogReport, TestCommand,
    TestCoverageSummary, TestError, TestItem, TestItemKind, TestOutputParser, TestPlan,
    TestPlanContext, TestProfileKind, TestProviderRegistry, TestResult, TestRoot, TestRunRequest,
    TestRunSummary, TestScope, TestStatus, built_in_registry, collect_test_artifacts,
    snapshot_test_artifacts,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::sync::watch;
use uuid::Uuid;

pub(crate) const OUTPUT_TAIL_BYTES: usize = 8 * 1024 * 1024;
const FAILURE_MESSAGE_BYTES: usize = 512 * 1024;
const EXPECTED_ACTUAL_BYTES: usize = 128 * 1024;
const EVIDENCE_BUDGET_BYTES: usize = 30 * 1024;
const EVIDENCE_FAILURE_EXCERPT_BYTES: usize = 1024;
const EVIDENCE_COMMAND_ARG_BYTES: usize = 512;
const RECENT_RUN_LIMIT: usize = 20;
const PREVIEW_LIMIT: usize = 8;
const PREVIEW_TTL_MS: i64 = 15 * 60 * 1000;
const PREVIEW_DISCLOSURE_LIMIT: usize = 64 * 1024;
const CATALOG_PAGE_LIMIT: usize = 200;
const WATCHER_DEBOUNCE_MS: u64 = 250;
const WATCH_RESTART_DEBOUNCE_MS: u64 = 300;
const CHANGED_FILES_LIMIT: usize = 32;
const WAIT_LIMIT: Duration = Duration::from_secs(30);
const WATCHER_OUTPUT_DIR: &str = ".engine/test-reports";
const WATCHER_CONFIG_FILE: &str = ".engine/tests.json";
const TRUNCATION_MARKER: &str = "[output truncated at the configured limit]";
const ACTION_TRIGGER: &str = "test-service";
/// Built-in parsers use this sentinel item id for run-level error results.
const RUN_LEVEL_RESULT_ID: &str = "run";

#[cfg(test)]
thread_local! {
    static TEST_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    static TEST_WATCH_READY_HOOK: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
    static TEST_WAIT_LIMIT_MS: std::cell::Cell<Option<u64>> =
        const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn set_test_hook(hook: impl FnOnce() + 'static) {
    TEST_HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

#[cfg(test)]
fn run_test_hook() {
    let hook = TEST_HOOK.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(test)]
fn set_test_watch_ready_hook(hook: impl FnOnce() + 'static) {
    TEST_WATCH_READY_HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
}

#[cfg(test)]
fn run_test_watch_ready_hook() {
    let hook = TEST_WATCH_READY_HOOK.with(|slot| slot.borrow_mut().take());
    if let Some(hook) = hook {
        hook();
    }
}

#[cfg(test)]
fn set_test_wait_limit_ms(limit_ms: Option<u64>) {
    TEST_WAIT_LIMIT_MS.with(|limit| limit.set(limit_ms));
}

fn wait_limit() -> Duration {
    #[cfg(test)]
    if let Some(limit_ms) = TEST_WAIT_LIMIT_MS.with(|limit| limit.get()) {
        return Duration::from_millis(limit_ms);
    }
    WAIT_LIMIT
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn new_ulid_id(prefix: &str) -> String {
    format!("{prefix}_{}", ActionId::generate().0)
}

fn bound_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let marker = format!("\n{TRUNCATION_MARKER}");
    let budget = max_bytes.saturating_sub(marker.len());
    let mut cut = budget;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{}", &text[..cut], marker)
}

// ---------------------------------------------------------------------------
// Public wire types
// ---------------------------------------------------------------------------

macro_rules! string_id {
    ($name:ident, $prefix:literal, $label:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            #[must_use]
            pub fn generate() -> Self {
                Self(new_ulid_id($prefix))
            }

            pub fn parse(value: &str) -> Result<Self, TestServiceError> {
                let prefix = format!("{}_", $prefix);
                let valid = value
                    .strip_prefix(&prefix)
                    .is_some_and(|suffix| ActionId::parse(suffix).is_ok());
                if valid {
                    Ok(Self(value.to_owned()))
                } else {
                    Err(TestServiceError::InvalidRequest(format!(
                        "invalid {} '{}'",
                        $label, value
                    )))
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

string_id!(TestRunId, "run", "test run id");
string_id!(TestWatchId, "watch", "test watch id");
string_id!(TestDiscoveryId, "disc", "test discovery id");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestRunStatus {
    Queued,
    Running,
    Cancelling,
    Passed,
    Failed,
    NoTests,
    Incomplete,
    Cancelled,
    Errored,
}

impl TestRunStatus {
    fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Passed
                | Self::Failed
                | Self::NoTests
                | Self::Incomplete
                | Self::Cancelled
                | Self::Errored
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestWatchState {
    Running,
    Watching,
    Stopping,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestRunPhase {
    Starting,
    Running,
    Reporting,
    Finalizing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestOutputStream {
    Stdout,
    Stderr,
}

impl From<ProcessStream> for TestOutputStream {
    fn from(stream: ProcessStream) -> Self {
        match stream {
            ProcessStream::Stdout => Self::Stdout,
            ProcessStream::Stderr => Self::Stderr,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestWatchTrigger {
    Initial,
    ProjectChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunInfo {
    pub run_id: TestRunId,
    pub start_sequence: u64,
    pub project_root: PathBuf,
    pub request: TestRunRequest,
    pub label: String,
    pub watch_id: Option<TestWatchId>,
    pub action_id: ActionId,
    pub state: TestRunStatus,
    pub started_at_ms: i64,
    pub ended_at_ms: Option<i64>,
    pub duration_ms: Option<u64>,
    pub summary: Option<TestRunSummary>,
    pub coverage: Option<TestCoverageSummary>,
    pub coverage_error: Option<String>,
    pub result_error: Option<String>,
    pub error: Option<String>,
    pub output_truncated: bool,
    pub results_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunOutput {
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunRecord {
    #[serde(flatten)]
    pub info: TestRunInfo,
    pub results: Vec<TestResult>,
    pub result_items: Vec<TestItem>,
    pub unresolved_item_ids: Vec<String>,
    pub output: TestRunOutput,
    pub incomplete_reason: Option<String>,
    pub evidence_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestWatchInfo {
    pub watch_id: TestWatchId,
    pub project_root: PathBuf,
    pub request: TestRunRequest,
    pub label: String,
    pub state: TestWatchState,
    pub active_run_id: Option<TestRunId>,
    pub last_run_start_sequence: Option<u64>,
    pub created_at_ms: i64,
    pub debounce_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalogSnapshot {
    pub report: Option<TestCatalogReport>,
    pub discovery_roots: Vec<TestRoot>,
    pub discovery_providers: Vec<ProviderStatus>,
    pub discovery_may_execute_tooling: bool,
    pub revision: u64,
    pub discovered_at_ms: Option<i64>,
    pub discovering: bool,
    pub last_error: Option<String>,
    pub active_discovery: Option<TestDiscoveryId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalogPage {
    pub revision: u64,
    pub discovered_at_ms: Option<i64>,
    pub discovering: bool,
    pub last_error: Option<String>,
    pub offset: usize,
    pub limit: usize,
    pub total_items: usize,
    pub roots: Vec<TestRoot>,
    pub providers: Vec<ProviderStatus>,
    pub errors: Vec<TestCatalogError>,
    pub items: Vec<TestItem>,
    pub next_offset: Option<usize>,
    pub items_omitted: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCommandPreview {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunPreview {
    pub preview_id: String,
    pub run_id: TestRunId,
    pub request: TestRunRequest,
    pub label: String,
    pub commands: Vec<TestCommandPreview>,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestPreviewRelease {
    pub preview_id: String,
    pub released: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCancelResult {
    pub run_id: TestRunId,
    pub accepted: bool,
    pub state: TestRunStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestWatchStopResult {
    pub watch_id: TestWatchId,
    pub accepted: bool,
    pub state: TestWatchState,
    pub cancelled_run_id: Option<TestRunId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestDiscoveryCancelResult {
    pub discovery_id: TestDiscoveryId,
    pub accepted: bool,
    pub job_cancelled: bool,
    pub catalog_available: bool,
    pub termination_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestServiceEvent {
    pub sequence: u64,
    pub project_root: PathBuf,
    pub run_id: Option<TestRunId>,
    pub watch_id: Option<TestWatchId>,
    pub start_sequence: Option<u64>,
    #[serde(flatten)]
    pub event: TestServiceEventKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TestServiceEventKind {
    Started {
        run: TestRunInfo,
    },
    Progress {
        phase: TestRunPhase,
        message: String,
        completed_commands: u32,
        total_commands: u32,
    },
    Result {
        result: TestResult,
        item: Option<TestItem>,
    },
    Output {
        command_index: u32,
        stream: TestOutputStream,
        chunk: String,
        offset_bytes: u64,
        truncated: bool,
    },
    Finished {
        run: TestRunInfo,
        incomplete_reason: Option<String>,
        evidence_error: Option<String>,
        termination_errors: Vec<String>,
    },
    Watch {
        state: TestWatchState,
        previous: Option<TestWatchState>,
        trigger: Option<TestWatchTrigger>,
        changed_files: Vec<String>,
        error: Option<String>,
    },
}

/// Engine-local discovery waiter handle. The waiter token stays private; the
/// caller can wait on or cancel the handle while the shared job continues for
/// other waiters.
#[derive(Debug, Clone)]
pub struct TestDiscoveryHandle {
    pub discovery_id: TestDiscoveryId,
    pub joined: bool,
    pub completed: bool,
    waiter_id: u64,
    generation: u64,
    outcome: watch::Receiver<Option<DiscoveryOutcome>>,
}

#[derive(Debug, Clone)]
enum DiscoveryOutcome {
    Ready(TestCatalogReport),
    Failed(String),
    Cancelled,
}

#[derive(Debug, Error)]
pub enum TestServiceError {
    #[error("no project is open")]
    ProjectNotOpen,
    #[error("the project is switching; test service is shutting down")]
    ProjectSwitching,
    #[error("no test catalog is available; run discovery first")]
    CatalogUnavailable,
    #[error("unknown test run {0}")]
    UnknownRun(TestRunId),
    #[error("unknown test watch {0}")]
    UnknownWatch(TestWatchId),
    #[error("the test preview was not found")]
    PreviewNotFound,
    #[error("the test preview expired")]
    PreviewExpired,
    #[error("the test preview was already consumed")]
    PreviewConsumed,
    #[error("at most {PREVIEW_LIMIT} test previews may be pending")]
    PreviewLimit,
    #[error("test report path is already in use: {0}")]
    ReportPathBusy(String),
    #[error("unknown test discovery {0}")]
    UnknownDiscovery(TestDiscoveryId),
    #[error("test discovery was cancelled")]
    DiscoveryCancelled,
    #[error("test discovery failed: {0}")]
    DiscoveryFailed(String),
    #[error("test watch failed: {0}")]
    Watch(String),
    #[error("test process cleanup failed: {0}")]
    TerminationFailed(String),
    #[error("invalid test request: {0}")]
    InvalidRequest(String),
    #[error("test provider failed: {0}")]
    Provider(#[from] TestError),
    #[error("store failed: {0}")]
    Store(#[from] StoreError),
}

// ---------------------------------------------------------------------------
// Internal state
// ---------------------------------------------------------------------------

type EventCallback = Box<dyn Fn(TestServiceEvent) + Send + 'static>;
type ConfigStamp = Option<(Option<SystemTime>, u64)>;
type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

struct EventSink {
    callback: Mutex<EventCallback>,
}

impl EventSink {
    fn emit(&self, event: TestServiceEvent) {
        let callback = self
            .callback
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        (callback)(event);
    }
}

#[derive(Clone)]
struct EventChannel {
    service: Weak<TestService>,
    sink: Arc<EventSink>,
    emission: Arc<Mutex<()>>,
    project_root: PathBuf,
    watch_id: Option<TestWatchId>,
}

impl EventChannel {
    fn allocate_sequence(&self) -> Option<u64> {
        let service = self.service.upgrade()?;
        let mut state = service.lock_state();
        state.next_sequence = state.next_sequence.saturating_add(1);
        Some(state.next_sequence)
    }

    fn build_event(
        &self,
        sequence: u64,
        run_id: Option<TestRunId>,
        start_sequence: Option<u64>,
        event: TestServiceEventKind,
    ) -> TestServiceEvent {
        TestServiceEvent {
            sequence,
            project_root: self.project_root.clone(),
            run_id,
            watch_id: self.watch_id.clone(),
            start_sequence,
            event,
        }
    }

    fn emit_run(&self, run_id: &TestRunId, start_sequence: u64, event: TestServiceEventKind) {
        let _guard = self
            .emission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        self.emit_run_locked(run_id, start_sequence, event);
    }

    fn emit_run_locked(
        &self,
        run_id: &TestRunId,
        start_sequence: u64,
        event: TestServiceEventKind,
    ) {
        let Some(sequence) = self.allocate_sequence() else {
            return;
        };
        self.sink.emit(self.build_event(
            sequence,
            Some(run_id.clone()),
            Some(start_sequence),
            event,
        ));
    }

    fn emit_watch_locked(&self, event: TestServiceEventKind) {
        let Some(sequence) = self.allocate_sequence() else {
            return;
        };
        self.sink
            .emit(self.build_event(sequence, None, None, event));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ServicePhase {
    #[default]
    Down,
    Bound,
    Switching,
}

struct DiscoveryJob {
    id: TestDiscoveryId,
    waiter_ids: Vec<u64>,
    cancel: CancelToken,
    termination_error: Arc<Mutex<Option<String>>>,
}

impl DiscoveryJob {
    fn new() -> Self {
        Self {
            id: TestDiscoveryId::generate(),
            waiter_ids: Vec::new(),
            cancel: CancelToken::new(),
            termination_error: Arc::new(Mutex::new(None)),
        }
    }

    fn clone_for_worker(&self) -> Self {
        Self {
            id: self.id.clone(),
            waiter_ids: self.waiter_ids.clone(),
            cancel: self.cancel.clone(),
            termination_error: Arc::clone(&self.termination_error),
        }
    }
}

#[derive(Default)]
struct DiscoveryState {
    running: Option<DiscoveryJob>,
    queued: Option<DiscoveryJob>,
    waiter_senders: HashMap<u64, watch::Sender<Option<DiscoveryOutcome>>>,
}

#[derive(Clone)]
enum SelectionExpectation {
    Broad { leaf_count: usize },
    Explicit { expected: Vec<TestItem> },
}

impl SelectionExpectation {
    /// Explicit Items/Failed scopes keep only the selected leaf tests (already
    /// expanded from selected suites along with their descendants). Provider
    /// run-level errors use the shared `run` sentinel and are always retained.
    fn accepts_result(&self, item_id: &str) -> bool {
        match self {
            Self::Broad { .. } => true,
            Self::Explicit { expected } => {
                item_id == RUN_LEVEL_RESULT_ID || expected.iter().any(|item| item.id == item_id)
            }
        }
    }
}

struct PreviewEntry {
    preview: TestRunPreview,
    plan: TestPlan,
    request: TestRunRequest,
    label: String,
    provider_label: String,
    provider_id: String,
    root_id: String,
    profile_id: String,
    profile_kind: TestProfileKind,
    root_cwd: PathBuf,
    catalog: TestCatalog,
    expires_at_ms: i64,
}

struct RunEntry {
    info: TestRunInfo,
    request: TestRunRequest,
    cancel: CancelToken,
    reservation_paths: Vec<PathBuf>,
    results: Vec<TestResult>,
    result_index: HashMap<String, usize>,
    resolved_items: BTreeMap<String, TestItem>,
    output: RunOutputBuffer,
    error: Option<String>,
    result_error: Option<String>,
    coverage_error: Option<String>,
    coverage: Option<TestCoverageSummary>,
    incomplete_reason: Option<String>,
    evidence_error: Option<String>,
    termination_errors: Vec<String>,
    termination_failed: bool,
    finished: bool,
    provider_id: String,
    root_id: String,
    profile_id: String,
    provider_label: String,
    profile_kind: TestProfileKind,
    label: String,
    expected: SelectionExpectation,
    watch_id: Option<TestWatchId>,
    action_id: ActionId,
    trace_id: TraceId,
    span_id: SpanId,
    commands: Vec<TestCommand>,
    exit_codes: Vec<Option<i32>>,
}

impl RunEntry {
    fn set_result(&mut self, result: TestResult) {
        if let Some(index) = self.result_index.get(&result.item_id).copied() {
            self.results[index] = result;
        } else {
            self.result_index
                .insert(result.item_id.clone(), self.results.len());
            self.results.push(result);
        }
    }

    fn record(&self) -> TestRunRecord {
        let mut result_items = Vec::new();
        let mut seen_items = BTreeSet::new();
        let mut unresolved_item_ids = Vec::new();
        let mut seen_unresolved = BTreeSet::new();
        for result in &self.results {
            if let Some(item) = self.resolved_items.get(&result.item_id) {
                if seen_items.insert(item.id.clone()) {
                    result_items.push(item.clone());
                }
            } else if seen_unresolved.insert(result.item_id.clone()) {
                unresolved_item_ids.push(result.item_id.clone());
            }
        }
        TestRunRecord {
            info: self.info.clone(),
            results: self.results.clone(),
            result_items,
            unresolved_item_ids,
            output: self.output.finish(),
            incomplete_reason: self.incomplete_reason.clone(),
            evidence_error: self.evidence_error.clone(),
        }
    }
}

struct WatchEntry {
    info: TestWatchInfo,
    request: TestRunRequest,
    channel: EventChannel,
    active_run_id: Option<TestRunId>,
    pending_changed_files: Vec<String>,
    pending_timer: bool,
    stopping: bool,
    generation: u64,
}

struct ServiceState {
    generation: u64,
    phase: ServicePhase,
    project_root: Option<PathBuf>,
    catalog: Option<TestCatalogReport>,
    catalog_items: HashMap<String, TestItem>,
    catalog_revision: u64,
    discovered_at_ms: Option<i64>,
    discovering: bool,
    last_error: Option<String>,
    discovery: DiscoveryState,
    discovery_roots: Vec<TestRoot>,
    discovery_providers: Vec<ProviderStatus>,
    config_stamp: ConfigStamp,
    config_epoch: u64,
    next_sequence: u64,
    next_start_sequence: u64,
    next_waiter_id: u64,
    next_preview_serial: u64,
    runs: HashMap<TestRunId, RunEntry>,
    active_runs: BTreeSet<TestRunId>,
    watches: HashMap<TestWatchId, WatchEntry>,
    watcher: Option<ProjectWatcher>,
    /// In-flight watch starts that have ensured (or are ensuring) the watcher
    /// but have not yet inserted their watch. The last-watch teardown must not
    /// drop the watcher while this is non-zero.
    watcher_setups: usize,
    reservations: HashMap<PathBuf, TestRunId>,
    previews: HashMap<String, PreviewEntry>,
    consumed_previews: VecDeque<String>,
    expired_previews: VecDeque<String>,
}

impl Default for ServiceState {
    fn default() -> Self {
        Self {
            generation: 0,
            phase: ServicePhase::Down,
            project_root: None,
            catalog: None,
            catalog_items: HashMap::new(),
            catalog_revision: 0,
            discovered_at_ms: None,
            discovering: false,
            last_error: None,
            discovery: DiscoveryState::default(),
            discovery_roots: Vec::new(),
            discovery_providers: Vec::new(),
            config_stamp: None,
            config_epoch: 0,
            next_sequence: 0,
            next_start_sequence: 0,
            next_waiter_id: 0,
            next_preview_serial: 0,
            runs: HashMap::new(),
            active_runs: BTreeSet::new(),
            watches: HashMap::new(),
            watcher: None,
            watcher_setups: 0,
            reservations: HashMap::new(),
            previews: HashMap::new(),
            consumed_previews: VecDeque::new(),
            expired_previews: VecDeque::new(),
        }
    }
}

/// In-memory Test Service shared by Engine and the Tauri commands.
pub(crate) struct TestService {
    store: Arc<Store>,
    data_dir: PathBuf,
    registry: RwLock<TestProviderRegistry>,
    state: Mutex<ServiceState>,
    changed: Condvar,
    config_lock: Mutex<()>,
    clock: Clock,
    preview_ttl_ms: i64,
    self_weak: Weak<TestService>,
}

impl TestService {
    pub(crate) fn new(store: Arc<Store>, data_dir: PathBuf) -> Arc<Self> {
        Self::new_with_clock(store, data_dir, Arc::new(now_millis), PREVIEW_TTL_MS)
    }

    fn new_with_clock(
        store: Arc<Store>,
        data_dir: PathBuf,
        clock: Clock,
        preview_ttl_ms: i64,
    ) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            store,
            data_dir,
            registry: RwLock::new(TestProviderRegistry::new()),
            state: Mutex::new(ServiceState::default()),
            changed: Condvar::new(),
            config_lock: Mutex::new(()),
            clock,
            preview_ttl_ms,
            self_weak: weak.clone(),
        })
    }

    fn lock_state(&self) -> MutexGuard<'_, ServiceState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn make_channel(
        &self,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
        project_root: PathBuf,
        watch_id: Option<TestWatchId>,
    ) -> EventChannel {
        EventChannel {
            service: self.self_weak.clone(),
            sink: Arc::new(EventSink {
                callback: Mutex::new(Box::new(on_event)),
            }),
            emission: Arc::new(Mutex::new(())),
            project_root,
            watch_id,
        }
    }

    pub(crate) fn bind_project(&self, root: &Path) -> Result<(), TestServiceError> {
        self.bind_project_with_registry(root, built_in_registry(root))
    }

    fn bind_project_with_registry(
        &self,
        root: &Path,
        mut registry: TestProviderRegistry,
    ) -> Result<(), TestServiceError> {
        let roots = registry.refresh_roots(root);
        *self
            .registry
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = registry;
        prune_report_dirs(&self.data_dir, None);
        let stamp = config_stamp(root);
        let old_watcher = {
            let mut state = self.lock_state();
            state.generation = state.generation.saturating_add(1);
            state.phase = ServicePhase::Bound;
            state.project_root = Some(root.to_path_buf());
            state.catalog = None;
            state.catalog_items.clear();
            state.catalog_revision = 0;
            state.discovered_at_ms = None;
            state.discovering = false;
            state.last_error = None;
            state.discovery = DiscoveryState::default();
            state.discovery_roots = roots.roots;
            state.discovery_providers = roots.providers;
            state.config_stamp = stamp;
            state.reservations.clear();
            state.previews.clear();
            state.consumed_previews.clear();
            state.expired_previews.clear();
            state.runs.clear();
            state.active_runs.clear();
            state.watches.clear();
            state.watcher.take()
        };
        drop(old_watcher);
        Ok(())
    }

    /// Cancel every active run/watch and wait for workers to finish, then
    /// clear project-scoped memory. A failed process cleanup leaves the
    /// project bound and returns an error so a project switch can abort.
    pub(crate) fn shutdown(&self) -> Result<(), TestServiceError> {
        {
            let state = self.lock_state();
            if state.phase == ServicePhase::Down && state.project_root.is_none() {
                return Ok(());
            }
        }
        let generation = {
            let mut state = self.lock_state();
            while state.phase == ServicePhase::Switching {
                let (guard, _) = self
                    .changed
                    .wait_timeout(state, Duration::from_millis(50))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = guard;
            }
            if state.phase == ServicePhase::Down && state.project_root.is_none() {
                return Ok(());
            }
            state.phase = ServicePhase::Switching;
            state.generation
        };
        // Test-only barrier after the switch decision; exercises the
        // acceptance/insertion critical section in service tests.
        #[cfg(test)]
        run_test_hook();
        let watch_specs: Vec<(TestWatchId, EventChannel)> = {
            let state = self.lock_state();
            state
                .watches
                .iter()
                .map(|(id, watch)| (id.clone(), watch.channel.clone()))
                .collect()
        };
        let mut watch_channels: Vec<(TestWatchId, EventChannel, TestWatchState)> = Vec::new();
        for (watch_id, channel) in watch_specs {
            let previous = {
                let _emission = channel
                    .emission
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let previous = {
                    let mut state = self.lock_state();
                    let Some(watch) = state.watches.get_mut(&watch_id) else {
                        continue;
                    };
                    let previous = watch.info.state;
                    watch.stopping = true;
                    watch.pending_changed_files.clear();
                    watch.pending_timer = false;
                    watch.info.state = TestWatchState::Stopping;
                    previous
                };
                channel.emit_watch_locked(TestServiceEventKind::Watch {
                    state: TestWatchState::Stopping,
                    previous: Some(previous),
                    trigger: None,
                    changed_files: Vec::new(),
                    error: None,
                });
                previous
            };
            watch_channels.push((watch_id, channel, previous));
        }
        self.cancel_discovery_for_shutdown();
        self.cancel_all_runs();
        let deadline = Instant::now() + WAIT_LIMIT;
        {
            let mut state = self.lock_state();
            while !state.active_runs.is_empty() || state.discovery.running.is_some() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let (guard, _) = self
                    .changed
                    .wait_timeout(state, remaining.min(Duration::from_millis(50)))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = guard;
            }
        }
        let termination_failed = {
            let state = self.lock_state();
            !state.active_runs.is_empty()
                || state.discovery.running.is_some()
                || state.runs.values().any(|entry| entry.termination_failed)
        };
        if termination_failed {
            {
                let mut state = self.lock_state();
                state.phase = ServicePhase::Bound;
                self.changed.notify_all();
            }
            for (watch_id, channel, previous) in &watch_channels {
                let _emission = channel
                    .emission
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let restored = {
                    let mut state = self.lock_state();
                    let Some(watch) = state.watches.get_mut(watch_id) else {
                        continue;
                    };
                    watch.stopping = false;
                    let restored =
                        if *previous == TestWatchState::Running && watch.active_run_id.is_none() {
                            TestWatchState::Watching
                        } else {
                            *previous
                        };
                    watch.info.state = restored;
                    watch.info.active_run_id = watch.active_run_id.clone();
                    restored
                };
                channel.emit_watch_locked(TestServiceEventKind::Watch {
                    state: restored,
                    previous: Some(TestWatchState::Stopping),
                    trigger: None,
                    changed_files: Vec::new(),
                    error: Some("test cleanup failed; watch restored".to_owned()),
                });
            }
            return Err(TestServiceError::TerminationFailed(
                "a test process group could not be removed; the project stayed open".to_owned(),
            ));
        }
        for (watch_id, channel, _) in &watch_channels {
            let _emission = channel
                .emission
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let removed = {
                let mut state = self.lock_state();
                state.watches.remove(watch_id).is_some()
            };
            if removed {
                channel.emit_watch_locked(TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    previous: Some(TestWatchState::Stopping),
                    trigger: None,
                    changed_files: Vec::new(),
                    error: None,
                });
            }
        }
        let watcher = {
            let mut state = self.lock_state();
            state.watches.clear();
            state.watcher.take()
        };
        drop(watcher);
        let mut state = self.lock_state();
        for (_, sender) in state.discovery.waiter_senders.drain() {
            let _ = sender.send(Some(DiscoveryOutcome::Cancelled));
        }
        state.discovery = DiscoveryState::default();
        state.discovering = false;
        state.runs.clear();
        state.active_runs.clear();
        state.catalog = None;
        state.catalog_items.clear();
        state.discovery_roots.clear();
        state.discovery_providers.clear();
        state.catalog_revision = 0;
        state.discovered_at_ms = None;
        state.last_error = None;
        state.config_stamp = None;
        state.reservations.clear();
        state.previews.clear();
        state.consumed_previews.clear();
        state.expired_previews.clear();
        state.project_root = None;
        state.phase = ServicePhase::Down;
        state.generation = generation.saturating_add(1);
        self.changed.notify_all();
        Ok(())
    }

    /// Last-resort cancellation from `EngineInner::drop`; never waits.
    pub(crate) fn signal_shutdown(&self) {
        let mut state = self.lock_state();
        state.phase = ServicePhase::Switching;
        state.discovering = false;
        for job in [
            state.discovery.running.take(),
            state.discovery.queued.take(),
        ]
        .into_iter()
        .flatten()
        {
            job.cancel.cancel();
        }
        for (_, sender) in state.discovery.waiter_senders.drain() {
            let _ = sender.send(Some(DiscoveryOutcome::Cancelled));
        }
        for watch in state.watches.values_mut() {
            watch.stopping = true;
            watch.pending_changed_files.clear();
        }
        let tokens: Vec<CancelToken> = state
            .runs
            .values()
            .filter(|entry| !entry.finished)
            .map(|entry| entry.cancel.clone())
            .collect();
        for token in tokens {
            token.cancel();
        }
        let _ = state.watcher.take();
    }

    fn cancel_all_runs(&self) {
        let tokens: Vec<CancelToken> = {
            let state = self.lock_state();
            state
                .runs
                .values()
                .filter(|entry| !entry.finished)
                .map(|entry| entry.cancel.clone())
                .collect()
        };
        for token in tokens {
            token.cancel();
        }
    }

    fn cancel_discovery_for_shutdown(&self) {
        let mut state = self.lock_state();
        if let Some(job) = state.discovery.queued.take() {
            job.cancel.cancel();
        }
        if let Some(job) = state.discovery.running.as_ref() {
            job.cancel.cancel();
        }
        for (_, sender) in state.discovery.waiter_senders.drain() {
            let _ = sender.send(Some(DiscoveryOutcome::Cancelled));
        }
    }

    /// Refresh provider roots when `.engine/tests.json` changed. Does not run
    /// discovery commands. Invalidates the catalog and stops active watches
    /// without starting any newly configured command.
    fn refresh_config_if_changed(&self, root: &Path) -> Result<bool, TestServiceError> {
        let _config_guard = self
            .config_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let stamp = config_stamp(root);
        {
            let state = self.lock_state();
            if state.phase != ServicePhase::Bound || state.project_root.as_deref() != Some(root) {
                return Ok(false);
            }
            if state.config_stamp == stamp {
                return Ok(false);
            }
        }
        let roots = {
            let mut registry = self
                .registry
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry.refresh_roots(root)
        };
        {
            let mut state = self.lock_state();
            if state.phase != ServicePhase::Bound || state.project_root.as_deref() != Some(root) {
                return Ok(false);
            }
            state.config_stamp = stamp;
            state.config_epoch = state.config_epoch.saturating_add(1);
            state.discovery_roots = roots.roots;
            state.discovery_providers = roots.providers;
            state.catalog = None;
            state.catalog_items.clear();
            state.catalog_revision = state.catalog_revision.saturating_add(1);
            state.discovered_at_ms = None;
            state.last_error = None;
        }
        self.stop_all_watches_blocking();
        Ok(true)
    }

    fn ensure_ready(&self) -> Result<(PathBuf, u64), TestServiceError> {
        let (phase, root) = {
            let state = self.lock_state();
            (state.phase, state.project_root.clone())
        };
        match phase {
            ServicePhase::Switching => return Err(TestServiceError::ProjectSwitching),
            ServicePhase::Down => return Err(TestServiceError::ProjectNotOpen),
            ServicePhase::Bound => {}
        }
        let root = root.ok_or(TestServiceError::ProjectNotOpen)?;
        self.refresh_config_if_changed(&root)?;
        let state = self.lock_state();
        match state.phase {
            ServicePhase::Switching => Err(TestServiceError::ProjectSwitching),
            ServicePhase::Down => Err(TestServiceError::ProjectNotOpen),
            ServicePhase::Bound => {
                if state.project_root.as_deref() != Some(root.as_path()) {
                    return Err(TestServiceError::ProjectNotOpen);
                }
                Ok((root, state.generation))
            }
        }
    }

    pub(crate) fn catalog_snapshot(&self) -> Result<TestCatalogSnapshot, TestServiceError> {
        self.ensure_ready()?;
        let state = self.lock_state();
        let providers = state.discovery_providers.clone();
        let may_execute = providers
            .iter()
            .any(|provider| provider.discovery_requires_tooling);
        Ok(TestCatalogSnapshot {
            report: state.catalog.clone(),
            discovery_roots: state.discovery_roots.clone(),
            discovery_providers: providers,
            discovery_may_execute_tooling: may_execute,
            revision: state.catalog_revision,
            discovered_at_ms: state.discovered_at_ms,
            discovering: state.discovering,
            last_error: state.last_error.clone(),
            active_discovery: state.discovery.running.as_ref().map(|job| job.id.clone()),
        })
    }

    pub(crate) fn catalog_page(
        &self,
        offset: usize,
        limit: usize,
    ) -> Result<TestCatalogPage, TestServiceError> {
        if limit == 0 || limit > CATALOG_PAGE_LIMIT {
            return Err(TestServiceError::InvalidRequest(format!(
                "catalog page limit must be between 1 and {CATALOG_PAGE_LIMIT}"
            )));
        }
        self.ensure_ready()?;
        let state = self.lock_state();
        let report = state
            .catalog
            .clone()
            .ok_or(TestServiceError::CatalogUnavailable)?;
        let total_items = report.catalog.items.len();
        let start = offset.min(total_items);
        let end = start.saturating_add(limit).min(total_items);
        let items = report.catalog.items[start..end].to_vec();
        let returned = items.len();
        let next_offset = if end < total_items { Some(end) } else { None };
        Ok(TestCatalogPage {
            revision: state.catalog_revision,
            discovered_at_ms: state.discovered_at_ms,
            discovering: state.discovering,
            last_error: state.last_error.clone(),
            offset,
            limit,
            total_items,
            roots: report.catalog.roots,
            providers: report.providers,
            errors: report.errors,
            items,
            next_offset,
            items_omitted: total_items.saturating_sub(returned),
        })
    }

    pub(crate) fn recent_test_runs(&self) -> Result<Vec<TestRunInfo>, TestServiceError> {
        self.ensure_ready()?;
        let state = self.lock_state();
        let mut runs: Vec<&RunEntry> = state.runs.values().collect();
        runs.sort_by_key(|left| std::cmp::Reverse(left.info.start_sequence));
        Ok(runs.into_iter().map(|entry| entry.info.clone()).collect())
    }

    pub(crate) fn get_test_results(
        &self,
        run_id: Option<&TestRunId>,
    ) -> Result<Option<TestRunRecord>, TestServiceError> {
        self.ensure_ready()?;
        let state = self.lock_state();
        let entry = match run_id {
            Some(run_id) => state.runs.get(run_id),
            None => state
                .runs
                .values()
                .max_by_key(|entry| entry.info.start_sequence),
        };
        Ok(entry.map(RunEntry::record))
    }

    fn purge_expired_previews(&self, state: &mut ServiceState) {
        let now = self.now();
        let expired: Vec<String> = state
            .previews
            .iter()
            .filter(|(_, preview)| preview.expires_at_ms <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            state.previews.remove(&id);
            state.expired_previews.push_back(id);
        }
        while state.expired_previews.len() > 64 {
            state.expired_previews.pop_front();
        }
    }

    fn remember_consumed_preview(state: &mut ServiceState, id: &str) {
        state.consumed_previews.push_back(id.to_owned());
        while state.consumed_previews.len() > 64 {
            state.consumed_previews.pop_front();
        }
    }

    pub(crate) fn preview_test_run(
        &self,
        request: &TestRunRequest,
    ) -> Result<TestRunPreview, TestServiceError> {
        let (project_root, _generation) = self.ensure_ready()?;
        let catalog = {
            let state = self.lock_state();
            state
                .catalog
                .as_ref()
                .map(|report| report.catalog.clone())
                .ok_or(TestServiceError::CatalogUnavailable)?
        };
        let prepared = self.prepare_run(
            &project_root,
            request.clone(),
            catalog,
            RunSelection::Run,
            TestRunId::generate(),
        )?;
        let now = self.now();
        let expires_at_ms = now.saturating_add(self.preview_ttl_ms);
        let preview_id = {
            let mut state = self.lock_state();
            state.next_preview_serial = state.next_preview_serial.saturating_add(1);
            format!("preview_{}", state.next_preview_serial)
        };
        let preview = TestRunPreview {
            preview_id,
            run_id: prepared.run_id.clone(),
            request: request.clone(),
            label: prepared.label.clone(),
            commands: command_previews(&prepared.plan.commands),
            expires_at_ms,
        };
        let encoded = serde_json::to_vec(&preview).unwrap_or_default();
        if encoded.len().saturating_add(512) > PREVIEW_DISCLOSURE_LIMIT {
            return Err(TestServiceError::InvalidRequest(format!(
                "the exact test run preview exceeds the {PREVIEW_DISCLOSURE_LIMIT}-byte disclosure limit"
            )));
        }
        let mut state = self.lock_state();
        self.purge_expired_previews(&mut state);
        if state.previews.len() >= PREVIEW_LIMIT {
            return Err(TestServiceError::PreviewLimit);
        }
        state.previews.insert(
            preview.preview_id.clone(),
            PreviewEntry {
                preview: preview.clone(),
                plan: prepared.plan,
                request: prepared.request,
                label: prepared.label,
                provider_label: prepared.provider_label,
                provider_id: prepared.provider_id,
                root_id: prepared.root_id,
                profile_id: prepared.profile_id,
                profile_kind: prepared.profile_kind,
                root_cwd: prepared.root_cwd,
                catalog: prepared.catalog,
                expires_at_ms,
            },
        );
        Ok(preview)
    }

    pub(crate) fn release_test_preview(
        &self,
        preview_id: &str,
    ) -> Result<TestPreviewRelease, TestServiceError> {
        self.ensure_ready()?;
        let mut state = self.lock_state();
        self.purge_expired_previews(&mut state);
        let released = state.previews.remove(preview_id).is_some();
        Ok(TestPreviewRelease {
            preview_id: preview_id.to_owned(),
            released,
        })
    }

    // -------------------------------------------------------------------
    // Discovery waiters
    // -------------------------------------------------------------------

    fn make_waiter(
        state: &mut ServiceState,
        job_id: Option<&TestDiscoveryId>,
        fresh: Option<TestCatalogReport>,
        joined: bool,
    ) -> TestDiscoveryHandle {
        state.next_waiter_id = state.next_waiter_id.saturating_add(1);
        let waiter_id = state.next_waiter_id;
        let (sender, receiver) = watch::channel(None);
        if let Some(report) = fresh {
            let _ = sender.send(Some(DiscoveryOutcome::Ready(report)));
            return TestDiscoveryHandle {
                discovery_id: TestDiscoveryId::generate(),
                joined,
                completed: true,
                waiter_id,
                generation: state.generation,
                outcome: receiver,
            };
        }
        if let Some(job_id) = job_id {
            let job = if let Some(running) = state
                .discovery
                .running
                .as_mut()
                .filter(|job| job.id == *job_id)
            {
                Some(running)
            } else {
                state
                    .discovery
                    .queued
                    .as_mut()
                    .filter(|job| job.id == *job_id)
            };
            if let Some(job) = job {
                job.waiter_ids.push(waiter_id);
            } else {
                let _ = sender.send(Some(DiscoveryOutcome::Cancelled));
                return TestDiscoveryHandle {
                    discovery_id: job_id.clone(),
                    joined,
                    completed: false,
                    waiter_id,
                    generation: state.generation,
                    outcome: receiver,
                };
            }
            state.discovery.waiter_senders.insert(waiter_id, sender);
            TestDiscoveryHandle {
                discovery_id: job_id.clone(),
                joined,
                completed: false,
                waiter_id,
                generation: state.generation,
                outcome: receiver,
            }
        } else {
            TestDiscoveryHandle {
                discovery_id: TestDiscoveryId::generate(),
                joined,
                completed: false,
                waiter_id,
                generation: state.generation,
                outcome: receiver,
            }
        }
    }

    pub(crate) fn start_test_discovery(
        &self,
        refresh: bool,
    ) -> Result<TestDiscoveryHandle, TestServiceError> {
        self.ensure_ready()?;
        let mut state = self.lock_state();
        let generation = state.generation;
        let epoch = state.config_epoch;
        let running_cancelled = state
            .discovery
            .running
            .as_ref()
            .is_some_and(|job| job.cancel.cancelled());
        if state.discovery.running.is_some() && !running_cancelled {
            if refresh {
                if state.discovery.queued.is_none() {
                    state.discovery.queued = Some(DiscoveryJob::new());
                    state.discovering = true;
                }
                let job_id = state
                    .discovery
                    .queued
                    .as_ref()
                    .map(|job| job.id.clone())
                    .expect("queued job exists");
                return Ok(Self::make_waiter(&mut state, Some(&job_id), None, false));
            }
            let job_id = state
                .discovery
                .running
                .as_ref()
                .map(|job| job.id.clone())
                .expect("running job exists");
            return Ok(Self::make_waiter(&mut state, Some(&job_id), None, false));
        }
        if running_cancelled {
            // The only running job is already being cancelled/reaped. Never
            // attach a fresh request to its canceled outcome: serve a fresh
            // cache or queue a follow-up behind the reaping job.
            if !refresh && state.catalog.is_some() {
                let report = state.catalog.clone();
                return Ok(Self::make_waiter(&mut state, None, report, false));
            }
            if state.discovery.queued.is_none() {
                state.discovery.queued = Some(DiscoveryJob::new());
                state.discovering = true;
            }
            let job_id = state
                .discovery
                .queued
                .as_ref()
                .map(|job| job.id.clone())
                .expect("queued job exists");
            return Ok(Self::make_waiter(&mut state, Some(&job_id), None, false));
        }
        if !refresh && state.catalog.is_some() {
            let report = state.catalog.clone();
            return Ok(Self::make_waiter(&mut state, None, report, false));
        }
        let job = DiscoveryJob::new();
        let job_id = job.id.clone();
        state.discovery.running = Some(job.clone_for_worker());
        state.discovering = true;
        let handle = Self::make_waiter(&mut state, Some(&job_id), None, false);
        drop(state);
        self.spawn_discovery_worker(job, generation, epoch);
        Ok(handle)
    }

    fn spawn_discovery_worker(&self, job: DiscoveryJob, generation: u64, epoch: u64) {
        let Some(service) = self.self_weak.upgrade() else {
            return;
        };
        if let Err(error) = thread::Builder::new()
            .name("engine-test-discovery".to_owned())
            .spawn(move || run_discovery_worker(service, job, generation, epoch))
        {
            let mut state = self.lock_state();
            let failed = state.discovery.running.take();
            state.discovering = false;
            let message = format!("could not start test discovery: {error}");
            state.last_error = Some(message.clone());
            for waiter_id in failed
                .as_ref()
                .map(|job| job.waiter_ids.clone())
                .unwrap_or_default()
            {
                if let Some(sender) = state.discovery.waiter_senders.remove(&waiter_id) {
                    let _ = sender.send(Some(DiscoveryOutcome::Failed(message.clone())));
                }
            }
            self.changed.notify_all();
        }
    }

    pub(crate) fn join_test_discovery(
        &self,
    ) -> Result<Option<TestDiscoveryHandle>, TestServiceError> {
        self.ensure_ready()?;
        let mut state = self.lock_state();
        let Some(job_id) = state.discovery.running.as_ref().map(|job| job.id.clone()) else {
            return Ok(None);
        };
        Ok(Some(Self::make_waiter(
            &mut state,
            Some(&job_id),
            None,
            true,
        )))
    }

    pub(crate) async fn wait_test_discovery(
        &self,
        handle: &TestDiscoveryHandle,
    ) -> Result<TestCatalogReport, TestServiceError> {
        {
            let state = self.lock_state();
            if state.generation != handle.generation {
                return Err(TestServiceError::UnknownDiscovery(
                    handle.discovery_id.clone(),
                ));
            }
        }
        let mut receiver = handle.outcome.clone();
        loop {
            let current = receiver.borrow().clone();
            if let Some(outcome) = current {
                return match outcome {
                    DiscoveryOutcome::Ready(report) => Ok(report),
                    DiscoveryOutcome::Failed(message) => {
                        Err(TestServiceError::DiscoveryFailed(message))
                    }
                    DiscoveryOutcome::Cancelled => Err(TestServiceError::DiscoveryCancelled),
                };
            }
            if receiver.changed().await.is_err() {
                return Err(TestServiceError::DiscoveryCancelled);
            }
        }
    }

    pub(crate) async fn cancel_test_discovery(
        &self,
        handle: &TestDiscoveryHandle,
    ) -> Result<TestDiscoveryCancelResult, TestServiceError> {
        let (job_cancelled, catalog_available, generation, wait_for_job) = {
            let mut state = self.lock_state();
            if state.generation != handle.generation {
                return Err(TestServiceError::UnknownDiscovery(
                    handle.discovery_id.clone(),
                ));
            }
            if let Some(outcome) = handle.outcome.borrow().clone() {
                let catalog_available = state.catalog.is_some();
                return Ok(TestDiscoveryCancelResult {
                    discovery_id: handle.discovery_id.clone(),
                    accepted: false,
                    job_cancelled: false,
                    catalog_available,
                    termination_error: match outcome {
                        DiscoveryOutcome::Failed(message) => Some(message),
                        _ => None,
                    },
                });
            }
            let sender = state.discovery.waiter_senders.remove(&handle.waiter_id);
            if let Some(sender) = sender {
                let _ = sender.send(Some(DiscoveryOutcome::Cancelled));
            }
            let mut job_cancelled = false;
            let mut wait_for_job: Option<(TestDiscoveryId, Arc<Mutex<Option<String>>>)> = None;
            let queued_removed = state
                .discovery
                .queued
                .as_mut()
                .and_then(|queued| {
                    queued
                        .waiter_ids
                        .iter()
                        .position(|id| *id == handle.waiter_id)
                        .map(|index| {
                            queued.waiter_ids.remove(index);
                            queued.waiter_ids.is_empty()
                        })
                })
                .unwrap_or(false);
            if queued_removed {
                state.discovery.queued = None;
                job_cancelled = true;
            } else if let Some(running) = state.discovery.running.as_mut()
                && let Some(index) = running
                    .waiter_ids
                    .iter()
                    .position(|id| *id == handle.waiter_id)
            {
                running.waiter_ids.remove(index);
                if running.waiter_ids.is_empty() {
                    running.cancel.cancel();
                    job_cancelled = true;
                    wait_for_job =
                        Some((running.id.clone(), Arc::clone(&running.termination_error)));
                }
            }
            (
                job_cancelled,
                state.catalog.is_some(),
                state.generation,
                wait_for_job,
            )
        };
        let mut termination_error = None;
        if let Some((job_id, error_slot)) = wait_for_job {
            let deadline = Instant::now() + wait_limit();
            let mut timed_out = false;
            loop {
                {
                    let state = self.lock_state();
                    if state.generation != generation {
                        break;
                    }
                    let still_running = state
                        .discovery
                        .running
                        .as_ref()
                        .is_some_and(|job| job.id == job_id);
                    if !still_running {
                        break;
                    }
                }
                if Instant::now() >= deadline {
                    timed_out = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            termination_error = error_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone();
            if timed_out && termination_error.is_none() {
                termination_error =
                    Some("timed out waiting for test discovery to terminate".to_owned());
            }
        }
        Ok(TestDiscoveryCancelResult {
            discovery_id: handle.discovery_id.clone(),
            accepted: true,
            job_cancelled,
            catalog_available,
            termination_error,
        })
    }

    // -------------------------------------------------------------------
    // Preview/run acceptance helpers
    // -------------------------------------------------------------------

    fn reserve_paths(
        state: &mut ServiceState,
        run_id: &TestRunId,
        paths: &[PathBuf],
    ) -> Result<(), TestServiceError> {
        let mut keys = Vec::new();
        for path in paths {
            let key = path_key(path);
            if let Some(existing) = state.reservations.get(&key)
                && existing != run_id
            {
                return Err(TestServiceError::ReportPathBusy(path.display().to_string()));
            }
            keys.push(key);
        }
        for key in keys {
            state.reservations.insert(key, run_id.clone());
        }
        Ok(())
    }

    fn release_reservations(state: &mut ServiceState, run_id: &TestRunId, paths: &[PathBuf]) {
        for path in paths {
            let key = path_key(path);
            if state
                .reservations
                .get(&key)
                .is_some_and(|owner| owner == run_id)
            {
                state.reservations.remove(&key);
            }
        }
    }

    fn run_reservation_paths(plan: &TestPlan) -> Vec<PathBuf> {
        let mut paths = plan.report_paths.clone();
        if let Some(coverage) = &plan.coverage_report {
            paths.push(coverage.clone());
        }
        paths
    }

    #[allow(clippy::too_many_arguments)]
    fn accept_run_locked(
        &self,
        state: &mut ServiceState,
        prepared: PreparedRun,
        channel: EventChannel,
        watch_id: Option<TestWatchId>,
        generation: u64,
        project_root: &Path,
    ) -> Result<(TestRunInfo, RunJob), TestServiceError> {
        if state.generation != generation
            || state.phase != ServicePhase::Bound
            || state.project_root.as_deref() != Some(project_root)
        {
            return Err(match state.phase {
                ServicePhase::Switching => TestServiceError::ProjectSwitching,
                _ => TestServiceError::ProjectNotOpen,
            });
        }
        state.next_start_sequence = state.next_start_sequence.saturating_add(1);
        let start_sequence = state.next_start_sequence;
        let reservation_paths = Self::run_reservation_paths(&prepared.plan);
        Self::reserve_paths(state, &prepared.run_id, &reservation_paths)?;
        let action_id = ActionId::generate();
        let trace_id = random_trace_id();
        let span_id = random_span_id();
        let session_id = SessionId::generate();
        let started_at_ms = self.now();
        let info = TestRunInfo {
            run_id: prepared.run_id.clone(),
            start_sequence,
            project_root: project_root.to_path_buf(),
            request: prepared.request.clone(),
            label: prepared.label.clone(),
            watch_id: watch_id.clone(),
            action_id: action_id.clone(),
            state: TestRunStatus::Running,
            started_at_ms,
            ended_at_ms: None,
            duration_ms: None,
            summary: None,
            coverage: None,
            coverage_error: None,
            result_error: None,
            error: None,
            output_truncated: false,
            results_truncated: false,
        };
        let action = running_action(&action_id, &session_id, &trace_id, &info, started_at_ms);
        if let Err(error) = self.store.insert_action_for_project(&action, project_root) {
            Self::release_reservations(state, &prepared.run_id, &reservation_paths);
            return Err(TestServiceError::Store(error));
        }
        let expected = compute_expectation(&prepared.catalog, &prepared.request);
        let service = self
            .self_weak
            .upgrade()
            .ok_or(TestServiceError::ProjectNotOpen)?;
        let entry = RunEntry {
            info: info.clone(),
            request: prepared.request.clone(),
            cancel: CancelToken::new(),
            reservation_paths,
            results: Vec::new(),
            result_index: HashMap::new(),
            resolved_items: BTreeMap::new(),
            output: RunOutputBuffer::default(),
            error: None,
            result_error: None,
            coverage_error: None,
            coverage: None,
            incomplete_reason: None,
            evidence_error: None,
            termination_errors: Vec::new(),
            termination_failed: false,
            finished: false,
            provider_id: prepared.provider_id.clone(),
            root_id: prepared.root_id.clone(),
            profile_id: prepared.profile_id.clone(),
            provider_label: prepared.provider_label.clone(),
            profile_kind: prepared.profile_kind,
            label: prepared.label.clone(),
            expected,
            watch_id: watch_id.clone(),
            action_id,
            trace_id,
            span_id,
            commands: prepared.plan.commands.clone(),
            exit_codes: Vec::new(),
        };
        let cancel = entry.cancel.clone();
        state.active_runs.insert(prepared.run_id.clone());
        state.runs.insert(prepared.run_id.clone(), entry);
        let job = RunJob {
            service,
            run_id: prepared.run_id,
            generation,
            project_root: project_root.to_path_buf(),
            channel,
            watch_id,
            start_sequence,
            parser: Some(prepared.plan.parser),
            commands: prepared.plan.commands,
            report_paths: prepared.plan.report_paths,
            coverage_report: prepared.plan.coverage_report,
            provider_id: prepared.provider_id,
            root_id: prepared.root_id,
            root_cwd: prepared.root_cwd,
            cancel,
        };
        Ok((info, job))
    }

    pub(crate) fn start_test_run(
        &self,
        request: TestRunRequest,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestRunInfo, TestServiceError> {
        let (project_root, generation) = self.ensure_ready()?;
        let catalog = {
            let state = self.lock_state();
            state
                .catalog
                .as_ref()
                .map(|report| report.catalog.clone())
                .ok_or(TestServiceError::CatalogUnavailable)?
        };
        let prepared = self.prepare_run(
            &project_root,
            request,
            catalog,
            RunSelection::Run,
            TestRunId::generate(),
        )?;
        let channel = self.make_channel(on_event, project_root.clone(), None);
        let (info, job) = {
            let mut state = self.lock_state();
            self.accept_run_locked(
                &mut state,
                prepared,
                channel,
                None,
                generation,
                &project_root,
            )?
        };
        self.spawn_run_worker(job);
        Ok(info)
    }

    pub(crate) fn start_previewed_test_run(
        &self,
        preview_id: &str,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestRunInfo, TestServiceError> {
        let (project_root, generation) = self.ensure_ready()?;
        let channel = self.make_channel(on_event, project_root.clone(), None);
        let mut state = self.lock_state();
        if state.generation != generation
            || state.phase != ServicePhase::Bound
            || state.project_root.as_deref() != Some(project_root.as_path())
        {
            return Err(match state.phase {
                ServicePhase::Switching => TestServiceError::ProjectSwitching,
                _ => TestServiceError::ProjectNotOpen,
            });
        }
        self.purge_expired_previews(&mut state);
        if state.consumed_previews.iter().any(|id| id == preview_id) {
            return Err(TestServiceError::PreviewConsumed);
        }
        if state.expired_previews.iter().any(|id| id == preview_id) {
            return Err(TestServiceError::PreviewExpired);
        }
        let Some(entry) = state.previews.get(preview_id) else {
            return Err(TestServiceError::PreviewNotFound);
        };
        if entry.expires_at_ms <= self.now() {
            state.previews.remove(preview_id);
            state.expired_previews.push_back(preview_id.to_owned());
            return Err(TestServiceError::PreviewExpired);
        }
        let reservation_paths = Self::run_reservation_paths(&entry.plan);
        if let Some(path) = reservation_paths
            .iter()
            .find(|path| state.reservations.contains_key(&path_key(path)))
        {
            return Err(TestServiceError::ReportPathBusy(path.display().to_string()));
        }
        let entry = state
            .previews
            .remove(preview_id)
            .expect("preview checked above");
        Self::remember_consumed_preview(&mut state, preview_id);
        let prepared = PreparedRun {
            run_id: entry.preview.run_id.clone(),
            request: entry.request,
            plan: entry.plan,
            label: entry.label,
            provider_label: entry.provider_label,
            provider_id: entry.provider_id,
            root_id: entry.root_id,
            profile_id: entry.profile_id,
            profile_kind: entry.profile_kind,
            root_cwd: entry.root_cwd,
            catalog: entry.catalog,
        };
        let (info, job) = self.accept_run_locked(
            &mut state,
            prepared,
            channel,
            None,
            generation,
            &project_root,
        )?;
        drop(state);
        self.spawn_run_worker(job);
        Ok(info)
    }

    pub(crate) fn cancel_test_run(
        &self,
        run_id: &TestRunId,
    ) -> Result<TestCancelResult, TestServiceError> {
        self.ensure_ready()?;
        let mut state = self.lock_state();
        let Some(entry) = state.runs.get_mut(run_id) else {
            return Err(TestServiceError::UnknownRun(run_id.clone()));
        };
        let state_value = entry.info.state;
        if state_value.is_terminal() || entry.finished {
            return Ok(TestCancelResult {
                run_id: run_id.clone(),
                accepted: false,
                state: state_value,
            });
        }
        entry.cancel.cancel();
        if state_value != TestRunStatus::Cancelling {
            entry.info.state = TestRunStatus::Cancelling;
        }
        Ok(TestCancelResult {
            run_id: run_id.clone(),
            accepted: true,
            state: TestRunStatus::Cancelling,
        })
    }

    fn spawn_run_worker(&self, job: RunJob) {
        let slot = Arc::new(Mutex::new(Some(job)));
        let thread_slot = Arc::clone(&slot);
        let spawned = thread::Builder::new()
            .name("engine-test-run".to_owned())
            .spawn(move || {
                let job = thread_slot
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .take();
                if let Some(job) = job {
                    run_job(job);
                }
            });
        if spawned.is_err() {
            // Thread creation failed: run the accepted job on this thread so
            // the caller still gets its events and durable evidence.
            let job = slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(job) = job {
                run_job(job);
            }
        }
    }
}

struct PreparedRun {
    run_id: TestRunId,
    request: TestRunRequest,
    plan: TestPlan,
    label: String,
    provider_label: String,
    provider_id: String,
    root_id: String,
    profile_id: String,
    profile_kind: TestProfileKind,
    root_cwd: PathBuf,
    catalog: TestCatalog,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunSelection {
    Run,
    Watch,
}

impl TestService {
    fn prepare_run(
        &self,
        project_root: &Path,
        request: TestRunRequest,
        catalog: TestCatalog,
        selection: RunSelection,
        run_id: TestRunId,
    ) -> Result<PreparedRun, TestServiceError> {
        let (root, provider_label, profile_kind) = {
            let state = self.lock_state();
            let root = state
                .discovery_roots
                .iter()
                .find(|root| root.id == request.root_id)
                .cloned()
                .ok_or_else(|| {
                    TestServiceError::InvalidRequest(format!(
                        "unknown test root '{}'",
                        request.root_id
                    ))
                })?;
            if root.provider_id != request.provider_id {
                return Err(TestServiceError::InvalidRequest(format!(
                    "test root '{}' belongs to provider '{}', not '{}'",
                    request.root_id, root.provider_id, request.provider_id
                )));
            }
            let profile = root
                .profiles
                .iter()
                .find(|profile| profile.id == request.profile_id)
                .ok_or_else(|| {
                    TestServiceError::InvalidRequest(format!(
                        "test profile '{}' is not defined for root '{}'",
                        request.profile_id, request.root_id
                    ))
                })?;
            if !profile.supported {
                return Err(TestServiceError::InvalidRequest(format!(
                    "test profile '{}' is unsupported: {}",
                    profile.id,
                    profile
                        .reason
                        .clone()
                        .unwrap_or_else(|| "not supported".to_owned())
                )));
            }
            match (selection, profile.kind) {
                (RunSelection::Run, TestProfileKind::Run | TestProfileKind::Coverage) => {}
                (RunSelection::Run, TestProfileKind::Watch) => {
                    return Err(TestServiceError::InvalidRequest(
                        "the watch profile starts a subscription; use start_test_watch".to_owned(),
                    ));
                }
                (RunSelection::Run, TestProfileKind::Debug) => {
                    return Err(TestServiceError::InvalidRequest(
                        "debug a test from the editor; a test run cannot use the debug profile"
                            .to_owned(),
                    ));
                }
                (RunSelection::Watch, TestProfileKind::Watch) => {}
                (RunSelection::Watch, _) => {
                    return Err(TestServiceError::InvalidRequest(
                        "a test watch requires the watch profile".to_owned(),
                    ));
                }
            }
            let provider_label = state
                .discovery_providers
                .iter()
                .find(|provider| provider.provider_id == request.provider_id)
                .map(|provider| provider.label.clone())
                .unwrap_or_else(|| request.provider_id.clone());
            let profile_kind = profile.kind;
            (root, provider_label, profile_kind)
        };
        validate_scope_items(&catalog, &request)?;
        let context = TestPlanContext {
            run_id: run_id.0.clone(),
            project_root: project_root.to_path_buf(),
            report_dir: self.data_dir.join("test-reports").join(&run_id.0),
            catalog: catalog.clone(),
        };
        let plan = {
            let registry = self
                .registry
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry.plan(&request, &context)?
        };
        validate_plan(&plan, profile_kind)?;
        let label = build_label(&provider_label, &request.scope, &root, profile_kind);
        Ok(PreparedRun {
            run_id,
            profile_id: request.profile_id.clone(),
            request,
            plan,
            label,
            provider_label,
            provider_id: root.provider_id.clone(),
            root_id: root.id.clone(),
            profile_kind,
            root_cwd: root.cwd.clone(),
            catalog,
        })
    }

    /// Plan the single command a debug session should run for a test. The
    /// debug profile is accepted here and refused by `prepare_run`, so a
    /// normal test run still cannot start it.
    pub(crate) fn plan_debug_command(
        &self,
        request: &TestRunRequest,
    ) -> Result<(TestCommand, String), TestServiceError> {
        let (project_root, _) = self.ensure_ready()?;
        let catalog = {
            let state = self.lock_state();
            state
                .catalog
                .as_ref()
                .map(|report| report.catalog.clone())
                .ok_or(TestServiceError::CatalogUnavailable)?
        };
        let (root, label) = {
            let state = self.lock_state();
            let root = state
                .discovery_roots
                .iter()
                .find(|root| root.id == request.root_id)
                .cloned()
                .ok_or_else(|| {
                    TestServiceError::InvalidRequest(format!(
                        "unknown test root '{}'",
                        request.root_id
                    ))
                })?;
            if root.provider_id != request.provider_id {
                return Err(TestServiceError::InvalidRequest(format!(
                    "test root '{}' belongs to provider '{}', not '{}'",
                    request.root_id, root.provider_id, request.provider_id
                )));
            }
            let profile = root
                .profiles
                .iter()
                .find(|profile| profile.id == request.profile_id)
                .ok_or_else(|| {
                    TestServiceError::InvalidRequest(format!(
                        "test profile '{}' is not defined for root '{}'",
                        request.profile_id, request.root_id
                    ))
                })?;
            if profile.kind != TestProfileKind::Debug {
                return Err(TestServiceError::InvalidRequest(
                    "debugging a test requires the debug profile".to_owned(),
                ));
            }
            if !profile.supported {
                return Err(TestServiceError::InvalidRequest(format!(
                    "test profile '{}' is unsupported: {}",
                    profile.id,
                    profile
                        .reason
                        .clone()
                        .unwrap_or_else(|| "not supported".to_owned())
                )));
            }
            let label = profile.label.clone();
            (root, label)
        };
        validate_scope_items(&catalog, request)?;
        let context = TestPlanContext {
            run_id: "debug".to_owned(),
            project_root,
            report_dir: self.data_dir.join("test-reports").join("debug"),
            catalog,
        };
        let plan = {
            let registry = self
                .registry
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry.plan(request, &context)?
        };
        if plan.commands.len() != 1 {
            return Err(TestServiceError::InvalidRequest(
                "debug one test at a time".to_owned(),
            ));
        }
        let command = plan.commands.into_iter().next().expect("one command");
        Ok((command, format!("{label} {}", root.label)))
    }

    fn stop_all_watches_blocking(&self) {
        let ids: Vec<TestWatchId> = {
            let state = self.lock_state();
            state.watches.keys().cloned().collect()
        };
        for id in ids {
            let _ = self.stop_watch_blocking(&id);
        }
    }
}

fn validate_scope_items(
    catalog: &TestCatalog,
    request: &TestRunRequest,
) -> Result<(), TestServiceError> {
    let item_ids = match &request.scope {
        TestScope::Items { item_ids, .. } | TestScope::Failed { item_ids, .. } => item_ids,
        TestScope::All | TestScope::File { .. } => return Ok(()),
    };
    for item_id in item_ids {
        let item = catalog
            .items
            .iter()
            .find(|item| item.id == *item_id)
            .ok_or_else(|| {
                TestServiceError::InvalidRequest(format!(
                    "test item '{}' is not present in the current catalog",
                    item_id
                ))
            })?;
        if item.root_id != request.root_id {
            return Err(TestServiceError::InvalidRequest(format!(
                "test item '{}' belongs to root '{}', not '{}'",
                item_id, item.root_id, request.root_id
            )));
        }
        if !item.runnable {
            return Err(TestServiceError::InvalidRequest(format!(
                "test item '{}' is not runnable; select a runnable scope",
                item.id
            )));
        }
    }
    Ok(())
}

fn validate_plan(plan: &TestPlan, profile_kind: TestProfileKind) -> Result<(), TestServiceError> {
    if plan.commands.is_empty() {
        return Err(TestServiceError::InvalidRequest(
            "the provider planned no test commands".to_owned(),
        ));
    }
    let mut cwd: Option<&Path> = None;
    for command in &plan.commands {
        match cwd {
            None => cwd = Some(command.cwd.as_path()),
            Some(existing) if existing != command.cwd => {
                return Err(TestServiceError::InvalidRequest(
                    "planned test commands use multiple working directories".to_owned(),
                ));
            }
            Some(_) => {}
        }
    }
    if profile_kind == TestProfileKind::Coverage && plan.commands.len() > 1 {
        return Err(TestServiceError::InvalidRequest(format!(
            "coverage with {} planned commands is not supported; select one target or test",
            plan.commands.len()
        )));
    }
    Ok(())
}

fn build_label(
    provider_label: &str,
    scope: &TestScope,
    root: &TestRoot,
    profile_kind: TestProfileKind,
) -> String {
    let scope_text = match scope {
        TestScope::All => "all".to_owned(),
        TestScope::File { file, .. } => file.display().to_string(),
        TestScope::Items { item_ids, .. } => {
            if item_ids.len() == 1 && item_ids[0] == root.id {
                "all".to_owned()
            } else {
                let count = item_ids.len();
                format!("{count} test{}", if count == 1 { "" } else { "s" })
            }
        }
        TestScope::Failed { item_ids, .. } => {
            let count = item_ids.len();
            format!(
                "rerun failed ({} test{})",
                count,
                if count == 1 { "" } else { "s" }
            )
        }
    };
    let mut label = format!("Tests: {} · {}", provider_label, scope_text);
    match profile_kind {
        TestProfileKind::Watch => label.push_str(" · watch"),
        TestProfileKind::Coverage => label.push_str(" · coverage"),
        TestProfileKind::Run | TestProfileKind::Debug => {}
    }
    let (mut label, _) = redact_text(&label);
    if label.chars().count() > 200 {
        label = label.chars().take(200).collect();
    }
    label
}

fn compute_expectation(catalog: &TestCatalog, request: &TestRunRequest) -> SelectionExpectation {
    let tests_for_root: Vec<&TestItem> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test && item.root_id == request.root_id)
        .collect();
    match &request.scope {
        TestScope::All => SelectionExpectation::Broad {
            leaf_count: tests_for_root.len(),
        },
        TestScope::File { file, .. } => {
            let leaf_count = tests_for_root
                .iter()
                .filter(|item| {
                    item.location
                        .as_ref()
                        .is_some_and(|location| location.file == *file)
                })
                .count();
            SelectionExpectation::Broad { leaf_count }
        }
        TestScope::Items { item_ids, .. } => {
            if item_ids.len() == 1 && item_ids[0] == request.root_id {
                SelectionExpectation::Broad {
                    leaf_count: tests_for_root.len(),
                }
            } else {
                SelectionExpectation::Explicit {
                    expected: expand_selected(catalog, item_ids),
                }
            }
        }
        TestScope::Failed { item_ids, .. } => SelectionExpectation::Explicit {
            expected: expand_selected(catalog, item_ids),
        },
    }
}

fn expand_selected(catalog: &TestCatalog, item_ids: &[String]) -> Vec<TestItem> {
    let mut expected: Vec<TestItem> = Vec::new();
    let mut seen = BTreeSet::new();
    for item_id in item_ids {
        let Some(item) = catalog.items.iter().find(|item| item.id == *item_id) else {
            continue;
        };
        if item.kind == TestItemKind::Test {
            if seen.insert(item.id.clone()) {
                expected.push(item.clone());
            }
            continue;
        }
        for candidate in &catalog.items {
            if candidate.kind != TestItemKind::Test || candidate.root_id != item.root_id {
                continue;
            }
            if is_descendant_of(catalog, &candidate.id, &item.id)
                && seen.insert(candidate.id.clone())
            {
                expected.push(candidate.clone());
            }
        }
    }
    expected
}

fn is_descendant_of(catalog: &TestCatalog, item_id: &str, ancestor_id: &str) -> bool {
    let mut current = catalog
        .items
        .iter()
        .find(|item| item.id == item_id)
        .and_then(|item| item.parent_id.clone());
    let mut depth = 0usize;
    while let Some(parent) = current {
        if parent == ancestor_id {
            return true;
        }
        depth += 1;
        if depth > 10_000 {
            return false;
        }
        current = catalog
            .items
            .iter()
            .find(|item| item.id == parent)
            .and_then(|item| item.parent_id.clone());
    }
    false
}

// ---------------------------------------------------------------------------
// Run output buffer, IDs and evidence helpers
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RunOutputBuffer {
    pieces: VecDeque<TailPiece>,
    retained_bytes: usize,
    stdout_offset: u64,
    stderr_offset: u64,
    stdout_truncated: bool,
    stderr_truncated: bool,
    truncated: bool,
    marker_emitted: bool,
}

struct TailPiece {
    stream: ProcessStream,
    text: String,
}

struct OutputPush {
    offset_bytes: u64,
    marker: Option<(ProcessStream, u64)>,
}

impl RunOutputBuffer {
    fn push(&mut self, stream: ProcessStream, chunk: &str) -> OutputPush {
        let offset_bytes = match stream {
            ProcessStream::Stdout => {
                let offset = self.stdout_offset;
                self.stdout_offset = self.stdout_offset.saturating_add(chunk.len() as u64);
                offset
            }
            ProcessStream::Stderr => {
                let offset = self.stderr_offset;
                self.stderr_offset = self.stderr_offset.saturating_add(chunk.len() as u64);
                offset
            }
        };
        if !chunk.is_empty() {
            self.pieces.push_back(TailPiece {
                stream,
                text: chunk.to_owned(),
            });
            self.retained_bytes = self.retained_bytes.saturating_add(chunk.len());
        }
        let mut dropped_stream = None;
        while self.retained_bytes > OUTPUT_TAIL_BYTES {
            let excess = self.retained_bytes - OUTPUT_TAIL_BYTES;
            let Some(front) = self.pieces.front_mut() else {
                break;
            };
            if front.text.len() <= excess {
                let piece = self.pieces.pop_front().expect("front exists");
                self.retained_bytes = self.retained_bytes.saturating_sub(piece.text.len());
                dropped_stream = Some(piece.stream);
            } else {
                let mut cut = excess;
                while cut < front.text.len() && !front.text.is_char_boundary(cut) {
                    cut += 1;
                }
                front.text.drain(..cut);
                self.retained_bytes = self.retained_bytes.saturating_sub(cut);
                dropped_stream = Some(front.stream);
                break;
            }
        }
        if let Some(stream) = dropped_stream {
            match stream {
                ProcessStream::Stdout => self.stdout_truncated = true,
                ProcessStream::Stderr => self.stderr_truncated = true,
            }
            self.truncated = true;
        }
        let marker = if self.truncated && !self.marker_emitted {
            self.marker_emitted = true;
            dropped_stream.map(|stream| {
                let offset = match stream {
                    ProcessStream::Stdout => self.stdout_offset,
                    ProcessStream::Stderr => self.stderr_offset,
                };
                (stream, offset)
            })
        } else {
            None
        };
        OutputPush {
            offset_bytes,
            marker,
        }
    }

    fn finish(&self) -> TestRunOutput {
        let mut stdout = String::new();
        let mut stderr = String::new();
        for piece in &self.pieces {
            match piece.stream {
                ProcessStream::Stdout => stdout.push_str(&piece.text),
                ProcessStream::Stderr => stderr.push_str(&piece.text),
            }
        }
        if self.stdout_truncated {
            stdout = format!("{TRUNCATION_MARKER}\n{stdout}");
        }
        if self.stderr_truncated {
            stderr = format!("{TRUNCATION_MARKER}\n{stderr}");
        }
        TestRunOutput {
            stdout,
            stderr,
            truncated: self.truncated,
        }
    }

    fn truncated(&self) -> bool {
        self.truncated
    }
}

/// Remove stale/previous app-data report directories. `keep` protects the
/// report directory of a run that is still alive. Project-owned CTRF reports
/// under `.engine/test-reports/` are never touched.
fn prune_report_dirs(data_dir: &Path, keep: Option<&Path>) {
    let root = data_dir.join("test-reports");
    let Ok(entries) = fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if keep.is_some_and(|keep| keep == path) {
            continue;
        }
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

fn config_stamp(root: &Path) -> ConfigStamp {
    let path = root.join(WATCHER_CONFIG_FILE);
    match fs::metadata(&path) {
        Ok(metadata) => Some((metadata.modified().ok(), metadata.len())),
        Err(_) => None,
    }
}

fn path_key(path: &Path) -> PathBuf {
    path.to_path_buf()
}

fn command_previews(commands: &[TestCommand]) -> Vec<TestCommandPreview> {
    commands
        .iter()
        .map(|command| TestCommandPreview {
            program: command.program.to_string_lossy().into_owned(),
            args: command
                .args
                .iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect(),
            cwd: command.cwd.clone(),
            env_keys: command
                .env
                .iter()
                .map(|(key, _)| key.to_string_lossy().into_owned())
                .collect(),
        })
        .collect()
}

fn random_trace_id() -> TraceId {
    let value = Uuid::new_v4().simple().to_string();
    TraceId::parse(&value).expect("UUID hex is a valid trace id")
}

fn random_span_id() -> SpanId {
    let value = Uuid::new_v4().simple().to_string();
    SpanId::parse(&value[..16]).expect("UUID hex prefix is a valid span id")
}

fn running_action(
    action_id: &ActionId,
    session_id: &SessionId,
    trace_id: &TraceId,
    info: &TestRunInfo,
    started_at_ms: i64,
) -> Action {
    let mut action = Action {
        id: action_id.clone(),
        session_id: session_id.clone(),
        kind: ActionKind::Command,
        label: info.label.clone(),
        trigger: Some(ACTION_TRIGGER.to_owned()),
        root_trace_ids: vec![trace_id.clone()],
        started_at_ms,
        ended_at_ms: None,
        duration_ms: None,
        status: ActionStatus::Running,
        source_refs: Vec::new(),
        root_provenance: Some(ActionProvenance {
            source: ActionSource::Command,
            adapter: None,
        }),
    };
    let _ = redact_action(&mut action);
    action
}

/// Discovery command runner that honours the job cancellation token and
/// records a termination failure for the waiter cancellation result.
struct CancellableRunner {
    cancel: CancelToken,
    termination_error: Arc<Mutex<Option<String>>>,
}

impl CommandRunner for CancellableRunner {
    fn capture(
        &self,
        command: &TestCommand,
        provider_cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError> {
        if provider_cancel.cancelled() || self.cancel.cancelled() {
            return Err(TestError::Cancelled);
        }
        match ProcessRunner::default().run_capture_outcome(command, &self.cancel) {
            Ok((output, _report)) => Ok(output),
            Err(error) => {
                if self.cancel.cancelled()
                    && !matches!(error, TestError::Cancelled)
                    && let Ok(mut slot) = self.termination_error.lock()
                {
                    *slot = Some(error.to_string());
                }
                Err(error)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Run worker and evidence
// ---------------------------------------------------------------------------

struct RunJob {
    service: Arc<TestService>,
    run_id: TestRunId,
    generation: u64,
    project_root: PathBuf,
    channel: EventChannel,
    watch_id: Option<TestWatchId>,
    start_sequence: u64,
    parser: Option<Box<dyn TestOutputParser>>,
    commands: Vec<TestCommand>,
    report_paths: Vec<PathBuf>,
    coverage_report: Option<PathBuf>,
    provider_id: String,
    root_id: String,
    root_cwd: PathBuf,
    cancel: CancelToken,
}

struct EvidenceContext {
    info: TestRunInfo,
    request: TestRunRequest,
    label: String,
    provider_id: String,
    provider_label: String,
    root_id: String,
    profile_id: String,
    profile_kind: TestProfileKind,
    watch_id: Option<TestWatchId>,
    action_id: ActionId,
    trace_id: TraceId,
    span_id: SpanId,
    commands: Vec<TestCommand>,
    exit_codes: Vec<Option<i32>>,
    results: Vec<TestResult>,
    coverage: Option<TestCoverageSummary>,
    coverage_error: Option<String>,
    result_error: Option<String>,
    error: Option<String>,
    output_truncated: bool,
    termination_errors: Vec<String>,
    incomplete_reason: Option<String>,
}

fn run_job(mut job: RunJob) {
    let service = Arc::clone(&job.service);
    let run_id = job.run_id.clone();
    let start_sequence = job.start_sequence;
    let initial_info = {
        let state = service.lock_state();
        match state.runs.get(&run_id) {
            Some(entry) => entry.info.clone(),
            None => return,
        }
    };
    job.channel.emit_run(
        &run_id,
        start_sequence,
        TestServiceEventKind::Started { run: initial_info },
    );
    let total_commands = u32::try_from(job.commands.len()).unwrap_or(u32::MAX);
    job.channel.emit_run(
        &run_id,
        start_sequence,
        TestServiceEventKind::Progress {
            phase: TestRunPhase::Starting,
            message: "starting".to_owned(),
            completed_commands: 0,
            total_commands,
        },
    );
    let parser = Arc::new(Mutex::new(job.parser.take().expect("run job has a parser")));
    let mut exit_codes: Vec<Option<i32>> = Vec::new();
    let mut last_exit: Option<engine_testing::CommandExit> = None;
    let mut cancel_seen = job.cancel.cancelled();
    let mut spawn_failed = false;
    let mut termination_failed = false;
    let mut fatal_error: Option<String> = None;
    let mut termination_errors: Vec<String> = Vec::new();
    let mut completed_commands: u32 = 0;
    let report_dir = service.data_dir.join("test-reports").join(&run_id.0);
    if !cancel_seen && let Err(error) = fs::create_dir_all(&report_dir) {
        fatal_error = Some(format!(
            "could not create the test report directory: {error}"
        ));
        spawn_failed = true;
    }
    let snapshot = if cancel_seen || spawn_failed {
        None
    } else {
        Some(snapshot_test_artifacts(
            &job.report_paths,
            job.coverage_report.as_deref(),
        ))
    };
    let run_started_at_ms = if cancel_seen || spawn_failed {
        None
    } else {
        Some(u64::try_from(now_millis()).unwrap_or(0))
    };
    if !cancel_seen && !spawn_failed {
        for (index, command) in job.commands.iter().enumerate() {
            if job.cancel.cancelled() {
                cancel_seen = true;
                break;
            }
            job.channel.emit_run(
                &run_id,
                start_sequence,
                TestServiceEventKind::Progress {
                    phase: TestRunPhase::Running,
                    message: format!("running command {} of {}", index + 1, job.commands.len()),
                    completed_commands,
                    total_commands,
                },
            );
            let command_index = u32::try_from(index).unwrap_or(u32::MAX);
            let stdout_service = Arc::clone(&service);
            let stdout_run = run_id.clone();
            let stdout_channel = job.channel.clone();
            let stdout_parser = Arc::clone(&parser);
            let stderr_service = Arc::clone(&service);
            let stderr_run = run_id.clone();
            let stderr_channel = job.channel.clone();
            let callbacks = engine_testing::StreamCallbacks {
                on_stdout: Box::new(move |chunk| {
                    stdout_service.record_output(
                        &stdout_run,
                        start_sequence,
                        command_index,
                        ProcessStream::Stdout,
                        chunk,
                        &stdout_channel,
                    );
                    let results = {
                        let mut parser = stdout_parser
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        parser.feed(chunk)
                    };
                    for result in results {
                        stdout_service.record_live_result(
                            &stdout_run,
                            start_sequence,
                            result,
                            &stdout_channel,
                        );
                    }
                }),
                on_stderr: Box::new(move |chunk| {
                    stderr_service.record_output(
                        &stderr_run,
                        start_sequence,
                        command_index,
                        ProcessStream::Stderr,
                        chunk,
                        &stderr_channel,
                    );
                }),
                on_exit: Box::new(|_| {}),
            };
            let mut handle =
                match ProcessRunner::default().stream_unbounded(command, callbacks, &job.cancel) {
                    Ok(handle) => handle,
                    Err(TestError::Cancelled) if job.cancel.cancelled() => {
                        cancel_seen = true;
                        break;
                    }
                    Err(error) => {
                        fatal_error = Some(format!(
                            "could not start test command {}: {error}",
                            index + 1
                        ));
                        spawn_failed = true;
                        break;
                    }
                };
            let outcome = match handle.wait_outcome() {
                Ok(outcome) => outcome,
                Err(error) => {
                    fatal_error = Some(format!("test command {} failed: {error}", index + 1));
                    spawn_failed = true;
                    break;
                }
            };
            let exit_code = outcome.exit.exit_code;
            last_exit = Some(outcome.exit);
            exit_codes.push(exit_code);
            completed_commands = completed_commands.saturating_add(1);
            if !outcome.report.reader_errors.is_empty() {
                let mut messages = Vec::new();
                for error in &outcome.report.reader_errors {
                    let stream = match error.stream {
                        ProcessStream::Stdout => "stdout",
                        ProcessStream::Stderr => "stderr",
                    };
                    messages.push(format!("{stream}: {}", error.message));
                }
                let message = format!(
                    "test command output could not be read: {}",
                    messages.join("; ")
                );
                termination_errors.push(message.clone());
                if fatal_error.is_none() {
                    fatal_error = Some(message);
                }
            }
            for kill_error in &outcome.report.kill_errors {
                termination_errors.push(format!("process termination warning: {kill_error}"));
            }
            if outcome.report.termination_failed {
                termination_failed = true;
                let message = "the test process group could not be terminated".to_owned();
                termination_errors.push(message.clone());
                if fatal_error.is_none() {
                    fatal_error = Some(message);
                }
                spawn_failed = true;
                break;
            }
            if job.cancel.cancelled() {
                cancel_seen = true;
                break;
            }
            if fatal_error.is_some() {
                break;
            }
        }
    }
    if !cancel_seen && !spawn_failed {
        let exit = last_exit.unwrap_or(engine_testing::CommandExit { exit_code: None });
        let finished = {
            let mut parser = parser
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            parser.finish(&exit)
        };
        match finished {
            Ok(results) => {
                for result in results {
                    service.record_live_result(&run_id, start_sequence, result, &job.channel);
                }
            }
            Err(error) => {
                if fatal_error.is_none() {
                    fatal_error = Some(format!("test output parse failed: {error}"));
                }
            }
        }
        job.channel.emit_run(
            &run_id,
            start_sequence,
            TestServiceEventKind::Progress {
                phase: TestRunPhase::Reporting,
                message: "collecting test reports".to_owned(),
                completed_commands,
                total_commands,
            },
        );
        if let (Some(snapshot), Some(run_started_at_ms)) = (snapshot, run_started_at_ms) {
            let cwd = job
                .commands
                .first()
                .map(|command| command.cwd.clone())
                .unwrap_or_else(|| job.root_cwd.clone());
            let artifacts = collect_test_artifacts(
                &job.provider_id,
                &job.project_root,
                &job.root_id,
                &cwd,
                &job.report_paths,
                job.coverage_report.as_deref(),
                &snapshot,
                run_started_at_ms,
            );
            service.merge_artifact_items(&artifacts.items);
            for result in artifacts.results.clone() {
                service.record_live_result(&run_id, start_sequence, result, &job.channel);
            }
            service.set_artifact_outcomes(&run_id, &artifacts);
        }
        job.channel.emit_run(
            &run_id,
            start_sequence,
            TestServiceEventKind::Progress {
                phase: TestRunPhase::Finalizing,
                message: "recording test results".to_owned(),
                completed_commands,
                total_commands,
            },
        );
    } else {
        job.channel.emit_run(
            &run_id,
            start_sequence,
            TestServiceEventKind::Progress {
                phase: TestRunPhase::Finalizing,
                message: "finalizing".to_owned(),
                completed_commands,
                total_commands,
            },
        );
    }
    let _ = fs::remove_dir_all(&report_dir);
    service.finish_run(
        &job,
        exit_codes,
        cancel_seen,
        fatal_error,
        termination_errors,
        termination_failed,
    );
}

impl TestService {
    fn record_output(
        &self,
        run_id: &TestRunId,
        start_sequence: u64,
        command_index: u32,
        stream: ProcessStream,
        chunk: &str,
        channel: &EventChannel,
    ) {
        // A termination failure can detach reader threads while the run is
        // already final. Serialize against the Finished emission and refuse
        // to touch the record or emit output once the run finished.
        let _emission = channel
            .emission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let push = {
            let mut state = self.lock_state();
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            if entry.finished {
                return;
            }
            entry.output.push(stream, chunk)
        };
        channel.emit_run_locked(
            run_id,
            start_sequence,
            TestServiceEventKind::Output {
                command_index,
                stream: stream.into(),
                chunk: chunk.to_owned(),
                offset_bytes: push.offset_bytes,
                truncated: false,
            },
        );
        if let Some((marker_stream, marker_offset)) = push.marker {
            channel.emit_run_locked(
                run_id,
                start_sequence,
                TestServiceEventKind::Output {
                    command_index,
                    stream: marker_stream.into(),
                    chunk: TRUNCATION_MARKER.to_owned(),
                    offset_bytes: marker_offset,
                    truncated: true,
                },
            );
        }
    }

    fn record_live_result(
        &self,
        run_id: &TestRunId,
        start_sequence: u64,
        result: TestResult,
        channel: &EventChannel,
    ) {
        let result = bound_result(result);
        // See record_output: after Finished the terminal record is immutable
        // and no further Result event may be emitted, even if a detached
        // reader still delivers a late result.
        let _emission = channel
            .emission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let event_item = {
            let mut state = self.lock_state();
            let accepted = state.runs.get(run_id).is_some_and(|entry| {
                !entry.finished && entry.expected.accepts_result(&result.item_id)
            });
            if !accepted {
                return;
            }
            let catalog_item = state.catalog_items.get(&result.item_id).cloned();
            let Some(entry) = state.runs.get_mut(run_id) else {
                return;
            };
            if entry.finished {
                return;
            }
            let mut event_item = None;
            if let Some(item) = catalog_item
                && !entry.resolved_items.contains_key(&item.id)
            {
                entry.resolved_items.insert(item.id.clone(), item.clone());
                event_item = Some(item);
            }
            entry.set_result(result.clone());
            event_item
        };
        channel.emit_run_locked(
            run_id,
            start_sequence,
            TestServiceEventKind::Result {
                result,
                item: event_item,
            },
        );
    }

    fn merge_artifact_items(&self, items: &[TestItem]) -> bool {
        let mut state = self.lock_state();
        let mut added = false;
        let state = &mut *state;
        if let Some(report) = state.catalog.as_mut() {
            for item in items {
                if state.catalog_items.contains_key(&item.id) {
                    continue;
                }
                report.catalog.items.push(item.clone());
                state.catalog_items.insert(item.id.clone(), item.clone());
                added = true;
            }
        }
        if added {
            state.catalog_revision = state.catalog_revision.saturating_add(1);
        }
        added
    }

    fn set_artifact_outcomes(&self, run_id: &TestRunId, artifacts: &TestArtifacts) {
        let mut state = self.lock_state();
        if let Some(entry) = state.runs.get_mut(run_id) {
            entry.result_error = artifacts.result_error.clone();
            entry.coverage_error = artifacts.coverage_error.clone();
            entry.coverage = artifacts.coverage;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_run(
        &self,
        job: &RunJob,
        exit_codes: Vec<Option<i32>>,
        cancel_seen: bool,
        fatal_error: Option<String>,
        termination_errors: Vec<String>,
        termination_failed: bool,
    ) {
        let run_id = job.run_id.clone();
        let start_sequence = job.start_sequence;
        let now = self.now();
        let (context, missing_results, incomplete_reason, initial_info) = {
            let mut state = self.lock_state();
            let Some(entry) = state.runs.get_mut(&run_id) else {
                return;
            };
            entry.exit_codes = exit_codes;
            entry.termination_errors.extend(termination_errors.clone());
            entry.termination_failed = termination_failed;
            let cancel_requested = entry.cancel.cancelled() || cancel_seen;
            let mut missing_results = Vec::new();
            let mut missing_count = 0usize;
            if !cancel_requested
                && let SelectionExpectation::Explicit { expected } = entry.expected.clone()
            {
                let existing: BTreeSet<String> = entry
                    .results
                    .iter()
                    .map(|result| result.item_id.clone())
                    .collect();
                for item in expected {
                    if existing.contains(&item.id) {
                        continue;
                    }
                    let result = TestResult {
                        item_id: item.id.clone(),
                        parent_id: item.parent_id.clone(),
                        suite_ids: Vec::new(),
                        status: TestStatus::NotRun,
                        duration_ms: None,
                        failure_message: None,
                        expected: None,
                        actual: None,
                        location: item.location.clone(),
                        output: None,
                    };
                    entry.set_result(result.clone());
                    entry.resolved_items.insert(item.id.clone(), item.clone());
                    missing_results.push((result, item));
                    missing_count += 1;
                }
            }
            let elapsed_ms = u64::try_from((now - entry.info.started_at_ms).max(0)).unwrap_or(0);
            let results = entry.results.clone();
            let any_errored = results
                .iter()
                .any(|result| result.status == TestStatus::Errored);
            let any_failed = results
                .iter()
                .any(|result| result.status == TestStatus::Failed);
            let nonzero = entry
                .exit_codes
                .iter()
                .any(|code| code.is_some_and(|value| value != 0));
            let abnormal_exit = !cancel_requested
                && !termination_failed
                && entry.exit_codes.iter().any(Option::is_none);
            let broad_leaf_count = match &entry.expected {
                SelectionExpectation::Broad { leaf_count } => *leaf_count,
                SelectionExpectation::Explicit { .. } => 0,
            };
            let mut error = entry.error.clone().or_else(|| fatal_error.clone());
            if termination_failed && error.is_none() {
                error = Some("the test process group could not be terminated".to_owned());
            }
            if abnormal_exit && error.is_none() {
                error =
                    Some("a test command terminated abnormally without an exit status".to_owned());
            }
            let result_state = if termination_failed
                || fatal_error.is_some()
                || abnormal_exit
                || entry.result_error.is_some()
                || any_errored
            {
                TestRunStatus::Errored
            } else if cancel_requested {
                TestRunStatus::Cancelled
            } else if any_failed {
                TestRunStatus::Failed
            } else if nonzero {
                TestRunStatus::Errored
            } else if missing_count > 0 {
                TestRunStatus::Incomplete
            } else if results.is_empty() && broad_leaf_count > 0 {
                TestRunStatus::Errored
            } else if results.is_empty() {
                TestRunStatus::NoTests
            } else {
                TestRunStatus::Passed
            };
            if result_state == TestRunStatus::Errored && error.is_none() {
                error = if entry.result_error.is_some() {
                    entry.result_error.clone()
                } else if nonzero {
                    Some(
                        "a test command exited with a non-zero status without a reported test failure"
                            .to_owned(),
                    )
                } else if results.is_empty() && broad_leaf_count > 0 {
                    Some(
                        "the test run reported no results for a non-empty catalog scope".to_owned(),
                    )
                } else {
                    Some("the test run failed".to_owned())
                };
            }
            if result_state == TestRunStatus::Cancelled && error.is_none() {
                error = Some("test run cancelled".to_owned());
            }
            let incomplete_reason = if missing_count > 0 {
                Some(format!(
                    "{missing_count} selected test(s) were not reported"
                ))
            } else {
                None
            };
            let summary = TestRunSummary {
                total: u32::try_from(results.len()).unwrap_or(u32::MAX),
                passed: count_status(&results, TestStatus::Passed),
                failed: count_status(&results, TestStatus::Failed),
                skipped: count_status(&results, TestStatus::Skipped),
                cancelled: count_status(&results, TestStatus::Cancelled),
                errored: count_status(&results, TestStatus::Errored),
                duration_ms: elapsed_ms,
            };
            let output_truncated = entry.output.truncated();
            let info = TestRunInfo {
                state: result_state,
                ended_at_ms: Some(now),
                duration_ms: Some(elapsed_ms),
                summary: Some(summary),
                coverage: entry.coverage,
                coverage_error: entry.coverage_error.clone(),
                result_error: entry.result_error.clone(),
                error: error.clone(),
                output_truncated,
                results_truncated: false,
                ..entry.info.clone()
            };
            let initial_info = info.clone();
            entry.info = info.clone();
            entry.incomplete_reason = incomplete_reason.clone();
            entry.finished = true;
            let context = EvidenceContext {
                info: info.clone(),
                request: entry.request.clone(),
                label: entry.label.clone(),
                provider_id: entry.provider_id.clone(),
                provider_label: entry.provider_label.clone(),
                root_id: entry.root_id.clone(),
                profile_id: entry.profile_id.clone(),
                profile_kind: entry.profile_kind,
                watch_id: entry.watch_id.clone(),
                action_id: entry.action_id.clone(),
                trace_id: entry.trace_id.clone(),
                span_id: entry.span_id.clone(),
                commands: entry.commands.clone(),
                exit_codes: entry.exit_codes.clone(),
                results,
                coverage: entry.coverage,
                coverage_error: entry.coverage_error.clone(),
                result_error: entry.result_error.clone(),
                error,
                output_truncated,
                termination_errors: entry.termination_errors.clone(),
                incomplete_reason: incomplete_reason.clone(),
            };
            (context, missing_results, incomplete_reason, initial_info)
        };
        for (result, item) in missing_results {
            job.channel.emit_run(
                &run_id,
                start_sequence,
                TestServiceEventKind::Result {
                    result,
                    item: Some(item),
                },
            );
        }
        let evidence_error = self.persist_evidence(&context);
        {
            let _emission = job
                .channel
                .emission
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let watch_event = {
                let mut state = self.lock_state();
                if let Some(entry) = state.runs.get_mut(&run_id) {
                    entry.evidence_error = evidence_error.clone();
                }
                let watch_event = if let Some(watch_id) = job.watch_id.as_ref() {
                    if let Some(watch) = state.watches.get_mut(watch_id) {
                        watch.active_run_id = None;
                        watch.info.active_run_id = None;
                        if !watch.stopping {
                            watch.info.state = TestWatchState::Watching;
                            Some(TestServiceEventKind::Watch {
                                state: TestWatchState::Watching,
                                previous: Some(TestWatchState::Running),
                                trigger: None,
                                changed_files: Vec::new(),
                                error: None,
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                // Release the active slot and evict old finished records before
                // the Finished event is delivered, so observers reacting to it
                // always see the settled recent-runs list.
                let reservation_paths = state
                    .runs
                    .get(&run_id)
                    .map(|entry| entry.reservation_paths.clone())
                    .unwrap_or_default();
                state.active_runs.remove(&run_id);
                Self::release_reservations(&mut state, &run_id, &reservation_paths);
                let active_ids: BTreeSet<TestRunId> = state.active_runs.iter().cloned().collect();
                let mut finished: Vec<(u64, TestRunId)> = state
                    .runs
                    .values()
                    .filter(|entry| entry.finished && !active_ids.contains(&entry.info.run_id))
                    .map(|entry| (entry.info.start_sequence, entry.info.run_id.clone()))
                    .collect();
                finished.sort_by_key(|(sequence, _)| *sequence);
                while finished.len() > RECENT_RUN_LIMIT {
                    let (_, oldest) = finished.remove(0);
                    state.runs.remove(&oldest);
                }
                watch_event
            };
            job.channel.emit_run_locked(
                &run_id,
                start_sequence,
                TestServiceEventKind::Finished {
                    run: initial_info,
                    incomplete_reason,
                    evidence_error,
                    termination_errors: context.termination_errors.clone(),
                },
            );
            if let Some(event) = watch_event {
                job.channel.emit_watch_locked(event);
            }
        };
        let schedule = {
            let mut state = self.lock_state();
            let schedule = if let Some(watch_id) = job.watch_id.as_ref() {
                if let Some(watch) = state.watches.get_mut(watch_id) {
                    if !watch.stopping
                        && !watch.pending_changed_files.is_empty()
                        && watch.active_run_id.is_none()
                        && !watch.pending_timer
                    {
                        watch.pending_timer = true;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            };
            self.changed.notify_all();
            schedule
        };
        if schedule && let Some(watch_id) = job.watch_id.as_ref() {
            self.spawn_watch_timer(watch_id.clone(), job.generation);
        }
    }

    fn persist_evidence(&self, context: &EvidenceContext) -> Option<String> {
        let (step, action_status) = build_step(context, self.now());
        let ended_at_ms = context.info.ended_at_ms.unwrap_or_else(|| self.now());
        if let Err(error) = self.store.insert_step(&step) {
            let message = format!(
                "could not store the Process step for action {}: {error}",
                context.action_id
            );
            if let Err(end_error) =
                self.store
                    .end_action(&context.action_id, ended_at_ms, ActionStatus::Failed)
            {
                return Some(format!(
                    "{message}; could not fail action {}: {end_error}",
                    context.action_id
                ));
            }
            return Some(message);
        }
        if let Err(error) = self
            .store
            .end_action(&context.action_id, ended_at_ms, action_status)
        {
            if action_status != ActionStatus::Failed {
                let _ =
                    self.store
                        .end_action(&context.action_id, ended_at_ms, ActionStatus::Failed);
            }
            return Some(format!(
                "could not end action {}: {error}",
                context.action_id
            ));
        }
        None
    }
}

fn count_status(results: &[TestResult], status: TestStatus) -> u32 {
    u32::try_from(
        results
            .iter()
            .filter(|result| result.status == status)
            .count(),
    )
    .unwrap_or(u32::MAX)
}

fn bound_result(mut result: TestResult) -> TestResult {
    if let Some(message) = result.failure_message.take() {
        result.failure_message = Some(bound_text(&message, FAILURE_MESSAGE_BYTES));
    }
    if let Some(expected) = result.expected.take() {
        result.expected = Some(bound_text(&expected, EXPECTED_ACTUAL_BYTES));
    }
    if let Some(actual) = result.actual.take() {
        result.actual = Some(bound_text(&actual, EXPECTED_ACTUAL_BYTES));
    }
    if let Some(output) = result.output.take() {
        result.output = Some(bound_text(&output, FAILURE_MESSAGE_BYTES));
    }
    result
}

fn redact_and_bound(text: &str, max_bytes: usize) -> String {
    let (redacted, _) = redact_text(text);
    bound_text(&redacted, max_bytes)
}

fn build_evidence(context: &EvidenceContext) -> (serde_json::Value, bool) {
    let total_commands = context.commands.len();
    let command_values: Vec<serde_json::Value> = context
        .commands
        .iter()
        .enumerate()
        .map(|(index, command)| {
            serde_json::json!({
                "program": redact_and_bound(
                    &command.program.to_string_lossy(),
                    EVIDENCE_COMMAND_ARG_BYTES
                ),
                "args": command.args.iter().map(|arg| {
                    serde_json::Value::String(redact_and_bound(
                        &arg.to_string_lossy(),
                        EVIDENCE_COMMAND_ARG_BYTES,
                    ))
                }).collect::<Vec<_>>(),
                "cwd": redact_and_bound(
                    &command.cwd.display().to_string(),
                    EVIDENCE_COMMAND_ARG_BYTES
                ),
                "exitCode": context.exit_codes.get(index).copied().flatten(),
            })
        })
        .collect();
    let mut results_sorted: Vec<&TestResult> = context.results.iter().collect();
    results_sorted.sort_by_key(|result| {
        if matches!(result.status, TestStatus::Failed | TestStatus::Errored) {
            0
        } else {
            1
        }
    });
    let result_values: Vec<serde_json::Value> = results_sorted
        .iter()
        .map(|result| {
            let mut value = serde_json::json!({
                "itemId": result.item_id,
                "status": result.status,
                "durationMs": result.duration_ms,
            });
            if let Some(message) = &result.failure_message {
                value["failureMessage"] = serde_json::Value::String(redact_and_bound(
                    message,
                    EVIDENCE_FAILURE_EXCERPT_BYTES,
                ));
            }
            value
        })
        .collect();
    let error = context
        .error
        .as_deref()
        .map(|message| redact_and_bound(message, 4 * 1024));
    let coverage_error = context
        .coverage_error
        .as_deref()
        .map(|message| redact_and_bound(message, 4 * 1024));
    let result_error = context
        .result_error
        .as_deref()
        .map(|message| redact_and_bound(message, 4 * 1024));
    let incomplete_reason = context
        .incomplete_reason
        .as_deref()
        .map(|message| redact_and_bound(message, 4 * 1024));
    let termination_errors: Vec<serde_json::Value> = context
        .termination_errors
        .iter()
        .take(16)
        .map(|message| serde_json::Value::String(redact_and_bound(message, 1024)))
        .collect();
    let base = serde_json::json!({
        "schema": "engine.test-run.v1",
        "providerId": context.provider_id,
        "rootId": context.root_id,
        "profileId": context.profile_id,
        "scope": serde_json::to_value(&context.request.scope).unwrap_or(serde_json::Value::Null),
        "runId": context.info.run_id.0,
        "watchId": context.watch_id.as_ref().map(|watch| watch.0.clone()),
        "state": serde_json::to_value(context.info.state).unwrap_or(serde_json::Value::Null),
        "exitCode": context.exit_codes.last().copied().flatten(),
        "commands": Vec::<serde_json::Value>::new(),
        "commandsOmitted": total_commands,
        "summary": context.info.summary,
        "coverage": context.coverage,
        "coverageError": coverage_error,
        "resultError": result_error,
        "error": error,
        "incompleteReason": incomplete_reason,
        "results": Vec::<serde_json::Value>::new(),
        "resultsTruncated": false,
        "outputTruncated": context.output_truncated,
        "terminationErrors": termination_errors,
    });
    let base_len = serde_json::to_vec(&base)
        .map(|value| value.len())
        .unwrap_or(usize::MAX);
    let available = EVIDENCE_BUDGET_BYTES.saturating_sub(base_len.saturating_add(512));
    let command_budget = available / 3;
    let mut included_commands = Vec::new();
    let mut command_used = 0usize;
    for value in &command_values {
        let length = serde_json::to_vec(value)
            .map(|encoded| encoded.len().saturating_add(1))
            .unwrap_or(usize::MAX);
        if command_used.saturating_add(length) <= command_budget {
            included_commands.push(value.clone());
            command_used = command_used.saturating_add(length);
        } else {
            break;
        }
    }
    let commands_omitted = total_commands.saturating_sub(included_commands.len());
    let mut included_results = Vec::new();
    let mut used = base_len.saturating_add(command_used);
    for value in &result_values {
        let length = serde_json::to_vec(value)
            .map(|encoded| encoded.len().saturating_add(1))
            .unwrap_or(usize::MAX);
        if used.saturating_add(length) <= EVIDENCE_BUDGET_BYTES.saturating_sub(512) {
            included_results.push(value.clone());
            used = used.saturating_add(length);
        } else {
            break;
        }
    }
    let results_truncated = included_results.len() < result_values.len();
    let mut value = base;
    value["commands"] = serde_json::Value::Array(included_commands);
    value["commandsOmitted"] = serde_json::json!(commands_omitted);
    value["results"] = serde_json::Value::Array(included_results);
    value["resultsTruncated"] = serde_json::json!(results_truncated);
    if commands_omitted > 0 {
        let mut hasher = Sha256::new();
        for command in &command_values {
            if let Ok(encoded) = serde_json::to_vec(command) {
                hasher.update(encoded);
            }
        }
        let digest: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        value["commandsDigest"] = serde_json::Value::String(digest[..16].to_owned());
    }
    loop {
        let length = serde_json::to_vec(&value)
            .map(|encoded| encoded.len())
            .unwrap_or(usize::MAX);
        if length <= EVIDENCE_BUDGET_BYTES {
            break;
        }
        let removed_result = value
            .get_mut("results")
            .and_then(serde_json::Value::as_array_mut)
            .map(|array| array.pop().is_some())
            .unwrap_or(false);
        if removed_result {
            value["resultsTruncated"] = serde_json::Value::Bool(true);
            continue;
        }
        let removed_command = value
            .get_mut("commands")
            .and_then(serde_json::Value::as_array_mut)
            .map(|array| array.pop().is_some())
            .unwrap_or(false);
        if removed_command {
            let included = value["commands"].as_array().map(Vec::len).unwrap_or(0);
            value["commandsOmitted"] = serde_json::json!(total_commands.saturating_sub(included));
            continue;
        }
        break;
    }
    let results_truncated = value["resultsTruncated"]
        .as_bool()
        .unwrap_or(results_truncated);
    (value, results_truncated)
}

fn build_step(context: &EvidenceContext, received_at_ms: i64) -> (Step, ActionStatus) {
    let (evidence, results_truncated) = build_evidence(context);
    let success = matches!(
        context.info.state,
        TestRunStatus::Passed | TestRunStatus::NoTests
    );
    let summary_failed = context
        .info
        .summary
        .map(|summary| summary.failed)
        .unwrap_or(0);
    let step_error = if success {
        None
    } else {
        context.error.clone().or_else(|| match context.info.state {
            TestRunStatus::Failed => Some(format!("{summary_failed} test(s) failed")),
            TestRunStatus::Incomplete => context
                .incomplete_reason
                .clone()
                .or_else(|| Some("selected tests were not all reported".to_owned())),
            TestRunStatus::Cancelled => Some("test run cancelled".to_owned()),
            TestRunStatus::Errored => Some("test run failed".to_owned()),
            _ => None,
        })
    };
    let attributes = serde_json::json!({
        "engine.testRun": true,
        "test.providerId": context.provider_id,
        "test.providerLabel": context.provider_label,
        "test.rootId": context.root_id,
        "test.profileId": context.profile_id,
        "test.profileKind": serde_json::to_value(context.profile_kind).unwrap_or(serde_json::Value::Null),
        "test.runId": context.info.run_id.0,
        "test.watchId": context.watch_id.as_ref().map(|watch| watch.0.clone()),
        "test.actionId": context.action_id.0,
        "test.state": serde_json::to_value(context.info.state).unwrap_or(serde_json::Value::Null),
        "test.exitCode": context.exit_codes.last().copied().flatten(),
        "test.commandCount": context.commands.len(),
        "test.summary": context.info.summary,
        "test.coverage": context.coverage,
        "test.coverageError": context.coverage_error.is_some(),
        "test.resultError": context.result_error.is_some(),
        "test.outputTruncated": context.output_truncated,
        "test.resultsTruncated": results_truncated,
        "test.terminationErrorCount": context.termination_errors.len(),
        "test.incompleteReason": context
            .incomplete_reason
            .as_deref()
            .map(|reason| bound_text(reason, 4 * 1024)),
    });
    let mut step = Step {
        id: context.span_id.clone(),
        trace_id: context.trace_id.clone(),
        action_id: Some(context.action_id.clone()),
        parent_id: None,
        kind: StepKind::Process,
        stage: Stage::Process,
        name: format!("Test run: {}", context.label),
        service: Some(ACTION_TRIGGER.to_owned()),
        status: if success {
            StepStatus::Ok
        } else {
            StepStatus::Error
        },
        error: step_error.map(|message| bound_text(&message, FAILURE_MESSAGE_BYTES)),
        started_at_ms: context.info.started_at_ms,
        duration_ms: context.info.duration_ms.unwrap_or(0),
        attributes,
        source: None,
        source_resolution: SourceResolution::Unknown,
        call_site: None,
        frames: Vec::new(),
        links: Vec::new(),
        language: None,
        process_id: None,
        adapter: None,
        raw_evidence: Some(RawEvidence::bounded(
            "engine-test",
            received_at_ms,
            evidence,
        )),
        values: Vec::new(),
    };
    let _ = redact_step_evidence(&mut step);
    let action_status = if success {
        ActionStatus::Completed
    } else {
        ActionStatus::Failed
    };
    (step, action_status)
}

fn run_discovery_worker(
    service: Arc<TestService>,
    initial: DiscoveryJob,
    generation: u64,
    initial_epoch: u64,
) {
    let mut job = initial;
    let mut epoch = initial_epoch;
    loop {
        let cancelled = job.cancel.cancelled();
        let result = if cancelled {
            None
        } else {
            let runner = CancellableRunner {
                cancel: job.cancel.clone(),
                termination_error: Arc::clone(&job.termination_error),
            };
            let report = {
                let registry = service
                    .registry
                    .read()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                registry.discover_catalog(&runner)
            };
            Some(report)
        };
        let mut state = service.lock_state();
        if state.generation != generation {
            complete_job_waiters(&mut state, &job, DiscoveryOutcome::Cancelled);
            service.changed.notify_all();
            return;
        }
        let still_running = state
            .discovery
            .running
            .as_ref()
            .is_some_and(|current| current.id == job.id);
        if !still_running {
            complete_job_waiters(&mut state, &job, DiscoveryOutcome::Cancelled);
            service.changed.notify_all();
            return;
        }
        let state_job = state
            .discovery
            .running
            .take()
            .expect("running job checked above");
        let token_cancelled = state_job.cancel.cancelled();
        let epoch_changed = state.config_epoch != epoch;
        let outcome = if token_cancelled {
            None
        } else if let Some(report) = result {
            if epoch_changed {
                Some(DiscoveryOutcome::Failed(
                    "the test configuration changed during discovery; run discovery again"
                        .to_owned(),
                ))
            } else {
                state.catalog = Some(report.clone());
                state.catalog_items = report
                    .catalog
                    .items
                    .iter()
                    .map(|item| (item.id.clone(), item.clone()))
                    .collect();
                state.catalog_revision = state.catalog_revision.saturating_add(1);
                state.discovered_at_ms = Some((service.clock)());
                state.last_error = None;
                Some(DiscoveryOutcome::Ready(report))
            }
        } else {
            Some(DiscoveryOutcome::Failed(
                state
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "test discovery failed".to_owned()),
            ))
        };
        match outcome {
            Some(outcome) => {
                if let DiscoveryOutcome::Failed(message) = &outcome {
                    state.last_error = Some(message.clone());
                }
                complete_job_waiters(&mut state, &state_job, outcome);
            }
            None => {
                complete_job_waiters(&mut state, &state_job, DiscoveryOutcome::Cancelled);
                state.last_error = Some("test discovery was cancelled".to_owned());
            }
        }
        if let Some(next) = state.discovery.queued.take() {
            epoch = state.config_epoch;
            state.discovery.running = Some(next.clone_for_worker());
            state.discovering = true;
            service.changed.notify_all();
            drop(state);
            job = next;
            continue;
        }
        state.discovery.running = None;
        state.discovering = false;
        service.changed.notify_all();
        return;
    }
}

fn complete_job_waiters(state: &mut ServiceState, job: &DiscoveryJob, outcome: DiscoveryOutcome) {
    for waiter_id in &job.waiter_ids {
        if let Some(sender) = state.discovery.waiter_senders.remove(waiter_id) {
            let _ = sender.send(Some(outcome.clone()));
        }
    }
}

// ---------------------------------------------------------------------------
// Watch subscriptions
// ---------------------------------------------------------------------------

impl TestService {
    pub(crate) fn start_test_watch(
        &self,
        request: TestRunRequest,
        on_event: impl Fn(TestServiceEvent) + Send + 'static,
    ) -> Result<TestWatchInfo, TestServiceError> {
        let (project_root, generation) = self.ensure_ready()?;
        let (catalog, config_epoch) = {
            let state = self.lock_state();
            (
                state
                    .catalog
                    .as_ref()
                    .map(|report| report.catalog.clone())
                    .ok_or(TestServiceError::CatalogUnavailable)?,
                state.config_epoch,
            )
        };
        let run_id = TestRunId::generate();
        let prepared = self.prepare_run(
            &project_root,
            request.clone(),
            catalog,
            RunSelection::Watch,
            run_id.clone(),
        )?;
        let label = prepared.label.clone();
        let reservation_paths = Self::run_reservation_paths(&prepared.plan);
        {
            let mut state = self.lock_state();
            if state.generation != generation
                || state.phase != ServicePhase::Bound
                || state.project_root.as_deref() != Some(project_root.as_path())
            {
                return Err(match state.phase {
                    ServicePhase::Switching => TestServiceError::ProjectSwitching,
                    _ => TestServiceError::ProjectNotOpen,
                });
            }
            if state.config_epoch != config_epoch {
                return Err(TestServiceError::InvalidRequest(
                    "the test configuration changed; start the watch again".to_owned(),
                ));
            }
            Self::reserve_paths(&mut state, &run_id, &reservation_paths)?;
        }
        {
            let mut state = self.lock_state();
            state.watcher_setups = state.watcher_setups.saturating_add(1);
        }
        if let Err(error) = self.ensure_test_watcher() {
            let mut state = self.lock_state();
            Self::release_reservations(&mut state, &run_id, &reservation_paths);
            state.watcher_setups = state.watcher_setups.saturating_sub(1);
            drop(state);
            self.drop_watcher_if_no_watches();
            return Err(error);
        }
        // Test-only barrier after the watcher is ensured and before the
        // accept+insert critical section, for last-watch teardown and config
        // refresh races.
        #[cfg(test)]
        run_test_watch_ready_hook();
        let watch_id = TestWatchId::generate();
        let channel = self.make_channel(on_event, project_root.clone(), Some(watch_id.clone()));
        let now = self.now();
        let _emission = channel
            .emission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let accepted = {
            let mut state = self.lock_state();
            if state.generation != generation
                || state.phase != ServicePhase::Bound
                || state.project_root.as_deref() != Some(project_root.as_path())
            {
                let error = match state.phase {
                    ServicePhase::Switching => TestServiceError::ProjectSwitching,
                    _ => TestServiceError::ProjectNotOpen,
                };
                Self::release_reservations(&mut state, &run_id, &reservation_paths);
                Err(error)
            } else if state.config_epoch != config_epoch {
                Self::release_reservations(&mut state, &run_id, &reservation_paths);
                Err(TestServiceError::InvalidRequest(
                    "the test configuration changed; start the watch again".to_owned(),
                ))
            } else if state.watcher.is_none() {
                Self::release_reservations(&mut state, &run_id, &reservation_paths);
                Err(TestServiceError::Watch(
                    "the test watcher is no longer available; start the watch again".to_owned(),
                ))
            } else {
                match self.accept_run_locked(
                    &mut state,
                    prepared,
                    channel.clone(),
                    Some(watch_id.clone()),
                    generation,
                    &project_root,
                ) {
                    Ok((info, job)) => {
                        // Test-only barrier between run acceptance and watch
                        // insertion, while the watch state critical section is held.
                        #[cfg(test)]
                        run_test_hook();
                        let watch_info = TestWatchInfo {
                            watch_id: watch_id.clone(),
                            project_root: project_root.clone(),
                            request: request.clone(),
                            label,
                            state: TestWatchState::Running,
                            active_run_id: Some(info.run_id.clone()),
                            last_run_start_sequence: Some(info.start_sequence),
                            created_at_ms: now,
                            debounce_ms: WATCH_RESTART_DEBOUNCE_MS,
                        };
                        state.watches.insert(
                            watch_id.clone(),
                            WatchEntry {
                                info: watch_info.clone(),
                                request,
                                channel: channel.clone(),
                                active_run_id: Some(info.run_id.clone()),
                                pending_changed_files: Vec::new(),
                                pending_timer: false,
                                stopping: false,
                                generation,
                            },
                        );
                        Ok((info, job, watch_info))
                    }
                    Err(error) => {
                        Self::release_reservations(&mut state, &run_id, &reservation_paths);
                        Err(error)
                    }
                }
            }
        };
        {
            let mut state = self.lock_state();
            state.watcher_setups = state.watcher_setups.saturating_sub(1);
        }
        let settled = match accepted {
            Ok((info, job, watch_info)) => {
                channel.emit_watch_locked(TestServiceEventKind::Watch {
                    state: TestWatchState::Running,
                    previous: None,
                    trigger: Some(TestWatchTrigger::Initial),
                    changed_files: Vec::new(),
                    error: None,
                });
                Ok((info, job, watch_info))
            }
            Err(error) => Err(error),
        };
        drop(_emission);
        match settled {
            Ok((_info, job, watch_info)) => {
                self.spawn_run_worker(job);
                Ok(watch_info)
            }
            Err(error) => {
                self.drop_watcher_if_no_watches();
                Err(error)
            }
        }
    }

    pub(crate) fn stop_test_watch(
        &self,
        watch_id: &TestWatchId,
    ) -> Result<TestWatchStopResult, TestServiceError> {
        self.ensure_ready()?;
        self.stop_watch_blocking(watch_id)
    }

    fn stop_watch_blocking(
        &self,
        watch_id: &TestWatchId,
    ) -> Result<TestWatchStopResult, TestServiceError> {
        let channel = {
            let state = self.lock_state();
            state
                .watches
                .get(watch_id)
                .map(|watch| watch.channel.clone())
                .ok_or_else(|| TestServiceError::UnknownWatch(watch_id.clone()))?
        };
        let active_run_id;
        {
            let _emission = channel
                .emission
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let (previous, active) = {
                let mut state = self.lock_state();
                let Some(watch) = state.watches.get_mut(watch_id) else {
                    return Err(TestServiceError::UnknownWatch(watch_id.clone()));
                };
                let previous = watch.info.state;
                let active = watch.active_run_id.clone();
                watch.stopping = true;
                watch.pending_changed_files.clear();
                watch.pending_timer = false;
                watch.info.state = TestWatchState::Stopping;
                (previous, active)
            };
            active_run_id = active;
            channel.emit_watch_locked(TestServiceEventKind::Watch {
                state: TestWatchState::Stopping,
                previous: Some(previous),
                trigger: None,
                changed_files: Vec::new(),
                error: None,
            });
            if let Some(run_id) = active_run_id.as_ref() {
                let cancel = {
                    let state = self.lock_state();
                    state
                        .runs
                        .get(run_id)
                        .filter(|entry| !entry.finished)
                        .map(|entry| entry.cancel.clone())
                };
                if let Some(cancel) = cancel {
                    cancel.cancel();
                }
            }
        }
        let deadline = Instant::now() + WAIT_LIMIT;
        {
            let mut state = self.lock_state();
            loop {
                let waiting = state
                    .watches
                    .get(watch_id)
                    .is_some_and(|watch| watch.active_run_id.is_some());
                if !waiting || active_run_id.is_none() {
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let (guard, _) = self
                    .changed
                    .wait_timeout(state, remaining.min(Duration::from_millis(50)))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = guard;
            }
        }
        let removed = {
            let _emission = channel
                .emission
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let removed = {
                let mut state = self.lock_state();
                state.watches.remove(watch_id).is_some()
            };
            if removed {
                channel.emit_watch_locked(TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    previous: Some(TestWatchState::Stopping),
                    trigger: None,
                    changed_files: Vec::new(),
                    error: None,
                });
            }
            removed
        };
        if !removed {
            return Err(TestServiceError::UnknownWatch(watch_id.clone()));
        }
        self.drop_watcher_if_no_watches();
        Ok(TestWatchStopResult {
            watch_id: watch_id.clone(),
            accepted: true,
            state: TestWatchState::Stopped,
            cancelled_run_id: active_run_id,
        })
    }

    fn drop_watcher_if_no_watches(&self) {
        let watcher = {
            let mut state = self.lock_state();
            if state.watches.is_empty() && state.watcher_setups == 0 {
                state.watcher.take()
            } else {
                None
            }
        };
        drop(watcher);
    }

    fn ensure_test_watcher(&self) -> Result<(), TestServiceError> {
        let (root, generation) = {
            let state = self.lock_state();
            if state.watcher.is_some() {
                return Ok(());
            }
            let root = state
                .project_root
                .clone()
                .ok_or(TestServiceError::ProjectNotOpen)?;
            (root, state.generation)
        };
        let data_dir = self.data_dir.clone();
        let weak = self.self_weak.clone();
        let predicate_weak = weak.clone();
        let predicate = move |path: &Path| {
            predicate_weak
                .upgrade()
                .is_some_and(|service| service.watch_path_allowed(generation, path))
        };
        let callback_weak = weak;
        let on_change = move |paths: &[PathBuf]| {
            let Some(service) = callback_weak.upgrade() else {
                return;
            };
            let paths = paths.to_vec();
            let _ = thread::Builder::new()
                .name("engine-test-watch-event".to_owned())
                .spawn(move || service.handle_watch_paths(generation, paths));
        };
        let watcher = ProjectWatcher::new_with_paths(
            &root,
            &[data_dir],
            Duration::from_millis(WATCHER_DEBOUNCE_MS),
            predicate,
            on_change,
        )
        .map_err(|error| TestServiceError::Watch(error.to_string()))?;
        let mut state = self.lock_state();
        if state.generation != generation || state.phase != ServicePhase::Bound {
            drop(state);
            drop(watcher);
            return Err(TestServiceError::ProjectSwitching);
        }
        if state.watcher.is_none() {
            state.watcher = Some(watcher);
        }
        Ok(())
    }

    fn watch_path_allowed(&self, generation: u64, path: &Path) -> bool {
        let (root, reservations) = {
            let state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return false;
            }
            let Some(root) = state.project_root.clone() else {
                return false;
            };
            let reservations: Vec<PathBuf> = state.reservations.keys().cloned().collect();
            (root, reservations)
        };
        path_is_watched(&root, &self.data_dir, &reservations, path)
    }

    fn handle_watch_paths(&self, generation: u64, paths: Vec<PathBuf>) {
        let root = {
            let state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return;
            }
            let Some(root) = state.project_root.clone() else {
                return;
            };
            root
        };
        let config_path = root.join(WATCHER_CONFIG_FILE);
        if paths.iter().any(|path| path == &config_path) {
            let _ = self.refresh_config_if_changed(&root);
            return;
        }
        let changed = relative_changed_files(&root, &paths);
        if changed.is_empty() {
            return;
        }
        let ids: Vec<TestWatchId> = {
            let state = self.lock_state();
            state.watches.keys().cloned().collect()
        };
        for watch_id in ids {
            self.note_watch_change(&watch_id, generation, &changed);
        }
    }

    fn note_watch_change(&self, watch_id: &TestWatchId, generation: u64, changed: &[String]) {
        let schedule = {
            let mut state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return;
            }
            let Some(watch) = state.watches.get_mut(watch_id) else {
                return;
            };
            if watch.stopping || watch.generation != generation {
                return;
            }
            for file in changed {
                if !watch.pending_changed_files.contains(file) {
                    watch.pending_changed_files.push(file.clone());
                }
            }
            if watch.pending_changed_files.len() > CHANGED_FILES_LIMIT {
                watch.pending_changed_files.truncate(CHANGED_FILES_LIMIT);
            }
            if watch.active_run_id.is_none() && !watch.pending_timer {
                watch.pending_timer = true;
                true
            } else {
                false
            }
        };
        if schedule {
            self.spawn_watch_timer(watch_id.clone(), generation);
        }
    }

    fn spawn_watch_timer(&self, watch_id: TestWatchId, generation: u64) {
        let weak = self.self_weak.clone();
        let timer_watch_id = watch_id.clone();
        let spawned = thread::Builder::new()
            .name("engine-test-watch-timer".to_owned())
            .spawn(move || {
                thread::sleep(Duration::from_millis(WATCH_RESTART_DEBOUNCE_MS));
                if let Some(service) = weak.upgrade() {
                    service.trigger_watch_rerun(timer_watch_id, generation);
                }
            });
        if spawned.is_err() {
            let mut state = self.lock_state();
            if let Some(watch) = state.watches.get_mut(&watch_id) {
                watch.pending_timer = false;
            }
        }
    }

    fn requeue_watch_changes(&self, watch_id: &TestWatchId, generation: u64, changed: &[String]) {
        let schedule = {
            let mut state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return;
            }
            let Some(watch) = state.watches.get_mut(watch_id) else {
                return;
            };
            if watch.stopping {
                return;
            }
            for file in changed {
                if !watch.pending_changed_files.contains(file) {
                    watch.pending_changed_files.push(file.clone());
                }
            }
            if watch.pending_changed_files.len() > CHANGED_FILES_LIMIT {
                watch.pending_changed_files.truncate(CHANGED_FILES_LIMIT);
            }
            if watch.active_run_id.is_none() && !watch.pending_timer {
                watch.pending_timer = true;
                true
            } else {
                false
            }
        };
        if schedule {
            self.spawn_watch_timer(watch_id.clone(), generation);
        }
    }

    fn trigger_watch_rerun(&self, watch_id: TestWatchId, generation: u64) {
        let (request, changed_files, catalog, project_root, channel) = {
            let mut state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return;
            }
            let catalog = state.catalog.as_ref().map(|report| report.catalog.clone());
            let Some(project_root) = state.project_root.clone() else {
                return;
            };
            let Some(watch) = state.watches.get_mut(&watch_id) else {
                return;
            };
            if watch.stopping {
                watch.pending_timer = false;
                return;
            }
            watch.pending_timer = false;
            if watch.active_run_id.is_some() {
                return;
            }
            if watch.pending_changed_files.is_empty() {
                return;
            }
            let changed_files = std::mem::take(&mut watch.pending_changed_files);
            let request = watch.request.clone();
            let channel = watch.channel.clone();
            (request, changed_files, catalog, project_root, channel)
        };
        let Some(catalog) = catalog else {
            self.mark_watch_error(
                &watch_id,
                generation,
                changed_files,
                "test catalog is unavailable; run discovery again".to_owned(),
                &channel,
            );
            return;
        };
        let run_id = TestRunId::generate();
        let prepared = match self.prepare_run(
            &project_root,
            request,
            catalog,
            RunSelection::Watch,
            run_id.clone(),
        ) {
            Ok(prepared) => prepared,
            Err(error) => {
                self.mark_watch_error(
                    &watch_id,
                    generation,
                    changed_files,
                    error.to_string(),
                    &channel,
                );
                return;
            }
        };
        let reservation_paths = Self::run_reservation_paths(&prepared.plan);
        let reserved = {
            let mut state = self.lock_state();
            if state.generation != generation || state.phase != ServicePhase::Bound {
                return;
            }
            match Self::reserve_paths(&mut state, &run_id, &reservation_paths) {
                Ok(()) => true,
                Err(TestServiceError::ReportPathBusy(_)) => false,
                Err(_) => false,
            }
        };
        if !reserved {
            self.requeue_watch_changes(&watch_id, generation, &changed_files);
            return;
        }
        let outcome = {
            let _emission = channel
                .emission
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let accepted = {
                let mut state = self.lock_state();
                if state.generation != generation || state.phase != ServicePhase::Bound {
                    Self::release_reservations(&mut state, &run_id, &reservation_paths);
                    return;
                }
                let current_previous = {
                    let Some(watch) = state.watches.get(&watch_id) else {
                        Self::release_reservations(&mut state, &run_id, &reservation_paths);
                        return;
                    };
                    if watch.generation != generation
                        || watch.stopping
                        || watch.active_run_id.is_some()
                    {
                        Self::release_reservations(&mut state, &run_id, &reservation_paths);
                        return;
                    }
                    watch.info.state
                };
                match self.accept_run_locked(
                    &mut state,
                    prepared,
                    channel.clone(),
                    Some(watch_id.clone()),
                    generation,
                    &project_root,
                ) {
                    Ok((info, job)) => {
                        if let Some(watch) = state.watches.get_mut(&watch_id) {
                            watch.active_run_id = Some(info.run_id.clone());
                            watch.info.state = TestWatchState::Running;
                            watch.info.active_run_id = Some(info.run_id.clone());
                            watch.info.last_run_start_sequence = Some(info.start_sequence);
                            watch.pending_timer = false;
                        }
                        Ok((info, job, current_previous))
                    }
                    Err(error) => {
                        Self::release_reservations(&mut state, &run_id, &reservation_paths);
                        Err(error)
                    }
                }
            };
            match accepted {
                Ok((_info, job, current_previous)) => {
                    // Test-only barrier after run acceptance and before watch
                    // event emission, while the channel emission lock is held.
                    #[cfg(test)]
                    run_test_hook();
                    channel.emit_watch_locked(TestServiceEventKind::Watch {
                        state: TestWatchState::Running,
                        previous: Some(current_previous),
                        trigger: Some(TestWatchTrigger::ProjectChange),
                        changed_files: changed_files.clone(),
                        error: None,
                    });
                    Ok((_info, job))
                }
                Err(error) => Err(error),
            }
        };
        match outcome {
            Ok((_info, job)) => self.spawn_run_worker(job),
            Err(error) => {
                self.mark_watch_error(
                    &watch_id,
                    generation,
                    changed_files,
                    error.to_string(),
                    &channel,
                );
            }
        }
    }

    fn mark_watch_error(
        &self,
        watch_id: &TestWatchId,
        generation: u64,
        changed_files: Vec<String>,
        error: String,
        channel: &EventChannel,
    ) {
        let _emission = channel
            .emission
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous = {
            let mut state = self.lock_state();
            let Some(watch) = state.watches.get_mut(watch_id) else {
                return;
            };
            if watch.generation != generation || watch.stopping || watch.active_run_id.is_some() {
                return;
            }
            let previous = watch.info.state;
            watch.info.state = TestWatchState::Error;
            watch.info.active_run_id = None;
            watch.active_run_id = None;
            watch.pending_timer = false;
            previous
        };
        channel.emit_watch_locked(TestServiceEventKind::Watch {
            state: TestWatchState::Error,
            previous: Some(previous),
            trigger: Some(TestWatchTrigger::ProjectChange),
            changed_files,
            error: Some(error),
        });
    }
}

fn path_is_watched(root: &Path, data_dir: &Path, reservations: &[PathBuf], path: &Path) -> bool {
    if !path.starts_with(root) {
        return false;
    }
    if data_dir.starts_with(root) && path.starts_with(data_dir) {
        return false;
    }
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    if relative.as_os_str().is_empty() {
        return false;
    }
    if relative == Path::new(WATCHER_CONFIG_FILE) {
        return true;
    }
    if relative.starts_with(Path::new(WATCHER_OUTPUT_DIR)) {
        return false;
    }
    let report_dir = root.join(WATCHER_OUTPUT_DIR);
    if report_dir.starts_with(path) {
        return false;
    }
    if reservations
        .iter()
        .any(|output| output == path || output.starts_with(path))
    {
        return false;
    }
    !relative.components().any(|component| {
        matches!(
            component,
            std::path::Component::Normal(name)
                if name == "node_modules" || name == "target" || name == ".git"
        )
    })
}

fn relative_changed_files(root: &Path, paths: &[PathBuf]) -> Vec<String> {
    let mut files = BTreeSet::new();
    let config_path = root.join(WATCHER_CONFIG_FILE);
    for path in paths {
        if path == &config_path {
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        if relative.as_os_str().is_empty() {
            continue;
        }
        let text = relative.to_string_lossy().into_owned();
        if text.starts_with(WATCHER_OUTPUT_DIR) {
            continue;
        }
        files.insert(text);
        if files.len() >= CHANGED_FILES_LIMIT {
            break;
        }
    }
    files.into_iter().collect()
}

#[cfg(test)]
mod service_tests {
    use super::*;
    use engine_testing::{
        CommandExit, TestLocation, TestOutputParser, TestProfile, TestProvider, VitestReportParser,
    };
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

    #[derive(Debug)]
    struct FakeProvider {
        labels: Vec<String>,
        results: Vec<TestResult>,
        discovery_sleep: bool,
        discovery_delay_ms: u64,
        discovery_block_ms: u64,
        discovery_entered: Option<Arc<AtomicBool>>,
        huge_args: bool,
        plan_delay_ms: u64,
        plan_fail: Option<Arc<AtomicBool>>,
    }

    impl FakeProvider {
        fn new(labels: &[&str], results: Vec<TestResult>) -> Self {
            Self {
                labels: labels.iter().map(|label| (*label).to_owned()).collect(),
                results,
                discovery_sleep: false,
                discovery_delay_ms: 0,
                discovery_block_ms: 0,
                discovery_entered: None,
                huge_args: false,
                plan_delay_ms: 0,
                plan_fail: None,
            }
        }

        fn profiles() -> Vec<TestProfile> {
            vec![
                TestProfile {
                    id: "run".to_owned(),
                    label: "Run".to_owned(),
                    kind: TestProfileKind::Run,
                    supported: true,
                    reason: None,
                },
                TestProfile {
                    id: "watch".to_owned(),
                    label: "Watch".to_owned(),
                    kind: TestProfileKind::Watch,
                    supported: true,
                    reason: None,
                },
                TestProfile {
                    id: "coverage".to_owned(),
                    label: "Coverage".to_owned(),
                    kind: TestProfileKind::Coverage,
                    supported: true,
                    reason: None,
                },
                TestProfile {
                    id: "debug".to_owned(),
                    label: "Debug".to_owned(),
                    kind: TestProfileKind::Debug,
                    supported: false,
                    reason: Some("no debug adapter".to_owned()),
                },
            ]
        }
    }

    #[derive(Debug)]
    struct FakeParser {
        results: Vec<TestResult>,
    }

    impl TestOutputParser for FakeParser {
        fn feed(&mut self, _chunk: &str) -> Vec<TestResult> {
            Vec::new()
        }

        fn finish(&mut self, _exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
            Ok(self.results.clone())
        }
    }

    impl TestProvider for FakeProvider {
        fn id(&self) -> &'static str {
            "fake"
        }

        fn label(&self) -> &'static str {
            "Fake"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "fake:root".to_owned(),
                provider_id: "fake".to_owned(),
                label: "Fake root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: Self::profiles(),
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            if let Some(entered) = &self.discovery_entered {
                entered.store(true, Ordering::SeqCst);
            }
            if self.discovery_block_ms > 0 {
                std::thread::sleep(Duration::from_millis(self.discovery_block_ms));
            }
            let sleep = if self.discovery_sleep {
                Some("30".to_owned())
            } else if self.discovery_delay_ms > 0 {
                Some(format!("{:.3}", self.discovery_delay_ms as f64 / 1000.0))
            } else {
                None
            };
            if let Some(sleep) = sleep {
                let cancel = CancelToken::new();
                let command = TestCommand {
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), format!("sleep {sleep}").into()],
                    cwd: root.cwd.clone(),
                    env: Vec::new(),
                };
                runner.capture(&command, &cancel)?;
            }
            let mut items = vec![
                TestItem {
                    id: root.id.clone(),
                    root_id: root.id.clone(),
                    parent_id: None,
                    kind: TestItemKind::Root,
                    label: root.label.clone(),
                    location: None,
                    runnable: true,
                },
                TestItem {
                    id: "fake:file".to_owned(),
                    root_id: root.id.clone(),
                    parent_id: Some(root.id.clone()),
                    kind: TestItemKind::File,
                    label: "a.test.ts".to_owned(),
                    location: Some(TestLocation {
                        file: PathBuf::from("src/a.test.ts"),
                        line: None,
                        column: None,
                    }),
                    runnable: true,
                },
                TestItem {
                    id: "fake:suite".to_owned(),
                    root_id: root.id.clone(),
                    parent_id: Some("fake:file".to_owned()),
                    kind: TestItemKind::Suite,
                    label: "suite".to_owned(),
                    location: None,
                    runnable: true,
                },
            ];
            for (index, label) in self.labels.iter().enumerate() {
                items.push(TestItem {
                    id: format!("fake:test{}", index + 1),
                    root_id: root.id.clone(),
                    parent_id: Some("fake:suite".to_owned()),
                    kind: TestItemKind::Test,
                    label: label.clone(),
                    location: Some(TestLocation {
                        file: PathBuf::from("src/a.test.ts"),
                        line: Some(index as u32 + 1),
                        column: None,
                    }),
                    runnable: true,
                });
            }
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items,
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            _context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            if self.plan_delay_ms > 0 {
                std::thread::sleep(Duration::from_millis(self.plan_delay_ms));
            }
            if self
                .plan_fail
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::SeqCst))
            {
                return Err(TestError::Provider {
                    provider: "fake".to_owned(),
                    message: "planned failure".to_owned(),
                });
            }
            let mut args: Vec<std::ffi::OsString> = vec!["-c".into(), "exit 0".into()];
            if self.huge_args {
                args.push("x".repeat(70_000).into());
            }
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: "/bin/sh".into(),
                    args,
                    cwd: root.cwd.clone(),
                    env: vec![("FAKE_KEY".into(), "secret-value".into())],
                }],
                parser: Box::new(FakeParser {
                    results: self.results.clone(),
                }),
                report_paths: Vec::new(),
                coverage_report: None,
            })
        }
    }

    #[derive(Debug)]
    struct MergeProvider;

    impl TestProvider for MergeProvider {
        fn id(&self) -> &'static str {
            "ctrf"
        }

        fn label(&self) -> &'static str {
            "Merge"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "ctrf:root".to_owned(),
                provider_id: "ctrf".to_owned(),
                label: "Merge root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: vec![TestProfile {
                    id: "run".to_owned(),
                    label: "Run".to_owned(),
                    kind: TestProfileKind::Run,
                    supported: true,
                    reason: None,
                }],
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            let file_id = format!("{}:file:@unlocated", root.id);
            let test_id = format!("{file_id}:test:same");
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![
                    TestItem {
                        id: root.id.clone(),
                        root_id: root.id.clone(),
                        parent_id: None,
                        kind: TestItemKind::Root,
                        label: root.label.clone(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: file_id.clone(),
                        root_id: root.id.clone(),
                        parent_id: Some(root.id.clone()),
                        kind: TestItemKind::File,
                        label: "(no file)".to_owned(),
                        location: None,
                        runnable: false,
                    },
                    TestItem {
                        id: test_id.clone(),
                        root_id: root.id.clone(),
                        parent_id: Some(file_id),
                        kind: TestItemKind::Test,
                        label: "same".to_owned(),
                        location: None,
                        runnable: true,
                    },
                ],
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            let report = context.project_root.join(".engine/test-reports/merge.json");
            let script = r#"now=$(( $(date +%s) * 1000 ))
cat > .engine/test-reports/merge.json <<ELUCID_EOF
{"reportFormat":"CTRF","specVersion":"0.3.0","results":{"tool":{"name":"merge"},"summary":{"tests":1,"passed":0,"failed":1,"skipped":0,"pending":0,"other":0,"start":__NOW__,"stop":__STOP__},"tests":[{"name":"same","status":"failed","message":"report says failed","duration":5}]}}
ELUCID_EOF
"#
            .replace("__NOW__", "$now")
            .replace("__STOP__", "$((now + 50))");
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), script.into()],
                    cwd: root.cwd.clone(),
                    env: Vec::new(),
                }],
                parser: Box::new(FakeParser {
                    results: vec![result(
                        "ctrf:root:file:@unlocated:test:same",
                        TestStatus::Passed,
                        Some("stream says passed"),
                    )],
                }),
                report_paths: vec![report],
                coverage_report: None,
            })
        }
    }

    #[derive(Debug)]
    struct SuiteSelectionProvider;

    impl TestProvider for SuiteSelectionProvider {
        fn id(&self) -> &'static str {
            "fake"
        }

        fn label(&self) -> &'static str {
            "Suite selection"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "fake:root".to_owned(),
                provider_id: "fake".to_owned(),
                label: "Suite selection root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: FakeProvider::profiles(),
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            let root_id = root.id.clone();
            let suite_a = "fake:root:suite:a".to_owned();
            let suite_b = "fake:root:suite:b".to_owned();
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![
                    TestItem {
                        id: root_id.clone(),
                        root_id: root_id.clone(),
                        parent_id: None,
                        kind: TestItemKind::Root,
                        label: root.label.clone(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: suite_a.clone(),
                        root_id: root_id.clone(),
                        parent_id: Some(root_id.clone()),
                        kind: TestItemKind::Suite,
                        label: "suite a".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: "fake:root:test:a1".to_owned(),
                        root_id: root_id.clone(),
                        parent_id: Some(suite_a.clone()),
                        kind: TestItemKind::Test,
                        label: "a1".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: "fake:root:test:a2".to_owned(),
                        root_id: root_id.clone(),
                        parent_id: Some(suite_a),
                        kind: TestItemKind::Test,
                        label: "a2".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: suite_b.clone(),
                        root_id: root_id.clone(),
                        parent_id: Some(root_id.clone()),
                        kind: TestItemKind::Suite,
                        label: "suite b".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: "fake:root:test:b1".to_owned(),
                        root_id: root_id.clone(),
                        parent_id: Some(suite_b),
                        kind: TestItemKind::Test,
                        label: "b1".to_owned(),
                        location: None,
                        runnable: true,
                    },
                ],
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            _context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), "exit 0".into()],
                    cwd: root.cwd.clone(),
                    env: Vec::new(),
                }],
                parser: Box::new(FakeParser {
                    results: vec![
                        result("fake:root:test:a1", TestStatus::Passed, None),
                        result("fake:root:test:a2", TestStatus::Skipped, None),
                        result(
                            "fake:root:test:b1",
                            TestStatus::Failed,
                            Some("sibling failure"),
                        ),
                    ],
                }),
                report_paths: Vec::new(),
                coverage_report: None,
            })
        }
    }

    #[derive(Debug)]
    struct ArtifactSelectionProvider;

    impl TestProvider for ArtifactSelectionProvider {
        fn id(&self) -> &'static str {
            "vitest"
        }

        fn label(&self) -> &'static str {
            "Artifact selection"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "vitest:root".to_owned(),
                provider_id: "vitest".to_owned(),
                label: "Artifact selection root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: vec![TestProfile {
                    id: "run".to_owned(),
                    label: "Run".to_owned(),
                    kind: TestProfileKind::Run,
                    supported: true,
                    reason: None,
                }],
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            let root_id = root.id.clone();
            let file_id = "vitest:root:src/app.test.ts".to_owned();
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![
                    TestItem {
                        id: root_id.clone(),
                        root_id: root_id.clone(),
                        parent_id: None,
                        kind: TestItemKind::Root,
                        label: root.label.clone(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: file_id.clone(),
                        root_id: root_id.clone(),
                        parent_id: Some(root_id.clone()),
                        kind: TestItemKind::File,
                        label: "src/app.test.ts".to_owned(),
                        location: None,
                        runnable: false,
                    },
                    TestItem {
                        id: format!("{file_id}:selected"),
                        root_id: root_id.clone(),
                        parent_id: Some(file_id.clone()),
                        kind: TestItemKind::Test,
                        label: "selected".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: format!("{file_id}:sibling"),
                        root_id,
                        parent_id: Some(file_id),
                        kind: TestItemKind::Test,
                        label: "sibling".to_owned(),
                        location: None,
                        runnable: true,
                    },
                ],
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            let report = context
                .project_root
                .join(".engine/test-reports/selection.json");
            let script = r#"cat > .engine/test-reports/selection.json <<'ELUCID_EOF'
{"success":true,"testResults":[{"name":"src/app.test.ts","status":"passed","message":"","assertionResults":[{"ancestorTitles":[],"title":"selected","status":"passed"},{"ancestorTitles":[],"title":"sibling","status":"skipped"}]}]}
ELUCID_EOF
"#;
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), script.into()],
                    cwd: root.cwd.clone(),
                    env: Vec::new(),
                }],
                parser: Box::new(FakeParser {
                    results: Vec::new(),
                }),
                report_paths: vec![report],
                coverage_report: None,
            })
        }
    }

    #[derive(Debug)]
    struct TapSelectionProvider;

    impl TestProvider for TapSelectionProvider {
        fn id(&self) -> &'static str {
            "vitest"
        }

        fn label(&self) -> &'static str {
            "TAP selection"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "vitest:root".to_owned(),
                provider_id: "vitest".to_owned(),
                label: "TAP selection root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: vec![TestProfile {
                    id: "run".to_owned(),
                    label: "Run".to_owned(),
                    kind: TestProfileKind::Run,
                    supported: true,
                    reason: None,
                }],
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            let root_id = root.id.clone();
            let file_id = "vitest:root:src/app.test.ts".to_owned();
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![
                    TestItem {
                        id: root_id.clone(),
                        root_id: root_id.clone(),
                        parent_id: None,
                        kind: TestItemKind::Root,
                        label: root.label.clone(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: file_id.clone(),
                        root_id: root_id.clone(),
                        parent_id: Some(root_id.clone()),
                        kind: TestItemKind::File,
                        label: "src/app.test.ts".to_owned(),
                        location: None,
                        runnable: false,
                    },
                    TestItem {
                        id: format!("{file_id}:selected"),
                        root_id: root_id.clone(),
                        parent_id: Some(file_id.clone()),
                        kind: TestItemKind::Test,
                        label: "selected".to_owned(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: format!("{file_id}:skipped sibling"),
                        root_id,
                        parent_id: Some(file_id),
                        kind: TestItemKind::Test,
                        label: "skipped sibling".to_owned(),
                        location: None,
                        runnable: true,
                    },
                ],
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            _context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            let script = r#"cat <<'ELUCID_EOF'
TAP version 13
1..1
ok 1 - src/app.test.ts # time=1.00ms {
    1..2
    ok 1 - selected # time=0.30ms
    ok 2 - skipped sibling # SKIP
}
ELUCID_EOF
"#;
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: "/bin/sh".into(),
                    args: vec!["-c".into(), script.into()],
                    cwd: root.cwd.clone(),
                    env: Vec::new(),
                }],
                parser: Box::new(VitestReportParser::new(root.id.clone(), root.cwd.clone())),
                report_paths: Vec::new(),
                coverage_report: None,
            })
        }
    }

    struct Harness {
        service: Arc<TestService>,
        _dir: tempfile::TempDir,
        clock: Arc<AtomicI64>,
    }

    fn harness(provider: impl TestProvider + 'static, ttl_ms: i64) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        let data = dir.path().join("data");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(root.join(".engine/test-reports")).unwrap();
        fs::create_dir_all(&data).unwrap();
        let store = Arc::new(Store::open(&data).unwrap());
        let clock = Arc::new(AtomicI64::new(1_000_000));
        let clock_reader = Arc::clone(&clock);
        let service = TestService::new_with_clock(
            store,
            data,
            Arc::new(move || clock_reader.load(Ordering::SeqCst)),
            ttl_ms,
        );
        let mut registry = TestProviderRegistry::new();
        registry
            .register(Arc::new(provider))
            .expect("fake provider registers");
        service
            .bind_project_with_registry(&root, registry)
            .expect("fake project binds");
        Harness {
            service,
            _dir: dir,
            clock,
        }
    }

    fn request(profile: &str, scope: TestScope) -> TestRunRequest {
        TestRunRequest {
            provider_id: "fake".to_owned(),
            root_id: "fake:root".to_owned(),
            profile_id: profile.to_owned(),
            scope,
        }
    }

    async fn discover(harness: &Harness) -> TestCatalogReport {
        let handle = harness.service.start_test_discovery(false).unwrap();
        harness.service.wait_test_discovery(&handle).await.unwrap()
    }

    async fn run(
        service: &Arc<TestService>,
        request: TestRunRequest,
    ) -> (TestRunInfo, Vec<TestServiceEvent>) {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let info = service
            .start_test_run(request, move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
        let mut events = Vec::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("run event before deadline")
                .expect("run channel open");
            let finished = matches!(event.event, TestServiceEventKind::Finished { .. });
            events.push(event);
            if finished {
                break;
            }
        }
        (info, events)
    }

    fn result(item_id: &str, status: TestStatus, message: Option<&str>) -> TestResult {
        TestResult {
            item_id: item_id.to_owned(),
            parent_id: Some("fake:suite".to_owned()),
            suite_ids: vec!["fake:suite".to_owned()],
            status,
            duration_ms: Some(3),
            failure_message: message.map(str::to_owned),
            expected: None,
            actual: None,
            location: None,
            output: None,
        }
    }

    fn finished_run_info(events: &[TestServiceEvent]) -> &TestRunInfo {
        events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { run, .. } => Some(run),
                _ => None,
            })
            .expect("finished event")
    }

    fn result_event_ids(events: &[TestServiceEvent]) -> Vec<&str> {
        events
            .iter()
            .filter_map(|event| match &event.event {
                TestServiceEventKind::Result { result, .. } => Some(result.item_id.as_str()),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn report_results_override_same_id_stream_results_and_evidence_is_complete() {
        let harness = harness(MergeProvider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let request = TestRunRequest {
            provider_id: "ctrf".to_owned(),
            root_id: "ctrf:root".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::All,
        };
        let (_, events) = run(&harness.service, request).await;
        let TestServiceEventKind::Finished { run, .. } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::Failed, "{events:?}");
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert_eq!(record.results.len(), 1);
        assert_eq!(record.results[0].status, TestStatus::Failed);
        assert!(
            record.results[0]
                .failure_message
                .as_deref()
                .is_some_and(|message| message.contains("report says failed")),
            "report result must replace the stream result: {record:?}"
        );
        assert_eq!(record.result_items[0].label, "same");
        let steps = harness
            .service
            .store
            .steps_for_action(&run.action_id)
            .unwrap();
        let step = &steps[0];
        let evidence = step.raw_evidence.as_ref().unwrap();
        let payload = &evidence.payload;
        assert_eq!(payload["schema"], "engine.test-run.v1");
        assert_eq!(payload["state"], "failed");
        assert_eq!(payload["exitCode"], 0);
        assert_eq!(payload["commandsOmitted"], 0);
        assert!(payload.get("commandsDigest").is_none());
        let commands = payload["commands"].as_array().unwrap();
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0]["program"], "/bin/sh");
        assert_eq!(commands[0]["exitCode"], 0);
        assert_eq!(commands[0]["args"][0], "-c");
        assert_eq!(payload["summary"]["total"], 1);
        assert_eq!(payload["summary"]["failed"], 1);
        assert!(payload["resultError"].is_null());
        assert!(payload["coverageError"].is_null());
        assert!(payload["coverage"].is_null());
        assert_eq!(payload["results"][0]["status"], "failed");
        assert_eq!(payload["resultsTruncated"], false);
        assert_eq!(payload["outputTruncated"], false);
    }

    #[tokio::test]
    async fn finished_run_ignores_late_output_and_results_from_detached_readers() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (info, _events) = run(&harness.service, request("run", TestScope::All)).await;
        let before = harness
            .service
            .get_test_results(Some(&info.run_id))
            .unwrap()
            .expect("finished record");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let channel = harness.service.make_channel(
            move |event| {
                let _ = tx.send(event);
            },
            harness._dir.path().join("project"),
            None,
        );
        harness.service.record_output(
            &info.run_id,
            info.start_sequence,
            0,
            ProcessStream::Stdout,
            "late output",
            &channel,
        );
        harness.service.record_live_result(
            &info.run_id,
            info.start_sequence,
            result(
                "fake:test1",
                TestStatus::Failed,
                Some("late failure after finish"),
            ),
            &channel,
        );
        harness.service.record_live_result(
            &info.run_id,
            info.start_sequence,
            result(
                "fake:unknown",
                TestStatus::Failed,
                Some("late unknown result after finish"),
            ),
            &channel,
        );
        assert!(
            rx.try_recv().is_err(),
            "no Output/Result event may follow Finished"
        );
        let after = harness
            .service
            .get_test_results(Some(&info.run_id))
            .unwrap()
            .expect("finished record");
        assert_eq!(after.results.len(), before.results.len());
        assert_eq!(after.results[0].status, TestStatus::Passed);
        assert_eq!(after.output.stdout, before.output.stdout);
        assert!(!after.output.stdout.contains("late output"));
        assert_eq!(after.unresolved_item_ids, before.unresolved_item_ids);
        assert_eq!(after.info.state, TestRunStatus::Passed);
    }

    #[test]
    fn evidence_includes_command_omissions_digest_summary_and_separate_errors() {
        let request = TestRunRequest {
            provider_id: "fake".to_owned(),
            root_id: "fake:root".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::All,
        };
        let summary = TestRunSummary {
            total: 2,
            passed: 1,
            failed: 0,
            skipped: 1,
            cancelled: 0,
            errored: 0,
            duration_ms: 7,
        };
        let coverage = TestCoverageSummary {
            statements_bps: Some(9000),
            lines_bps: Some(9100),
            branches_bps: None,
            functions_bps: Some(8000),
        };
        let info = TestRunInfo {
            run_id: TestRunId("run_01ARZ3NDEKTSV4RRFFQ69G5FAY".to_owned()),
            start_sequence: 1,
            project_root: PathBuf::from("/p"),
            request: request.clone(),
            label: "Tests: Fake · all".to_owned(),
            watch_id: None,
            action_id: ActionId::generate(),
            state: TestRunStatus::Errored,
            started_at_ms: 1,
            ended_at_ms: Some(8),
            duration_ms: Some(7),
            summary: Some(summary),
            coverage: Some(coverage),
            coverage_error: Some("coverage failed".to_owned()),
            result_error: Some("report failed".to_owned()),
            error: Some("run failed".to_owned()),
            output_truncated: true,
            results_truncated: false,
        };
        let commands: Vec<TestCommand> = (0..200)
            .map(|index| TestCommand {
                program: "/bin/sh".into(),
                args: vec!["-c".into(), format!("exit {index}").into()],
                cwd: PathBuf::from("/p"),
                env: Vec::new(),
            })
            .collect();
        let exit_codes: Vec<Option<i32>> = (0..200).map(|index| Some(index % 2)).collect();
        let context = EvidenceContext {
            info,
            request,
            label: "Tests: Fake · all".to_owned(),
            provider_id: "fake".to_owned(),
            provider_label: "Fake".to_owned(),
            root_id: "fake:root".to_owned(),
            profile_id: "run".to_owned(),
            profile_kind: TestProfileKind::Run,
            watch_id: None,
            action_id: ActionId::generate(),
            trace_id: random_trace_id(),
            span_id: random_span_id(),
            commands,
            exit_codes,
            results: vec![result("fake:test1", TestStatus::Failed, Some("boom"))],
            coverage: Some(coverage),
            coverage_error: Some("coverage failed".to_owned()),
            result_error: Some("report failed".to_owned()),
            error: Some("run failed".to_owned()),
            output_truncated: true,
            termination_errors: vec!["termination warning".to_owned()],
            incomplete_reason: None,
        };
        let (evidence, results_truncated) = build_evidence(&context);
        assert_eq!(evidence["exitCode"], 1);
        let included = evidence["commands"].as_array().unwrap();
        assert!(included.len() < 200, "command evidence must be bounded");
        assert_eq!(
            evidence["commandsOmitted"].as_u64().unwrap() as usize,
            200 - included.len()
        );
        let digest = evidence["commandsDigest"].as_str().expect("omitted digest");
        assert_eq!(digest.len(), 16);
        assert!(
            digest
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        );
        assert_eq!(evidence["summary"]["total"], 2);
        assert_eq!(evidence["summary"]["passed"], 1);
        assert_eq!(evidence["summary"]["skipped"], 1);
        assert_eq!(evidence["coverage"]["linesBps"], 9100);
        assert_eq!(evidence["resultError"], "report failed");
        assert_eq!(evidence["coverageError"], "coverage failed");
        assert_eq!(evidence["error"], "run failed");
        assert_eq!(evidence["outputTruncated"], true);
        assert_eq!(evidence["resultsTruncated"], false);
        assert!(!results_truncated);
        assert_eq!(evidence["results"][0]["status"], "failed");
        assert_eq!(evidence["results"][0]["failureMessage"], "boom");
    }

    #[tokio::test]
    async fn no_tests_is_a_successful_empty_execution_not_a_pass() {
        let harness = harness(FakeProvider::new(&[], Vec::new()), PREVIEW_TTL_MS);
        discover(&harness).await;
        let (_, events) = run(&harness.service, request("run", TestScope::All)).await;
        let TestServiceEventKind::Finished { run, .. } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::NoTests);
        assert_eq!(run.summary.unwrap().total, 0);
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert!(record.results.is_empty());
        let story = harness
            .service
            .store
            .steps_for_action(&run.action_id)
            .unwrap();
        assert_eq!(story[0].status, StepStatus::Ok);
    }

    #[tokio::test]
    async fn explicit_selection_reports_not_run_and_incomplete_with_labels() {
        let provider = FakeProvider::new(
            &["test one", "test two"],
            vec![
                result("fake:test1", TestStatus::Passed, None),
                result("fake:ghost", TestStatus::Passed, None),
            ],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Items {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:test1".to_owned(), "fake:test2".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let TestServiceEventKind::Finished {
            run,
            incomplete_reason,
            ..
        } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::Incomplete);
        assert!(incomplete_reason.is_some());
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        let results = &record.results;
        assert!(
            results
                .iter()
                .any(|r| r.item_id == "fake:test1" && r.status == TestStatus::Passed)
        );
        assert!(
            results
                .iter()
                .any(|r| r.item_id == "fake:test2" && r.status == TestStatus::NotRun)
        );
        assert!(
            record
                .result_items
                .iter()
                .any(|item| item.label == "test two")
        );
        assert!(
            results.iter().all(|result| result.item_id != "fake:ghost"),
            "an unselected result must not be ingested for an explicit scope"
        );
        assert!(record.unresolved_item_ids.is_empty());
    }

    #[tokio::test]
    async fn explicit_leaf_selection_reports_only_the_selected_item() {
        let provider = FakeProvider::new(
            &["test one", "test two", "test three"],
            vec![
                result("fake:test1", TestStatus::Passed, None),
                result("fake:test2", TestStatus::Skipped, None),
                result("fake:test3", TestStatus::Skipped, None),
            ],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Items {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:test1".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Passed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.passed, summary.skipped), (1, 1, 0));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert_eq!(record.results.len(), 1);
        assert_eq!(record.results[0].item_id, "fake:test1");
        assert_eq!(record.results[0].status, TestStatus::Passed);
        assert_eq!(result_event_ids(&events), vec!["fake:test1"]);
    }

    #[tokio::test]
    async fn failed_scope_reports_only_selected_failed_items() {
        let provider = FakeProvider::new(
            &["test one", "test two"],
            vec![
                result("fake:test1", TestStatus::Failed, Some("boom")),
                result("fake:test2", TestStatus::Skipped, None),
            ],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Failed {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:test1".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Failed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.failed, summary.skipped), (1, 1, 0));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert_eq!(record.results.len(), 1);
        assert_eq!(record.results[0].item_id, "fake:test1");
        assert_eq!(record.results[0].status, TestStatus::Failed);
        assert_eq!(result_event_ids(&events), vec!["fake:test1"]);
    }

    #[tokio::test]
    async fn selected_suite_keeps_descendants_and_drops_sibling_results() {
        let harness = harness(SuiteSelectionProvider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Items {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:root:suite:a".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Passed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!(
            (
                summary.total,
                summary.passed,
                summary.skipped,
                summary.failed
            ),
            (2, 1, 1, 0)
        );
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = record
            .results
            .iter()
            .map(|result| result.item_id.as_str())
            .collect();
        assert_eq!(ids, vec!["fake:root:test:a1", "fake:root:test:a2"]);
        assert_eq!(
            result_event_ids(&events),
            vec!["fake:root:test:a1", "fake:root:test:a2"]
        );
    }

    #[tokio::test]
    async fn broad_run_all_keeps_result_only_static_skip_and_unresolved_ids() {
        let provider = FakeProvider::new(
            &["test one"],
            vec![
                result("fake:test1", TestStatus::Passed, None),
                result("fake:static-skip", TestStatus::Skipped, None),
            ],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let (_, events) = run(&harness.service, request("run", TestScope::All)).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Passed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.passed, summary.skipped), (2, 1, 1));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert!(
            record
                .results
                .iter()
                .any(|result| result.item_id == "fake:static-skip"
                    && result.status == TestStatus::Skipped)
        );
        assert_eq!(
            record.unresolved_item_ids,
            vec!["fake:static-skip".to_owned()]
        );
        assert_eq!(
            result_event_ids(&events),
            vec!["fake:test1", "fake:static-skip"]
        );
    }

    #[tokio::test]
    async fn explicit_tap_results_drop_filtered_skipped_siblings() {
        let harness = harness(TapSelectionProvider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let request = TestRunRequest {
            provider_id: "vitest".to_owned(),
            root_id: "vitest:root".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::Items {
                root_id: "vitest:root".to_owned(),
                item_ids: vec!["vitest:root:src/app.test.ts:selected".to_owned()],
            },
        };
        let (_, events) = run(&harness.service, request).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Passed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.passed, summary.skipped), (1, 1, 0));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert_eq!(record.results.len(), 1);
        assert_eq!(
            record.results[0].item_id,
            "vitest:root:src/app.test.ts:selected"
        );
        assert_eq!(
            result_event_ids(&events),
            vec!["vitest:root:src/app.test.ts:selected"]
        );
    }

    #[tokio::test]
    async fn explicit_artifact_results_drop_filtered_siblings() {
        let harness = harness(ArtifactSelectionProvider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let request = TestRunRequest {
            provider_id: "vitest".to_owned(),
            root_id: "vitest:root".to_owned(),
            profile_id: "run".to_owned(),
            scope: TestScope::Items {
                root_id: "vitest:root".to_owned(),
                item_ids: vec!["vitest:root:src/app.test.ts:selected".to_owned()],
            },
        };
        let (_, events) = run(&harness.service, request).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Passed);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.passed, summary.skipped), (1, 1, 0));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert_eq!(record.results.len(), 1);
        assert_eq!(
            record.results[0].item_id,
            "vitest:root:src/app.test.ts:selected"
        );
        assert_eq!(
            result_event_ids(&events),
            vec!["vitest:root:src/app.test.ts:selected"]
        );
    }

    #[tokio::test]
    async fn explicit_scope_preserves_run_level_error_results() {
        let provider = FakeProvider::new(
            &["test one", "test two"],
            vec![
                result("fake:test1", TestStatus::Passed, None),
                result("run", TestStatus::Errored, Some("collector failure")),
                result("fake:test2", TestStatus::Skipped, None),
            ],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Items {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:test1".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let run = finished_run_info(&events);
        assert_eq!(run.state, TestRunStatus::Errored);
        let summary = run.summary.as_ref().expect("summary");
        assert_eq!((summary.total, summary.passed, summary.errored), (2, 1, 1));
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        let ids: Vec<&str> = record
            .results
            .iter()
            .map(|result| result.item_id.as_str())
            .collect();
        assert_eq!(ids, vec!["fake:test1", "run"]);
        assert_eq!(result_event_ids(&events), vec!["fake:test1", "run"]);
    }

    #[tokio::test]
    async fn previews_expire_and_the_pool_is_bounded() {
        let harness = harness(FakeProvider::new(&["test one"], Vec::new()), 15_000);
        discover(&harness).await;
        let all = || request("run", TestScope::All);
        let preview = harness.service.preview_test_run(&all()).unwrap();
        assert_eq!(preview.commands[0].env_keys, vec!["FAKE_KEY".to_owned()]);
        let serialized = serde_json::to_string(&preview).unwrap();
        assert!(!serialized.contains("secret-value"));
        harness.clock.fetch_add(15_001, Ordering::SeqCst);
        let expired = harness
            .service
            .start_previewed_test_run(&preview.preview_id, |_| {})
            .unwrap_err();
        assert!(matches!(expired, TestServiceError::PreviewExpired));
        assert!(
            !harness
                .service
                .release_test_preview(&preview.preview_id)
                .unwrap()
                .released
        );

        harness.clock.store(1_000_000, Ordering::SeqCst);
        let mut ids = Vec::new();
        for _ in 0..PREVIEW_LIMIT {
            ids.push(harness.service.preview_test_run(&all()).unwrap().preview_id);
        }
        let limit = harness.service.preview_test_run(&all()).unwrap_err();
        assert!(matches!(limit, TestServiceError::PreviewLimit));
        assert!(
            harness
                .service
                .release_test_preview(&ids[0])
                .unwrap()
                .released
        );
        let replacement = harness.service.preview_test_run(&all()).unwrap();
        assert!(replacement.preview_id != ids[0]);
    }

    #[test]
    fn previews_refuse_undisclosable_commands() {
        let provider = FakeProvider {
            huge_args: true,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(discover(&harness));
        let error = harness
            .service
            .preview_test_run(&request("run", TestScope::All))
            .unwrap_err();
        assert!(error.to_string().contains("disclosure limit"), "{error}");
    }

    #[tokio::test]
    async fn last_waiter_cancellation_kills_the_discovery_job() {
        let provider = FakeProvider {
            discovery_sleep: true,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let handle = harness.service.start_test_discovery(false).unwrap();
        tokio::time::sleep(Duration::from_millis(150)).await;
        let cancel = harness
            .service
            .cancel_test_discovery(&handle)
            .await
            .unwrap();
        assert!(cancel.accepted);
        assert!(cancel.job_cancelled);
        assert!(!cancel.catalog_available);
        assert_eq!(cancel.termination_error, None);
        let waited = harness
            .service
            .wait_test_discovery(&handle)
            .await
            .unwrap_err();
        assert!(matches!(waited, TestServiceError::DiscoveryCancelled));
        assert!(harness.service.join_test_discovery().unwrap().is_none());
    }

    #[tokio::test]
    async fn broad_empty_result_for_known_tests_is_errored() {
        let harness = harness(FakeProvider::new(&["test one"], Vec::new()), PREVIEW_TTL_MS);
        discover(&harness).await;
        let (_, events) = run(&harness.service, request("run", TestScope::All)).await;
        let TestServiceEventKind::Finished { run, .. } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::Errored);
        assert!(run.result_error.is_none());
        assert!(
            run.error
                .as_deref()
                .is_some_and(|error| error.contains("no results")),
            "{run:?}"
        );
    }

    #[tokio::test]
    async fn explicit_failed_result_with_a_missing_selection_is_failed() {
        let provider = FakeProvider::new(
            &["test one", "test two"],
            vec![result("fake:test1", TestStatus::Failed, Some("boom"))],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let scope = TestScope::Items {
            root_id: "fake:root".to_owned(),
            item_ids: vec!["fake:test1".to_owned(), "fake:test2".to_owned()],
        };
        let (_, events) = run(&harness.service, request("run", scope)).await;
        let TestServiceEventKind::Finished { run, .. } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::Failed);
        let record = harness
            .service
            .get_test_results(Some(&run.run_id))
            .unwrap()
            .unwrap();
        assert!(
            record
                .results
                .iter()
                .any(|item| item.item_id == "fake:test2" && item.status == TestStatus::NotRun)
        );
        assert!(record.incomplete_reason.is_some());
    }

    #[tokio::test]
    async fn recent_runs_evict_the_oldest_finished_record_but_keep_the_action() {
        let provider = FakeProvider::new(
            &["test one"],
            vec![result("fake:test1", TestStatus::Passed, None)],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let mut first: Option<TestRunInfo> = None;
        for _ in 0..=RECENT_RUN_LIMIT {
            let (info, events) = run(&harness.service, request("run", TestScope::All)).await;
            let TestServiceEventKind::Finished {
                run: final_info, ..
            } = &events
                .iter()
                .find_map(|event| match &event.event {
                    TestServiceEventKind::Finished { .. } => Some(&event.event),
                    _ => None,
                })
                .expect("finished event")
            else {
                unreachable!()
            };
            assert_eq!(final_info.state, TestRunStatus::Passed);
            first.get_or_insert(info);
        }
        let recent = harness.service.recent_test_runs().unwrap();
        assert_eq!(recent.len(), RECENT_RUN_LIMIT);
        let first = first.expect("first run");
        assert!(!recent.iter().any(|info| info.run_id == first.run_id));
        assert!(
            harness
                .service
                .get_test_results(Some(&first.run_id))
                .unwrap()
                .is_none(),
            "evicted run record is gone"
        );
        assert!(
            harness
                .service
                .store
                .get_action(&first.action_id)
                .unwrap()
                .is_some(),
            "the durable Action survives recent-run eviction"
        );
        assert!(
            !harness
                .service
                .store
                .steps_for_action(&first.action_id)
                .unwrap()
                .is_empty()
        );
    }

    #[tokio::test]
    async fn shutdown_aborts_when_a_termination_failure_was_recorded() {
        let provider = FakeProvider::new(
            &["test one"],
            vec![result("fake:test1", TestStatus::Passed, None)],
        );
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let _ = run(&harness.service, request("run", TestScope::All)).await;
        {
            let mut state = harness.service.lock_state();
            let entry = state.runs.values_mut().next().expect("finished run");
            entry.termination_failed = true;
        }
        let error = harness.service.shutdown().unwrap_err();
        assert!(
            matches!(error, TestServiceError::TerminationFailed(_)),
            "{error}"
        );
        let snapshot = harness
            .service
            .catalog_snapshot()
            .expect("project stays bound after a failed cleanup");
        assert!(snapshot.report.is_some());
    }

    #[tokio::test]
    async fn evidence_stays_bounded_and_marks_truncated_results() {
        let labels: Vec<String> = (0..30).map(|index| format!("test {index}")).collect();
        let results: Vec<TestResult> = labels
            .iter()
            .enumerate()
            .map(|(index, _)| {
                result(
                    &format!("fake:test{}", index + 1),
                    TestStatus::Failed,
                    Some(&"failure detail ".repeat(2000)),
                )
            })
            .collect();
        let provider = FakeProvider {
            labels,
            results,
            ..FakeProvider::new(&[], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let (_, events) = run(&harness.service, request("run", TestScope::All)).await;
        let TestServiceEventKind::Finished { run, .. } = &events
            .iter()
            .find_map(|event| match &event.event {
                TestServiceEventKind::Finished { .. } => Some(&event.event),
                _ => None,
            })
            .expect("finished event")
        else {
            unreachable!()
        };
        assert_eq!(run.state, TestRunStatus::Failed);
        let steps = harness
            .service
            .store
            .steps_for_action(&run.action_id)
            .unwrap();
        let step = &steps[0];
        let evidence = step.raw_evidence.as_ref().unwrap();
        assert!(evidence.serialized_len() <= 32 * 1024);
        assert_eq!(evidence.payload["resultsTruncated"], true);
        assert_eq!(evidence.payload["state"], "failed");
        let results = evidence.payload["results"].as_array().unwrap();
        assert!(results.len() < 30);
        assert!(
            results[0]["failureMessage"].as_str().unwrap().len()
                <= EVIDENCE_FAILURE_EXCERPT_BYTES + 128
        );
        assert!(step.attributes.to_string().len() < 8 * 1024);
    }

    #[test]
    fn run_output_buffer_keeps_the_exact_last_8_mib_across_streams() {
        let mib = 1024 * 1024;
        let mut buffer = RunOutputBuffer::default();
        let mut marker_pushes = 0;
        let mut marker_at = None;
        let mut next_stdout_offset = 0u64;
        for marker in ['0', '1', '2', '3', '4'] {
            let chunk = marker.to_string().repeat(mib);
            let push = buffer.push(ProcessStream::Stdout, &chunk);
            assert_eq!(push.offset_bytes, next_stdout_offset);
            next_stdout_offset += chunk.len() as u64;
            if let Some(marker) = push.marker {
                marker_pushes += 1;
                marker_at = Some(marker);
            }
        }
        assert_eq!(marker_pushes, 0, "stdout alone fits in the window");
        let mut next_stderr_offset = 0u64;
        for marker in ['A', 'B', 'C', 'D', 'E'] {
            let chunk = marker.to_string().repeat(mib);
            let push = buffer.push(ProcessStream::Stderr, &chunk);
            assert_eq!(push.offset_bytes, next_stderr_offset);
            next_stderr_offset += chunk.len() as u64;
            if let Some(marker) = push.marker {
                marker_pushes += 1;
                marker_at = Some(marker);
            }
        }
        assert_eq!(marker_pushes, 1, "marker chunk emitted once");
        assert_eq!(
            marker_at,
            Some((ProcessStream::Stdout, 5 * mib as u64)),
            "the first dropped prefix is on stdout at its final offset"
        );
        assert!(buffer.stdout_truncated);
        assert!(!buffer.stderr_truncated);
        assert!(buffer.truncated());
        let output = buffer.finish();
        assert!(output.truncated);
        let expected_stdout = format!(
            "{TRUNCATION_MARKER}\n{}{}{}",
            "2".repeat(mib),
            "3".repeat(mib),
            "4".repeat(mib)
        );
        let expected_stderr = format!(
            "{}{}{}{}{}",
            "A".repeat(mib),
            "B".repeat(mib),
            "C".repeat(mib),
            "D".repeat(mib),
            "E".repeat(mib)
        );
        assert_eq!(output.stdout, expected_stdout);
        assert_eq!(output.stderr, expected_stderr);
        assert!(!output.stdout.contains(&"0".repeat(mib)));
        assert!(!output.stdout.contains(&"1".repeat(mib)));
        assert_eq!(
            output.stdout.len() + output.stderr.len(),
            OUTPUT_TAIL_BYTES + TRUNCATION_MARKER.len() + 1
        );
    }

    #[tokio::test]
    async fn join_cancels_only_its_waiter_and_the_job_survives() {
        let provider = FakeProvider {
            discovery_sleep: true,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let first = harness.service.start_test_discovery(false).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let joined = harness
            .service
            .join_test_discovery()
            .unwrap()
            .expect("running discovery can be joined");
        assert!(joined.joined);
        assert_eq!(joined.discovery_id, first.discovery_id);
        let first_cancel = harness.service.cancel_test_discovery(&first).await.unwrap();
        assert!(first_cancel.accepted);
        assert!(
            !first_cancel.job_cancelled,
            "the joined waiter keeps it alive"
        );
        let snapshot = harness.service.catalog_snapshot().unwrap();
        assert!(snapshot.discovering);
        assert!(snapshot.active_discovery.is_some());
        let final_cancel = harness
            .service
            .cancel_test_discovery(&joined)
            .await
            .unwrap();
        assert!(final_cancel.accepted);
        assert!(final_cancel.job_cancelled);
        assert!(matches!(
            harness.service.wait_test_discovery(&first).await,
            Err(TestServiceError::DiscoveryCancelled)
        ));
        assert!(matches!(
            harness.service.wait_test_discovery(&joined).await,
            Err(TestServiceError::DiscoveryCancelled)
        ));
        assert!(harness.service.join_test_discovery().unwrap().is_none());
    }

    #[tokio::test]
    async fn refresh_during_a_job_coalesces_into_one_follow_up() {
        let provider = FakeProvider {
            discovery_delay_ms: 120,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let first = harness.service.start_test_discovery(false).unwrap();
        let refresh_a = harness.service.start_test_discovery(true).unwrap();
        let refresh_b = harness.service.start_test_discovery(true).unwrap();
        assert_eq!(refresh_a.discovery_id, refresh_b.discovery_id);
        assert_ne!(refresh_a.discovery_id, first.discovery_id);
        assert!(harness.service.wait_test_discovery(&first).await.is_ok());
        let refreshed = harness
            .service
            .wait_test_discovery(&refresh_a)
            .await
            .unwrap();
        assert!(
            refreshed
                .catalog
                .roots
                .iter()
                .any(|root| root.id == "fake:root")
        );
        assert!(
            harness
                .service
                .wait_test_discovery(&refresh_b)
                .await
                .is_ok()
        );
        let snapshot = harness.service.catalog_snapshot().unwrap();
        assert!(snapshot.revision >= 2, "both jobs publish a report");
        assert!(harness.service.join_test_discovery().unwrap().is_none());
    }

    async fn next_watch_event(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<TestServiceEvent>,
    ) -> TestServiceEvent {
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("watch event before deadline")
            .expect("watch channel open")
    }

    fn start_watch_channel(
        service: &Arc<TestService>,
    ) -> (
        TestWatchInfo,
        tokio::sync::mpsc::UnboundedReceiver<TestServiceEvent>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let watch = service
            .start_test_watch(request("watch", TestScope::All), move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
        (watch, rx)
    }

    async fn wait_for_initial_watching(
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<TestServiceEvent>,
    ) -> Vec<TestServiceEvent> {
        let mut events = Vec::new();
        loop {
            let event = next_watch_event(rx).await;
            let settled = matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Watching,
                    ..
                }
            );
            events.push(event);
            if settled {
                break;
            }
        }
        assert!(
            events
                .iter()
                .any(|event| matches!(&event.event, TestServiceEventKind::Finished { .. }))
        );
        events
    }

    fn push_pending(service: &Arc<TestService>, watch_id: &TestWatchId, file: &str) {
        let mut state = service.lock_state();
        let watch = state
            .watches
            .get_mut(watch_id)
            .expect("watch exists when arming a rerun");
        watch.pending_changed_files.push(file.to_owned());
    }

    #[test]
    fn watch_predicate_excludes_outputs_dependencies_and_data_dir_but_keeps_config() {
        let root = PathBuf::from("/tmp/elucid-watch-root");
        let data_dir = root.join(".engine-data");
        let outputs = vec![root.join("custom/report.json")];
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join("node_modules/pkg/index.js")
        ));
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join("target/debug/test")
        ));
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join(".git/index")
        ));
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join(".engine/test-reports/report.json")
        ));
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join(".engine-data/file")
        ));
        assert!(!path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join("custom/report.json")
        ));
        assert!(path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join("src/lib.rs")
        ));
        assert!(path_is_watched(
            &root,
            &data_dir,
            &outputs,
            &root.join(".engine/tests.json")
        ));
    }

    #[tokio::test]
    async fn start_watch_rejects_during_project_switch() {
        let provider = FakeProvider {
            plan_delay_ms: 200,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let service = Arc::clone(&harness.service);
        let handle = std::thread::spawn(move || {
            service.start_test_watch(request("watch", TestScope::All), |_| {})
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        harness.service.shutdown().unwrap();
        let started = handle.join().unwrap();
        assert!(
            started.is_err(),
            "a watch starting concurrently with project switch must be rejected"
        );
        let state = harness.service.lock_state();
        assert!(state.watches.is_empty());
        assert!(state.runs.is_empty());
        assert_eq!(state.phase, ServicePhase::Down);
    }

    #[tokio::test]
    async fn stopping_a_watch_during_a_rerun_suppresses_the_stale_running_event() {
        let provider = FakeProvider {
            plan_delay_ms: 200,
            ..FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            )
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let (watch, mut rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut rx).await;
        let generation = harness.service.lock_state().generation;
        push_pending(&harness.service, &watch.watch_id, "src/a.rs");
        let service = Arc::clone(&harness.service);
        let watch_id = watch.watch_id.clone();
        let rerun = std::thread::spawn(move || {
            service.trigger_watch_rerun(watch_id, generation);
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        harness.service.stop_test_watch(&watch.watch_id).unwrap();
        rerun.join().unwrap();
        let mut after_stop = Vec::new();
        loop {
            let event = next_watch_event(&mut rx).await;
            let stopped = matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    ..
                }
            );
            after_stop.push(event);
            if stopped {
                break;
            }
        }
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(300), rx.recv()).await
        {
            after_stop.push(event);
        }
        assert!(
            after_stop.iter().all(|event| matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopping | TestWatchState::Stopped,
                    ..
                }
            )),
            "a stopped watch must not emit a stale rerun event: {after_stop:?}"
        );
    }

    #[tokio::test]
    async fn stopping_a_watch_during_a_rerun_plan_error_emits_no_stale_error() {
        let plan_fail = Arc::new(AtomicBool::new(false));
        let provider = FakeProvider {
            plan_delay_ms: 200,
            plan_fail: Some(Arc::clone(&plan_fail)),
            ..FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            )
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let (watch, mut rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut rx).await;
        plan_fail.store(true, Ordering::SeqCst);
        let generation = harness.service.lock_state().generation;
        push_pending(&harness.service, &watch.watch_id, "src/a.rs");
        let service = Arc::clone(&harness.service);
        let watch_id = watch.watch_id.clone();
        let rerun = std::thread::spawn(move || {
            service.trigger_watch_rerun(watch_id, generation);
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        harness.service.stop_test_watch(&watch.watch_id).unwrap();
        rerun.join().unwrap();
        let mut after_stop = Vec::new();
        loop {
            let event = next_watch_event(&mut rx).await;
            let stopped = matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    ..
                }
            );
            after_stop.push(event);
            if stopped {
                break;
            }
        }
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(300), rx.recv()).await
        {
            after_stop.push(event);
        }
        assert!(
            after_stop.iter().all(|event| !matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Error,
                    ..
                }
            )),
            "a removed watch must not emit a stale plan error: {after_stop:?}"
        );
        assert!(
            after_stop.iter().all(|event| matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopping | TestWatchState::Stopped,
                    ..
                }
            )),
            "only stopping/stopped events may follow a removed watch: {after_stop:?}"
        );
    }

    #[tokio::test]
    async fn watch_replan_error_is_visible_and_a_later_trigger_recovers() {
        let plan_fail = Arc::new(AtomicBool::new(false));
        let provider = FakeProvider {
            plan_fail: Some(Arc::clone(&plan_fail)),
            ..FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            )
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        discover(&harness).await;
        let (watch, mut rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut rx).await;
        plan_fail.store(true, Ordering::SeqCst);
        let generation = harness.service.lock_state().generation;
        push_pending(&harness.service, &watch.watch_id, "src/a.rs");
        harness
            .service
            .trigger_watch_rerun(watch.watch_id.clone(), generation);
        let error_event = next_watch_event(&mut rx).await;
        match &error_event.event {
            TestServiceEventKind::Watch {
                state: TestWatchState::Error,
                error: Some(error),
                ..
            } => assert!(error.contains("planned failure"), "{error}"),
            other => panic!("expected a visible watch plan error, got {other:?}"),
        }
        assert_eq!(
            harness
                .service
                .lock_state()
                .watches
                .get(&watch.watch_id)
                .unwrap()
                .info
                .state,
            TestWatchState::Error
        );
        plan_fail.store(false, Ordering::SeqCst);
        push_pending(&harness.service, &watch.watch_id, "src/a.rs");
        harness
            .service
            .trigger_watch_rerun(watch.watch_id.clone(), generation);
        let running = next_watch_event(&mut rx).await;
        assert!(
            matches!(
                &running.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Running,
                    previous: Some(TestWatchState::Error),
                    trigger: Some(TestWatchTrigger::ProjectChange),
                    ..
                }
            ),
            "{running:?}"
        );
        let mut recovered = false;
        while !recovered {
            let event = next_watch_event(&mut rx).await;
            recovered = matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Watching,
                    ..
                }
            );
        }
    }

    #[tokio::test]
    async fn failed_cleanup_restores_a_watch_and_emits_a_corrective_event() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (watch, mut rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut rx).await;
        {
            let mut state = harness.service.lock_state();
            let entry = state.runs.values_mut().next().expect("watch run record");
            entry.termination_failed = true;
        }
        let error = harness.service.shutdown().unwrap_err();
        assert!(
            matches!(error, TestServiceError::TerminationFailed(_)),
            "{error}"
        );
        let mut events = Vec::new();
        loop {
            let event = next_watch_event(&mut rx).await;
            let corrective = matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Watching,
                    previous: Some(TestWatchState::Stopping),
                    error: Some(_),
                    ..
                }
            );
            events.push(event);
            if corrective {
                break;
            }
        }
        assert!(
            events.iter().any(|event| matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopping,
                    ..
                }
            )),
            "the failed cleanup must first emit Stopping: {events:?}"
        );
        let state = harness.service.lock_state();
        assert_eq!(state.phase, ServicePhase::Bound);
        assert_eq!(
            state.watches.get(&watch.watch_id).unwrap().info.state,
            TestWatchState::Watching
        );
        assert!(!state.watches.get(&watch.watch_id).unwrap().stopping);
        drop(state);
        harness.service.stop_test_watch(&watch.watch_id).unwrap();
    }

    #[tokio::test]
    async fn no_refresh_during_a_cancelled_job_uses_a_fresh_cache() {
        let provider = FakeProvider {
            discovery_delay_ms: 200,
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let cached = discover(&harness).await;
        assert!(
            cached
                .catalog
                .roots
                .iter()
                .any(|root| root.id == "fake:root")
        );
        let refresh = harness.service.start_test_discovery(true).unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        let cancel_service = Arc::clone(&harness.service);
        let cancel_handle = refresh.clone();
        let cancel_task =
            tokio::spawn(async move { cancel_service.cancel_test_discovery(&cancel_handle).await });
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if harness
                .service
                .lock_state()
                .discovery
                .running
                .as_ref()
                .is_some_and(|job| job.cancel.cancelled())
            {
                break;
            }
            assert!(Instant::now() < deadline, "refresh job was not cancelled");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let cached_handle = harness.service.start_test_discovery(false).unwrap();
        assert!(
            cached_handle.completed,
            "a fresh cache must answer without joining the cancelled job"
        );
        let report = harness
            .service
            .wait_test_discovery(&cached_handle)
            .await
            .unwrap();
        assert!(
            report
                .catalog
                .roots
                .iter()
                .any(|root| root.id == "fake:root")
        );
        let cancel = cancel_task.await.unwrap().unwrap();
        assert!(cancel.accepted);
        assert!(cancel.job_cancelled);
    }

    #[test]
    fn generated_test_ids_are_single_underscore_ulids_that_parse_back() {
        let run = TestRunId::generate();
        assert!(
            run.0.starts_with("run_") && !run.0.starts_with("run__"),
            "{run}"
        );
        assert_eq!(TestRunId::parse(&run.0).unwrap(), run);
        let watch = TestWatchId::generate();
        assert!(
            watch.0.starts_with("watch_") && !watch.0.starts_with("watch__"),
            "{watch}"
        );
        assert_eq!(TestWatchId::parse(&watch.0).unwrap(), watch);
        let discovery = TestDiscoveryId::generate();
        assert!(
            discovery.0.starts_with("disc_") && !discovery.0.starts_with("disc__"),
            "{discovery}"
        );
        assert_eq!(TestDiscoveryId::parse(&discovery.0).unwrap(), discovery);
        assert!(TestRunId::parse("run_not-a-ulid").is_err());
        assert!(TestWatchId::parse("watch_not-a-ulid").is_err());
    }

    #[tokio::test]
    async fn watch_stop_after_rerun_acceptance_still_orders_running_before_stopping() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (watch, mut rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut rx).await;
        let generation = harness.service.lock_state().generation;
        push_pending(&harness.service, &watch.watch_id, "src/a.rs");
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let service = Arc::clone(&harness.service);
        let watch_id = watch.watch_id.clone();
        let trigger = std::thread::spawn(move || {
            set_test_hook(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            service.trigger_watch_rerun(watch_id, generation);
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("rerun reached the post-acceptance seam");
        // Stop is attempted while the rerun has accepted its run but has not
        // emitted Watch(Running). The fixed service holds the watch event
        // emission lock across acceptance and emission, so this stop cannot
        // produce Stopping before the Running event.
        let stop_service = Arc::clone(&harness.service);
        let stop_watch_id = watch.watch_id.clone();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel();
        let stopper = std::thread::spawn(move || {
            let result = stop_service.stop_test_watch(&stop_watch_id);
            let _ = stop_tx.send(result);
        });
        let wait_until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < wait_until {
            if let Ok(event) = rx.try_recv() {
                panic!(
                    "stop emitted {event:?} while the rerun acceptance had not emitted Watch(Running)"
                );
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        release_tx.send(()).expect("release rerun seam");
        trigger.join().unwrap();
        let stop_result = stop_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("stop completed")
            .unwrap();
        stopper.join().unwrap();
        assert!(stop_result.accepted);
        assert_eq!(stop_result.state, TestWatchState::Stopped);
        let mut events = Vec::new();
        let mut saw_running = false;
        let mut saw_stopping = false;
        loop {
            let event = next_watch_event(&mut rx).await;
            match &event.event {
                TestServiceEventKind::Watch {
                    state: TestWatchState::Running,
                    trigger: Some(TestWatchTrigger::ProjectChange),
                    ..
                } => {
                    assert!(
                        !saw_stopping,
                        "Watch(Running) was emitted after Watch(Stopping): {events:?} {event:?}"
                    );
                    saw_running = true;
                }
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopping,
                    ..
                } => saw_stopping = true,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    ..
                } => {
                    events.push(event);
                    break;
                }
                _ => {}
            }
            events.push(event);
        }
        assert!(
            saw_running && saw_stopping,
            "expected the accepted rerun and a stop transition: {events:?}"
        );
        while let Ok(Some(event)) =
            tokio::time::timeout(Duration::from_millis(300), rx.recv()).await
        {
            assert!(
                !matches!(
                    &event.event,
                    TestServiceEventKind::Watch {
                        state: TestWatchState::Running,
                        trigger: Some(TestWatchTrigger::ProjectChange),
                        ..
                    }
                ),
                "Watch(Running) arrived after Watch(Stopped): {event:?}"
            );
            events.push(event);
        }
    }

    #[tokio::test]
    async fn watch_start_keeps_the_watcher_when_the_last_watch_stops_during_setup() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (first, mut first_rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut first_rx).await;

        let service = Arc::clone(&harness.service);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let starter = std::thread::spawn(move || {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            set_test_watch_ready_hook(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            let result = service.start_test_watch(request("watch", TestScope::All), move |event| {
                let _ = tx.send(event);
            });
            (result, rx)
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("watch start reached the watcher-ready seam");
        harness
            .service
            .stop_test_watch(&first.watch_id)
            .expect("stop the only existing watch");
        release_tx.send(()).expect("release watcher setup");
        let (started, mut rx) = starter.join().expect("starter thread");
        let started = started.expect("watch start succeeds");
        wait_for_initial_watching(&mut rx).await;
        let state = harness.service.lock_state();
        assert!(
            state.watcher.is_some(),
            "the new watch must still have its watcher"
        );
        assert!(state.watches.contains_key(&started.watch_id));
        assert_eq!(state.watcher_setups, 0);
    }

    #[tokio::test]
    async fn watch_start_rejects_a_config_refresh_that_lands_during_setup() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (_first, mut first_rx) = start_watch_channel(&harness.service);
        wait_for_initial_watching(&mut first_rx).await;

        let service = Arc::clone(&harness.service);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let starter = std::thread::spawn(move || {
            let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
            set_test_watch_ready_hook(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            let result = service.start_test_watch(request("watch", TestScope::All), move |event| {
                let _ = tx.send(event);
            });
            (result, rx)
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("watch start reached the watcher-ready seam");
        let root = harness._dir.path().join("project");
        let epoch_before = harness.service.lock_state().config_epoch;
        fs::write(root.join(".engine/tests.json"), "{}\n").expect("write test config");
        harness
            .service
            .refresh_config_if_changed(&root)
            .expect("config refresh");
        assert!(harness.service.lock_state().config_epoch > epoch_before);
        release_tx.send(()).expect("release watcher setup");
        let (started, _rx) = starter.join().expect("starter thread");
        let error = started.expect_err("stale watch start must not be accepted");
        assert!(
            matches!(
                &error,
                TestServiceError::InvalidRequest(message)
                    if message.contains("configuration changed")
            ),
            "unexpected watch-start error: {error:?}"
        );
        let state = harness.service.lock_state();
        assert!(state.watches.is_empty());
        assert!(state.watcher.is_none());
        assert_eq!(state.watcher_setups, 0);
    }

    #[tokio::test]
    async fn project_switch_cannot_interleave_watch_acceptance_and_watch_insertion() {
        let harness = harness(
            FakeProvider::new(
                &["test one"],
                vec![result("fake:test1", TestStatus::Passed, None)],
            ),
            PREVIEW_TTL_MS,
        );
        discover(&harness).await;
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
        let service = Arc::clone(&harness.service);
        let starter = std::thread::spawn(move || {
            set_test_hook(move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            service.start_test_watch(request("watch", TestScope::All), move |event| {
                let _ = event_tx.send(event);
            })
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("watch start reached the post-acceptance seam");
        let shutdown_service = Arc::clone(&harness.service);
        let (shutdown_tx, shutdown_rx) = std::sync::mpsc::channel();
        let (shutdown_entered_tx, shutdown_entered_rx) = std::sync::mpsc::channel::<()>();
        let shutdown_thread = std::thread::spawn(move || {
            set_test_hook(move || {
                let _ = shutdown_entered_tx.send(());
            });
            let result = shutdown_service.shutdown();
            let _ = shutdown_tx.send(result);
        });
        let wait_until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < wait_until {
            if shutdown_entered_rx.try_recv().is_ok() {
                panic!("shutdown crossed the accept+insert critical section");
            }
            if shutdown_rx.try_recv().is_ok() {
                panic!("shutdown completed before watch insertion finished");
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        release_tx.send(()).expect("release start seam");
        let started = starter.join().unwrap();
        let shutdown_result = shutdown_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("shutdown completed");
        shutdown_thread.join().unwrap();
        assert!(
            shutdown_result.is_ok(),
            "the switch should reap the accepted watch cleanly"
        );
        let started = started.expect("watch accepted before the shutdown critical section");
        assert_eq!(started.state, TestWatchState::Running);
        let state = harness.service.lock_state();
        assert!(
            state.watches.is_empty(),
            "the watch inserted in the critical section must be stopped and removed"
        );
        assert!(state.runs.is_empty());
        assert_eq!(state.phase, ServicePhase::Down);
        drop(state);
        let mut events = Vec::new();
        while let Ok(event) = event_rx.try_recv() {
            events.push(event);
        }
        assert!(
            events.iter().any(|event| matches!(
                &event.event,
                TestServiceEventKind::Watch {
                    state: TestWatchState::Stopped,
                    ..
                }
            )),
            "an accepted watch must receive Stopped before shutdown clears state: {events:?}"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn discovery_cancel_timeout_reports_a_termination_error() {
        let entered = Arc::new(AtomicBool::new(false));
        let provider = FakeProvider {
            discovery_block_ms: 300,
            discovery_entered: Some(Arc::clone(&entered)),
            ..FakeProvider::new(&["test one"], Vec::new())
        };
        let harness = harness(provider, PREVIEW_TTL_MS);
        let handle = harness.service.start_test_discovery(false).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !entered.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < deadline,
                "discovery did not enter provider"
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        set_test_wait_limit_ms(Some(50));
        let cancel = harness
            .service
            .cancel_test_discovery(&handle)
            .await
            .unwrap();
        set_test_wait_limit_ms(None);
        assert!(cancel.accepted);
        assert!(cancel.job_cancelled);
        assert!(
            cancel
                .termination_error
                .as_deref()
                .is_some_and(|error| error.contains("timed out waiting for test discovery")),
            "{cancel:?}"
        );
        assert!(!cancel.catalog_available);
        assert!(matches!(
            harness.service.wait_test_discovery(&handle).await,
            Err(TestServiceError::DiscoveryCancelled)
        ));
        tokio::time::sleep(Duration::from_millis(350)).await;
    }
}
