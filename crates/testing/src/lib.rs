//! Normalized test models, process-group runner and provider contract for the
//! Engine Test Explorer (phase 2B).
//!
//! The crate is provider-neutral: Vitest, Cargo and CTRF adapters live in
//! later tasks. The Engine owns lifecycle, project integration and evidence;
//! this crate defines the contract they share.

#[cfg(not(unix))]
compile_error!("engine-testing currently supports Unix targets only (Linux and macOS)");

pub mod model;
pub mod process;
pub mod provider;

pub use model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestRunRequest, TestRunSummary, TestScope,
    TestStatus,
};
pub use process::{
    CancelToken, CommandExit, CommandOutput, DEFAULT_GRACE, DEFAULT_OUTPUT_LIMIT, ProcessHandle,
    ProcessRunner, StreamCallbacks, TRUNCATION_MARKER,
};
pub use provider::{
    CommandRunner, TestError, TestOutputParser, TestPlan, TestPlanContext, TestProvider,
    TestProviderRegistry,
};
