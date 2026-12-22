//! Cargo provider: offline workspace/member root detection, exact
//! package-scoped `cargo test --color never --package <pkg> -- --list`
//! discovery (or `cargo nextest list --color never --package <pkg>
//! --message-format json` when nextest is already installed), a bounded
//! Rust source scanner for `#[test]` locations, exact package/target/name
//! run argv and libtest/nextest (`libtest-json`) output parsers.
//!
//! Detection is offline file parsing — never `cargo metadata` network
//! package resolution, never an auto-install of `cargo`, `cargo-nextest`
//! or `cargo-llvm-cov`, and never shell interpolation. `--color never`
//! keeps output free of ANSI escapes regardless of `CARGO_TERM_COLOR`;
//! nextest runs add `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1` so the
//! `--message-format libtest-json` stream is machine-readable. A missing
//! `cargo` produces an explicit unavailable-provider reason (never a
//! panic), a failed `--list` produces a visible provider error (never a
//! green empty catalog), and compile/runner output is retained for
//! run-level errors. Debug is unsupported with a reason in phase 2B; Run
//! and Watch share argv (watch is Engine-managed re-runs); Coverage
//! requires an installed `cargo-llvm-cov` capability.

use crate::model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestScope, TestStatus,
};
use crate::process::{CancelToken, CommandExit};
use crate::provider::{
    CommandRunner, TestError, TestOutputParser, TestPlan, TestPlanContext, TestProvider,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Stable provider id.
pub const PROVIDER_ID: &str = "cargo";
/// Human-readable provider label.
pub const PROVIDER_LABEL: &str = "Cargo";

/// Directories never descended into during root/member/source discovery.
const EXCLUDED_DIRS: [&str; 4] = ["node_modules", "target", ".git", ".engine"];
/// Maximum relative-path depth for member/source walks.
const MAX_WALK_DEPTH: usize = 12;
/// Maximum number of source files the location scanner inspects.
const MAX_SCAN_FILES: usize = 200;
/// Maximum lines scanned per source file.
const MAX_SCAN_LINES: usize = 4_000;
/// Maximum test functions extracted per source file.
const MAX_TESTS_PER_FILE: usize = 200;
/// Source files larger than this are skipped by the location scanner.
const MAX_SCAN_FILE_BYTES: u64 = 512 * 1024;
/// Cargo manifests larger than this are not parsed.
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// Bound for a single retained failure message (512 KiB per the spec).
const MAX_FAILURE_BYTES: usize = 512 * 1024;
/// Bound for the compile-error excerpt carried in a run-level error.
const MAX_COMPILE_ERROR_BYTES: usize = 512 * 1024;

/// The built-in Cargo provider.
#[derive(Debug, Clone, Default)]
pub struct CargoProvider {
    /// Explicit `cargo` program path (tests); `None` probes `PATH`.
    cargo_program: Option<PathBuf>,
    /// Explicit nextest detection: `Some(Some(p))` detected at `p`,
    /// `Some(None)` explicitly absent, `None` probes `PATH`.
    nextest_program: Option<Option<PathBuf>>,
    /// Explicit `cargo-llvm-cov` detection with the same tri-state.
    llvm_cov_program: Option<Option<PathBuf>>,
}

impl CargoProvider {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Pin the `cargo` program path (existence is still checked offline).
    #[must_use]
    pub fn with_cargo_program(mut self, program: impl Into<PathBuf>) -> Self {
        self.cargo_program = Some(program.into());
        self
    }

    /// Pin nextest detection: `Some(path)` = installed, `None` = absent.
    #[must_use]
    pub fn with_nextest_program(mut self, program: Option<PathBuf>) -> Self {
        self.nextest_program = Some(program);
        self
    }

    /// Pin `cargo-llvm-cov` detection: `Some(path)` = installed,
    /// `None` = absent.
    #[must_use]
    pub fn with_llvm_cov_program(mut self, program: Option<PathBuf>) -> Self {
        self.llvm_cov_program = Some(program);
        self
    }

    /// Report one test root per Cargo workspace package (the workspace
    /// root package plus every `[workspace] members` entry, globs expanded,
    /// `exclude` honoured). Detection parses `Cargo.toml` files offline —
    /// never `cargo metadata` network resolution, never an auto-install.
    /// A missing `cargo` tool produces an explicit unavailable-provider
    /// reason, and a directory without `Cargo.toml` reports no roots.
    fn detect_roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        let manifest = project_root.join("Cargo.toml");
        if !manifest.is_file() {
            return Ok(Vec::new()); // Not a Rust project: no roots, no error.
        }
        let cargo = self.resolve_cargo().ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: "cargo toolchain not found (install cargo to enable the Cargo provider)"
                .to_owned(),
        })?;
        let info = parse_manifest(&manifest)?;

        let mut entries: Vec<(PathBuf, String)> = Vec::new();
        if let Some(name) = info.package_name {
            entries.push((project_root.to_path_buf(), name));
        }
        if info.is_workspace {
            let excludes: Vec<String> = info
                .exclude
                .iter()
                .flat_map(|entry| expand_glob(project_root, entry))
                .collect();
            for member in &info.members {
                for relative in expand_glob(project_root, member) {
                    let normalized = normalize_relative(&relative);
                    if excludes.contains(&normalized) {
                        continue;
                    }
                    let dir = project_root.join(&normalized);
                    if dir.join("Cargo.toml").is_file() {
                        let name = parse_manifest(&dir.join("Cargo.toml"))?
                            .package_name
                            .unwrap_or_else(|| basename(&normalized));
                        entries.push((dir, name));
                    }
                }
            }
        }

        let coverage_supported = self.resolve_llvm_cov().is_some();
        let _ = cargo; // Existence gate above; argv is re-derived per call.
        let mut roots: Vec<TestRoot> = entries
            .into_iter()
            .map(|(dir, name)| TestRoot {
                id: root_id(project_root, &dir),
                provider_id: PROVIDER_ID.to_owned(),
                label: name,
                cwd: dir,
                profiles: profiles(coverage_supported),
            })
            .collect();
        roots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(roots)
    }

    fn discover_libtest(
        &self,
        root: &TestRoot,
        runner: &dyn CommandRunner,
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String, String)>, TestError> {
        let program = self.cargo_program_or_resolve()?;
        let package = package_name(&root.cwd)?;
        let output = runner.capture(
            &TestCommand {
                program: program.into(),
                args: vec![
                    OsString::from("test"),
                    OsString::from("--color"),
                    OsString::from("never"),
                    OsString::from("--package"),
                    OsString::from(package.as_str()),
                    OsString::from("--"),
                    OsString::from("--list"),
                ],
                cwd: root.cwd.clone(),
                env: Vec::new(),
            },
            cancel,
        )?;
        if output.exit_code != Some(0) {
            // A failed `--list` (e.g. a compile error) is a visible
            // provider error, never a green empty catalog.
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "cargo test --package {package} -- --list failed (exit {}): {}",
                    exit_detail(output.exit_code),
                    first_effective_line(&output.stderr)
                ),
            });
        }

        // `Executable <kind> <src-path> (...)` lines scope the following
        // `name: test` entries to one target of this package.
        let mut discovered = Vec::new();
        let mut current: Option<(String, String)> = None;
        for line in output.stdout.lines() {
            if let Some((name, kind)) = parse_executable_line(line, &package) {
                current = Some((name, kind));
                continue;
            }
            if let Some(raw_name) = line.strip_suffix(": test") {
                let name = raw_name.trim();
                if !name.is_empty()
                    && let Some((target, kind)) = &current
                {
                    discovered.push((target.clone(), kind.clone(), name.to_owned()));
                }
            }
        }
        Ok(discovered)
    }

    fn discover_nextest(
        &self,
        root: &TestRoot,
        nextest: &Path,
        runner: &dyn CommandRunner,
        cancel: &CancelToken,
    ) -> Result<Vec<(String, String, String)>, TestError> {
        let package = package_name(&root.cwd)?;
        let output = runner.capture(
            &TestCommand {
                program: nextest.to_path_buf().into_os_string(),
                args: vec![
                    OsString::from("nextest"),
                    OsString::from("list"),
                    OsString::from("--color"),
                    OsString::from("never"),
                    OsString::from("--package"),
                    OsString::from(package.as_str()),
                    OsString::from("--message-format"),
                    OsString::from("json"),
                ],
                cwd: root.cwd.clone(),
                env: Vec::new(),
            },
            cancel,
        )?;
        if output.exit_code != Some(0) {
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "cargo nextest list --package {package} --message-format json failed (exit {}): {}",
                    exit_detail(output.exit_code),
                    first_effective_line(&output.stderr)
                ),
            });
        }
        let list: NextestList = serde_json::from_str(&output.stdout)
            .map_err(|error| TestError::Parse(format!("cargo nextest list json: {error}")))?;
        let mut discovered = Vec::new();
        // Current schema: `rust-suites` map keyed by suite id; each suite
        // carries `package-name`, `binary-name`, `kind` and a `testcases`
        // map whose keys are fully-qualified test names.
        for suite in list.rust_suites.values() {
            if suite.kind == "bench" {
                continue; // Benchmarks are not tests.
            }
            let target = if suite.kind == "lib" {
                suite.package_name.clone()
            } else {
                suite.binary_name.clone()
            };
            for name in suite.testcases.keys() {
                discovered.push((target.clone(), suite.kind.clone(), name.clone()));
            }
        }
        Ok(discovered)
    }

    /// Resolve an existing executable on `PATH` (offline; no spawn).
    fn detect_program(name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }

    fn resolve_cargo(&self) -> Option<PathBuf> {
        match &self.cargo_program {
            Some(program) if is_executable_file(program) => Some(program.clone()),
            Some(_) => None,
            None => Self::detect_program("cargo"),
        }
    }

    fn resolve_nextest(&self) -> Option<PathBuf> {
        match &self.nextest_program {
            Some(program) => program.clone(),
            None => Self::detect_program("cargo-nextest"),
        }
    }

    fn resolve_llvm_cov(&self) -> Option<PathBuf> {
        match &self.llvm_cov_program {
            Some(program) => program.clone(),
            None => Self::detect_program("cargo-llvm-cov"),
        }
    }

    /// Resolved `cargo` program or the same explicit unavailable reason.
    fn cargo_program_or_resolve(&self) -> Result<PathBuf, TestError> {
        self.resolve_cargo().ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: "cargo toolchain not found (install cargo to enable the Cargo provider)"
                .to_owned(),
        })
    }

    /// Parse an llvm-cov `--json` export into the bounded basis-point
    /// summary (statements/lines/branches/functions).
    ///
    /// # Errors
    ///
    /// Returns `TestError::Parse` when the JSON is malformed.
    pub fn parse_coverage_summary(json: &str) -> Result<TestCoverageSummary, TestError> {
        let report: LlvmCovReport = serde_json::from_str(json)
            .map_err(|error| TestError::Parse(format!("cargo-llvm-cov json: {error}")))?;
        let mut totals = CoverageTotals::default();
        for data in report.data {
            for value in data.values.values() {
                totals.add(value);
            }
        }
        Ok(totals.summary())
    }
}

impl TestProvider for CargoProvider {
    fn id(&self) -> &'static str {
        PROVIDER_ID
    }

    fn label(&self) -> &'static str {
        PROVIDER_LABEL
    }

    fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        self.detect_roots(project_root)
    }

    /// Discovery never runs test bodies: `-- --list` (or nextest's
    /// machine-readable list) enumerates target/test names, and a bounded
    /// `.rs` scanner attaches `file`/`line` only when the discovered name
    /// matches an attributed function; unknown locations stay `None`.
    fn discover(
        &self,
        root: &TestRoot,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let cancel = CancelToken::new();
        let mut discovered = match self.resolve_nextest() {
            Some(nextest) => self.discover_nextest(root, &nextest, runner, &cancel)?,
            None => self.discover_libtest(root, runner, &cancel)?,
        };

        let locations = scan_test_locations(&root.cwd);
        let mut targets: BTreeMap<String, (String, String)> = BTreeMap::new();
        for (target, kind, _name) in &discovered {
            targets
                .entry(target.clone())
                .or_insert_with(|| (target.clone(), kind.clone()));
        }

        let mut items = vec![TestItem {
            id: root.id.clone(),
            root_id: root.id.clone(),
            parent_id: None,
            kind: TestItemKind::Root,
            label: root.label.clone(),
            location: None,
            runnable: true,
        }];
        for (name, kind) in targets.values() {
            items.push(TestItem {
                id: format!("{}:{name}:{kind}", root.id),
                root_id: root.id.clone(),
                parent_id: Some(root.id.clone()),
                kind: TestItemKind::Suite,
                label: format!("{name}:{kind}"),
                location: None,
                runnable: true,
            });
        }
        // Stable across re-runs: sorted by (target, kind, name).
        discovered.sort();
        for (target, kind, name) in &discovered {
            let location = locations.get(name).map(|(file, line)| TestLocation {
                file: file.clone(),
                line: Some(*line),
                column: None,
            });
            items.push(TestItem {
                id: format!("{}:{target}:{kind}:{name}", root.id),
                root_id: root.id.clone(),
                parent_id: Some(format!("{}:{target}:{kind}", root.id)),
                kind: TestItemKind::Test,
                label: name.clone(),
                location,
                runnable: true,
            });
        }

        Ok(TestCatalog {
            roots: vec![root.clone()],
            items,
        })
    }

    /// Plan exact argv: `cargo test --color never --package <pkg>
    /// [--test <target>] [-- <name> --exact]`, or `cargo nextest run
    /// --color never --message-format libtest-json --package <pkg>
    /// [--test <target>] -E exact(<name>)` with
    /// `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1` when nextest is detected, or
    /// `cargo llvm-cov test ... --json --output-path=<report>` for the
    /// gated Coverage profile. Watch is an Engine-managed re-run of the
    /// Run argv; no snapshot/update flags exist for Cargo.
    fn plan(
        &self,
        root: &TestRoot,
        profile: &TestProfile,
        scope: &TestScope,
        context: &TestPlanContext,
    ) -> Result<TestPlan, TestError> {
        let program = self.cargo_program_or_resolve()?;
        let package = package_name(&root.cwd)?;
        let coverage = profile.kind == TestProfileKind::Coverage;
        let use_nextest = !coverage && self.resolve_nextest().is_some();

        let base: Vec<OsString> = if coverage {
            vec![
                OsString::from("llvm-cov"),
                OsString::from("test"),
                OsString::from("--color"),
                OsString::from("never"),
                OsString::from("--package"),
                OsString::from(package.as_str()),
            ]
        } else if use_nextest {
            vec![
                OsString::from("nextest"),
                OsString::from("run"),
                OsString::from("--color"),
                OsString::from("never"),
                OsString::from("--message-format"),
                OsString::from("libtest-json"),
                OsString::from("--package"),
                OsString::from(package.as_str()),
            ]
        } else {
            vec![
                OsString::from("test"),
                OsString::from("--color"),
                OsString::from("never"),
                OsString::from("--package"),
                OsString::from(package.as_str()),
            ]
        };
        // `--color never` keeps output free of ANSI escapes even when the
        // environment sets `CARGO_TERM_COLOR=always`; libtest-json run
        // output requires the documented experimental env gate.
        let env: Vec<(OsString, OsString)> = if use_nextest {
            vec![(
                OsString::from("NEXTEST_EXPERIMENTAL_LIBTEST_JSON"),
                OsString::from("1"),
            )]
        } else {
            Vec::new()
        };

        // Per-command scope components; argv is composed once so
        // llvm-cov report flags land before the libtest `--` tail.
        let mut specs: Vec<(Option<String>, Option<String>)> = Vec::new();
        match scope {
            TestScope::All => specs.push((None, None)),
            TestScope::File { file, .. } => {
                for target in file_target_ids(root, &context.catalog, file)? {
                    let (name, _kind) = split_target_id(&target, &root.id)?;
                    specs.push((Some(name), None));
                }
            }
            TestScope::Items { item_ids, .. } | TestScope::Failed { item_ids, .. } => {
                for item_id in item_ids {
                    let item = context
                        .catalog
                        .items
                        .iter()
                        .find(|item| item.id == *item_id && item.root_id == root.id)
                        .ok_or_else(|| TestError::Provider {
                            provider: PROVIDER_ID.to_owned(),
                            message: format!("test item {item_id} is not in the catalog"),
                        })?;
                    match item.kind {
                        TestItemKind::Root => specs.push((None, None)),
                        TestItemKind::Suite => {
                            let (name, _kind) = split_target_id(item_id, &root.id)?;
                            specs.push((Some(name), None));
                        }
                        TestItemKind::Test => {
                            let (name, _kind) = split_target_id(item_id, &root.id)?;
                            specs.push((Some(name), Some(item.label.clone())));
                        }
                        TestItemKind::File | TestItemKind::Provider => {
                            return Err(TestError::Provider {
                                provider: PROVIDER_ID.to_owned(),
                                message: format!("test item {item_id} is not runnable"),
                            });
                        }
                    }
                }
            }
        }

        let mut commands = Vec::new();
        let mut report_paths: Vec<PathBuf> = Vec::new();
        for (index, (target, test)) in specs.into_iter().enumerate() {
            let mut args = base.clone();
            if let Some(target) = &target {
                args.extend([OsString::from("--test"), OsString::from(target.clone())]);
            }
            if coverage {
                let path = context
                    .report_dir
                    .join(format!("{}-{index}.json", context.run_id));
                args.extend([
                    OsString::from("--json"),
                    OsString::from(format!("--output-path={}", path.display())),
                ]);
                report_paths.push(path);
            }
            if let Some(test) = &test {
                if use_nextest {
                    args.extend([
                        OsString::from("-E"),
                        OsString::from(format!("exact({test})")),
                    ]);
                } else {
                    args.extend([
                        OsString::from("--"),
                        OsString::from(test.clone()),
                        OsString::from("--exact"),
                    ]);
                }
            }
            commands.push(TestCommand {
                program: program.clone().into(),
                args,
                cwd: root.cwd.clone(),
                env: env.clone(),
            });
        }

        let parser: Box<dyn TestOutputParser> = if use_nextest {
            Box::new(CargoNextestParser::new(root.id.clone(), package))
        } else {
            Box::new(CargoLibtestParser::new(root.id.clone(), package))
        };

        let coverage_report = report_paths.first().cloned();
        Ok(TestPlan {
            commands,
            parser,
            report_paths,
            coverage_report,
        })
    }
}

fn profiles(coverage_supported: bool) -> Vec<TestProfile> {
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
            supported: coverage_supported,
            reason: (!coverage_supported).then(|| {
                "cargo-llvm-cov is not installed (coverage requires the cargo-llvm-cov subcommand)"
                    .to_owned()
            }),
        },
        TestProfile {
            id: "debug".to_owned(),
            label: "Debug".to_owned(),
            kind: TestProfileKind::Debug,
            supported: false,
            reason: Some(
                "no debug adapter (DAP) is configured for the Cargo provider in phase 2B"
                    .to_owned(),
            ),
        },
    ]
}

/// `cargo:<relative-dir>` (or `cargo` for the project root).
fn root_id(project_root: &Path, dir: &Path) -> String {
    let relative = dir
        .strip_prefix(project_root)
        .unwrap_or(dir)
        .to_string_lossy()
        .replace('\\', "/");
    if relative.is_empty() {
        PROVIDER_ID.to_owned()
    } else {
        format!("{PROVIDER_ID}:{relative}")
    }
}

/// `[package] name` from a manifest (offline file parse).
fn package_name(dir: &Path) -> Result<String, TestError> {
    parse_manifest(&dir.join("Cargo.toml"))?
        .package_name
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("Cargo.toml in {} has no [package] name", dir.display()),
        })
}

/// Split `<root_id>:<target>:<name>` test ids (or `<root_id>:<target>`)
/// back into the target's `<name>`/`<kind>` parts.
fn split_target_id(item_id: &str, root_id: &str) -> Result<(String, String), TestError> {
    let suffix = item_id
        .strip_prefix(&format!("{root_id}:"))
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {item_id} does not belong to root {root_id}"),
        })?;
    // Target ids are `<name>:<kind>` (optionally followed by `:<test>`);
    // package/target names never contain `:`.
    let (name, rest) = suffix.split_once(':').ok_or_else(|| TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: format!("test item id {item_id} is missing a :<kind> segment"),
    })?;
    let kind = rest.split(':').next().unwrap_or(rest);
    Ok((name.to_owned(), kind.to_owned()))
}

/// `cargo nextest list` `binary-id` form `name:kind`.
fn split_binary_id(binary_id: &str) -> (String, String) {
    match binary_id.rsplit_once(':') {
        Some((name, kind)) => (name.to_owned(), kind.to_owned()),
        None => (binary_id.to_owned(), "lib".to_owned()),
    }
}

/// Resolve root-relative `file` to the target ids whose discovered tests
/// live in it (locations from the scanner).
fn file_target_ids(
    root: &TestRoot,
    catalog: &TestCatalog,
    file: &Path,
) -> Result<Vec<String>, TestError> {
    let relative = file.to_string_lossy().replace('\\', "/");
    let mut targets: Vec<String> = Vec::new();
    for item in &catalog.items {
        if item.root_id != root.id || item.kind != TestItemKind::Test {
            continue;
        }
        let matches = item
            .location
            .as_ref()
            .is_some_and(|location| location.file.to_string_lossy() == relative);
        if matches
            && let Some(parent) = &item.parent_id
            && !targets.iter().any(|target| target == parent)
        {
            targets.push(parent.clone());
        }
    }
    // Convention fallback: an integration-test file path names its target.
    let normalized = relative.trim_start_matches("./");
    if targets.is_empty()
        && let Some(rest) = normalized.strip_prefix("tests/")
        && let Some(stem) = rest.strip_suffix(".rs")
        && !stem.is_empty()
        && !stem.contains('/')
    {
        targets.push(format!("{stem}:test"));
    }
    if targets.is_empty() {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!(
                "no discovered test target owns file {relative} (test locations may be unknown)"
            ),
        });
    }
    targets.sort();
    Ok(targets)
}

// ---------------------------------------------------------------------------
// Minimal offline Cargo.toml parsing (no TOML dependency, no metadata spawn)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct ManifestInfo {
    package_name: Option<String>,
    is_workspace: bool,
    members: Vec<String>,
    exclude: Vec<String>,
}

fn parse_manifest(path: &Path) -> Result<ManifestInfo, TestError> {
    let metadata = fs::metadata(path).map_err(|error| TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: format!("cannot read {}: {error}", path.display()),
    })?;
    if metadata.len() > MAX_MANIFEST_BYTES {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!(
                "manifest {} exceeds the {} byte parse limit",
                path.display(),
                MAX_MANIFEST_BYTES
            ),
        });
    }
    let text = fs::read_to_string(path).map_err(|error| TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: format!("cannot read {}: {error}", path.display()),
    })?;

    let mut info = ManifestInfo::default();
    let mut section = String::new();
    let mut lines = text.lines();
    while let Some(raw) = lines.next() {
        let line = strip_comment(raw).trim().to_owned();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[[") {
            // Array-of-table sections ([[bin]], [[test]]) are ignored.
            let _ = rest;
            section = String::new();
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            section = rest.strip_suffix(']').unwrap_or(rest).trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match section.as_str() {
            "package" if key == "name" => {
                info.package_name = Some(unquote(value));
            }
            "workspace" if key == "members" => {
                info.is_workspace = true;
                info.members = parse_string_array(value, &mut lines);
            }
            "workspace" if key == "exclude" => {
                info.exclude = parse_string_array(value, &mut lines);
            }
            _ => {}
        }
    }
    Ok(info)
}

fn strip_comment(line: &str) -> &str {
    // Quoted strings never contain `#` in the manifests parsed here
    // (package names and member paths), so a plain scan is sufficient.
    match line.find('#') {
        Some(index) => &line[..index],
        None => line,
    }
}

/// Strip a trailing `//` line comment (naive: quotes are not tracked, but
/// the scanner only inspects attribute/`mod`/`fn` line prefixes).
fn strip_line_comment(line: &str) -> &str {
    match line.find("//") {
        Some(index) => &line[..index],
        None => line,
    }
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
    {
        trimmed[1..trimmed.len() - 1].to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Parse `key = [ "a", "b" ]` including multi-line arrays.
fn parse_string_array(value: &str, lines: &mut std::str::Lines<'_>) -> Vec<String> {
    let mut entries = Vec::new();
    let mut current = value.to_owned();
    loop {
        let closed = current.trim().ends_with(']');
        if closed {
            let inner = current.trim().trim_start_matches('[').trim_end_matches(']');
            for token in inner.split(',') {
                let token = token.trim();
                if !token.is_empty() {
                    entries.push(unquote(token));
                }
            }
            return entries;
        }
        match lines.next() {
            Some(next) => current = format!("{current},{}", next.trim()),
            None => return entries,
        }
    }
}

/// Expand a single `*` path segment against the filesystem (offline).
fn expand_glob(base: &Path, entry: &str) -> Vec<String> {
    let normalized = normalize_relative(entry);
    let segments: Vec<&str> = normalized.split('/').collect();
    let Some(index) = segments.iter().position(|segment| segment.contains('*')) else {
        return vec![normalized];
    };
    let prefix = segments[..index].join("/");
    let suffix = segments[index + 1..].join("/");
    let Ok(read_dir) = fs::read_dir(if prefix.is_empty() {
        base.to_path_buf()
    } else {
        base.join(&prefix)
    }) else {
        return Vec::new();
    };
    let mut expanded = Vec::new();
    for child in read_dir.flatten() {
        let name = child.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || !child.path().is_dir() {
            continue;
        }
        let joined = match (prefix.is_empty(), suffix.is_empty()) {
            (true, true) => name,
            (true, false) => format!("{name}/{suffix}"),
            (false, true) => format!("{prefix}/{name}"),
            (false, false) => format!("{prefix}/{name}/{suffix}"),
        };
        expanded.push(normalize_relative(&joined));
    }
    expanded.sort();
    expanded
}

fn normalize_relative(path: &str) -> String {
    path.trim_start_matches("./")
        .trim_end_matches('/')
        .replace("\\", "/")
}

fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn is_executable_file(path: &Path) -> bool {
    fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Exit description for error details: the numeric code or `signal`.
fn exit_detail(exit_code: Option<i32>) -> String {
    match exit_code {
        Some(code) => code.to_string(),
        None => "signal".to_owned(),
    }
}

/// First non-blank line of captured output (for error details).
fn first_effective_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("(no output)")
        .to_owned()
}

// ---------------------------------------------------------------------------
// Bounded Rust source scanner: `#[test]` / async-test attributes with
// enclosing `mod` paths; never attaches locations to non-test functions.
// ---------------------------------------------------------------------------

/// Scan `*.rs` files under `root` (bounded, excluding generated dirs) and
/// map each attributed function's full module path to `(file, line)`.
fn scan_test_locations(root: &Path) -> BTreeMap<String, (PathBuf, u32)> {
    let mut locations = BTreeMap::new();
    let mut visited = 0usize;
    scan_dir(root, root, 0, &mut visited, &mut locations);
    locations
}

fn scan_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    locations: &mut BTreeMap<String, (PathBuf, u32)>,
) {
    if *visited >= MAX_SCAN_FILES || depth > MAX_WALK_DEPTH {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if *visited >= MAX_SCAN_FILES {
            return;
        }
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        if path.is_dir() && !EXCLUDED_DIRS.contains(&name.as_str()) {
            scan_dir(root, &path, depth + 1, visited, locations);
        } else if name.ends_with(".rs") {
            *visited += 1;
            scan_file(root, &path, locations);
        }
    }
}

fn scan_file(root: &Path, path: &Path, locations: &mut BTreeMap<String, (PathBuf, u32)>) {
    let Ok(metadata) = fs::metadata(path) else {
        return;
    };
    if metadata.len() > MAX_SCAN_FILE_BYTES {
        return;
    }
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let relative = path.strip_prefix(root).unwrap_or(path).to_path_buf();

    let mut brace_depth = 0i32;
    let mut mod_stack: Vec<(String, i32)> = Vec::new();
    let mut pending_attr = false;
    let mut found = 0usize;
    for (index, raw) in text.lines().enumerate() {
        if index >= MAX_SCAN_LINES {
            break;
        }
        let line = strip_line_comment(raw);
        let line_number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        let trimmed = line.trim();

        let after_visibility = trimmed
            .strip_prefix("pub(in ")
            .and_then(|rest| rest.split_once(')').map(|(_, tail)| tail.trim_start()))
            .unwrap_or_else(|| {
                trimmed
                    .strip_prefix("pub(crate) ")
                    .or_else(|| trimmed.strip_prefix("pub(super) "))
                    .or_else(|| trimmed.strip_prefix("pub "))
                    .unwrap_or(trimmed)
            });
        if let Some(rest) = after_visibility.strip_prefix("mod ") {
            let rest = rest.trim();
            if let Some(name) = rest.split_whitespace().next()
                && rest.contains('{')
                && is_ident(name)
            {
                mod_stack.push((name.to_owned(), brace_depth));
            }
            brace_depth +=
                trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
            continue;
        }

        if is_test_attr(trimmed) {
            pending_attr = true;
            continue;
        }

        if trimmed.starts_with("fn ")
            || trimmed.starts_with("pub fn ")
            || trimmed.starts_with("async fn ")
            || trimmed.starts_with("pub async fn ")
            || trimmed.starts_with("unsafe fn ")
            || trimmed.starts_with("pub unsafe fn ")
        {
            if pending_attr && found < MAX_TESTS_PER_FILE {
                let name = fn_name(trimmed);
                if let Some(name) = name {
                    let full = if mod_stack.is_empty() {
                        name
                    } else {
                        let prefix: Vec<&str> = mod_stack.iter().map(|(m, _)| m.as_str()).collect();
                        format!("{}::{name}", prefix.join("::"))
                    };
                    locations
                        .entry(full)
                        .or_insert((relative.clone(), line_number));
                    found += 1;
                }
            }
            pending_attr = false;
        }

        brace_depth += trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
        while let Some((_, entry_depth)) = mod_stack.last() {
            if brace_depth <= *entry_depth {
                mod_stack.pop();
            } else {
                break;
            }
        }
    }
}

fn is_test_attr(trimmed: &str) -> bool {
    // `#[test]`, `#[tokio::test]`, `#[async_std::test]`,
    // `#[tokio::test(flavor = "multi_thread")]`, `#[test_log::test]`.
    let Some(inner) = trimmed
        .strip_prefix("#[")
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return false;
    };
    let attr = inner.split(['(', ' ']).next().unwrap_or("").trim();
    matches!(
        attr,
        "test" | "tokio::test" | "async_std::test" | "smol::test" | "test_log::test"
    )
}

fn is_ident(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|c: char| c.is_numeric())
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn fn_name(trimmed: &str) -> Option<String> {
    let rest = trimmed
        .trim_start_matches("pub ")
        .trim_start_matches("async ")
        .trim_start_matches("unsafe ")
        .trim_start_matches("pub ")
        .strip_prefix("fn ")?
        .trim_start();
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    if name.is_empty() || name.starts_with(|c: char| c.is_numeric()) {
        None
    } else {
        Some(name)
    }
}

// ---------------------------------------------------------------------------
// libtest live parser: `test <name> ... ok|FAILED|ignored` + `failures:`
// blocks; a non-zero exit without observed tests is a run-level error.
// ---------------------------------------------------------------------------

/// Live parser for `cargo test` (libtest) output.
#[derive(Debug)]
pub struct CargoLibtestParser {
    root_id: String,
    package: String,
    line_buffer: String,
    target: Option<(String, String)>,
    saw_tests: bool,
    compile_errors: Vec<String>,
    pending_failed: Vec<TestResult>,
    capturing: Option<usize>,
    captured_lines: Vec<String>,
}

impl CargoLibtestParser {
    #[must_use]
    pub fn new(root_id: String, package: String) -> Self {
        Self {
            root_id,
            package,
            line_buffer: String::new(),
            target: None,
            saw_tests: false,
            compile_errors: Vec::new(),
            pending_failed: Vec::new(),
            capturing: None,
            captured_lines: Vec::new(),
        }
    }

    fn item_id(&self, name: &str) -> String {
        let (target, kind) = self
            .target
            .clone()
            .unwrap_or_else(|| (self.package.clone(), "lib".to_owned()));
        format!("{}:{target}:{kind}:{name}", self.root_id)
    }

    fn parent_id(&self) -> String {
        let (target, kind) = self
            .target
            .clone()
            .unwrap_or_else(|| (self.package.clone(), "lib".to_owned()));
        format!("{}:{target}:{kind}", self.root_id)
    }

    fn handle_line(&mut self, line: &str, results: &mut Vec<TestResult>) {
        let trimmed = line.trim_end();

        if let Some((name, kind)) = parse_executable_line(trimmed, &self.package) {
            self.target = Some((name, kind));
            return;
        }

        // `failures:` section: `---- <name> stdout ----` blocks retain the
        // failure output for the buffered FAILED result. The capture gate
        // precedes the compile-error branch: an `error:` line inside a
        // failure block is the test's own output, not a compile error.
        if let Some(rest) = trimmed.strip_prefix("---- ")
            && let Some(name) = rest.strip_suffix(" stdout ----")
        {
            // Match the buffered FAILED by its discovered test name
            // (the id's `:<target>:<kind>:` prefix never ends with the
            // full module path, so compare the id suffix instead).
            self.capturing = self
                .pending_failed
                .iter()
                .position(|result| result.item_id.ends_with(&format!(":{}", name.trim())));
            self.captured_lines = Vec::new();
            return;
        }
        if self.capturing.is_some() {
            if trimmed == "failures:" || trimmed.starts_with("test result:") {
                self.flush_captured(results);
                return;
            }
            self.captured_lines.push(line.to_owned());
            return;
        }

        // Compile/runner diagnostics (stderr shares the same feed).
        if trimmed.starts_with("error[E") || trimmed.starts_with("error:") {
            if self.compile_errors.iter().map(String::len).sum::<usize>() < MAX_COMPILE_ERROR_BYTES
            {
                self.compile_errors.push(trimmed.to_owned());
            }
            return;
        }

        if let Some(rest) = trimmed.strip_prefix("test ")
            && let Some((name, tail)) = rest.split_once(" ... ")
        {
            let name = name.trim();
            if let Some(status) = tail.strip_prefix("ok") {
                if status.is_empty() {
                    self.saw_tests = true;
                    results.push(TestResult {
                        item_id: self.item_id(name),
                        parent_id: Some(self.parent_id()),
                        suite_ids: Vec::new(),
                        status: TestStatus::Passed,
                        duration_ms: None,
                        failure_message: None,
                        expected: None,
                        actual: None,
                        location: None,
                        output: None,
                    });
                }
                return;
            }
            if let Some(status) = tail.strip_prefix("FAILED") {
                if status.is_empty() {
                    self.saw_tests = true;
                    // Buffer until the `---- name stdout ----` block
                    // supplies the retained failure output.
                    self.pending_failed.push(TestResult {
                        item_id: self.item_id(name),
                        parent_id: Some(self.parent_id()),
                        suite_ids: Vec::new(),
                        status: TestStatus::Failed,
                        duration_ms: None,
                        failure_message: None,
                        expected: None,
                        actual: None,
                        location: None,
                        output: None,
                    });
                }
                return;
            }
            if let Some(status) = tail.strip_prefix("ignored") {
                self.saw_tests = true;
                let message = status
                    .strip_prefix(", ")
                    .map(|message| message.trim().to_owned());
                results.push(TestResult {
                    item_id: self.item_id(name),
                    parent_id: Some(self.parent_id()),
                    suite_ids: Vec::new(),
                    status: TestStatus::Skipped,
                    duration_ms: None,
                    failure_message: None,
                    expected: None,
                    actual: None,
                    location: None,
                    output: message,
                });
            }
        }
    }

    fn flush_captured(&mut self, results: &mut Vec<TestResult>) {
        if let Some(index) = self.capturing.take() {
            let message = join_bounded(&self.captured_lines, MAX_FAILURE_BYTES);
            self.captured_lines.clear();
            if let Some(result) = self.pending_failed.get_mut(index) {
                result.failure_message = Some(message);
                results.push(self.pending_failed.remove(index));
            }
        }
    }
}

impl TestOutputParser for CargoLibtestParser {
    fn feed(&mut self, chunk: &str) -> Vec<TestResult> {
        self.line_buffer.push_str(chunk);
        let mut results = Vec::new();
        while let Some(index) = self.line_buffer.find('\n') {
            let line = self.line_buffer[..index].to_owned();
            self.line_buffer.drain(..=index);
            self.handle_line(&line, &mut results);
        }
        results
    }

    fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
        let mut results = Vec::new();
        if !self.line_buffer.is_empty() {
            let line = std::mem::take(&mut self.line_buffer);
            self.handle_line(&line, &mut results);
        }
        // Flush any captured/pending FAILED results (never a fabricated
        // pass on a crash before the `failures:` section closed).
        if self.capturing.is_some() {
            self.flush_captured(&mut results);
        }
        results.append(&mut self.pending_failed);

        match exit.exit_code {
            Some(0) => Ok(results),
            Some(_code) if self.saw_tests || !results.is_empty() => Ok(results),
            Some(code) => {
                let mut message =
                    format!("cargo test exited with code {code} without reporting any tests");
                if !self.compile_errors.is_empty() {
                    message.push_str(": ");
                    message.push_str(
                        &self
                            .compile_errors
                            .join("\n")
                            .chars()
                            .take(MAX_COMPILE_ERROR_BYTES)
                            .collect::<String>(),
                    );
                }
                results.push(run_result(&TestStatus::Errored, &message));
                Ok(results)
            }
            None => {
                results.push(run_result(
                    &TestStatus::Errored,
                    "cargo test process terminated before reporting results",
                ));
                Ok(results)
            }
        }
    }
}

/// `Executable unittests src/lib.rs (...)` / `Running tests/integration.rs`.
fn parse_executable_line(line: &str, package: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    let rest = trimmed
        .strip_prefix("Executable ")
        .or_else(|| trimmed.strip_prefix("Running "))
        .or_else(|| trimmed.strip_prefix("Doc-tests "))?;
    let mut tokens = rest.split_whitespace();
    let first = tokens.next()?;
    // Two-token form: `<kind-word> <src-path>` (`unittests src/lib.rs`);
    // one-token form: the src path itself carries the directory
    // (`Running tests/integration.rs`).
    let (kind_word, src) = match first {
        "unittests" | "tests" | "benches" | "examples" => (first, tokens.next().unwrap_or("")),
        _ => (path_dir_segment(first)?, first),
    };
    let normalized = src.replace('\\', "/");
    let file_name = normalized.rsplit('/').next().unwrap_or(&normalized);
    let stem = file_name.strip_suffix(".rs").unwrap_or(file_name);
    match kind_word {
        "unittests" => {
            if normalized == "src/lib.rs" {
                Some((package.to_owned(), "lib".to_owned()))
            } else if normalized == "src/main.rs" {
                Some((package.to_owned(), "bin".to_owned()))
            } else if let Some(bin) = normalized
                .strip_prefix("src/bin/")
                .and_then(|b| b.strip_suffix(".rs"))
            {
                Some((bin.to_owned(), "bin".to_owned()))
            } else {
                Some((stem.to_owned(), "lib".to_owned()))
            }
        }
        "tests" => Some((stem.to_owned(), "test".to_owned())),
        "examples" => Some((stem.to_owned(), "example".to_owned())),
        "benches" => Some((stem.to_owned(), "bench".to_owned())),
        _ => Some((stem.to_owned(), kind_word.to_owned())),
    }
}

/// Directory segment of a bare target path (`tests/x.rs` → `tests`);
/// `None` for paths that do not start with a known target directory.
fn path_dir_segment(path: &str) -> Option<&str> {
    match path.split('/').next()? {
        "tests" | "benches" | "examples" => Some(path.split('/').next()?),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// nextest `--format json` line-delimited event parser
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct NextestList {
    #[serde(rename = "rust-suites")]
    rust_suites: BTreeMap<String, NextestSuite>,
}

#[derive(Debug, Deserialize)]
struct NextestSuite {
    #[serde(rename = "package-name")]
    package_name: String,
    #[serde(rename = "binary-name")]
    binary_name: String,
    kind: String,
    #[serde(default)]
    testcases: BTreeMap<String, NextestTestCase>,
}

#[derive(Debug, Deserialize)]
struct NextestTestCase {
    // Part of the documented `testcases` schema; discovery keeps ignored
    // tests in the catalog (run-time skip is reported by the live parser).
    #[serde(default)]
    #[allow(dead_code)]
    ignored: bool,
}

#[derive(Debug, Deserialize)]
struct NextestLibtestEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    suite: Option<String>,
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    exec_time: Option<f64>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    stdout: Option<String>,
}

/// Live parser for `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1 cargo nextest run
/// --message-format libtest-json` (line-delimited libtest JSON events:
/// `type`/`event` `started|ok|failed|ignored`, `name`, `exec_time`,
/// `reason`/`stdout`).
#[derive(Debug)]
pub struct CargoNextestParser {
    root_id: String,
    line_buffer: String,
    saw_tests: bool,
    // Current suite target, updated by `type: "suite"` events; defaults to
    // the planned package's lib binary before the first suite header.
    target: (String, String),
}

impl CargoNextestParser {
    #[must_use]
    pub fn new(root_id: String, package: String) -> Self {
        Self {
            root_id,
            line_buffer: String::new(),
            saw_tests: false,
            target: (package, "lib".to_owned()),
        }
    }

    fn duration_ms(&self, exec_time: Option<f64>) -> Option<u64> {
        exec_time.map(|seconds| (seconds * 1_000.0).round().max(0.0) as u64)
    }

    fn handle_event(&mut self, event: NextestLibtestEvent, results: &mut Vec<TestResult>) {
        match event.kind.as_str() {
            "suite" => {
                // `suite` carries the binary id (`name:kind`, or the bare
                // package name for lib binaries); attribute subsequent
                // test events until the next suite header.
                if let Some(suite) = &event.suite {
                    self.target = split_binary_id(suite);
                }
            }
            "test" => {
                let Some(name) = &event.name else {
                    return;
                };
                let (target, kind) = self.target.clone();
                let item_id = format!("{}:{target}:{kind}:{name}", self.root_id);
                let parent_id = format!("{}:{target}:{kind}", self.root_id);
                match event.event.as_deref() {
                    Some("started") => {
                        self.saw_tests = true;
                    }
                    Some("ok") => {
                        self.saw_tests = true;
                        results.push(TestResult {
                            item_id,
                            parent_id: Some(parent_id),
                            suite_ids: Vec::new(),
                            status: TestStatus::Passed,
                            duration_ms: self.duration_ms(event.exec_time),
                            failure_message: None,
                            expected: None,
                            actual: None,
                            location: None,
                            output: None,
                        });
                    }
                    Some("ignored") => {
                        self.saw_tests = true;
                        results.push(TestResult {
                            item_id,
                            parent_id: Some(parent_id),
                            suite_ids: Vec::new(),
                            status: TestStatus::Skipped,
                            duration_ms: None,
                            failure_message: None,
                            expected: None,
                            actual: None,
                            location: None,
                            output: event.reason.clone(),
                        });
                    }
                    Some("failed") | Some("timeout") | Some("exec-fail") => {
                        self.saw_tests = true;
                        let message = event
                            .stdout
                            .as_ref()
                            .map(|text| text.chars().take(MAX_FAILURE_BYTES).collect())
                            .or_else(|| event.reason.clone());
                        results.push(TestResult {
                            item_id,
                            parent_id: Some(parent_id),
                            suite_ids: Vec::new(),
                            status: TestStatus::Failed,
                            duration_ms: self.duration_ms(event.exec_time),
                            failure_message: message,
                            expected: None,
                            actual: None,
                            location: None,
                            output: None,
                        });
                    }
                    _ => {}
                }
            }
            _ => {} // `result` and unknown event types are inert.
        }
    }
}

impl TestOutputParser for CargoNextestParser {
    fn feed(&mut self, chunk: &str) -> Vec<TestResult> {
        self.line_buffer.push_str(chunk);
        let mut results = Vec::new();
        while let Some(index) = self.line_buffer.find('\n') {
            let line = self.line_buffer[..index].to_owned();
            self.line_buffer.drain(..=index);
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // Tolerant line streaming: malformed lines are skipped; a
            // fully failed run still surfaces via `finish`.
            if let Ok(event) = serde_json::from_str::<NextestLibtestEvent>(line) {
                self.handle_event(event, &mut results);
            }
        }
        results
    }

    fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
        let results = Vec::new();
        match exit.exit_code {
            Some(0) => Ok(results),
            Some(_code) if self.saw_tests => Ok(results),
            Some(code) => Ok(vec![run_result(
                &TestStatus::Errored,
                &format!("cargo nextest exited with code {code} without reporting any tests"),
            )]),
            None => Ok(vec![run_result(
                &TestStatus::Errored,
                "cargo nextest process terminated before reporting results",
            )]),
        }
    }
}

// ---------------------------------------------------------------------------
// Coverage summary (cargo-llvm-cov `--json` export: llvm-cov format)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct LlvmCovReport {
    data: Vec<LlvmCovData>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovData {
    values: BTreeMap<String, LlvmCovFile>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovFile {
    #[serde(default)]
    regions: LlvmCovAggregated<LlvmCovRegion>,
    #[serde(default)]
    lines: LlvmCovLines,
    #[serde(default)]
    branches: LlvmCovBranches,
    #[serde(default)]
    functions: LlvmCovFunctions,
}

#[derive(Debug, Default, Deserialize)]
struct LlvmCovAggregated<T> {
    #[serde(default)]
    regions: Vec<T>,
}

/// Region: `[lineStart, colStart, lineEnd, colEnd, executionCount, isCode, kind]`.
type LlvmCovRegion = Vec<u64>;

#[derive(Debug, Default, Deserialize)]
struct LlvmCovLines {
    #[serde(default)]
    line: BTreeMap<String, LlvmCovLine>,
}

#[derive(Debug, Deserialize)]
struct LlvmCovLine {
    #[serde(default)]
    count: u64,
}

#[derive(Debug, Default, Deserialize)]
struct LlvmCovBranches {
    #[serde(default)]
    expansions: Vec<Vec<u64>>,
}

#[derive(Debug, Default, Deserialize)]
struct LlvmCovFunctions {
    #[serde(default)]
    regions: BTreeMap<String, Vec<LlvmCovRegion>>,
}

#[derive(Debug, Default)]
struct CoverageTotals {
    statements_total: u64,
    statements_covered: u64,
    lines_total: u64,
    lines_covered: u64,
    branches_total: u64,
    branches_covered: u64,
    functions_total: u64,
    functions_covered: u64,
}

impl CoverageTotals {
    fn add(&mut self, file: &LlvmCovFile) {
        for region in &file.regions.regions {
            let is_code = region.get(5).copied().unwrap_or(1) == 1;
            if !is_code {
                continue;
            }
            self.statements_total += 1;
            if region.get(4).copied().unwrap_or(0) > 0 {
                self.statements_covered += 1;
            }
        }
        for line in file.lines.line.values() {
            self.lines_total += 1;
            if line.count > 0 {
                self.lines_covered += 1;
            }
        }
        for expansion in &file.branches.expansions {
            self.branches_total += 1;
            if expansion.last().copied().unwrap_or(0) > 0 {
                self.branches_covered += 1;
            }
        }
        for regions in file.functions.regions.values() {
            self.functions_total += 1;
            if regions
                .iter()
                .any(|region| region.get(4).copied().unwrap_or(0) > 0)
            {
                self.functions_covered += 1;
            }
        }
    }

    fn summary(self) -> TestCoverageSummary {
        TestCoverageSummary {
            statements_bps: basis_points(self.statements_covered, self.statements_total),
            lines_bps: basis_points(self.lines_covered, self.lines_total),
            branches_bps: basis_points(self.branches_covered, self.branches_total),
            functions_bps: basis_points(self.functions_covered, self.functions_total),
        }
    }
}

fn basis_points(covered: u64, total: u64) -> Option<u32> {
    if total == 0 {
        return None;
    }
    u32::try_from(covered * 10_000 / total).ok()
}

fn run_result(status: &TestStatus, message: &str) -> TestResult {
    TestResult {
        item_id: "run".to_owned(),
        parent_id: None,
        suite_ids: Vec::new(),
        status: *status,
        duration_ms: None,
        failure_message: Some(message.to_owned()),
        expected: None,
        actual: None,
        location: None,
        output: None,
    }
}

/// Join captured lines with the retained 512 KiB failure budget.
fn join_bounded(lines: &[String], max_bytes: usize) -> String {
    let mut joined = String::new();
    for line in lines {
        let cost = line.len() + usize::from(!joined.is_empty());
        if joined.len() + cost > max_bytes {
            joined.push_str(crate::process::TRUNCATION_MARKER);
            break;
        }
        if !joined.is_empty() {
            joined.push('\n');
        }
        joined.push_str(line);
    }
    joined
}
