//! Provider contract: trait objects for discovery/planning, the command
//! runner abstraction, output parsers and the provider registry.
//!
//! All traits are `Send + Sync` (parsers `Send`) so the Engine Test Service
//! can hold `Arc<dyn TestProvider>` and dispatch concurrent runs. The
//! registry rejects duplicate provider ids and owns root/provider lookup so
//! `TestRunRequest.provider_id` can be validated against the authoritative
//! `root_id`.

use crate::cargo::CargoProvider;
use crate::ctrf::{
    CtrfProvider, parse_ctrf_coverage_summary, parse_ctrf_report_detailed, read_bounded_utf8,
    resolve_ctrf_artifact,
};
use crate::model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestProfile, TestResult,
    TestRoot, TestRunRequest, TestScope,
};
use crate::process::{CancelToken, CommandExit, CommandOutput};
use crate::vitest::{VitestProvider, VitestReportParser};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Upper bound for a run report or coverage artifact read by the collector.
pub(crate) const MAX_TEST_ARTIFACT_BYTES: usize = 16 * 1024 * 1024;
/// Upper bound for provider, config, discovery and collector error text.
pub(crate) const MAX_BOUNDED_TEXT_BYTES: usize = 512 * 1024;

/// Bound untrusted text to `max_bytes`, including the truncation marker.
/// Cutting is UTF-8-safe, and the marker is preserved inside the bound.
pub(crate) fn bound_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let marker = format!("\n{}", crate::process::TRUNCATION_MARKER);
    let budget = max_bytes.saturating_sub(marker.len());
    let mut cut = budget;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{}", &text[..cut], marker)
}

/// Errors surfaced by providers, the registry and the process runner.
#[derive(Debug, Error)]
pub enum TestError {
    #[error("process i/o failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not signal process group: {0}")]
    Signal(String),
    #[error("run cancelled")]
    Cancelled,
    #[error("provider {0} is not registered")]
    UnknownProvider(String),
    #[error("test root {0} is not registered")]
    UnknownRoot(String),
    #[error("provider id {0} is already registered")]
    DuplicateProvider(String),
    #[error("test root {0} is registered by more than one provider")]
    DuplicateRoot(String),
    #[error("test profile {profile_id} is not defined for root {root_id}")]
    UnknownProfile { profile_id: String, root_id: String },
    #[error("test profile {profile_id} for root {root_id} is unsupported: {reason}")]
    ProfileUnsupported {
        profile_id: String,
        root_id: String,
        reason: String,
    },
    #[error("test root {root_id} belongs to provider {expected}, not {requested}")]
    ProviderMismatch {
        root_id: String,
        expected: String,
        requested: String,
    },
    #[error("test scope root {scope_root_id} does not match request root {root_id}")]
    ScopeRootMismatch {
        root_id: String,
        scope_root_id: String,
    },
    #[error("provider {provider} failed: {message}")]
    Provider { provider: String, message: String },
    #[error("test output parse failed: {0}")]
    Parse(String),
}

/// Abstraction over the process runner so providers can execute discovery
/// commands without depending on the concrete spawn implementation.
pub trait CommandRunner: Send + Sync {
    fn capture(
        &self,
        command: &TestCommand,
        cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError>;
}

/// Incremental test-output parser. `feed` returns only results observed in
/// the stream; duplicate/late result reconciliation is the Test Service's
/// job (latest-started run owns item status). `finish` maps the exit code to
/// final run-level results (never a fabricated pass).
pub trait TestOutputParser: std::fmt::Debug + Send {
    fn feed(&mut self, chunk: &str) -> Vec<TestResult>;
    fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError>;
}

/// An exact run plan: argv commands, the streaming parser and expected
/// report paths inside the service-provided report directory.
#[derive(Debug)]
pub struct TestPlan {
    pub commands: Vec<TestCommand>,
    pub parser: Box<dyn TestOutputParser>,
    pub report_paths: Vec<PathBuf>,
    pub coverage_report: Option<PathBuf>,
}

/// Context handed to `TestProvider::plan` for one requested run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestPlanContext {
    pub run_id: String,
    pub project_root: PathBuf,
    pub report_dir: PathBuf,
    pub catalog: TestCatalog,
}

/// A test provider: stable id, label, root detection, discovery and run
/// planning. Implementations must be cheap, offline and thread-safe.
pub trait TestProvider: Send + Sync + std::fmt::Debug {
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError>;
    fn discover(
        &self,
        root: &TestRoot,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError>;
    fn plan(
        &self,
        root: &TestRoot,
        profile: &TestProfile,
        scope: &TestScope,
        context: &TestPlanContext,
    ) -> Result<TestPlan, TestError>;

    /// Whether `TestScope::File` has a documented provider-owned fallback when
    /// no located runnable item matches the file. The Cargo provider resolves
    /// owning targets from its bounded module scan; other providers default to
    /// no fallback so the UI never broadens a file request on their behalf.
    fn file_scope_fallback(&self) -> bool {
        false
    }
}

/// Availability and discovery-tooling metadata for one provider, surfaced to
/// the service and UI instead of hiding provider errors behind an all-or-
/// nothing root listing. `discovery_requires_tooling` comes from the
/// registration descriptor: the built-in CTRF provider is registered with
/// `false`; `register` conservatively defaults custom providers to `true`, and
/// `register_with_discovery_tooling` lets a custom report-only provider opt
/// out without changing the frozen `TestProvider` trait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub provider_id: String,
    pub label: String,
    pub available: bool,
    pub reason: Option<String>,
    pub root_count: u32,
    pub discovery_requires_tooling: bool,
    /// Additive capability: a `File` scope may use the provider's documented
    /// owning-target fallback when no located item matches.
    #[serde(default)]
    pub file_scope_fallback: bool,
}

/// Roots plus the availability of every provider from a `refresh_roots` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootsReport {
    pub roots: Vec<TestRoot>,
    pub providers: Vec<ProviderStatus>,
}

/// One per-root discovery failure; other roots/providers are not dropped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalogError {
    pub provider_id: String,
    pub root_id: Option<String>,
    pub message: String,
}

/// A partial catalog with provider availability and per-root discovery
/// errors. Callers must not translate unavailable providers into "no tests".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestCatalogReport {
    pub catalog: TestCatalog,
    pub providers: Vec<ProviderStatus>,
    pub errors: Vec<TestCatalogError>,
}

#[derive(Debug)]
struct KnownRoot {
    provider_id: String,
    root: TestRoot,
}

/// Registry of providers; reports roots, dispatches discovery/planning and
/// validates the root/provider relationship.
#[derive(Debug, Default)]
pub struct TestProviderRegistry {
    providers: Vec<std::sync::Arc<dyn TestProvider>>,
    roots: BTreeMap<String, KnownRoot>,
    provider_statuses: Vec<ProviderStatus>,
    provider_tooling: BTreeMap<String, bool>,
}

impl TestProviderRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a provider; duplicate ids are rejected. Discovery is
    /// conservatively assumed to require tooling for custom providers.
    pub fn register(
        &mut self,
        provider: std::sync::Arc<dyn TestProvider>,
    ) -> Result<(), TestError> {
        self.register_with_discovery_tooling(provider, true)
    }

    /// Register a provider with an explicit discovery-tooling descriptor.
    /// Built-in report-only providers (CTRF) pass `false`; custom providers
    /// remain tooling-capable unless they opt out through this method. This
    /// keeps the frozen `TestProvider` trait unchanged while avoiding any
    /// provider-id special case.
    pub fn register_with_discovery_tooling(
        &mut self,
        provider: std::sync::Arc<dyn TestProvider>,
        discovery_requires_tooling: bool,
    ) -> Result<(), TestError> {
        let id = provider.id();
        if self.providers.iter().any(|p| p.id() == id) {
            return Err(TestError::DuplicateProvider(id.to_owned()));
        }
        self.provider_tooling
            .insert(id.to_owned(), discovery_requires_tooling);
        self.providers.push(provider);
        Ok(())
    }

    #[must_use]
    pub fn provider_ids(&self) -> Vec<&'static str> {
        self.providers
            .iter()
            .map(|provider| provider.id())
            .collect()
    }

    /// Look up a provider by provider id.
    pub fn provider(&self, provider_id: &str) -> Result<&dyn TestProvider, TestError> {
        self.providers
            .iter()
            .find(|provider| provider.id() == provider_id)
            .map(std::convert::AsRef::as_ref)
            .ok_or_else(|| TestError::UnknownProvider(provider_id.to_owned()))
    }

    /// Collect every provider's roots for `project_root` and remember the
    /// root → provider relationship for later dispatch.
    pub fn roots(&mut self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        self.roots.clear();
        self.provider_statuses.clear();
        let mut all = Vec::new();
        for provider in &self.providers {
            let provider_id = provider.id();
            for root in provider.roots(project_root)? {
                if self.roots.contains_key(&root.id) {
                    return Err(TestError::DuplicateRoot(root.id));
                }
                self.roots.insert(
                    root.id.clone(),
                    KnownRoot {
                        provider_id: provider_id.to_owned(),
                        root: root.clone(),
                    },
                );
                all.push(root);
            }
        }
        Ok(all)
    }

    /// Look up the provider that owns `root_id`.
    pub fn provider_for_root(&self, root_id: &str) -> Result<&dyn TestProvider, TestError> {
        let provider_id = self
            .roots
            .get(root_id)
            .ok_or_else(|| TestError::UnknownRoot(root_id.to_owned()))?
            .provider_id
            .as_str();
        self.provider(provider_id)
    }

    /// Discover the catalog for a known root.
    pub fn discover(
        &self,
        root_id: &str,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let known = self
            .roots
            .get(root_id)
            .ok_or_else(|| TestError::UnknownRoot(root_id.to_owned()))?;
        self.provider(&known.provider_id)?
            .discover(&known.root, runner)
    }

    /// Discover a root's catalog under an explicitly named provider,
    /// validating the root/provider relationship.
    pub fn discover_with_provider(
        &self,
        provider_id: &str,
        root_id: &str,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let known = self
            .roots
            .get(root_id)
            .ok_or_else(|| TestError::UnknownRoot(root_id.to_owned()))?;
        if known.provider_id != provider_id {
            return Err(TestError::ProviderMismatch {
                root_id: root_id.to_owned(),
                expected: known.provider_id.clone(),
                requested: provider_id.to_owned(),
            });
        }
        self.provider(provider_id)?.discover(&known.root, runner)
    }

    /// Dispatch a run request: resolve the authoritative root, validate the
    /// provider relationship, resolve the profile (existence and
    /// supportability) and ask the provider for an exact plan.
    pub fn plan(
        &self,
        request: &TestRunRequest,
        context: &TestPlanContext,
    ) -> Result<TestPlan, TestError> {
        let known = self
            .roots
            .get(&request.root_id)
            .ok_or_else(|| TestError::UnknownRoot(request.root_id.clone()))?;
        if known.provider_id != request.provider_id {
            return Err(TestError::ProviderMismatch {
                root_id: request.root_id.clone(),
                expected: known.provider_id.clone(),
                requested: request.provider_id.clone(),
            });
        }
        if let Some(scope_root_id) = scope_root_id(&request.scope)
            && scope_root_id != request.root_id
        {
            return Err(TestError::ScopeRootMismatch {
                root_id: request.root_id.clone(),
                scope_root_id: scope_root_id.to_owned(),
            });
        }
        let profile = known
            .root
            .profiles
            .iter()
            .find(|profile| profile.id == request.profile_id)
            .ok_or_else(|| TestError::UnknownProfile {
                profile_id: request.profile_id.clone(),
                root_id: request.root_id.clone(),
            })?;
        if !profile.supported {
            return Err(TestError::ProfileUnsupported {
                profile_id: request.profile_id.clone(),
                root_id: request.root_id.clone(),
                reason: profile
                    .reason
                    .clone()
                    .unwrap_or_else(|| "profile is not supported".to_owned()),
            });
        }
        self.provider(&known.provider_id)?
            .plan(&known.root, profile, &request.scope, context)
    }

    /// Clear and rebuild the root table, isolating provider failures: a
    /// failing or duplicate-contributing provider becomes unavailable with a
    /// visible reason while every other provider's roots survive. Success
    /// with zero roots means "available, not detected".
    pub fn refresh_roots(&mut self, project_root: &Path) -> RootsReport {
        self.roots.clear();
        self.provider_statuses.clear();
        let providers: Vec<std::sync::Arc<dyn TestProvider>> = self.providers.clone();
        let mut all_roots = Vec::new();
        for provider in providers {
            let provider_id = provider.id();
            let discovery_requires_tooling = self
                .provider_tooling
                .get(provider_id)
                .copied()
                .unwrap_or(true);
            let file_scope_fallback = provider.file_scope_fallback();
            match provider.roots(project_root) {
                Ok(roots) => match self.stage_provider_roots(provider_id, roots) {
                    Ok(accepted) => {
                        let root_count = u32::try_from(accepted.len()).unwrap_or(u32::MAX);
                        self.provider_statuses.push(ProviderStatus {
                            provider_id: provider_id.to_owned(),
                            label: provider.label().to_owned(),
                            available: true,
                            reason: None,
                            root_count,
                            discovery_requires_tooling,
                            file_scope_fallback,
                        });
                        all_roots.extend(accepted);
                    }
                    Err(message) => {
                        self.provider_statuses.push(ProviderStatus {
                            provider_id: provider_id.to_owned(),
                            label: provider.label().to_owned(),
                            available: false,
                            reason: Some(bound_text(&message, MAX_BOUNDED_TEXT_BYTES)),
                            root_count: 0,
                            discovery_requires_tooling,
                            file_scope_fallback,
                        });
                    }
                },
                Err(error) => {
                    self.provider_statuses.push(ProviderStatus {
                        provider_id: provider_id.to_owned(),
                        label: provider.label().to_owned(),
                        available: false,
                        reason: Some(provider_error_message(error)),
                        root_count: 0,
                        discovery_requires_tooling,
                        file_scope_fallback,
                    });
                }
            }
        }
        RootsReport {
            roots: all_roots,
            providers: self.provider_statuses.clone(),
        }
    }

    fn stage_provider_roots(
        &mut self,
        provider_id: &str,
        roots: Vec<TestRoot>,
    ) -> Result<Vec<TestRoot>, String> {
        let mut seen = BTreeSet::new();
        for root in &roots {
            if root.provider_id != provider_id {
                return Err(format!(
                    "provider {provider_id} returned root '{}' owned by provider '{}'",
                    root.id, root.provider_id
                ));
            }
            if !seen.insert(root.id.clone()) || self.roots.contains_key(&root.id) {
                return Err(format!(
                    "provider {provider_id} returned duplicate test root '{}'",
                    root.id
                ));
            }
        }
        for root in &roots {
            self.roots.insert(
                root.id.clone(),
                KnownRoot {
                    provider_id: provider_id.to_owned(),
                    root: root.clone(),
                },
            );
        }
        Ok(roots)
    }

    /// Discover a partial catalog from the stored roots and provider
    /// statuses. Root fallback items are always present; provider items are
    /// merged by id; per-root discovery failures become `TestCatalogError`s
    /// while other roots and providers survive.
    pub fn discover_catalog(&self, runner: &dyn CommandRunner) -> TestCatalogReport {
        let mut ordered_roots: Vec<(String, TestRoot)> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for status in &self.provider_statuses {
            for (root_id, known) in &self.roots {
                if known.provider_id == status.provider_id && seen.insert(root_id.clone()) {
                    ordered_roots.push((known.provider_id.clone(), known.root.clone()));
                }
            }
        }
        for (root_id, known) in &self.roots {
            if seen.insert(root_id.clone()) {
                ordered_roots.push((known.provider_id.clone(), known.root.clone()));
            }
        }

        let mut catalog = TestCatalog {
            roots: Vec::new(),
            items: Vec::new(),
        };
        let mut errors = Vec::new();
        let mut root_index: BTreeMap<String, usize> = BTreeMap::new();
        let mut item_index: BTreeMap<String, usize> = BTreeMap::new();

        for (_, root) in &ordered_roots {
            root_index.insert(root.id.clone(), catalog.roots.len());
            catalog.roots.push(root.clone());
            let runnable = root.profiles.iter().any(|profile| profile.supported);
            let item = TestItem {
                id: root.id.clone(),
                root_id: root.id.clone(),
                parent_id: None,
                kind: TestItemKind::Root,
                label: root.label.clone(),
                location: None,
                runnable,
            };
            if let Some(index) = item_index.get(&item.id) {
                catalog.items[*index] = item;
            } else {
                item_index.insert(item.id.clone(), catalog.items.len());
                catalog.items.push(item);
            }
        }

        for (provider_id, root) in &ordered_roots {
            let provider = match self.provider(provider_id) {
                Ok(provider) => provider,
                Err(error) => {
                    errors.push(TestCatalogError {
                        provider_id: provider_id.clone(),
                        root_id: Some(root.id.clone()),
                        message: provider_error_message(error),
                    });
                    continue;
                }
            };
            match provider.discover(root, runner) {
                Ok(discovered) => {
                    for discovered_root in discovered.roots {
                        if let Some(index) = root_index.get(&discovered_root.id) {
                            catalog.roots[*index] = discovered_root;
                        } else {
                            let index = catalog.roots.len();
                            root_index.insert(discovered_root.id.clone(), index);
                            catalog.roots.push(discovered_root);
                        }
                    }
                    for item in discovered.items {
                        if let Some(index) = item_index.get(&item.id) {
                            catalog.items[*index] = item;
                        } else {
                            let index = catalog.items.len();
                            item_index.insert(item.id.clone(), index);
                            catalog.items.push(item);
                        }
                    }
                }
                Err(error) => errors.push(TestCatalogError {
                    provider_id: provider_id.clone(),
                    root_id: Some(root.id.clone()),
                    message: provider_error_message(error),
                }),
            }
        }

        TestCatalogReport {
            catalog,
            providers: self.provider_statuses.clone(),
            errors,
        }
    }
}

/// Build the project-scoped registry with the three built-ins in order:
/// Vitest, Cargo, then the project-bound CTRF provider. It only registers
/// providers (empty root table, no `roots()` call) and is infallible.
#[must_use]
pub fn built_in_registry(project_root: &Path) -> TestProviderRegistry {
    let mut registry = TestProviderRegistry::new();
    registry
        .register(std::sync::Arc::new(VitestProvider::new()))
        .expect("built-in provider ids are unique");
    registry
        .register(std::sync::Arc::new(CargoProvider::new()))
        .expect("built-in provider ids are unique");
    registry
        .register_with_discovery_tooling(
            std::sync::Arc::new(CtrfProvider::new(project_root)),
            false,
        )
        .expect("built-in provider ids are unique");
    registry
}

fn provider_error_message(error: TestError) -> String {
    let message = match error {
        TestError::Provider { message, .. } | TestError::Parse(message) => message,
        other => other.to_string(),
    };
    bound_text(&message, MAX_BOUNDED_TEXT_BYTES)
}

/// Opaque pre-run metadata for the report and coverage artifacts. The
/// collector only accepts an artifact whose existence/mtime/size/inode
/// changed after this snapshot and whose mtime is not older than the run
/// start recorded by the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestArtifactSnapshot {
    entries: Vec<ArtifactStamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArtifactStamp {
    path: PathBuf,
    exists: bool,
    modified: Option<SystemTime>,
    len: u64,
    inode: u64,
}

impl ArtifactStamp {
    fn capture(path: &Path) -> Self {
        match fs::metadata(path) {
            Ok(metadata) => Self {
                path: path.to_path_buf(),
                exists: true,
                modified: metadata.modified().ok(),
                len: metadata.len(),
                inode: metadata_inode(&metadata),
            },
            Err(_) => Self {
                path: path.to_path_buf(),
                exists: false,
                modified: None,
                len: 0,
                inode: 0,
            },
        }
    }

    fn from_metadata(path: &Path, metadata: &fs::Metadata) -> Self {
        Self {
            path: path.to_path_buf(),
            exists: true,
            modified: metadata.modified().ok(),
            len: metadata.len(),
            inode: metadata_inode(metadata),
        }
    }

    fn changed_from(&self, previous: &Self) -> bool {
        self.exists != previous.exists
            || self.modified != previous.modified
            || self.len != previous.len
            || self.inode != previous.inode
    }
}

/// Record report/coverage metadata immediately before a run starts. No
/// content is read and no file is created, modified or deleted.
#[must_use]
pub fn snapshot_test_artifacts(
    report_paths: &[PathBuf],
    coverage_report: Option<&Path>,
) -> TestArtifactSnapshot {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for path in report_paths
        .iter()
        .map(PathBuf::as_path)
        .chain(coverage_report)
    {
        if seen.insert(path.to_path_buf()) {
            entries.push(ArtifactStamp::capture(path));
        }
    }
    TestArtifactSnapshot { entries }
}

/// Post-exit artifacts from provider reports. Report-level and coverage-level
/// errors are always separate; coverage never changes a test status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestArtifacts {
    pub results: Vec<TestResult>,
    pub items: Vec<TestItem>,
    pub coverage: Option<TestCoverageSummary>,
    pub result_error: Option<String>,
    pub coverage_error: Option<String>,
}

/// Parse the planned report and coverage artifacts after every command of a
/// run has exited. The caller passes the pre-spawn snapshot and the run start
/// recorded immediately before spawning; a missing, invalid, unchanged or
/// older-than-run-start artifact is an error, never a green result. Unknown
/// provider ids produce empty artifacts (custom providers keep working).
#[allow(clippy::too_many_arguments)]
pub fn collect_test_artifacts(
    provider_id: &str,
    project_root: &Path,
    root_id: &str,
    command_cwd: &Path,
    report_paths: &[PathBuf],
    coverage_report: Option<&Path>,
    snapshot: &TestArtifactSnapshot,
    run_started_at_ms: u64,
) -> TestArtifacts {
    match provider_id {
        crate::vitest::PROVIDER_ID => collect_vitest_artifacts(
            project_root,
            root_id,
            command_cwd,
            report_paths,
            coverage_report,
            snapshot,
            run_started_at_ms,
        ),
        crate::cargo::PROVIDER_ID => {
            collect_cargo_artifacts(project_root, coverage_report, snapshot, run_started_at_ms)
        }
        crate::ctrf::PROVIDER_ID => collect_ctrf_artifacts(
            project_root,
            root_id,
            command_cwd,
            report_paths,
            coverage_report,
            snapshot,
            run_started_at_ms,
        ),
        _ => TestArtifacts::default(),
    }
}

#[allow(clippy::too_many_arguments)]
fn collect_vitest_artifacts(
    project_root: &Path,
    root_id: &str,
    command_cwd: &Path,
    report_paths: &[PathBuf],
    coverage_report: Option<&Path>,
    snapshot: &TestArtifactSnapshot,
    run_started_at_ms: u64,
) -> TestArtifacts {
    let mut results = Vec::new();
    let mut result_errors = Vec::new();
    for path in report_paths {
        match load_fresh_artifact(path, snapshot, run_started_at_ms, None) {
            Ok(json) => match VitestReportParser::parse_json_report(root_id, command_cwd, &json) {
                Ok(parsed) => results.extend(parsed),
                Err(error) => result_errors.push(format!(
                    "{}: {}",
                    artifact_label(project_root, path),
                    provider_error_message(error)
                )),
            },
            Err(message) => {
                result_errors.push(format!("{}: {message}", artifact_label(project_root, path)))
            }
        }
    }
    let (coverage, coverage_error) = match coverage_report {
        Some(path) => match load_fresh_artifact(path, snapshot, run_started_at_ms, None) {
            Ok(json) => match VitestReportParser::parse_coverage_summary(&json) {
                Ok(summary) => (Some(summary), None),
                Err(error) => (
                    None,
                    Some(bound_text_with_error_cap(&format!(
                        "{}: {}",
                        artifact_label(project_root, path),
                        provider_error_message(error)
                    ))),
                ),
            },
            Err(message) => (
                None,
                Some(bound_text_with_error_cap(&format!(
                    "{}: {message}",
                    artifact_label(project_root, path)
                ))),
            ),
        },
        None => (None, None),
    };
    TestArtifacts {
        results,
        items: Vec::new(),
        coverage,
        result_error: join_artifact_errors(result_errors),
        coverage_error,
    }
}

fn collect_cargo_artifacts(
    project_root: &Path,
    coverage_report: Option<&Path>,
    snapshot: &TestArtifactSnapshot,
    run_started_at_ms: u64,
) -> TestArtifacts {
    // Cargo streams its results; report_paths are legacy/ignored coverage
    // paths and only the single coverage_report is parsed here.
    let mut artifacts = TestArtifacts::default();
    if let Some(path) = coverage_report {
        match load_fresh_artifact(path, snapshot, run_started_at_ms, None) {
            Ok(json) => match CargoProvider::parse_coverage_summary(&json) {
                Ok(summary) => artifacts.coverage = Some(summary),
                Err(error) => {
                    artifacts.coverage_error = Some(bound_text_with_error_cap(&format!(
                        "{}: {}",
                        artifact_label(project_root, path),
                        provider_error_message(error)
                    )));
                }
            },
            Err(message) => {
                artifacts.coverage_error = Some(bound_text_with_error_cap(&format!(
                    "{}: {message}",
                    artifact_label(project_root, path)
                )));
            }
        }
    }
    artifacts
}

#[allow(clippy::too_many_arguments)]
fn collect_ctrf_artifacts(
    project_root: &Path,
    root_id: &str,
    command_cwd: &Path,
    report_paths: &[PathBuf],
    coverage_report: Option<&Path>,
    snapshot: &TestArtifactSnapshot,
    run_started_at_ms: u64,
) -> TestArtifacts {
    let mut artifacts = TestArtifacts::default();
    let mut result_errors = Vec::new();
    if report_paths.is_empty() {
        result_errors.push("no CTRF report path was planned".to_owned());
    }
    for path in report_paths {
        match load_fresh_artifact(path, snapshot, run_started_at_ms, Some(project_root)) {
            Ok(json) => {
                match parse_ctrf_report_detailed(root_id, project_root, command_cwd, &json) {
                    Ok((report, timing)) => {
                        if timing.stop_ms < timing.start_ms
                            || timing.start_ms.saturating_add(1000) < run_started_at_ms
                        {
                            result_errors.push(format!(
                                "{}: CTRF report summary is stale",
                                artifact_label(project_root, path)
                            ));
                        } else {
                            artifacts.results.extend(report.results);
                            artifacts.items.extend(report.items);
                            result_errors.extend(report.run_errors);
                        }
                    }
                    Err(error) => result_errors.push(format!(
                        "{}: {}",
                        artifact_label(project_root, path),
                        provider_error_message(error)
                    )),
                }
            }
            Err(message) => {
                result_errors.push(format!("{}: {message}", artifact_label(project_root, path)))
            }
        }
    }
    artifacts.result_error = join_artifact_errors(result_errors);

    if let Some(path) = coverage_report {
        match load_fresh_artifact(path, snapshot, run_started_at_ms, Some(project_root)) {
            Ok(json) => match parse_ctrf_coverage_summary(&json) {
                Ok(summary) => artifacts.coverage = Some(summary),
                Err(error) => {
                    artifacts.coverage_error = Some(bound_text_with_error_cap(&format!(
                        "{}: {}",
                        artifact_label(project_root, path),
                        provider_error_message(error)
                    )));
                }
            },
            Err(message) => {
                artifacts.coverage_error = Some(bound_text_with_error_cap(&format!(
                    "{}: {message}",
                    artifact_label(project_root, path)
                )));
            }
        }
    }
    artifacts
}

fn load_fresh_artifact(
    path: &Path,
    snapshot: &TestArtifactSnapshot,
    run_started_at_ms: u64,
    ctrf_project_root: Option<&Path>,
) -> Result<String, String> {
    let recorded = snapshot
        .entries
        .iter()
        .find(|entry| entry.path == path)
        .ok_or_else(|| "was not recorded in the pre-run artifact snapshot".to_owned())?;
    let read_path = match ctrf_project_root {
        Some(project_root) => {
            resolve_ctrf_artifact(project_root, path)?.ok_or_else(|| "is missing".to_owned())?
        }
        None => path.to_path_buf(),
    };
    let metadata = fs::metadata(&read_path).map_err(|error| artifact_io_error(&error))?;
    if !metadata.is_file() {
        return Err("is not a regular file".to_owned());
    }
    let current = ArtifactStamp::from_metadata(path, &metadata);
    if !current.changed_from(recorded) {
        return Err("was not modified during the run".to_owned());
    }
    let modified = current
        .modified
        .ok_or_else(|| "has no modified time".to_owned())?;
    let run_start = UNIX_EPOCH + Duration::from_millis(run_started_at_ms);
    if modified < run_start {
        return Err("is older than the run start".to_owned());
    }
    read_bounded_utf8(&read_path, MAX_TEST_ARTIFACT_BYTES)
}

fn artifact_io_error(error: &std::io::Error) -> String {
    if error.kind() == std::io::ErrorKind::NotFound {
        "is missing".to_owned()
    } else {
        format!("could not be read: {error}")
    }
}

fn bound_text_with_error_cap(text: &str) -> String {
    bound_text(text, MAX_BOUNDED_TEXT_BYTES)
}

fn artifact_label(project_root: &Path, path: &Path) -> String {
    path.strip_prefix(project_root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn join_artifact_errors(errors: Vec<String>) -> Option<String> {
    if errors.is_empty() {
        None
    } else {
        Some(bound_text_with_error_cap(&errors.join("\n")))
    }
}

fn scope_root_id(scope: &TestScope) -> Option<&str> {
    match scope {
        TestScope::All => None,
        TestScope::File { root_id, .. }
        | TestScope::Items { root_id, .. }
        | TestScope::Failed { root_id, .. } => Some(root_id),
    }
}

#[cfg(unix)]
fn metadata_inode(metadata: &fs::Metadata) -> u64 {
    metadata.ino()
}

#[cfg(not(unix))]
fn metadata_inode(_metadata: &fs::Metadata) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TestItem, TestItemKind, TestProfileKind, TestStatus};
    use crate::process::ProcessRunner;
    use std::ffi::OsString;
    use std::path::Path;
    use std::sync::Arc;

    #[derive(Debug)]
    struct FakeParser {
        fed: Vec<String>,
    }

    impl FakeParser {
        fn new() -> Self {
            Self { fed: Vec::new() }
        }
    }

    impl TestOutputParser for FakeParser {
        fn feed(&mut self, chunk: &str) -> Vec<TestResult> {
            self.fed.push(chunk.to_owned());
            // Return exactly the observed line results; dedup/late handling
            // belongs to the service, not the parser.
            chunk
                .lines()
                .filter_map(|line| {
                    let item_id = line.strip_prefix("pass ")?;
                    Some(TestResult {
                        item_id: item_id.to_owned(),
                        parent_id: None,
                        suite_ids: Vec::new(),
                        status: TestStatus::Passed,
                        duration_ms: Some(1),
                        failure_message: None,
                        expected: None,
                        actual: None,
                        location: None,
                        output: None,
                    })
                })
                .collect()
        }

        fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
            let status = if exit.exit_code == Some(0) {
                TestStatus::Passed
            } else {
                TestStatus::Errored
            };
            Ok(vec![TestResult {
                item_id: "run".to_owned(),
                parent_id: None,
                suite_ids: Vec::new(),
                status,
                duration_ms: None,
                failure_message: None,
                expected: None,
                actual: None,
                location: None,
                output: None,
            }])
        }
    }

    #[derive(Debug)]
    struct FakeProvider {
        fail_roots: bool,
    }

    impl FakeProvider {
        fn new() -> Self {
            Self { fail_roots: false }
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
            if self.fail_roots {
                return Err(TestError::Provider {
                    provider: "fake".to_owned(),
                    message: "toolchain missing".to_owned(),
                });
            }
            Ok(vec![TestRoot {
                id: "fake:root".to_owned(),
                provider_id: "fake".to_owned(),
                label: "Fake root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: vec![
                    TestProfile {
                        id: "run".to_owned(),
                        label: "Run".to_owned(),
                        kind: TestProfileKind::Run,
                        supported: true,
                        reason: None,
                    },
                    TestProfile {
                        id: "coverage".to_owned(),
                        label: "Coverage".to_owned(),
                        kind: TestProfileKind::Coverage,
                        supported: false,
                        reason: Some("no coverage tool installed".to_owned()),
                    },
                ],
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: vec![
                    TestItem {
                        id: "fake:root".to_owned(),
                        root_id: root.id.clone(),
                        parent_id: None,
                        kind: TestItemKind::Root,
                        label: root.label.clone(),
                        location: None,
                        runnable: true,
                    },
                    TestItem {
                        id: "fake:root:test-a".to_owned(),
                        root_id: root.id.clone(),
                        parent_id: Some("fake:root".to_owned()),
                        kind: TestItemKind::Test,
                        label: "test a".to_owned(),
                        location: None,
                        runnable: true,
                    },
                ],
            })
        }

        fn plan(
            &self,
            root: &TestRoot,
            profile: &TestProfile,
            scope: &TestScope,
            context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            let item_ids = match scope {
                TestScope::All => vec!["all".to_owned()],
                TestScope::File { file, .. } => vec![file.to_string_lossy().into_owned()],
                TestScope::Items { item_ids, .. } | TestScope::Failed { item_ids, .. } => {
                    item_ids.clone()
                }
            };
            Ok(TestPlan {
                commands: vec![TestCommand {
                    program: OsString::from("/bin/fake-runner"),
                    args: item_ids
                        .into_iter()
                        .map(|id| OsString::from(format!("{}/{id}", profile.id)))
                        .collect(),
                    cwd: root.cwd.clone(),
                    env: vec![(
                        OsString::from("RUN_ID"),
                        OsString::from(context.run_id.clone()),
                    )],
                }],
                parser: Box::new(FakeParser::new()),
                report_paths: vec![context.report_dir.join("report.json")],
                coverage_report: (profile.kind == TestProfileKind::Coverage)
                    .then(|| context.report_dir.join("coverage.json")),
            })
        }
    }

    #[derive(Debug)]
    struct OtherProvider;

    impl TestProvider for OtherProvider {
        fn id(&self) -> &'static str {
            "other"
        }

        fn label(&self) -> &'static str {
            "Other"
        }

        fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
            Ok(vec![TestRoot {
                id: "other:root".to_owned(),
                provider_id: "other".to_owned(),
                label: "Other root".to_owned(),
                cwd: project_root.to_path_buf(),
                profiles: Vec::new(),
            }])
        }

        fn discover(
            &self,
            root: &TestRoot,
            _runner: &dyn CommandRunner,
        ) -> Result<TestCatalog, TestError> {
            Ok(TestCatalog {
                roots: vec![root.clone()],
                items: Vec::new(),
            })
        }

        fn plan(
            &self,
            _root: &TestRoot,
            _profile: &TestProfile,
            _scope: &TestScope,
            _context: &TestPlanContext,
        ) -> Result<TestPlan, TestError> {
            Err(TestError::Provider {
                provider: "other".to_owned(),
                message: "no plans".to_owned(),
            })
        }
    }

    fn context(project_root: &Path) -> TestPlanContext {
        TestPlanContext {
            run_id: "run-1".to_owned(),
            project_root: project_root.to_path_buf(),
            report_dir: project_root.join(".engine/test-reports/run-1"),
            catalog: TestCatalog {
                roots: Vec::new(),
                items: Vec::new(),
            },
        }
    }

    fn registry_with_fake(project_root: &Path) -> TestProviderRegistry {
        let mut registry = TestProviderRegistry::new();
        registry
            .register(Arc::new(FakeProvider::new()))
            .expect("register fake");
        registry.roots(project_root).expect("roots");
        registry
    }

    #[test]
    fn registry_rejects_duplicate_provider_ids() {
        let mut registry = TestProviderRegistry::new();
        registry
            .register(Arc::new(FakeProvider::new()))
            .expect("first registration");
        let error = registry
            .register(Arc::new(FakeProvider::new()))
            .expect_err("duplicate id rejected");
        assert!(matches!(error, TestError::DuplicateProvider(id) if id == "fake"));
        assert_eq!(registry.provider_ids(), vec!["fake"]);
    }

    #[test]
    fn registry_reports_roots_and_looks_up_by_root_and_provider_id() {
        let dir = std::env::current_dir().expect("current dir");
        let mut registry = TestProviderRegistry::new();
        registry
            .register(Arc::new(FakeProvider::new()))
            .expect("register fake");
        registry
            .register(Arc::new(OtherProvider))
            .expect("register other");
        let roots = registry.roots(&dir).expect("roots");
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].id, "fake:root");
        assert_eq!(roots[0].provider_id, "fake");
        assert_eq!(roots[1].id, "other:root");
        assert_eq!(registry.provider("fake").expect("fake").id(), "fake");
        assert_eq!(
            registry
                .provider_for_root("other:root")
                .expect("other")
                .id(),
            "other"
        );
        let error = registry.provider("missing").expect_err("unknown provider");
        assert!(matches!(error, TestError::UnknownProvider(id) if id == "missing"));
        let error = registry
            .provider_for_root("missing:root")
            .expect_err("unknown root");
        assert!(matches!(error, TestError::UnknownRoot(id) if id == "missing:root"));
    }

    #[test]
    fn registry_surfaces_provider_root_errors() {
        let dir = std::env::current_dir().expect("current dir");
        let mut registry = TestProviderRegistry::new();
        registry
            .register(Arc::new(FakeProvider { fail_roots: true }))
            .expect("register");
        let error = registry.roots(&dir).expect_err("roots fail");
        assert!(
            matches!(&error, TestError::Provider { provider, message } if provider == "fake" && message == "toolchain missing")
        );
    }

    #[test]
    fn registry_dispatches_discovery_for_known_root() {
        let dir = std::env::current_dir().expect("current dir");
        let registry = registry_with_fake(&dir);
        let runner = ProcessRunner::default();
        let catalog = registry
            .discover("fake:root", &runner)
            .expect("discover dispatches");
        assert_eq!(catalog.roots.len(), 1);
        assert_eq!(catalog.roots[0].id, "fake:root");
        assert_eq!(catalog.items.len(), 2);
        assert_eq!(catalog.items[1].id, "fake:root:test-a");

        let error = registry
            .discover("missing:root", &runner)
            .expect_err("unknown root");
        assert!(matches!(error, TestError::UnknownRoot(id) if id == "missing:root"));
    }

    #[test]
    fn registry_validates_provider_relationship_on_discovery() {
        let dir = std::env::current_dir().expect("current dir");
        let registry = registry_with_fake(&dir);
        let runner = ProcessRunner::default();
        let catalog = registry
            .discover_with_provider("fake", "fake:root", &runner)
            .expect("matching provider");
        assert_eq!(catalog.roots[0].provider_id, "fake");
        let error = registry
            .discover_with_provider("other", "fake:root", &runner)
            .expect_err("mismatched provider");
        assert!(matches!(
            &error,
            TestError::ProviderMismatch { root_id, expected, requested }
                if root_id == "fake:root" && expected == "fake" && requested == "other"
        ));
    }

    #[test]
    fn registry_dispatches_plan_with_profile_and_scope_validation() {
        let dir = std::env::current_dir().expect("current dir");
        let registry = registry_with_fake(&dir);
        let plan_context = context(&dir);

        let plan = registry
            .plan(
                &TestRunRequest {
                    provider_id: "fake".to_owned(),
                    root_id: "fake:root".to_owned(),
                    profile_id: "run".to_owned(),
                    scope: TestScope::Items {
                        root_id: "fake:root".to_owned(),
                        item_ids: vec!["fake:root:test-a".to_owned()],
                    },
                },
                &plan_context,
            )
            .expect("plan dispatches");
        assert_eq!(plan.commands.len(), 1);
        assert_eq!(plan.commands[0].program, OsString::from("/bin/fake-runner"));
        assert_eq!(plan.commands[0].cwd, dir);
        assert_eq!(
            plan.report_paths,
            vec![dir.join(".engine/test-reports/run-1/report.json")]
        );
        assert!(plan.coverage_report.is_none());

        let error = registry
            .plan(
                &TestRunRequest {
                    provider_id: "other".to_owned(),
                    root_id: "fake:root".to_owned(),
                    profile_id: "run".to_owned(),
                    scope: TestScope::All,
                },
                &plan_context,
            )
            .expect_err("provider/root mismatch");
        assert!(matches!(
            &error,
            TestError::ProviderMismatch { root_id, expected, requested }
                if root_id == "fake:root" && expected == "fake" && requested == "other"
        ));

        let error = registry
            .plan(
                &TestRunRequest {
                    provider_id: "fake".to_owned(),
                    root_id: "missing:root".to_owned(),
                    profile_id: "run".to_owned(),
                    scope: TestScope::All,
                },
                &plan_context,
            )
            .expect_err("unknown root");
        assert!(matches!(error, TestError::UnknownRoot(id) if id == "missing:root"));

        let error = registry
            .plan(
                &TestRunRequest {
                    provider_id: "fake".to_owned(),
                    root_id: "fake:root".to_owned(),
                    profile_id: "debug".to_owned(),
                    scope: TestScope::All,
                },
                &plan_context,
            )
            .expect_err("unknown profile");
        assert!(matches!(
            &error,
            TestError::UnknownProfile { profile_id, root_id }
                if profile_id == "debug" && root_id == "fake:root"
        ));

        let error = registry
            .plan(
                &TestRunRequest {
                    provider_id: "fake".to_owned(),
                    root_id: "fake:root".to_owned(),
                    profile_id: "coverage".to_owned(),
                    scope: TestScope::All,
                },
                &plan_context,
            )
            .expect_err("unsupported profile");
        assert!(matches!(
            &error,
            TestError::ProfileUnsupported { profile_id, root_id, reason }
                if profile_id == "coverage" && root_id == "fake:root"
                    && reason == "no coverage tool installed"
        ));

        let error = registry
            .plan(
                &TestRunRequest {
                    provider_id: "fake".to_owned(),
                    root_id: "fake:root".to_owned(),
                    profile_id: "run".to_owned(),
                    scope: TestScope::File {
                        root_id: "other:root".to_owned(),
                        file: std::path::Path::new("a.ts").to_path_buf(),
                    },
                },
                &plan_context,
            )
            .expect_err("scope root mismatch");
        assert!(matches!(
            &error,
            TestError::ScopeRootMismatch { root_id, scope_root_id }
                if root_id == "fake:root" && scope_root_id == "other:root"
        ));
    }

    #[test]
    fn parser_feed_returns_observed_results_and_finish_maps_exit() {
        let mut parser = FakeParser::new();
        let first = parser.feed("pass a\n");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].item_id, "a");
        assert_eq!(first[0].status, TestStatus::Passed);

        // Late/duplicate lines are returned as observed; the service
        // reconciles latest-started ownership.
        let late = parser.feed("pass a\npass b\n");
        assert_eq!(late.len(), 2);
        assert_eq!(late[0].item_id, "a");
        assert_eq!(late[1].item_id, "b");

        let results = parser
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish succeeds");
        assert_eq!(results[0].item_id, "run");
        assert_eq!(results[0].status, TestStatus::Passed);

        let results = parser
            .finish(&CommandExit { exit_code: Some(1) })
            .expect("finish succeeds");
        assert_eq!(results[0].status, TestStatus::Errored);

        let results = parser
            .finish(&CommandExit { exit_code: None })
            .expect("finish succeeds");
        assert_eq!(results[0].status, TestStatus::Errored);
    }
}
