//! Normalized test models, process-group runner and provider contract for the
//! Engine Test Explorer (phase 2B).
//!
//! The model, runner and contract are provider-neutral: the Vitest and
//! Cargo adapters ship here, with the CTRF fallback following in a later
//! task. The Engine owns lifecycle, project integration and evidence; this
//! crate defines the contract they share.

#[cfg(not(unix))]
compile_error!("engine-testing currently supports Unix targets only (Linux and macOS)");

pub mod cargo;
pub mod model;
pub mod process;
pub mod provider;
pub mod vitest;

pub use cargo::{
    CargoLibtestParser, CargoNextestParser, CargoProvider, PROVIDER_ID as CARGO_PROVIDER_ID,
    PROVIDER_LABEL as CARGO_PROVIDER_LABEL,
};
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
pub use vitest::{
    PROVIDER_ID as VITEST_PROVIDER_ID, PROVIDER_LABEL as VITEST_PROVIDER_LABEL, VitestProvider,
    VitestReportParser,
};
