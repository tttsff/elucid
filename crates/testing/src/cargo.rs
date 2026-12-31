//! Cargo provider: offline workspace/member root detection, exact
//! package-scoped discovery (`cargo test --color never --package <pkg>
//! -- --list`, or `cargo nextest list --color never --package <pkg>
//! --message-format json` when nextest is already installed), target/kind
//! identity from the package manifest plus conventional target discovery,
//! a bounded Rust source scanner for project-relative `#[test]` locations
//! (inline/out-of-line modules), target-kind-aware exact run argv, and
//! libtest / nextest (`libtest-json-plus` v0.1) output parsers.
//!
//! Detection is offline file parsing — never `cargo metadata` network
//! package resolution, never an auto-install of `cargo`, `cargo-nextest`
//! or `cargo-llvm-cov`, and never shell interpolation. `--color never`
//! keeps output free of ANSI escapes regardless of `CARGO_TERM_COLOR`;
//! nextest runs add `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1` and pin
//! `--message-format libtest-json-plus --message-format-version 0.1` so
//! target identity and test names are machine-readable. A missing `cargo`
//! produces an explicit unavailable-provider reason (never a panic), a
//! failed `--list` produces a visible provider error (never a green empty
//! catalog), and compile/runner output is retained for run-level errors.
//! Debug is unsupported with a reason in phase 2B; Run and Watch share
//! argv (watch is Engine-managed re-runs); Coverage requires an installed
//! `cargo-llvm-cov` capability.
//!
//! Task 5 owns selection/scope completeness: the parsers report protocol
//! facts and never claim that a planned selection ran. In particular,
//! nextest 0.9.x emits no result event for an ignored test unless the same
//! suite also has a finished test, so `started` alone is never turned into
//! a fabricated `Skipped` result. A successful libtest run with zero test
//! lines is a legitimate empty package/selection and remains empty; a
//! successful nextest run with no structured protocol event is a protocol
//! error because the provider explicitly requested machine-readable output.

use crate::model::{
    TestCatalog, TestCommand, TestCoverageSummary, TestItem, TestItemKind, TestLocation,
    TestProfile, TestProfileKind, TestResult, TestRoot, TestScope, TestStatus,
};
use crate::process::{CancelToken, CommandExit};
use crate::provider::{
    CommandRunner, TestError, TestOutputParser, TestPlan, TestPlanContext, TestProvider,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsString;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

/// Stable provider id.
pub const PROVIDER_ID: &str = "cargo";
/// Human-readable provider label.
pub const PROVIDER_LABEL: &str = "Cargo";

/// Maximum module depth followed by the source scanner.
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
/// Bound for protocol-error details retained by a parser.
const MAX_PROTOCOL_ERRORS: usize = 8;

/// Cargo target kinds after normalization. `proc-macro` libraries are
/// normalized to `lib` so ids are stable whether discovery used libtest or
/// nextest; Cargo selects them with `--lib` in both cases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TargetKind {
    Lib,
    Test,
    Bin,
    Example,
    Bench,
}

impl TargetKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Lib => "lib",
            Self::Test => "test",
            Self::Bin => "bin",
            Self::Example => "example",
            Self::Bench => "bench",
        }
    }

    fn from_kind_str(value: &str) -> Option<Self> {
        match value {
            "lib" => Some(Self::Lib),
            "test" => Some(Self::Test),
            "bin" => Some(Self::Bin),
            "example" => Some(Self::Example),
            "bench" => Some(Self::Bench),
            _ => None,
        }
    }

    /// nextest's `RustTestBinaryKind` serialization (`proc-macro` is a
    /// library unit-test binary and maps to the provider's canonical `lib`).
    fn from_nextest(value: &str) -> Option<Self> {
        match value {
            "lib" | "proc-macro" => Some(Self::Lib),
            "test" => Some(Self::Test),
            "bin" => Some(Self::Bin),
            "example" => Some(Self::Example),
            "bench" => Some(Self::Bench),
            _ => None,
        }
    }
}

/// One Cargo target as discovered from the package manifest / conventional
/// source layout. `source` is package-relative (or absolute when the
/// manifest names an absolute path).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CargoTarget {
    name: String,
    kind: TargetKind,
    source: PathBuf,
}

/// Canonical target selector used in run argv.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TargetSelector {
    name: String,
    kind: TargetKind,
}

#[derive(Debug, Clone, Default)]
struct PackageModel {
    package: String,
    targets: Vec<CargoTarget>,
}

impl PackageModel {
    fn target_for_source(&self, source: &Path) -> Option<&CargoTarget> {
        let normalized = normalize_relative(&path_to_forward(source));
        self.targets.iter().find(|target| {
            let target_source = path_to_forward(&target.source);
            normalize_relative(&target_source) == normalized
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct DiscoveredTest {
    target: String,
    kind: String,
    name: String,
}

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
    /// root package plus every explicit `members` entry and every path
    /// dependency that Cargo automatically promotes to a member, globs
    /// expanded, recursive path dependencies followed, `exclude` honoured
    /// including subtree exclusions). Detection parses `Cargo.toml` files
    /// offline — never `cargo metadata` network resolution, never an
    /// auto-install. A missing `cargo` tool produces an explicit
    /// unavailable-provider reason, and a directory without `Cargo.toml`
    /// reports no roots.
    fn detect_roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        let manifest = project_root.join("Cargo.toml");
        if !manifest.is_file() {
            return Ok(Vec::new()); // Not a Rust project: no roots, no error.
        }
        self.resolve_cargo().ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: "cargo toolchain not found (install cargo to enable the Cargo provider)"
                .to_owned(),
        })?;
        let project_root = lexical_normalize(project_root);
        let root_info = parse_manifest(&manifest)?;
        let excludes = expanded_excludes(&project_root, &root_info.exclude);
        let mut members: BTreeMap<String, String> = BTreeMap::new();
        let mut queue: Vec<(String, PathBuf)> = Vec::new();

        if let Some(name) = &root_info.package_name {
            insert_root_candidate(
                &mut members,
                &mut queue,
                String::new(),
                project_root.clone(),
                name.clone(),
            );
        }
        if root_info.is_workspace {
            for member in &root_info.members {
                // Cargo applies `exclude` to glob-matched/automatic members,
                // but a literal `members` entry still wins over `exclude`.
                let glob_member = member.contains(['*', '?', '[']);
                for relative in expand_glob(&project_root, member) {
                    let relative = normalize_relative(&relative);
                    if relative.is_empty()
                        || escapes_project(&relative)
                        || (glob_member && is_excluded(&relative, &excludes))
                    {
                        continue;
                    }
                    let dir = project_root.join(&relative);
                    if dir.join("Cargo.toml").is_file() {
                        let name = parse_manifest(&dir.join("Cargo.toml"))?
                            .package_name
                            .unwrap_or_else(|| basename(&relative));
                        insert_root_candidate(&mut members, &mut queue, relative, dir, name);
                    }
                }
            }
            // Cargo automatically makes path dependencies residing in the
            // workspace directory members, recursively; path dependencies of
            // any known member count as well. `[workspace.dependencies]`
            // paths inherited with `workspace = true` are resolved relative
            // to the workspace root.
            let workspace_deps = root_info.workspace_dependency_paths.clone();
            let mut index = 0;
            while index < queue.len() {
                let (_, dir) = queue[index].clone();
                index += 1;
                let info = parse_manifest(&dir.join("Cargo.toml"))?;
                let mut dep_paths: Vec<(String, bool)> = info
                    .dependency_paths
                    .iter()
                    .map(|path| (path.clone(), false))
                    .collect();
                for name in &info.workspace_dependency_names {
                    if let Some(path) = workspace_deps.get(name) {
                        dep_paths.push((path.clone(), true));
                    }
                }
                for (path, workspace_relative) in dep_paths {
                    let base = if workspace_relative {
                        &project_root
                    } else {
                        &dir
                    };
                    let Some(relative) = resolve_project_relative(&project_root, base, &path)
                    else {
                        continue;
                    };
                    let relative = normalize_relative(&relative);
                    if relative.is_empty()
                        || escapes_project(&relative)
                        || is_excluded(&relative, &excludes)
                    {
                        continue;
                    }
                    let dep_dir = project_root.join(&relative);
                    if !dep_dir.join("Cargo.toml").is_file() || members.contains_key(&relative) {
                        continue;
                    }
                    let name = parse_manifest(&dep_dir.join("Cargo.toml"))?
                        .package_name
                        .unwrap_or_else(|| basename(&relative));
                    insert_root_candidate(&mut members, &mut queue, relative, dep_dir, name);
                }
            }
        }

        let coverage_supported = self.resolve_llvm_cov().is_some();
        let mut roots: Vec<TestRoot> = members
            .into_iter()
            .map(|(relative, label)| {
                let dir = if relative.is_empty() {
                    project_root.clone()
                } else {
                    project_root.join(relative)
                };
                TestRoot {
                    id: root_id(&project_root, &dir),
                    provider_id: PROVIDER_ID.to_owned(),
                    label,
                    cwd: dir,
                    profiles: profiles(coverage_supported),
                }
            })
            .collect();
        roots.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(roots)
    }

    fn discover_libtest(
        &self,
        root: &TestRoot,
        model: &PackageModel,
        runner: &dyn CommandRunner,
        cancel: &CancelToken,
    ) -> Result<Vec<DiscoveredTest>, TestError> {
        let program = self.cargo_program_or_resolve()?;
        let package = model.package.as_str();
        let output = runner.capture(
            &TestCommand {
                program: program.into(),
                args: vec![
                    OsString::from("test"),
                    OsString::from("--color"),
                    OsString::from("never"),
                    OsString::from("--package"),
                    OsString::from(package),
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
                    error_excerpt(&output.stderr)
                ),
            });
        }
        if output.truncated {
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "cargo test --package {package} -- --list output was truncated before the test list was complete; cannot enumerate tests safely"
                ),
            });
        }
        parse_libtest_list(&output.stdout, &output.stderr, model)
    }

    fn discover_nextest(
        &self,
        root: &TestRoot,
        model: &PackageModel,
        nextest: &Path,
        runner: &dyn CommandRunner,
        cancel: &CancelToken,
    ) -> Result<Vec<DiscoveredTest>, TestError> {
        let package = model.package.as_str();
        let output = runner.capture(
            &TestCommand {
                program: nextest.to_path_buf().into_os_string(),
                args: vec![
                    OsString::from("nextest"),
                    OsString::from("list"),
                    OsString::from("--color"),
                    OsString::from("never"),
                    OsString::from("--package"),
                    OsString::from(package),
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
                    error_excerpt(&output.stderr)
                ),
            });
        }
        if output.truncated {
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "cargo nextest list --package {package} --message-format json output was truncated; cannot enumerate tests safely"
                ),
            });
        }
        let list: NextestList = serde_json::from_str(&output.stdout)
            .map_err(|error| TestError::Parse(format!("cargo nextest list json: {error}")))?;
        let mut discovered = Vec::new();
        // Current schema: `rust-suites` keyed by binary id; each suite
        // carries `package-name`, `binary-name`, `kind` and a `testcases`
        // map whose keys are fully-qualified test names. The suite key and
        // `binary-id` are nextest's binary ids, not this provider's catalog
        // id grammar; target identity comes from `kind` plus the fields
        // below so a `proc-macro` library normalizes to `lib` and the lib
        // target is named after the package.
        for suite in list.rust_suites.values() {
            let Some(kind) = TargetKind::from_nextest(&suite.kind) else {
                return Err(TestError::Provider {
                    provider: PROVIDER_ID.to_owned(),
                    message: format!(
                        "cargo nextest list reported unsupported target kind {:?} (package {})",
                        suite.kind, suite.package_name
                    ),
                });
            };
            if kind == TargetKind::Bench {
                continue; // Benchmarks are not tests in this provider.
            }
            let target = if kind == TargetKind::Lib {
                model.package.clone()
            } else {
                suite.binary_name.clone()
            };
            for name in suite.testcases.keys() {
                discovered.push(DiscoveredTest {
                    target: target.clone(),
                    kind: kind.as_str().to_owned(),
                    name: name.clone(),
                });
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

    fn file_scope_fallback(&self) -> bool {
        true
    }

    fn roots(&self, project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        self.detect_roots(project_root)
    }

    /// Discovery never runs test bodies: `-- --list` (or nextest's
    /// machine-readable list) enumerates target/test names, and a bounded
    /// `.rs` scanner attaches project-relative `file`/`line` only when the
    /// discovered target+name matches an attributed function; unknown
    /// locations stay `None`. Suites are keyed by target name **and** kind,
    /// so a package with a lib and a bin/integration target of the same
    /// name keeps both suites and every test parent resolves.
    fn discover(
        &self,
        root: &TestRoot,
        runner: &dyn CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        let cancel = CancelToken::new();
        let model = package_model(&root.cwd)?;
        let mut discovered = match self.resolve_nextest() {
            Some(nextest) => self.discover_nextest(root, &model, &nextest, runner, &cancel)?,
            None => self.discover_libtest(root, &model, runner, &cancel)?,
        };

        let project_root = project_root_for(root);
        let scan = scan_package_targets(&project_root, &root.cwd, &model);
        let mut suites: BTreeSet<(String, String)> = BTreeSet::new();
        for test in &discovered {
            suites.insert((test.target.clone(), test.kind.clone()));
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
        for (name, kind) in &suites {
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
        for test in &discovered {
            let location = scan
                .locations
                .get(&(test.target.clone(), test.kind.clone()))
                .and_then(|target| target.get(&test.name))
                .map(|(file, line)| TestLocation {
                    file: file.clone(),
                    line: Some(*line),
                    column: None,
                });
            items.push(TestItem {
                id: format!("{}:{}:{}:{}", root.id, test.target, test.kind, test.name),
                root_id: root.id.clone(),
                parent_id: Some(format!("{}:{}:{}", root.id, test.target, test.kind)),
                kind: TestItemKind::Test,
                label: test.name.clone(),
                location,
                runnable: true,
            });
        }

        Ok(TestCatalog {
            roots: vec![root.clone()],
            items,
        })
    }

    /// Plan exact argv with the target's **kind** selector (`--lib`,
    /// `--test`, `--bin`, `--example`, `--bench`) for both libtest and
    /// nextest. Nextest runs use `--message-format libtest-json-plus
    /// --message-format-version 0.1` with the experimental env gate and the
    /// valid filterset `-E test(=name)`; libtest runs use `-- name --exact`.
    /// Targetless scopes (`All` and the root item) run every test binary in
    /// the package and add `--no-fail-fast` so a failing binary does not stop
    /// later ones; selected target/test scopes keep their exact argv. Coverage
    /// stays on `cargo llvm-cov test` and libtest parsing. A multi-command
    /// coverage scope is rejected visibly because the contract exposes one
    /// coverage report path; single-command coverage keeps the report. Watch
    /// is an Engine-managed re-run of the Run argv; no snapshot/update flags
    /// exist for Cargo.
    fn plan(
        &self,
        root: &TestRoot,
        profile: &TestProfile,
        scope: &TestScope,
        context: &TestPlanContext,
    ) -> Result<TestPlan, TestError> {
        let program = self.cargo_program_or_resolve()?;
        let model = package_model(&root.cwd)?;
        let package = model.package.clone();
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
                OsString::from("libtest-json-plus"),
                OsString::from("--message-format-version"),
                OsString::from("0.1"),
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
        // environment sets `CARGO_TERM_COLOR=always`; the structured nextest
        // output requires the documented experimental env gate.
        let env: Vec<(OsString, OsString)> = if use_nextest {
            vec![(
                OsString::from("NEXTEST_EXPERIMENTAL_LIBTEST_JSON"),
                OsString::from("1"),
            )]
        } else {
            Vec::new()
        };

        let specs = plan_specs(root, scope, &model, context)?;
        if coverage && specs.len() > 1 {
            return Err(TestError::Provider {
                provider: PROVIDER_ID.to_owned(),
                message: format!(
                    "cargo-llvm-cov coverage with {} selected commands is not supported by the Cargo provider (one run exposes one coverage report); select one target/test at a time",
                    specs.len()
                ),
            });
        }

        let mut commands = Vec::new();
        let mut report_paths: Vec<PathBuf> = Vec::new();
        for (index, spec) in specs.into_iter().enumerate() {
            let mut args = base.clone();
            if let Some(target) = &spec.target {
                append_target_selector(&mut args, target);
            } else {
                // A targetless scope (All or the root item) runs every test
                // binary in the package. Cargo's default fail-fast stops
                // after the first failing binary, so ask libtest/nextest/
                // cargo-llvm-cov to attempt all discovered tests. Selected
                // target/test scopes keep their exact single-binary argv.
                args.push(OsString::from("--no-fail-fast"));
            }
            if coverage {
                let path = context
                    .report_dir
                    .join(format!("{}-{index}.json", context.run_id));
                let mut output_arg = OsString::from("--output-path=");
                output_arg.push(path.as_os_str());
                args.extend([OsString::from("--json"), output_arg]);
                report_paths.push(path);
            }
            if let Some(test) = &spec.test {
                if use_nextest {
                    args.extend([
                        OsString::from("-E"),
                        OsString::from(format!("test(={})", escape_nextest_filter_name(test))),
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
            Box::new(
                CargoNextestParser::new(root.id.clone(), package).with_catalog(&context.catalog),
            )
        } else {
            Box::new(
                CargoLibtestParser::for_package(root.id.clone(), package, &root.cwd)
                    .with_catalog(&context.catalog),
            )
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

/// Project root inferred from the root id (`cargo:<relative>`), falling
/// back to the root cwd for the project-root root. Locations are stored
/// project-relative as required by the normalized model.
fn project_root_for(root: &TestRoot) -> PathBuf {
    if let Some(relative) = root.id.strip_prefix("cargo:") {
        let depth = Path::new(relative)
            .components()
            .filter(|component| matches!(component, Component::Normal(_)))
            .count();
        if let Some(ancestor) = root.cwd.ancestors().nth(depth) {
            return lexical_normalize(ancestor);
        }
    }
    lexical_normalize(&root.cwd)
}

/// Lexically normalize a path without touching the filesystem.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::Normal(part) => out.push(part),
            Component::RootDir => out.push(Path::new("/")),
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn path_to_forward(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn normalize_relative(path: &str) -> String {
    let replaced = path.trim().replace('\\', "/");
    let absolute = replaced.starts_with('/');
    let mut parts = Vec::new();
    for part in replaced.split('/') {
        match part {
            "" | "." => {}
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

fn escapes_project(relative: &str) -> bool {
    relative == ".." || relative.starts_with("../") || relative.starts_with('/')
}

/// Resolve a path written relative to `base` (or absolute) into a
/// project-relative normalized string, rejecting paths that escape the
/// project root.
fn resolve_project_relative(project_root: &Path, base: &Path, relative: &str) -> Option<String> {
    let joined = if Path::new(relative).is_absolute() {
        PathBuf::from(relative)
    } else {
        base.join(relative)
    };
    let absolute = lexical_normalize(&joined);
    let root = lexical_normalize(project_root);
    absolute.strip_prefix(&root).ok().map(path_to_forward)
}

fn insert_root_candidate(
    members: &mut BTreeMap<String, String>,
    queue: &mut Vec<(String, PathBuf)>,
    relative: String,
    dir: PathBuf,
    label: String,
) {
    if members.contains_key(&relative) {
        return;
    }
    members.insert(relative.clone(), label);
    queue.push((relative, dir));
}

fn expanded_excludes(project_root: &Path, entries: &[String]) -> Vec<String> {
    let mut excludes = Vec::new();
    for entry in entries {
        let normalized = normalize_relative(entry);
        if normalized.is_empty() {
            continue;
        }
        if normalized.contains(['*', '?', '[']) {
            for candidate in expand_glob(project_root, &normalized) {
                excludes.push(normalize_relative(&candidate));
            }
        } else {
            excludes.push(normalized);
        }
    }
    excludes.sort();
    excludes.dedup();
    excludes
}

fn is_excluded(candidate: &str, excludes: &[String]) -> bool {
    excludes
        .iter()
        .any(|excluded| candidate == excluded || candidate.starts_with(&format!("{excluded}/")))
}

// ---------------------------------------------------------------------------
// Minimal offline Cargo.toml parsing (no TOML dependency, no metadata spawn)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExplicitKind {
    Bin,
    Test,
    Example,
    Bench,
}

impl ExplicitKind {
    fn from_word(word: &str) -> Option<Self> {
        match word {
            "bin" => Some(Self::Bin),
            "test" => Some(Self::Test),
            "example" => Some(Self::Example),
            "bench" => Some(Self::Bench),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ExplicitTarget {
    name: Option<String>,
    path: Option<String>,
}

#[derive(Debug, Clone)]
enum ManifestSection {
    Other,
    Package,
    Workspace,
    WorkspaceDependencies,
    Lib,
    TargetArray,
    DepMap { workspace: bool },
    DepFields { workspace: bool, dep: String },
}

#[derive(Debug, Clone)]
struct ManifestInfo {
    package_name: Option<String>,
    is_workspace: bool,
    members: Vec<String>,
    exclude: Vec<String>,
    autobins: bool,
    autoexamples: bool,
    autotests: bool,
    autobenches: bool,
    lib: Option<ExplicitTarget>,
    bins: Vec<ExplicitTarget>,
    tests: Vec<ExplicitTarget>,
    examples: Vec<ExplicitTarget>,
    benches: Vec<ExplicitTarget>,
    dependency_paths: Vec<String>,
    workspace_dependency_names: Vec<String>,
    workspace_dependency_paths: BTreeMap<String, String>,
}

impl Default for ManifestInfo {
    fn default() -> Self {
        Self {
            package_name: None,
            is_workspace: false,
            members: Vec::new(),
            exclude: Vec::new(),
            autobins: true,
            autoexamples: true,
            autotests: true,
            autobenches: true,
            lib: None,
            bins: Vec::new(),
            tests: Vec::new(),
            examples: Vec::new(),
            benches: Vec::new(),
            dependency_paths: Vec::new(),
            workspace_dependency_names: Vec::new(),
            workspace_dependency_paths: BTreeMap::new(),
        }
    }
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
    let mut section = ManifestSection::Other;
    let mut explicit: Option<(ExplicitKind, ExplicitTarget)> = None;
    let mut lines = text.lines();
    while let Some(raw) = lines.next() {
        let line = strip_toml_comment(raw).trim().to_owned();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[[") {
            finalize_explicit(&mut info, explicit.take());
            let name = rest.trim_end_matches(']').trim();
            if let Some(kind) = ExplicitKind::from_word(name) {
                explicit = Some((kind, ExplicitTarget::default()));
                section = ManifestSection::TargetArray;
            } else {
                section = ManifestSection::Other;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            finalize_explicit(&mut info, explicit.take());
            let name = rest.strip_suffix(']').unwrap_or(rest).trim();
            section = manifest_section(name, &mut info);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if let Some((_, target)) = explicit.as_mut() {
            match key {
                "name" => target.name = Some(unquote(value)),
                "path" => target.path = Some(unquote(value)),
                _ => {}
            }
            continue;
        }
        match &section {
            ManifestSection::Package => match key {
                "name" => info.package_name = Some(unquote(value)),
                "autobins" => info.autobins = parse_bool(value),
                "autoexamples" => info.autoexamples = parse_bool(value),
                "autotests" => info.autotests = parse_bool(value),
                "autobenches" => info.autobenches = parse_bool(value),
                _ => {}
            },
            ManifestSection::Workspace => match key {
                "members" => info.members = parse_string_array(value, &mut lines),
                "exclude" => info.exclude = parse_string_array(value, &mut lines),
                _ => {}
            },
            ManifestSection::Lib => {
                let target = info.lib.get_or_insert_with(ExplicitTarget::default);
                match key {
                    "name" => target.name = Some(unquote(value)),
                    "path" => target.path = Some(unquote(value)),
                    _ => {}
                }
            }
            ManifestSection::TargetArray => {}
            ManifestSection::DepMap { workspace } => {
                if value.starts_with('{') {
                    let fields = parse_inline_table(value);
                    let mut dep_path = None;
                    let mut inherited = false;
                    for (field, field_value) in fields {
                        if field == "path" {
                            dep_path = Some(unquote(&field_value));
                        } else if field == "workspace" && parse_bool(&field_value) {
                            inherited = true;
                        }
                    }
                    if let Some(dep_path) = dep_path {
                        record_dependency_path(&mut info, *workspace, key, &dep_path);
                    }
                    if inherited && !*workspace {
                        info.workspace_dependency_names.push(key.to_owned());
                    }
                }
            }
            ManifestSection::DepFields { workspace, dep } => match key {
                "path" => {
                    record_dependency_path(&mut info, *workspace, dep, &unquote(value));
                }
                "workspace" if parse_bool(value) && !*workspace => {
                    info.workspace_dependency_names.push(dep.clone());
                }
                _ => {}
            },
            ManifestSection::WorkspaceDependencies => {
                if value.starts_with('{') {
                    for (field, field_value) in parse_inline_table(value) {
                        if field == "path" {
                            info.workspace_dependency_paths
                                .insert(key.to_owned(), unquote(&field_value));
                        }
                    }
                }
            }
            ManifestSection::Other => {}
        }
    }
    finalize_explicit(&mut info, explicit);
    Ok(info)
}

fn manifest_section(name: &str, info: &mut ManifestInfo) -> ManifestSection {
    if name == "workspace"
        || name == "workspace.dependencies"
        || name.starts_with("workspace.dependencies.")
    {
        info.is_workspace = true;
    }
    match name {
        "package" => ManifestSection::Package,
        "workspace" => ManifestSection::Workspace,
        "workspace.dependencies" => ManifestSection::WorkspaceDependencies,
        "lib" => {
            info.lib.get_or_insert_with(ExplicitTarget::default);
            ManifestSection::Lib
        }
        other => classify_dependency_section(other).unwrap_or(ManifestSection::Other),
    }
}

fn classify_dependency_section(section: &str) -> Option<ManifestSection> {
    if matches!(
        section,
        "dependencies" | "dev-dependencies" | "build-dependencies"
    ) {
        return Some(ManifestSection::DepMap { workspace: false });
    }
    for prefix in ["dependencies.", "dev-dependencies.", "build-dependencies."] {
        if let Some(dep) = section.strip_prefix(prefix)
            && !dep.is_empty()
        {
            return Some(ManifestSection::DepFields {
                workspace: false,
                dep: dep.to_owned(),
            });
        }
    }
    if let Some(dep) = section.strip_prefix("workspace.dependencies.")
        && !dep.is_empty()
    {
        return Some(ManifestSection::DepFields {
            workspace: true,
            dep: dep.to_owned(),
        });
    }
    if section.starts_with("target.") {
        for segment in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let needle = format!(".{segment}");
            if let Some(position) = section.rfind(&needle) {
                let after = &section[position + needle.len()..];
                if after.is_empty() {
                    return Some(ManifestSection::DepMap { workspace: false });
                }
                if let Some(dep) = after.strip_prefix('.')
                    && !dep.is_empty()
                {
                    return Some(ManifestSection::DepFields {
                        workspace: false,
                        dep: dep.to_owned(),
                    });
                }
            }
        }
    }
    None
}

fn record_dependency_path(info: &mut ManifestInfo, workspace: bool, dep: &str, path: &str) {
    if workspace {
        info.workspace_dependency_paths
            .insert(dep.to_owned(), path.to_owned());
    } else {
        info.dependency_paths.push(path.to_owned());
    }
}

fn finalize_explicit(info: &mut ManifestInfo, explicit: Option<(ExplicitKind, ExplicitTarget)>) {
    let Some((kind, target)) = explicit else {
        return;
    };
    match kind {
        ExplicitKind::Bin => info.bins.push(target),
        ExplicitKind::Test => info.tests.push(target),
        ExplicitKind::Example => info.examples.push(target),
        ExplicitKind::Bench => info.benches.push(target),
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escape = false;
    for (index, ch) in line.char_indices() {
        if let Some(active) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' && active == '"' {
                escape = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '#' => return &line[..index],
            _ => {}
        }
    }
    line
}

fn parse_bool(value: &str) -> bool {
    value.trim() == "true"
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

fn array_complete(text: &str) -> bool {
    let mut depth = 0i32;
    let mut saw_open = false;
    let mut quote: Option<char> = None;
    let mut escape = false;
    for ch in text.chars() {
        if let Some(active) = quote {
            if escape {
                escape = false;
            } else if ch == '\\' && active == '"' {
                escape = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '[' => {
                depth += 1;
                saw_open = true;
            }
            ']' => depth -= 1,
            _ => {}
        }
    }
    saw_open && depth <= 0
}

fn extract_quoted_strings(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '"' || ch == '\'' {
            let quote = ch;
            index += 1;
            let mut value = String::new();
            while index < chars.len() {
                let current = chars[index];
                if current == '\\' && quote == '"' && index + 1 < chars.len() {
                    value.push(chars[index + 1]);
                    index += 2;
                    continue;
                }
                if current == quote {
                    index += 1;
                    break;
                }
                value.push(current);
                index += 1;
            }
            out.push(value);
        } else {
            index += 1;
        }
    }
    out
}

/// Parse `key = [ "a", "b" ]` including multi-line arrays and comments.
fn parse_string_array(value: &str, lines: &mut std::str::Lines<'_>) -> Vec<String> {
    let mut text = value.to_owned();
    while !array_complete(&text) {
        match lines.next() {
            Some(next) => {
                text.push(' ');
                text.push_str(strip_toml_comment(next).trim());
            }
            None => break,
        }
    }
    extract_quoted_strings(&text)
}

fn split_top_level(text: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0i32;
    let mut escape = false;
    for ch in text.chars() {
        if let Some(active) = quote {
            current.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' && active == '"' {
                escape = true;
            } else if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            '[' | '{' | '(' => {
                depth += 1;
                current.push(ch);
            }
            ']' | '}' | ')' => {
                depth -= 1;
                current.push(ch);
            }
            other if other == separator && depth == 0 => {
                parts.push(std::mem::take(&mut current));
            }
            other => current.push(other),
        }
    }
    parts.push(current);
    parts
}

fn parse_inline_table(value: &str) -> Vec<(String, String)> {
    let inner = value
        .trim()
        .strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .unwrap_or(value);
    let mut fields = Vec::new();
    for field in split_top_level(inner, ',') {
        let Some((key, field_value)) = field.split_once('=') else {
            continue;
        };
        fields.push((key.trim().to_owned(), field_value.trim().to_owned()));
    }
    fields
}

// ---------------------------------------------------------------------------
// Target model from the manifest + conventional Cargo source layout
// ---------------------------------------------------------------------------

fn path_key(path: &Path) -> String {
    normalize_relative(&path_to_forward(path))
}

fn normalize_target_path(dir: &Path, raw: &str) -> PathBuf {
    let raw_path = Path::new(raw);
    if raw_path.is_absolute() {
        let absolute = lexical_normalize(raw_path);
        if let Ok(relative) = absolute.strip_prefix(lexical_normalize(dir)) {
            return relative.to_path_buf();
        }
        return absolute;
    }
    let normalized = normalize_relative(raw);
    if normalized.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(normalized)
    }
}

fn infer_target_name(package: &str, kind: TargetKind, raw_path: &str) -> String {
    let normalized = normalize_relative(raw_path);
    if kind == TargetKind::Bin {
        if normalized == "src/main.rs" {
            return package.to_owned();
        }
        if let Some(rest) = normalized.strip_prefix("src/bin/") {
            if let Some(name) = rest.strip_suffix("/main.rs")
                && !name.is_empty()
            {
                return name.rsplit('/').next().unwrap_or(name).to_owned();
            }
            if let Some(stem) = rest.strip_suffix(".rs") {
                return stem.to_owned();
            }
        }
    }
    if let Some(name) = normalized.strip_suffix("/main.rs")
        && let Some(last) = name.rsplit('/').next()
        && !last.is_empty()
    {
        return last.to_owned();
    }
    let file = normalized.rsplit('/').next().unwrap_or(&normalized);
    file.strip_suffix(".rs").unwrap_or(file).to_owned()
}

fn explicit_target_name_and_source(
    dir: &Path,
    package: &str,
    kind: TargetKind,
    entry: &ExplicitTarget,
) -> Option<(String, PathBuf)> {
    if let Some(raw_path) = &entry.path {
        let name = entry
            .name
            .clone()
            .unwrap_or_else(|| infer_target_name(package, kind, raw_path));
        return Some((name, normalize_target_path(dir, raw_path)));
    }
    let name = entry.name.clone()?;
    let candidates: Vec<String> = match kind {
        TargetKind::Bin => {
            let mut candidates = Vec::new();
            if name == package {
                candidates.push("src/main.rs".to_owned());
            }
            candidates.push(format!("src/bin/{name}.rs"));
            candidates.push(format!("src/bin/{name}/main.rs"));
            candidates
        }
        TargetKind::Test => vec![format!("tests/{name}.rs"), format!("tests/{name}/main.rs")],
        TargetKind::Example => vec![
            format!("examples/{name}.rs"),
            format!("examples/{name}/main.rs"),
        ],
        TargetKind::Bench => vec![
            format!("benches/{name}.rs"),
            format!("benches/{name}/main.rs"),
        ],
        TargetKind::Lib => vec!["src/lib.rs".to_owned()],
    };
    for candidate in candidates {
        if dir.join(&candidate).is_file() {
            return Some((name, normalize_target_path(dir, &candidate)));
        }
    }
    None
}

fn add_explicit_targets(
    dir: &Path,
    package: &str,
    kind: TargetKind,
    entries: &[ExplicitTarget],
    targets: &mut BTreeMap<(String, TargetKind), PathBuf>,
    explicit_paths: &mut BTreeMap<TargetKind, BTreeSet<String>>,
    explicit_names: &mut BTreeSet<(String, TargetKind)>,
) {
    for entry in entries {
        let Some((name, source)) = explicit_target_name_and_source(dir, package, kind, entry)
        else {
            continue;
        };
        explicit_paths
            .entry(kind)
            .or_default()
            .insert(path_key(&source));
        explicit_names.insert((name.clone(), kind));
        targets.insert((name, kind), source);
    }
}

fn auto_target_files(dir: &Path, package: &str, kind: TargetKind) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    match kind {
        TargetKind::Lib => {}
        TargetKind::Bin => {
            if dir.join("src/main.rs").is_file() {
                found.push((package.to_owned(), PathBuf::from("src/main.rs")));
            }
            collect_target_files(&dir.join("src/bin"), &mut found);
        }
        TargetKind::Test => collect_target_files(&dir.join("tests"), &mut found),
        TargetKind::Example => collect_target_files(&dir.join("examples"), &mut found),
        TargetKind::Bench => collect_target_files(&dir.join("benches"), &mut found),
    }
    found.sort();
    found
}

fn collect_target_files(base: &Path, found: &mut Vec<(String, PathBuf)>) {
    let Ok(read_dir) = fs::read_dir(base) else {
        return;
    };
    let mut entries: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_file() {
            if let Some(stem) = name.strip_suffix(".rs")
                && !stem.is_empty()
            {
                found.push((stem.to_owned(), path));
            }
        } else if path.is_dir() && path.join("main.rs").is_file() {
            found.push((name.to_owned(), path.join("main.rs")));
        }
    }
}

fn add_auto_targets(
    dir: &Path,
    package: &str,
    kind: TargetKind,
    targets: &mut BTreeMap<(String, TargetKind), PathBuf>,
    explicit_paths: &BTreeMap<TargetKind, BTreeSet<String>>,
    explicit_names: &BTreeSet<(String, TargetKind)>,
) {
    for (name, source) in auto_target_files(dir, package, kind) {
        let source = normalize_target_path(dir, &path_to_forward(&source));
        let key = (name.clone(), kind);
        if explicit_names.contains(&key) || targets.contains_key(&key) {
            continue;
        }
        if explicit_paths
            .get(&kind)
            .is_some_and(|paths| paths.contains(&path_key(&source)))
        {
            continue;
        }
        targets.insert(key, source);
    }
}

fn package_model(dir: &Path) -> Result<PackageModel, TestError> {
    let info = parse_manifest(&dir.join("Cargo.toml"))?;
    let package = info
        .package_name
        .clone()
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("Cargo.toml in {} has no [package] name", dir.display()),
        })?;
    let mut targets: BTreeMap<(String, TargetKind), PathBuf> = BTreeMap::new();
    let mut explicit_paths: BTreeMap<TargetKind, BTreeSet<String>> = BTreeMap::new();
    let mut explicit_names: BTreeSet<(String, TargetKind)> = BTreeSet::new();

    if let Some(lib) = &info.lib {
        let raw = lib.path.clone().unwrap_or_else(|| "src/lib.rs".to_owned());
        let source = normalize_target_path(dir, &raw);
        explicit_paths
            .entry(TargetKind::Lib)
            .or_default()
            .insert(path_key(&source));
        explicit_names.insert((package.clone(), TargetKind::Lib));
        targets.insert((package.clone(), TargetKind::Lib), source);
    } else if dir.join("src/lib.rs").is_file() {
        targets.insert(
            (package.clone(), TargetKind::Lib),
            PathBuf::from("src/lib.rs"),
        );
    }

    add_explicit_targets(
        dir,
        &package,
        TargetKind::Bin,
        &info.bins,
        &mut targets,
        &mut explicit_paths,
        &mut explicit_names,
    );
    add_explicit_targets(
        dir,
        &package,
        TargetKind::Test,
        &info.tests,
        &mut targets,
        &mut explicit_paths,
        &mut explicit_names,
    );
    add_explicit_targets(
        dir,
        &package,
        TargetKind::Example,
        &info.examples,
        &mut targets,
        &mut explicit_paths,
        &mut explicit_names,
    );
    add_explicit_targets(
        dir,
        &package,
        TargetKind::Bench,
        &info.benches,
        &mut targets,
        &mut explicit_paths,
        &mut explicit_names,
    );

    if info.autobins {
        add_auto_targets(
            dir,
            &package,
            TargetKind::Bin,
            &mut targets,
            &explicit_paths,
            &explicit_names,
        );
    }
    if info.autotests {
        add_auto_targets(
            dir,
            &package,
            TargetKind::Test,
            &mut targets,
            &explicit_paths,
            &explicit_names,
        );
    }
    if info.autoexamples {
        add_auto_targets(
            dir,
            &package,
            TargetKind::Example,
            &mut targets,
            &explicit_paths,
            &explicit_names,
        );
    }
    if info.autobenches {
        add_auto_targets(
            dir,
            &package,
            TargetKind::Bench,
            &mut targets,
            &explicit_paths,
            &explicit_names,
        );
    }

    let mut list: Vec<CargoTarget> = targets
        .into_iter()
        .map(|((name, kind), source)| CargoTarget { name, kind, source })
        .collect();
    list.sort();
    Ok(PackageModel {
        package,
        targets: list,
    })
}

// ---------------------------------------------------------------------------
// Cargo glob expansion (members/exclude): `*`, `?`, `[...]`, multi-segment
// ---------------------------------------------------------------------------

fn expand_glob(base: &Path, entry: &str) -> Vec<String> {
    let normalized = normalize_relative(entry);
    if normalized.is_empty() {
        return Vec::new();
    }
    let segments: Vec<&str> = normalized
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let mut current: Vec<String> = vec![String::new()];
    for segment in segments {
        let mut next = Vec::new();
        for prefix in &current {
            if segment.contains(['*', '?', '[']) {
                let dir = if prefix.is_empty() {
                    base.to_path_buf()
                } else {
                    base.join(prefix)
                };
                let Ok(read_dir) = fs::read_dir(&dir) else {
                    continue;
                };
                for child in read_dir.flatten() {
                    if !child.path().is_dir() {
                        continue;
                    }
                    let name = child.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') && !segment.starts_with('.') {
                        continue;
                    }
                    if glob_match(segment, &name) {
                        next.push(if prefix.is_empty() {
                            name
                        } else {
                            format!("{prefix}/{name}")
                        });
                    }
                }
            } else {
                next.push(if prefix.is_empty() {
                    (*segment).to_owned()
                } else {
                    format!("{prefix}/{segment}")
                });
            }
        }
        next.sort();
        next.dedup();
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    fn matches(pattern: &[char], text: &[char]) -> bool {
        if pattern.is_empty() {
            return text.is_empty();
        }
        match pattern[0] {
            '*' => {
                if matches(&pattern[1..], text) {
                    return true;
                }
                !text.is_empty() && matches(pattern, &text[1..])
            }
            '?' => !text.is_empty() && matches(&pattern[1..], &text[1..]),
            '[' => {
                if let Some((consumed, matched)) =
                    match_bracket(&pattern[1..], text.first().copied())
                {
                    if text.is_empty() || !matched {
                        return false;
                    }
                    matches(&pattern[1 + consumed..], &text[1..])
                } else {
                    !text.is_empty() && text[0] == '[' && matches(&pattern[1..], &text[1..])
                }
            }
            other => !text.is_empty() && text[0] == other && matches(&pattern[1..], &text[1..]),
        }
    }
    matches(&pattern, &text)
}

/// Match a `[...]` character class. `class` starts just after `[`.
/// Returns `(consumed characters including the closing bracket, matched)`.
fn match_bracket(class: &[char], candidate: Option<char>) -> Option<(usize, bool)> {
    let mut index = 0;
    let mut negated = false;
    if class.first().is_some_and(|ch| *ch == '!' || *ch == '^') {
        negated = true;
        index = 1;
    }
    let mut matched = false;
    let mut saw_any = false;
    while index < class.len() {
        if class[index] == ']' && saw_any {
            let result = if negated { !matched } else { matched };
            return Some((index + 1, result));
        }
        let start = class[index];
        if index + 2 < class.len() && class[index + 1] == '-' && class[index + 2] != ']' {
            let end = class[index + 2];
            if let Some(candidate) = candidate
                && start <= candidate
                && candidate <= end
            {
                matched = true;
            }
            index += 3;
        } else {
            if let Some(candidate) = candidate
                && candidate == start
            {
                matched = true;
            }
            index += 1;
        }
        saw_any = true;
    }
    None
}

// ---------------------------------------------------------------------------
// Libtest discovery: stderr carries target headers, stdout carries sections
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum TestHeader {
    Target { path: String },
    Doctests,
    Unknown,
}

fn parse_test_header_line(line: &str) -> Option<TestHeader> {
    let trimmed = line.trim();
    if trimmed.starts_with("Doc-tests ") {
        return Some(TestHeader::Doctests);
    }
    let rest = trimmed
        .strip_prefix("Running ")
        .or_else(|| trimmed.strip_prefix("Executable "))?;
    let mut tokens = rest.split_whitespace();
    let first = tokens.next()?;
    let path = match first {
        "unittests" | "tests" | "benches" | "examples" => match tokens.next() {
            Some(path) => path,
            None => return Some(TestHeader::Unknown),
        },
        _ => first,
    };
    if path.is_empty() {
        return Some(TestHeader::Unknown);
    }
    Some(TestHeader::Target {
        path: normalize_relative(path),
    })
}

#[derive(Debug, Default)]
struct ListSection {
    tests: Vec<String>,
    benchmarks: usize,
}

#[derive(Debug, Clone, Copy)]
struct ListSummary {
    tests: usize,
    benchmarks: usize,
}

fn parse_list_summary(line: &str) -> Option<ListSummary> {
    let mut parts = line.trim().split(',');
    let first = parts.next()?;
    let second = parts.next()?;
    let mut first_tokens = first.split_whitespace();
    let tests: usize = first_tokens.next()?.parse().ok()?;
    let test_word = first_tokens.next()?;
    if test_word != "test" && test_word != "tests" {
        return None;
    }
    if first_tokens.next().is_some() {
        return None;
    }
    let mut second_tokens = second.split_whitespace();
    let benchmarks: usize = second_tokens.next()?.parse().ok()?;
    let benchmark_word = second_tokens.next()?;
    if benchmark_word != "benchmark" && benchmark_word != "benchmarks" {
        return None;
    }
    if second_tokens.next().is_some() {
        return None;
    }
    Some(ListSummary { tests, benchmarks })
}

fn parse_list_sections(stdout: &str) -> Result<Vec<ListSection>, TestError> {
    let mut sections = Vec::new();
    let mut current = ListSection::default();
    for raw in stdout.lines() {
        let line = raw.trim();
        if let Some(summary) = parse_list_summary(line) {
            if summary.tests != current.tests.len() || summary.benchmarks != current.benchmarks {
                return Err(TestError::Provider {
                    provider: PROVIDER_ID.to_owned(),
                    message: format!(
                        "cargo test -- --list section summary ({}) does not match its listed tests ({} tests, {} benchmarks); refusing to guess target attribution",
                        line,
                        current.tests.len(),
                        current.benchmarks
                    ),
                });
            }
            sections.push(std::mem::take(&mut current));
            continue;
        }
        if let Some(name) = line.strip_suffix(": test") {
            let name = name.trim();
            if !name.is_empty() {
                current.tests.push(name.to_owned());
            }
        } else if line.ends_with(": benchmark") {
            current.benchmarks += 1;
        }
    }
    if !current.tests.is_empty() || current.benchmarks > 0 {
        sections.push(current);
    }
    Ok(sections)
}

fn parse_libtest_list(
    stdout: &str,
    stderr: &str,
    model: &PackageModel,
) -> Result<Vec<DiscoveredTest>, TestError> {
    let mut headers = Vec::new();
    for raw in stderr.lines() {
        if let Some(header) = parse_test_header_line(raw) {
            headers.push(header);
        }
    }
    let sections = parse_list_sections(stdout)?;
    if headers.len() != sections.len() {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!(
                "cargo test --package {} -- --list produced {} target headers on stderr but {} test-list sections on stdout; refusing to attribute tests to the wrong target",
                model.package,
                headers.len(),
                sections.len()
            ),
        });
    }
    let mut discovered = Vec::new();
    for (header, section) in headers.into_iter().zip(sections) {
        match header {
            TestHeader::Doctests => {
                // Doctests are not Cargo targets in this provider's model;
                // ignore their section explicitly instead of inheriting the
                // previous target's identity.
            }
            TestHeader::Unknown => {
                return Err(TestError::Provider {
                    provider: PROVIDER_ID.to_owned(),
                    message: format!(
                        "cargo test --package {} -- --list emitted an unrecognized target header; refusing to attribute its tests",
                        model.package
                    ),
                });
            }
            TestHeader::Target { path } => {
                let Some(target) = model.target_for_source(Path::new(&path)) else {
                    return Err(TestError::Provider {
                        provider: PROVIDER_ID.to_owned(),
                        message: format!(
                            "cargo test --package {} -- --list reported target source {path:?}, which is not a manifest/conventional target of this package",
                            model.package
                        ),
                    });
                };
                for name in section.tests {
                    discovered.push(DiscoveredTest {
                        target: target.name.clone(),
                        kind: target.kind.as_str().to_owned(),
                        name,
                    });
                }
            }
        }
    }
    Ok(discovered)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LibtestSection {
    Target(TargetSelector),
    Doctests,
    Unknown,
}

fn infer_target_from_source_path(path: &str, package: &str) -> Option<TargetSelector> {
    let normalized = normalize_relative(path);
    if normalized == "src/lib.rs" {
        return Some(TargetSelector {
            name: package.to_owned(),
            kind: TargetKind::Lib,
        });
    }
    if normalized == "src/main.rs" {
        return Some(TargetSelector {
            name: package.to_owned(),
            kind: TargetKind::Bin,
        });
    }
    if let Some(rest) = normalized.strip_prefix("src/bin/") {
        let name = if let Some(name) = rest.strip_suffix("/main.rs") {
            name.rsplit('/').next().unwrap_or(name).to_owned()
        } else {
            rest.strip_suffix(".rs").unwrap_or(rest).to_owned()
        };
        if !name.is_empty() {
            return Some(TargetSelector {
                name,
                kind: TargetKind::Bin,
            });
        }
    }
    for (prefix, kind) in [
        ("tests/", TargetKind::Test),
        ("examples/", TargetKind::Example),
        ("benches/", TargetKind::Bench),
    ] {
        if let Some(rest) = normalized.strip_prefix(prefix) {
            let name = if let Some(name) = rest.strip_suffix("/main.rs") {
                name.rsplit('/').next().unwrap_or(name).to_owned()
            } else {
                rest.strip_suffix(".rs").unwrap_or(rest).to_owned()
            };
            if !name.is_empty() {
                return Some(TargetSelector { name, kind });
            }
        }
    }
    if let Some(rest) = normalized.strip_prefix("src/") {
        let name = rest
            .strip_suffix("/main.rs")
            .map(|name| name.rsplit('/').next().unwrap_or(name))
            .or_else(|| rest.strip_suffix(".rs"))
            .unwrap_or(rest);
        if !name.is_empty() {
            return Some(TargetSelector {
                name: name.rsplit('/').next().unwrap_or(name).to_owned(),
                kind: TargetKind::Lib,
            });
        }
    }
    None
}

fn libtest_section_for_line(
    line: &str,
    targets: &[CargoTarget],
    package: &str,
) -> Option<LibtestSection> {
    let header = parse_test_header_line(line)?;
    match header {
        TestHeader::Doctests => Some(LibtestSection::Doctests),
        TestHeader::Unknown => Some(LibtestSection::Unknown),
        TestHeader::Target { path } => {
            if let Some(target) = targets.iter().find(|target| {
                normalize_relative(&path_to_forward(&target.source)) == normalize_relative(&path)
            }) {
                return Some(LibtestSection::Target(TargetSelector {
                    name: target.name.clone(),
                    kind: target.kind,
                }));
            }
            if targets.is_empty()
                && let Some(selector) = infer_target_from_source_path(&path, package)
            {
                return Some(LibtestSection::Target(selector));
            }
            Some(LibtestSection::Unknown)
        }
    }
}

#[derive(Debug, Clone, Default)]
struct CatalogTargetIndex {
    enabled: bool,
    targets: BTreeSet<(String, TargetKind)>,
    tests: BTreeMap<(String, TargetKind), BTreeSet<String>>,
}

impl CatalogTargetIndex {
    fn from_catalog(root_id: &str, catalog: &TestCatalog) -> Self {
        let mut index = Self::default();
        for item in &catalog.items {
            if item.root_id != root_id {
                continue;
            }
            match item.kind {
                TestItemKind::Suite => {
                    if let Ok((name, kind)) = parse_suite_id(&item.id, root_id) {
                        index.targets.insert((name, kind));
                        index.enabled = true;
                    }
                }
                TestItemKind::Test => {
                    let Some(parent) = &item.parent_id else {
                        continue;
                    };
                    if let Ok((name, kind)) = parse_suite_id(parent, root_id) {
                        index
                            .tests
                            .entry((name, kind))
                            .or_default()
                            .insert(item.label.clone());
                        index.enabled = true;
                    }
                }
                _ => {}
            }
        }
        index
    }

    fn contains_target(&self, selector: &TargetSelector) -> bool {
        self.targets
            .contains(&(selector.name.clone(), selector.kind))
    }

    fn candidates_for_test(&self, test_name: &str) -> Vec<TargetSelector> {
        self.tests
            .iter()
            .filter(|(_, tests)| tests.contains(test_name))
            .map(|((name, kind), _)| TargetSelector {
                name: name.clone(),
                kind: *kind,
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Bounded Rust source scanner: target-aware, inline + out-of-line modules
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct ScanOutput {
    locations: BTreeMap<(String, String), BTreeMap<String, (PathBuf, u32)>>,
    file_targets: BTreeMap<PathBuf, Vec<(String, TargetKind)>>,
}

#[derive(Debug, Default)]
struct ParsedSource {
    tests: Vec<ParsedTest>,
    out_of_line: Vec<OutOfLineModule>,
}

#[derive(Debug)]
struct ParsedTest {
    module: Vec<String>,
    name: String,
    line: u32,
}

#[derive(Debug)]
struct OutOfLineModule {
    inline: Vec<String>,
    name: String,
    path_attr: Option<String>,
}

fn scan_package_targets(
    project_root: &Path,
    package_dir: &Path,
    model: &PackageModel,
) -> ScanOutput {
    let project_root = lexical_normalize(project_root);
    let package_dir = lexical_normalize(package_dir);
    let mut out = ScanOutput::default();
    let mut budget = 0usize;
    for target in &model.targets {
        let source = if target.source.is_absolute() {
            lexical_normalize(&target.source)
        } else {
            lexical_normalize(&package_dir.join(&target.source))
        };
        if !source.starts_with(&project_root) || !source.is_file() {
            continue;
        }
        let target_key = (target.name.clone(), target.kind);
        let mut target_locations = BTreeMap::new();
        let mut seen_files = BTreeSet::new();
        scan_module_file(
            &project_root,
            &source,
            true,
            &[],
            &mut budget,
            &mut seen_files,
            &target_key,
            &mut target_locations,
            &mut out.file_targets,
            0,
        );
        out.locations.insert(
            (target_key.0.clone(), target_key.1.as_str().to_owned()),
            target_locations,
        );
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn scan_module_file(
    project_root: &Path,
    file: &Path,
    is_crate_root: bool,
    module_path: &[String],
    budget: &mut usize,
    seen_files: &mut BTreeSet<PathBuf>,
    target_key: &(String, TargetKind),
    locations: &mut BTreeMap<String, (PathBuf, u32)>,
    file_targets: &mut BTreeMap<PathBuf, Vec<(String, TargetKind)>>,
    depth: usize,
) {
    if *budget >= MAX_SCAN_FILES || depth > MAX_WALK_DEPTH {
        return;
    }
    if !seen_files.insert(file.to_path_buf()) {
        return;
    }
    let Ok(metadata) = fs::metadata(file) else {
        return;
    };
    if metadata.len() > MAX_SCAN_FILE_BYTES {
        return;
    }
    let Ok(text) = fs::read_to_string(file) else {
        return;
    };
    let Ok(relative) = file.strip_prefix(project_root) else {
        return;
    };
    let relative = relative.to_path_buf();
    *budget += 1;
    let target_entry = file_targets.entry(relative.clone()).or_default();
    if !target_entry.contains(target_key) {
        target_entry.push(target_key.clone());
    }

    let parsed = parse_source_file(&text);
    for test in parsed.tests {
        let mut full = module_path.to_vec();
        full.extend(test.module);
        full.push(test.name);
        locations
            .entry(full.join("::"))
            .or_insert((relative.clone(), test.line));
    }

    let file_is_mod_rs = file
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mod.rs");
    let base_dir = if is_crate_root || file_is_mod_rs {
        let Some(parent) = file.parent() else {
            return;
        };
        parent.to_path_buf()
    } else {
        file.with_extension("")
    };
    for child in parsed.out_of_line {
        let mut module_dir = base_dir.clone();
        for inline in &child.inline {
            module_dir.push(inline);
        }
        let child_file = if let Some(path_attr) = &child.path_attr {
            let dir = if child.inline.is_empty() {
                let Some(parent) = file.parent() else {
                    continue;
                };
                parent.to_path_buf()
            } else {
                module_dir
            };
            let attr_path = Path::new(path_attr);
            if attr_path.is_absolute() {
                attr_path.to_path_buf()
            } else {
                dir.join(attr_path)
            }
        } else {
            let candidate_rs = module_dir.join(format!("{}.rs", child.name));
            let candidate_mod = module_dir.join(&child.name).join("mod.rs");
            if candidate_rs.is_file() {
                candidate_rs
            } else if candidate_mod.is_file() {
                candidate_mod
            } else {
                continue;
            }
        };
        let child_file = lexical_normalize(&child_file);
        if !child_file.is_file() || !child_file.starts_with(project_root) {
            continue;
        }
        let mut child_module = module_path.to_vec();
        child_module.extend(child.inline);
        child_module.push(child.name);
        scan_module_file(
            project_root,
            &child_file,
            false,
            &child_module,
            budget,
            seen_files,
            target_key,
            locations,
            file_targets,
            depth + 1,
        );
    }
}

fn parse_source_file(text: &str) -> ParsedSource {
    let mut parsed = ParsedSource::default();
    let mut brace_depth = 0i32;
    let mut inline_stack: Vec<(String, i32)> = Vec::new();
    let mut pending_test = false;
    let mut pending_path: Option<String> = None;
    let mut found = 0usize;
    for (index, raw) in text.lines().enumerate() {
        if index >= MAX_SCAN_LINES {
            break;
        }
        let line = strip_rust_line_comment(raw);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_number = u32::try_from(index + 1).unwrap_or(u32::MAX);
        if trimmed.starts_with("#[") {
            if is_test_attr(trimmed) {
                pending_test = true;
            }
            if let Some(path) = parse_path_attr(trimmed) {
                pending_path = Some(path);
            }
            continue;
        }
        let after_visibility = strip_visibility(trimmed);
        if let Some(rest) = after_visibility.strip_prefix("mod ") {
            let rest = rest.trim();
            let name: String = rest
                .chars()
                .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect();
            if !name.is_empty() && is_ident(&name) {
                let inline: Vec<String> =
                    inline_stack.iter().map(|(name, _)| name.clone()).collect();
                if rest.contains('{') {
                    inline_stack.push((name, brace_depth));
                } else if rest.contains(';') {
                    parsed.out_of_line.push(OutOfLineModule {
                        inline,
                        name,
                        path_attr: pending_path.take(),
                    });
                }
            }
            pending_test = false;
            pending_path = None;
        } else {
            let after_modifiers = strip_fn_modifiers(after_visibility);
            if pending_test
                && after_modifiers.starts_with("fn ")
                && found < MAX_TESTS_PER_FILE
                && let Some(name) = fn_name_from(after_modifiers)
            {
                parsed.tests.push(ParsedTest {
                    module: inline_stack.iter().map(|(name, _)| name.clone()).collect(),
                    name,
                    line: line_number,
                });
                found += 1;
            }
            pending_test = false;
            pending_path = None;
        }
        brace_depth += trimmed.matches('{').count() as i32 - trimmed.matches('}').count() as i32;
        while let Some((_, entry_depth)) = inline_stack.last() {
            if brace_depth <= *entry_depth {
                inline_stack.pop();
            } else {
                break;
            }
        }
    }
    parsed
}

fn strip_visibility(trimmed: &str) -> &str {
    if let Some(rest) = trimmed.strip_prefix("pub") {
        if let Some(after_open) = rest.strip_prefix('(') {
            if let Some(close) = after_open.find(')') {
                return after_open[close + 1..].trim_start();
            }
        } else if rest.is_empty() || rest.chars().next().is_some_and(|ch| ch.is_whitespace()) {
            return rest.trim_start();
        }
    }
    trimmed
}

fn strip_fn_modifiers(mut line: &str) -> &str {
    loop {
        if let Some(rest) = line.strip_prefix("async ") {
            line = rest.trim_start();
            continue;
        }
        if let Some(rest) = line.strip_prefix("unsafe ") {
            line = rest.trim_start();
            continue;
        }
        if let Some(rest) = line.strip_prefix("const ") {
            line = rest.trim_start();
            continue;
        }
        break;
    }
    line
}

fn strip_rust_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let mut in_string = false;
    let mut escape = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if in_string {
            if escape {
                escape = false;
            } else if byte == b'\\' {
                escape = true;
            } else if byte == b'"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if byte == b'"' {
            in_string = true;
            index += 1;
            continue;
        }
        if byte == b'/' && index + 1 < bytes.len() && bytes[index + 1] == b'/' {
            return &line[..index];
        }
        index += 1;
    }
    line
}

fn is_test_attr(trimmed: &str) -> bool {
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

fn parse_path_attr(trimmed: &str) -> Option<String> {
    let inner = trimmed.strip_prefix("#[")?.strip_suffix(']')?;
    let rest = inner.strip_prefix("path")?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    if rest.starts_with('"') && rest.ends_with('"') && rest.len() >= 2 {
        Some(rest[1..rest.len() - 1].to_owned())
    } else {
        None
    }
}

fn is_ident(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(|ch: char| ch.is_numeric())
        && name.chars().all(|ch| ch.is_alphanumeric() || ch == '_')
}

fn fn_name_from(line: &str) -> Option<String> {
    let rest = line.strip_prefix("fn ")?.trim_start();
    let name: String = rest
        .chars()
        .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
        .collect();
    if name.is_empty() || name.starts_with(|ch: char| ch.is_numeric()) {
        None
    } else {
        Some(name)
    }
}

// ---------------------------------------------------------------------------
// Planning helpers: typed target selectors, exact file/item scopes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct PlanSpec {
    target: Option<TargetSelector>,
    test: Option<String>,
}

fn parse_suite_id(item_id: &str, root_id: &str) -> Result<(String, TargetKind), TestError> {
    let suffix = item_id
        .strip_prefix(&format!("{root_id}:"))
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {item_id} does not belong to root {root_id}"),
        })?;
    let (name, kind) = suffix.split_once(':').ok_or_else(|| TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: format!("test item id {item_id} is missing a :<kind> segment"),
    })?;
    if name.is_empty() || kind.is_empty() || kind.contains(':') {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item id {item_id} is not a target suite id"),
        });
    }
    let kind = TargetKind::from_kind_str(kind).ok_or_else(|| TestError::Provider {
        provider: PROVIDER_ID.to_owned(),
        message: format!("test item id {item_id} has unsupported target kind {kind:?}"),
    })?;
    Ok((name.to_owned(), kind))
}

fn catalog_item<'a>(
    catalog: &'a TestCatalog,
    root_id: &str,
    item_id: &str,
) -> Result<&'a TestItem, TestError> {
    catalog
        .items
        .iter()
        .find(|item| item.id == item_id && item.root_id == root_id)
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {item_id} is not in the catalog"),
        })
}

fn test_target_selector(
    root: &TestRoot,
    catalog: &TestCatalog,
    item: &TestItem,
) -> Result<TargetSelector, TestError> {
    let parent_id = item
        .parent_id
        .as_deref()
        .ok_or_else(|| TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!(
                "test item {} has no target suite parent in the catalog",
                item.id
            ),
        })?;
    let parent = catalog_item(catalog, &root.id, parent_id)?;
    if parent.kind != TestItemKind::Suite {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!(
                "test item {} has parent {parent_id} which is not a target suite",
                item.id
            ),
        });
    }
    let (name, kind) = parse_suite_id(&parent.id, &root.id)?;
    Ok(TargetSelector { name, kind })
}

fn suite_target_selector(root: &TestRoot, item: &TestItem) -> Result<TargetSelector, TestError> {
    if item.kind != TestItemKind::Suite {
        return Err(TestError::Provider {
            provider: PROVIDER_ID.to_owned(),
            message: format!("test item {} is not a target suite", item.id),
        });
    }
    let (name, kind) = parse_suite_id(&item.id, &root.id)?;
    Ok(TargetSelector { name, kind })
}

fn normalize_scope_file(project_root: &Path, file: &Path) -> PathBuf {
    let root = lexical_normalize(project_root);
    let absolute = if file.is_absolute() {
        lexical_normalize(file)
    } else {
        lexical_normalize(&root.join(file))
    };
    absolute.strip_prefix(&root).map_or_else(
        |_| PathBuf::from(normalize_relative(&path_to_forward(file))),
        Path::to_path_buf,
    )
}

fn plan_specs(
    root: &TestRoot,
    scope: &TestScope,
    model: &PackageModel,
    context: &TestPlanContext,
) -> Result<Vec<PlanSpec>, TestError> {
    let catalog = &context.catalog;
    let mut specs = Vec::new();
    match scope {
        TestScope::All => specs.push(PlanSpec {
            target: None,
            test: None,
        }),
        TestScope::File { file, .. } => {
            let relative = normalize_scope_file(&context.project_root, file);
            let mut located = Vec::new();
            for item in &catalog.items {
                if item.root_id != root.id || item.kind != TestItemKind::Test {
                    continue;
                }
                let matches = item
                    .location
                    .as_ref()
                    .is_some_and(|location| location.file == relative);
                if matches {
                    located.push(PlanSpec {
                        target: Some(test_target_selector(root, catalog, item)?),
                        test: Some(item.label.clone()),
                    });
                }
            }
            if !located.is_empty() {
                specs.extend(located);
            } else {
                // No test location in this file: resolve the owning target(s)
                // from the bounded module scan and run that target. This is
                // the documented fallback for generated/macro tests whose
                // locations are undeterminable; it never guesses a target
                // from a filename convention alone.
                let scan = scan_package_targets(&context.project_root, &root.cwd, model);
                let mut candidates = Vec::new();
                if let Some(targets) = scan.file_targets.get(&relative) {
                    for (name, kind) in targets {
                        let suite_id = format!("{}:{}:{}", root.id, name, kind.as_str());
                        let has_tests = catalog.items.iter().any(|item| {
                            item.root_id == root.id
                                && item.kind == TestItemKind::Test
                                && item.parent_id.as_deref() == Some(suite_id.as_str())
                        });
                        if has_tests {
                            candidates.push(TargetSelector {
                                name: name.clone(),
                                kind: *kind,
                            });
                        }
                    }
                }
                if candidates.is_empty() {
                    return Err(TestError::Provider {
                        provider: PROVIDER_ID.to_owned(),
                        message: format!(
                            "no discovered tests in file {} (no test location was determinable and no owning target with discovered tests matched)",
                            path_to_forward(&relative)
                        ),
                    });
                }
                for target in candidates {
                    specs.push(PlanSpec {
                        target: Some(target),
                        test: None,
                    });
                }
            }
        }
        TestScope::Items { item_ids, .. } | TestScope::Failed { item_ids, .. } => {
            for item_id in item_ids {
                let item = catalog_item(catalog, &root.id, item_id)?;
                match item.kind {
                    TestItemKind::Root => specs.push(PlanSpec {
                        target: None,
                        test: None,
                    }),
                    TestItemKind::Suite => specs.push(PlanSpec {
                        target: Some(suite_target_selector(root, item)?),
                        test: None,
                    }),
                    TestItemKind::Test => specs.push(PlanSpec {
                        target: Some(test_target_selector(root, catalog, item)?),
                        test: Some(item.label.clone()),
                    }),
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
    Ok(specs)
}

fn append_target_selector(args: &mut Vec<OsString>, selector: &TargetSelector) {
    match selector.kind {
        TargetKind::Lib => args.push(OsString::from("--lib")),
        TargetKind::Test => {
            args.push(OsString::from("--test"));
            args.push(OsString::from(selector.name.clone()));
        }
        TargetKind::Bin => {
            args.push(OsString::from("--bin"));
            args.push(OsString::from(selector.name.clone()));
        }
        TargetKind::Example => {
            args.push(OsString::from("--example"));
            args.push(OsString::from(selector.name.clone()));
        }
        TargetKind::Bench => {
            args.push(OsString::from("--bench"));
            args.push(OsString::from(selector.name.clone()));
        }
    }
}

fn escape_nextest_filter_name(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ')' => escaped.push_str("\\)"),
            ',' => escaped.push_str("\\,"),
            other => escaped.push(other),
        }
    }
    escaped
}

// ---------------------------------------------------------------------------
// libtest live parser: target headers from stderr, results from stdout
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct PendingFailure {
    result: TestResult,
    name: String,
}

#[derive(Debug)]
struct FailureCapture {
    result_index: Option<usize>,
    lines: Vec<String>,
    last_failures_marker: Option<usize>,
}

impl FailureCapture {
    fn new(result_index: Option<usize>) -> Self {
        Self {
            result_index,
            lines: Vec::new(),
            last_failures_marker: None,
        }
    }
}

#[derive(Debug)]
struct LibtestSummary {
    failed: usize,
    failed_status: bool,
}

/// Live parser for `cargo test` (libtest) output. Cargo prints target
/// headers on stderr and test lines on stdout; the parser tolerates either
/// stream order by also resolving unique catalog names via the catalog
/// index. Unrecognized headers reset the current target instead of
/// inheriting the previous one, and doctest sections are ignored.
#[derive(Debug)]
pub struct CargoLibtestParser {
    root_id: String,
    package: String,
    targets: Vec<CargoTarget>,
    index: CatalogTargetIndex,
    line_buffer: String,
    section: Option<LibtestSection>,
    queued_sections: VecDeque<LibtestSection>,
    saw_tests: bool,
    failed_observed: usize,
    failed_names_current: BTreeSet<String>,
    compile_errors: Vec<String>,
    pending_failed: Vec<PendingFailure>,
    capture: Option<FailureCapture>,
    protocol_errors: Vec<String>,
}

impl CargoLibtestParser {
    #[must_use]
    pub fn new(root_id: String, package: String) -> Self {
        Self {
            root_id,
            package,
            targets: Vec::new(),
            index: CatalogTargetIndex::default(),
            line_buffer: String::new(),
            section: None,
            queued_sections: VecDeque::new(),
            saw_tests: false,
            failed_observed: 0,
            failed_names_current: BTreeSet::new(),
            compile_errors: Vec::new(),
            pending_failed: Vec::new(),
            capture: None,
            protocol_errors: Vec::new(),
        }
    }

    /// Build a parser that maps Cargo's target headers through the package
    /// manifest/conventional targets instead of filename heuristics.
    #[must_use]
    pub fn for_package(root_id: String, package: String, package_dir: &Path) -> Self {
        let mut parser = Self::new(root_id, package);
        if let Ok(model) = package_model(package_dir) {
            parser.targets = model.targets;
        }
        parser
    }

    /// Provide the discovered catalog so unique test names can be attributed
    /// even when stdout/stderr chunks arrive in an unfortunate order, and
    /// duplicate names require the current target header.
    #[must_use]
    pub fn with_catalog(mut self, catalog: &TestCatalog) -> Self {
        self.index = CatalogTargetIndex::from_catalog(&self.root_id, catalog);
        self
    }

    fn fallback_target(&self) -> TargetSelector {
        TargetSelector {
            name: self.package.clone(),
            kind: TargetKind::Lib,
        }
    }

    fn current_target(&self) -> Option<TargetSelector> {
        match &self.section {
            Some(LibtestSection::Target(target)) => Some(target.clone()),
            _ => None,
        }
    }

    fn record_protocol_error(&mut self, message: String) {
        if self.protocol_errors.len() < MAX_PROTOCOL_ERRORS {
            self.protocol_errors.push(message);
        }
    }

    fn resolve_test_target(&mut self, name: &str) -> Option<TargetSelector> {
        let current = self.current_target();
        if self.index.enabled {
            let candidates = self.index.candidates_for_test(name);
            if candidates.len() == 1 {
                return candidates.into_iter().next();
            }
            if candidates.len() > 1 {
                if let Some(current) = &current
                    && candidates.iter().any(|candidate| candidate == current)
                {
                    return Some(current.clone());
                }
                self.record_protocol_error(format!(
                    "test {name:?} matches multiple catalog targets and no current target header disambiguates it"
                ));
                return None;
            }
            if let Some(current) = current {
                return Some(current);
            }
            self.record_protocol_error(format!(
                "test {name:?} is not in the catalog and no current target header identifies it"
            ));
            return None;
        }
        current.or_else(|| Some(self.fallback_target()))
    }

    fn item_id(&self, target: &TargetSelector, name: &str) -> String {
        format!(
            "{}:{}:{}:{}",
            self.root_id,
            target.name,
            target.kind.as_str(),
            name
        )
    }

    fn parent_id(&self, target: &TargetSelector) -> String {
        format!("{}:{}:{}", self.root_id, target.name, target.kind.as_str())
    }

    fn result_for(
        &self,
        target: &TargetSelector,
        name: &str,
        status: TestStatus,
        output: Option<String>,
    ) -> TestResult {
        let parent = self.parent_id(target);
        TestResult {
            item_id: self.item_id(target, name),
            parent_id: Some(parent.clone()),
            suite_ids: vec![parent],
            status,
            duration_ms: None,
            failure_message: None,
            expected: None,
            actual: None,
            location: None,
            output,
        }
    }

    fn flush_pending_for_target(&mut self, target: &TargetSelector, results: &mut Vec<TestResult>) {
        let suite_id = self.parent_id(target);
        let mut remaining = Vec::new();
        for pending in self.pending_failed.drain(..) {
            if pending.result.parent_id.as_deref() == Some(suite_id.as_str()) {
                results.push(pending.result);
            } else {
                remaining.push(pending);
            }
        }
        self.pending_failed = remaining;
    }

    fn finalize_capture(&mut self, results: &mut Vec<TestResult>, trim_at_marker: bool) {
        let Some(mut capture) = self.capture.take() else {
            return;
        };
        let Some(index) = capture.result_index else {
            return;
        };
        if trim_at_marker
            && let Some(marker) = capture.last_failures_marker
            && marker <= capture.lines.len()
        {
            capture.lines.truncate(marker);
        }
        while capture
            .lines
            .last()
            .is_some_and(|line| line.trim().is_empty())
        {
            capture.lines.pop();
        }
        let message = join_bounded(&capture.lines, MAX_FAILURE_BYTES);
        if let Some(pending) = self.pending_failed.get_mut(index) {
            pending.result.failure_message = Some(message);
        }
        if index < self.pending_failed.len() {
            let result = self.pending_failed.remove(index).result;
            results.push(result);
        }
    }

    fn summary_matches_capture(&self, summary: &LibtestSummary) -> bool {
        if !summary.failed_status || summary.failed != self.failed_names_current.len() {
            return false;
        }
        let Some(capture) = &self.capture else {
            return false;
        };
        let Some(marker) = capture.last_failures_marker else {
            return false;
        };
        if marker + 1 > capture.lines.len() {
            return false;
        }
        let listed: BTreeSet<String> = capture.lines[marker + 1..]
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        listed == self.failed_names_current
    }

    fn start_capture(&mut self, name: &str) {
        let target = match &self.section {
            Some(LibtestSection::Target(target)) => Some(target.clone()),
            Some(LibtestSection::Doctests | LibtestSection::Unknown) => return,
            None => {
                let candidates = self.index.candidates_for_test(name);
                if candidates.len() == 1 {
                    candidates.into_iter().next()
                } else {
                    None
                }
            }
        };
        let result_index = match &target {
            Some(target) => {
                let item_id = self.item_id(target, name);
                self.pending_failed
                    .iter()
                    .position(|pending| pending.result.item_id == item_id && pending.name == name)
            }
            None => {
                let mut matches = self
                    .pending_failed
                    .iter()
                    .enumerate()
                    .filter(|(_, pending)| pending.name == name);
                match (matches.next(), matches.next()) {
                    (Some((index, _)), None) => Some(index),
                    _ => None,
                }
            }
        };
        self.capture = Some(FailureCapture::new(result_index));
    }

    fn handle_line(&mut self, line: &str, results: &mut Vec<TestResult>) {
        let trimmed = line.trim_end();

        // While capturing a failure block, do not interpret target headers,
        // test lines, or compile diagnostics inside the test's own output.
        if self.capture.is_some() {
            if trimmed == "failures:" {
                if let Some(capture) = self.capture.as_mut() {
                    capture.last_failures_marker = Some(capture.lines.len());
                    capture.lines.push(line.to_owned());
                }
                return;
            }
            if let Some(summary) = parse_libtest_summary(trimmed)
                && self.summary_matches_capture(&summary)
            {
                let target = self.current_target();
                self.finalize_capture(results, true);
                if let Some(target) = target {
                    self.flush_pending_for_target(&target, results);
                }
                self.section = self.queued_sections.pop_front();
                self.failed_names_current.clear();
                return;
            }
            if let Some(name) = failure_block_name(trimmed) {
                self.finalize_capture(results, false);
                self.start_capture(name);
                return;
            }
            if let Some(capture) = self.capture.as_mut() {
                capture.lines.push(line.to_owned());
            }
            return;
        }

        if let Some(section) = libtest_section_for_line(trimmed, &self.targets, &self.package) {
            // Cargo emits one header per target before that target's test
            // output. If the stderr stream runs ahead (for example when a
            // service buffers the streams separately), queue later headers
            // instead of overwriting the target whose stdout is still being
            // consumed; a test summary advances to the next queued header.
            if self.section.is_none() {
                self.section = Some(section);
                self.failed_names_current.clear();
            } else {
                self.queued_sections.push_back(section);
            }
            return;
        }

        if let Some(name) = failure_block_name(trimmed) {
            self.start_capture(name);
            return;
        }

        if parse_libtest_summary(trimmed).is_some() {
            if let Some(target) = self.current_target() {
                self.flush_pending_for_target(&target, results);
            }
            self.section = self.queued_sections.pop_front();
            self.failed_names_current.clear();
            return;
        }

        if is_compile_diagnostic(trimmed) {
            if self.compile_errors.iter().map(String::len).sum::<usize>() < MAX_COMPILE_ERROR_BYTES
            {
                self.compile_errors.push(trimmed.to_owned());
            }
            return;
        }

        if matches!(
            &self.section,
            Some(LibtestSection::Doctests | LibtestSection::Unknown)
        ) {
            return;
        }

        let Some(rest) = trimmed.strip_prefix("test ") else {
            return;
        };
        let Some((name, tail)) = rest.split_once(" ... ") else {
            return;
        };
        let name = name.trim();
        let tail = tail.trim_end();
        let (status, output, failed) = if tail == "ok" {
            (TestStatus::Passed, None, false)
        } else if tail == "FAILED" {
            (TestStatus::Failed, None, true)
        } else if tail == "ignored" {
            (TestStatus::Skipped, None, false)
        } else if let Some(message) = tail.strip_prefix("ignored,") {
            let message = message.trim();
            (
                TestStatus::Skipped,
                (!message.is_empty()).then(|| message.to_owned()),
                false,
            )
        } else {
            return;
        };
        self.saw_tests = true;
        let Some(target) = self.resolve_test_target(name) else {
            return;
        };
        let result = self.result_for(&target, name, status, output);
        if failed {
            self.failed_observed += 1;
            self.failed_names_current.insert(name.to_owned());
            self.pending_failed.push(PendingFailure {
                result,
                name: name.to_owned(),
            });
            return;
        }
        results.push(result);
    }

    fn finish_results(&mut self, results: &mut Vec<TestResult>) {
        if !self.line_buffer.is_empty() {
            let line = std::mem::take(&mut self.line_buffer);
            self.handle_line(&line, results);
        }
        self.finalize_capture(results, false);
        for pending in self.pending_failed.drain(..) {
            results.push(pending.result);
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
        self.finish_results(&mut results);
        if !self.queued_sections.is_empty() {
            let count = self.queued_sections.len();
            self.record_protocol_error(format!(
                "{count} target header(s) were not followed by a matching test section"
            ));
        }
        if !self.protocol_errors.is_empty() {
            let mut message = String::from("cargo test output could not be attributed safely: ");
            message.push_str(&self.protocol_errors.join("; "));
            if let Some(code) = exit.exit_code
                && code != 0
            {
                message.push_str(&format!(" (process exit {code})"));
            }
            if !self.compile_errors.is_empty() {
                message.push_str(": ");
                message.push_str(&join_bounded(&self.compile_errors, MAX_COMPILE_ERROR_BYTES));
            }
            results.push(run_result(
                &TestStatus::Errored,
                &bound_text(&message, MAX_FAILURE_BYTES),
            ));
            return Ok(results);
        }
        match exit.exit_code {
            Some(0) => Ok(results),
            None => {
                let mut message =
                    "cargo test process terminated before reporting results".to_owned();
                if !self.compile_errors.is_empty() {
                    message.push_str(": ");
                    message.push_str(&join_bounded(&self.compile_errors, MAX_COMPILE_ERROR_BYTES));
                }
                results.push(run_result(
                    &TestStatus::Errored,
                    &bound_text(&message, MAX_FAILURE_BYTES),
                ));
                Ok(results)
            }
            Some(code) => {
                let explained = self.failed_observed > 0 && self.compile_errors.is_empty();
                if !explained {
                    let mut message = if self.failed_observed > 0 {
                        format!(
                            "cargo test exited with code {code} after reporting test failures and compile/runner diagnostics"
                        )
                    } else if self.saw_tests {
                        format!(
                            "cargo test exited with code {code} after reporting only passing/ignored test results; no failing test explains the exit"
                        )
                    } else {
                        format!("cargo test exited with code {code} without reporting any tests")
                    };
                    if !self.compile_errors.is_empty() {
                        message.push_str(": ");
                        message
                            .push_str(&join_bounded(&self.compile_errors, MAX_COMPILE_ERROR_BYTES));
                    }
                    results.push(run_result(
                        &TestStatus::Errored,
                        &bound_text(&message, MAX_FAILURE_BYTES),
                    ));
                }
                Ok(results)
            }
        }
    }
}

fn failure_block_name(line: &str) -> Option<&str> {
    let rest = line.trim().strip_prefix("---- ")?;
    let rest = rest.strip_suffix(" ----")?;
    let name = rest
        .strip_suffix(" stdout")
        .or_else(|| rest.strip_suffix(" stderr"))?;
    let name = name.trim();
    (!name.is_empty()).then_some(name)
}

fn parse_libtest_summary(line: &str) -> Option<LibtestSummary> {
    let rest = line.trim().strip_prefix("test result:")?.trim();
    let failed_status = rest.starts_with("FAILED");
    if !failed_status && !rest.starts_with("ok") {
        return None;
    }
    if !rest.contains(" passed")
        || !rest.contains(" failed")
        || !rest.contains(" ignored")
        || !rest.contains(" filtered out")
    {
        return None;
    }
    let failed = parse_count_before(rest, "failed")?;
    Some(LibtestSummary {
        failed,
        failed_status,
    })
}

fn parse_count_before(text: &str, keyword: &str) -> Option<usize> {
    let index = text.find(keyword)?;
    let before = &text[..index];
    before.split_whitespace().last()?.parse().ok()
}

/// Compile/runner diagnostics, excluding cargo's normal "test failed" run
/// summaries. A run with observed failing tests and only those summaries is
/// explained by the failures and must not gain a second run-level error.
fn is_compile_diagnostic(line: &str) -> bool {
    if line.starts_with("error[E")
        || line.starts_with("error: could not compile")
        || line.starts_with("error: aborting due to")
        || line.starts_with("error: linking with")
    {
        return true;
    }
    if let Some(rest) = line.strip_prefix("error:") {
        let rest = rest.trim_start();
        if rest.starts_with("test failed, to rerun")
            || rest.starts_with("doctest failed, to rerun")
            || (rest.contains("target") && rest.contains("failed"))
        {
            return false;
        }
        return true;
    }
    false
}

// ---------------------------------------------------------------------------
// nextest list/run: list JSON schema + libtest-json-plus v0.1 event parser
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
    testcases: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct NextestLibtestEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    exec_time: Option<f64>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    stdout: Option<String>,
    #[serde(default)]
    nextest: Option<NextestSuiteMeta>,
}

#[derive(Debug, Deserialize)]
struct NextestSuiteMeta {
    #[serde(rename = "crate")]
    crate_name: String,
    test_binary: String,
    kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NextestTestName {
    crate_name: String,
    test_binary: String,
    test_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct NextestSuiteDescriptor {
    crate_name: String,
    test_binary: String,
    kind: TargetKind,
}

/// Live parser for `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1 cargo nextest run
/// --message-format libtest-json-plus --message-format-version 0.1`.
///
/// Suite events carry `nextest: {crate, test_binary, kind}` metadata and test
/// events carry `crate::binary$test[#retry]` names. There is no single
/// "current suite": suite blocks interleave and repeat, so each test's target
/// is derived from its name prefix plus the accumulated suite descriptors,
/// with the catalog resolving the lib/bin same-prefix collision.
#[derive(Debug)]
pub struct CargoNextestParser {
    root_id: String,
    index: CatalogTargetIndex,
    line_buffer: String,
    suites: BTreeSet<NextestSuiteDescriptor>,
    saw_protocol_event: bool,
    saw_finished_test: bool,
    failed_results: usize,
    protocol_errors: Vec<String>,
}

impl CargoNextestParser {
    #[must_use]
    pub fn new(root_id: String, _package: String) -> Self {
        Self {
            root_id,
            index: CatalogTargetIndex::default(),
            line_buffer: String::new(),
            suites: BTreeSet::new(),
            saw_protocol_event: false,
            saw_finished_test: false,
            failed_results: 0,
            protocol_errors: Vec::new(),
        }
    }

    /// Provide the discovered catalog for ambiguous lib/bin prefixes and for
    /// failing closed when a test event maps to a target not in the catalog
    /// (for example a bench target skipped by discovery).
    #[must_use]
    pub fn with_catalog(mut self, catalog: &TestCatalog) -> Self {
        self.index = CatalogTargetIndex::from_catalog(&self.root_id, catalog);
        self
    }

    fn record_protocol_error(&mut self, message: String) {
        if self.protocol_errors.len() < MAX_PROTOCOL_ERRORS {
            self.protocol_errors.push(message);
        }
    }

    fn duration_ms(exec_time: Option<f64>) -> Option<u64> {
        exec_time
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
            .map(|seconds| (seconds * 1_000.0).round() as u64)
    }

    fn nextest_target(&mut self, name: &NextestTestName, raw: &str) -> Option<TargetSelector> {
        let mut candidates: Vec<TargetSelector> = Vec::new();
        for descriptor in &self.suites {
            if descriptor.crate_name != name.crate_name
                || descriptor.test_binary != name.test_binary
            {
                continue;
            }
            let target_name = if descriptor.kind == TargetKind::Lib {
                descriptor.crate_name.clone()
            } else {
                descriptor.test_binary.clone()
            };
            let selector = TargetSelector {
                name: target_name,
                kind: descriptor.kind,
            };
            if !candidates.contains(&selector) {
                candidates.push(selector);
            }
        }
        candidates.sort();
        if candidates.is_empty() {
            self.record_protocol_error(format!(
                "nextest test {raw:?} has no suite metadata for crate {:?} binary {:?}",
                name.crate_name, name.test_binary
            ));
            return None;
        }
        if candidates.len() == 1 {
            let selector = candidates.remove(0);
            if self.index.enabled && !self.index.contains_target(&selector) {
                self.record_protocol_error(format!(
                    "nextest test {raw:?} maps to target {}:{} which is not in the catalog",
                    selector.name,
                    selector.kind.as_str()
                ));
                return None;
            }
            return Some(selector);
        }
        if self.index.enabled {
            let matching: Vec<TargetSelector> = candidates
                .iter()
                .filter(|candidate| {
                    self.index
                        .tests
                        .get(&(candidate.name.clone(), candidate.kind))
                        .is_some_and(|tests| tests.contains(&name.test_path))
                })
                .cloned()
                .collect();
            if matching.len() == 1 {
                return Some(matching[0].clone());
            }
            let described = candidates
                .iter()
                .map(|candidate| format!("{}:{}", candidate.name, candidate.kind.as_str()))
                .collect::<Vec<_>>()
                .join(", ");
            if matching.is_empty() {
                self.record_protocol_error(format!(
                    "nextest test {raw:?} is ambiguous between targets {described} and none contains its test name"
                ));
            } else {
                self.record_protocol_error(format!(
                    "nextest test {raw:?} is ambiguous between targets {described} which all contain its test name; refusing to guess"
                ));
            }
            return None;
        }
        let described = candidates
            .iter()
            .map(|candidate| format!("{}:{}", candidate.name, candidate.kind.as_str()))
            .collect::<Vec<_>>()
            .join(", ");
        self.record_protocol_error(format!(
            "nextest test {raw:?} is ambiguous between targets {described}; refusing to guess"
        ));
        None
    }

    fn handle_event(&mut self, event: NextestLibtestEvent, results: &mut Vec<TestResult>) {
        match event.kind.as_str() {
            "suite" => {
                self.saw_protocol_event = true;
                let Some(meta) = &event.nextest else {
                    self.record_protocol_error(
                        "nextest suite event carried no `nextest` metadata; expected libtest-json-plus v0.1"
                            .to_owned(),
                    );
                    return;
                };
                let Some(kind) = TargetKind::from_nextest(&meta.kind) else {
                    self.record_protocol_error(format!(
                        "nextest suite reported unsupported target kind {:?} for crate {:?} binary {:?}",
                        meta.kind, meta.crate_name, meta.test_binary
                    ));
                    return;
                };
                self.suites.insert(NextestSuiteDescriptor {
                    crate_name: meta.crate_name.clone(),
                    test_binary: meta.test_binary.clone(),
                    kind,
                });
            }
            "test" => {
                self.saw_protocol_event = true;
                let Some(raw) = event.name.as_deref() else {
                    self.record_protocol_error(
                        "nextest test event did not carry a name".to_owned(),
                    );
                    return;
                };
                let parsed_name = match parse_nextest_test_name(raw) {
                    Ok(name) => name,
                    Err(error) => {
                        self.record_protocol_error(error);
                        return;
                    }
                };
                let event_name = event.event.as_deref().unwrap_or("");
                let finished = matches!(
                    event_name,
                    "ok" | "failed" | "ignored" | "timeout" | "exec-fail"
                );
                if finished {
                    self.saw_finished_test = true;
                }
                if event_name == "started" {
                    return;
                }
                if !finished {
                    return;
                }
                let Some(target) = self.nextest_target(&parsed_name, raw) else {
                    return;
                };
                let parent = format!("{}:{}:{}", self.root_id, target.name, target.kind.as_str());
                let item_id = format!("{}:{}", parent, parsed_name.test_path);
                let (status, failure_message, output) = match event_name {
                    "ok" => (TestStatus::Passed, None, None),
                    "ignored" => (
                        TestStatus::Skipped,
                        None,
                        event
                            .message
                            .as_deref()
                            .filter(|message| !message.is_empty())
                            .map(|message| bound_text(message, MAX_FAILURE_BYTES)),
                    ),
                    "failed" | "timeout" | "exec-fail" => {
                        let message = event
                            .stdout
                            .as_deref()
                            .filter(|text| !text.is_empty())
                            .map(|text| bound_text(text, MAX_FAILURE_BYTES))
                            .or_else(|| {
                                event
                                    .reason
                                    .as_deref()
                                    .filter(|text| !text.is_empty())
                                    .map(|text| bound_text(text, MAX_FAILURE_BYTES))
                            });
                        (TestStatus::Failed, message, None)
                    }
                    _ => return,
                };
                if status == TestStatus::Failed {
                    self.failed_results += 1;
                }
                results.push(TestResult {
                    item_id,
                    parent_id: Some(parent.clone()),
                    suite_ids: vec![parent],
                    status,
                    duration_ms: Self::duration_ms(event.exec_time),
                    failure_message,
                    expected: None,
                    actual: None,
                    location: None,
                    output,
                });
            }
            _ => {}
        }
    }

    fn handle_line(&mut self, line: &str, results: &mut Vec<TestResult>) {
        let line = line.trim();
        if line.is_empty() || !line.starts_with('{') {
            return;
        }
        let json_like = line.contains("\"type\"");
        match serde_json::from_str::<NextestLibtestEvent>(line) {
            Ok(event) => self.handle_event(event, results),
            Err(error) if json_like => self.record_protocol_error(format!(
                "malformed nextest JSON event ({error}): {}",
                bound_text(line, 512)
            )),
            Err(_) => {}
        }
    }

    fn finish_results(&mut self, results: &mut Vec<TestResult>) {
        if !self.line_buffer.is_empty() {
            let line = std::mem::take(&mut self.line_buffer);
            self.handle_line(&line, results);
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
            self.handle_line(&line, &mut results);
        }
        results
    }

    fn finish(&mut self, exit: &CommandExit) -> Result<Vec<TestResult>, TestError> {
        let mut results = Vec::new();
        self.finish_results(&mut results);
        let mut error_message = None;
        if !self.protocol_errors.is_empty() {
            let mut message = String::from("cargo nextest output could not be attributed safely: ");
            message.push_str(&self.protocol_errors.join("; "));
            if let Some(code) = exit.exit_code
                && code != 0
            {
                message.push_str(&format!(" (process exit {code})"));
            }
            error_message = Some(message);
        } else {
            match exit.exit_code {
                Some(0) => {
                    if !self.saw_protocol_event {
                        error_message = Some(
                            "cargo nextest produced no libtest-json-plus events (is the installed nextest too old for --message-format-version 0.1?)"
                                .to_owned(),
                        );
                    }
                }
                None => {
                    error_message = Some(
                        "cargo nextest process terminated before reporting results".to_owned(),
                    );
                }
                Some(code) => {
                    if !self.saw_finished_test {
                        error_message = Some(format!(
                            "cargo nextest exited with code {code} without reporting any finished tests"
                        ));
                    } else if self.failed_results == 0 || code != 100 {
                        error_message = Some(format!(
                            "cargo nextest exited with code {code} after reporting test results without an explaining failure"
                        ));
                    }
                }
            }
        }
        if let Some(message) = error_message {
            results.push(run_result(
                &TestStatus::Errored,
                &bound_text(&message, MAX_FAILURE_BYTES),
            ));
        }
        Ok(results)
    }
}

fn parse_nextest_test_name(raw: &str) -> Result<NextestTestName, String> {
    let (prefix, test_part) = raw
        .split_once('$')
        .ok_or_else(|| format!("nextest test name {raw:?} has no '$' crate::binary prefix"))?;
    let (crate_name, binary_part) = prefix
        .split_once("::")
        .ok_or_else(|| format!("nextest test name {raw:?} has no 'crate::binary' prefix"))?;
    if crate_name.is_empty() {
        return Err(format!("nextest test name {raw:?} has an empty crate name"));
    }
    let (test_binary, _stress) = match binary_part.rsplit_once("@stress-") {
        Some((binary, index))
            if !index.is_empty() && index.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            (binary, Some(index))
        }
        _ => (binary_part, None),
    };
    if test_binary.is_empty() {
        return Err(format!(
            "nextest test name {raw:?} has an empty binary name"
        ));
    }
    let test_path = match test_part.rsplit_once('#') {
        Some((path, attempt))
            if !attempt.is_empty() && attempt.chars().all(|ch| ch.is_ascii_digit()) =>
        {
            path
        }
        _ => test_part,
    };
    if test_path.is_empty() {
        return Err(format!("nextest test name {raw:?} has an empty test path"));
    }
    Ok(NextestTestName {
        crate_name: crate_name.to_owned(),
        test_binary: test_binary.to_owned(),
        test_path: test_path.to_owned(),
    })
}

// ---------------------------------------------------------------------------
// Small shared helpers
// ---------------------------------------------------------------------------

fn error_excerpt(text: &str) -> String {
    let mut errors = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("error[") || trimmed.starts_with("error:") {
            errors.push(trimmed.to_owned());
            if errors.len() >= 2 {
                break;
            }
        }
    }
    if errors.is_empty() {
        first_effective_line(text)
    } else {
        errors.join(" | ")
    }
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

fn basename(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_owned()
}

fn is_executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        fs::metadata(path)
            .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        fs::metadata(path).map(|m| m.is_file()).unwrap_or(false)
    }
}

/// Truncate a message at a UTF-8 boundary with the shared truncation marker.
fn bound_text(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut bounded = text[..end].to_owned();
    bounded.push_str(crate::process::TRUNCATION_MARKER);
    bounded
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nextest_name_parser_strips_stress_and_retry_suffixes() {
        let parsed = parse_nextest_test_name("pkg::bin@stress-2$tests::inner#3").unwrap();
        assert_eq!(parsed.crate_name, "pkg");
        assert_eq!(parsed.test_binary, "bin");
        assert_eq!(parsed.test_path, "tests::inner");
        assert!(parse_nextest_test_name("no_prefix").is_err());
        assert!(parse_nextest_test_name("pkg::bin$").is_err());
    }

    #[test]
    fn compile_diagnostics_exclude_cargo_test_failure_summaries() {
        assert!(is_compile_diagnostic("error[E0433]: unresolved"));
        assert!(is_compile_diagnostic(
            "error: could not compile `x` (lib test)"
        ));
        assert!(!is_compile_diagnostic(
            "error: test failed, to rerun pass `-p x --lib`"
        ));
        assert!(!is_compile_diagnostic("error: 2 targets failed:"));
    }

    #[test]
    fn glob_match_supports_classes_and_question_marks() {
        assert!(glob_match("pkg-?", "pkg-a"));
        assert!(glob_match("crates/*/one", "crates/a/one"));
        assert!(glob_match("pkg-[ab]", "pkg-b"));
        assert!(glob_match("pkg-[!ab]", "pkg-c"));
        assert!(!glob_match("pkg-[ab]", "pkg-c"));
    }

    #[test]
    fn toml_arrays_strip_comments_and_quoted_hashes() {
        let text = "members = [\"a\", # comment\n  \"b#hash\",\n]\n";
        let mut lines = text.lines();
        let first = lines.next().unwrap();
        let (_, value) = first.split_once('=').unwrap();
        let entries = parse_string_array(value.trim(), &mut lines);
        assert_eq!(entries, vec!["a", "b#hash"]);
    }

    #[test]
    fn source_file_parser_tracks_path_attributes_and_tests() {
        let parsed = parse_source_file(
            "#[cfg(test)]\n#[path = \"alt.rs\"]\nmod alt;\n#[test]\nfn direct() {}\n",
        );
        assert_eq!(parsed.out_of_line.len(), 1);
        assert_eq!(parsed.out_of_line[0].name, "alt");
        assert_eq!(parsed.out_of_line[0].path_attr.as_deref(), Some("alt.rs"));
        assert_eq!(parsed.tests.len(), 1);
        assert_eq!(parsed.tests[0].name, "direct");
    }

    #[test]
    fn scanner_resolves_path_attribute_module_files() {
        let root = std::env::temp_dir().join(format!(
            "elucid-scan-path-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(root.join("src/custom")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"scan\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n",
        )
        .unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "#[cfg(test)]\n#[path = \"custom/alt.rs\"]\nmod alt;\n",
        )
        .unwrap();
        fs::write(
            root.join("src/custom/alt.rs"),
            "#[test]\nfn alt_test() {}\n",
        )
        .unwrap();
        let model = package_model(&root).expect("model");
        let scan = scan_package_targets(&root, &root, &model);
        let locations = scan
            .locations
            .get(&("scan".to_owned(), "lib".to_owned()))
            .expect("lib locations");
        let (file, line) = locations
            .get("alt::alt_test")
            .expect("path-attribute test location");
        assert_eq!(file, &PathBuf::from("src/custom/alt.rs"));
        assert_eq!(*line, 2);
        fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn list_header_parser_handles_running_executable_and_doctests() {
        assert!(matches!(
            parse_test_header_line("     Running unittests src/lib.rs (target/debug/deps/x)"),
            Some(TestHeader::Target { path }) if path == "src/lib.rs"
        ));
        assert!(matches!(
            parse_test_header_line("     Executable unittests src/lib.rs (target/debug/deps/x)"),
            Some(TestHeader::Target { .. })
        ));
        assert!(matches!(
            parse_test_header_line("     Running tests/integration.rs (target/debug/deps/x)"),
            Some(TestHeader::Target { path }) if path == "tests/integration.rs"
        ));
        assert!(matches!(
            parse_test_header_line("   Doc-tests api"),
            Some(TestHeader::Doctests)
        ));
        assert!(parse_test_header_line("running 2 tests").is_none());
    }
}
