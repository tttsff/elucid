//! Normalized test models, process-group runner and provider contract for the
//! Engine Test Explorer (phase 2B).
//!
//! The model, runner and contract are provider-neutral: the Vitest, Cargo and
//! generic CTRF adapters ship here, plus the registry/availability and
//! post-exit artifact collector the Engine service consumes. The Engine owns
//! lifecycle, project integration and evidence; this crate defines the
//! contract they share.

#[cfg(not(unix))]
compile_error!("engine-testing currently supports Unix targets only (Linux and macOS)");

pub mod cargo;
pub mod ctrf;
pub mod model;
pub mod process;
pub mod provider;
pub mod vitest;

pub use cargo::{
    CargoLibtestParser, CargoNextestParser, CargoProvider, PROVIDER_ID as CARGO_PROVIDER_ID,
    PROVIDER_LABEL as CARGO_PROVIDER_LABEL,
};
pub use ctrf::{
    CTRF_REPORT_DIR, CtrfProvider, CtrfReport, PROVIDER_ID as CTRF_PROVIDER_ID,
    PROVIDER_LABEL as CTRF_PROVIDER_LABEL, parse_ctrf_coverage_summary, parse_ctrf_report,
};
pub use model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestRunRequest, TestRunSummary, TestScope,
    TestStatus,
};
pub use process::{
    CancelToken, CommandExit, CommandOutput, DEFAULT_GRACE, DEFAULT_OUTPUT_LIMIT, ProcessHandle,
    ProcessOutcome, ProcessReport, ProcessRunner, ProcessStream, StreamCallbacks, StreamReadError,
    TRUNCATION_MARKER,
};
pub use provider::{
    CommandRunner, ProviderStatus, RootsReport, TestArtifactSnapshot, TestArtifacts,
    TestCatalogError, TestCatalogReport, TestError, TestOutputParser, TestPlan, TestPlanContext,
    TestProvider, TestProviderRegistry, built_in_registry, collect_test_artifacts,
    snapshot_test_artifacts,
};
pub use vitest::{
    PROVIDER_ID as VITEST_PROVIDER_ID, PROVIDER_LABEL as VITEST_PROVIDER_LABEL, VitestProvider,
    VitestReportParser,
};
