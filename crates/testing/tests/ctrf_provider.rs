//! Task 4 tests: the generic CTRF provider/config/report/coverage rules, the
//! built-in registry and availability API, and the post-exit artifact
//! snapshot/collector used by the Task 5 service. Temp projects use only
//! `std::env::temp_dir`; no external tools, no network, no sleeps.

use engine_testing::{
    CARGO_PROVIDER_ID, CTRF_PROVIDER_ID, CTRF_PROVIDER_LABEL, CancelToken, CommandOutput,
    CtrfProvider, CtrfReport, ProviderStatus, TestArtifacts, TestCatalog, TestCatalogError,
    TestCatalogReport, TestCommand, TestCoverageSummary, TestError, TestItem, TestItemKind,
    TestLocation, TestPlanContext, TestProfile, TestProfileKind, TestProvider,
    TestProviderRegistry, TestRoot, TestRunRequest, TestScope, TestStatus, VITEST_PROVIDER_ID,
    built_in_registry, collect_test_artifacts, parse_ctrf_coverage_summary, parse_ctrf_report,
    snapshot_test_artifacts,
};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

const RUN_START_MS: u64 = 1_700_000_000_000;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Temp project, JSON fixtures and shared helpers
// ---------------------------------------------------------------------------

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!(
            "engine-testing-ctrf-{label}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp project");
        let path = fs::canonicalize(&path).expect("canonical temp project");
        Self { path }
    }

    fn root(&self) -> &Path {
        &self.path
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.path.join(relative)
    }

    fn write(&self, relative: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent directory");
        }
        fs::write(&path, contents).expect("write temp file");
        path
    }

    fn write_config(&self, contents: impl AsRef<[u8]>) -> PathBuf {
        self.write(".engine/tests.json", contents)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

const BASE_CONFIG: &str = r#"{
  "version": 1,
  "commands": [
    {
      "id": "browser",
      "label": "Browser tests",
      "program": "fake-browser",
      "args": ["run", "--project", "browser"],
      "cwd": ".",
      "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"},
      "coverage": {"format": "istanbul-json-summary", "path": ".engine/test-reports/coverage-summary.json"}
    },
    {
      "id": "api",
      "label": "API tests",
      "program": "fake-api",
      "args": ["--json", ".engine/test-reports/api.json"],
      "cwd": ".",
      "report": {"format": "ctrf", "path": ".engine/test-reports/api.json"}
    }
  ]
}"#;

const LITERAL_CONFIG: &str = r#"{
  "version": 1,
  "commands": [
    {
      "id": "browser",
      "label": "Browser tests",
      "program": "fake-runner",
      "args": ["run", "--out", ".engine/test-reports/browser.json", "$HOME", "*.spec.ts"],
      "cwd": ".",
      "report": {"format": "ctrf", "path": ".engine/test-reports/browser.json"},
      "coverage": {"format": "istanbul-json-summary", "path": ".engine/test-reports/coverage-summary.json"}
    }
  ]
}"#;

fn browser_command(cwd: &str, report_path: &str) -> Value {
    json!({
        "id": "browser",
        "label": "Browser tests",
        "program": "fake-runner",
        "args": ["--out", report_path],
        "cwd": cwd,
        "report": {"format": "ctrf", "path": report_path}
    })
}

fn config_with_commands(commands: Value) -> String {
    json!({"version": 1, "commands": commands}).to_string()
}

fn one_command_config(cwd: &str, report_path: &str, coverage: Option<(&str, &str)>) -> String {
    let mut command = browser_command(cwd, report_path);
    if let Some((format, path)) = coverage {
        command["coverage"] = json!({"format": format, "path": path});
    }
    config_with_commands(json!([command]))
}

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(relative)
}

fn read_fixture(relative: &str) -> String {
    fs::read_to_string(fixture(relative)).expect("fixture readable")
}

fn report_value(tests: Value) -> Value {
    let tests_array = tests.as_array().cloned().unwrap_or_default();
    let mut passed = 0u64;
    let mut failed = 0u64;
    let mut skipped = 0u64;
    let mut pending = 0u64;
    let mut other = 0u64;
    for test in &tests_array {
        match test.get("status").and_then(Value::as_str) {
            Some("passed") => passed += 1,
            Some("failed") => failed += 1,
            Some("skipped") => skipped += 1,
            Some("pending") => pending += 1,
            Some("other") => other += 1,
            _ => {}
        }
    }
    json!({
        "reportFormat": "CTRF",
        "specVersion": "0.3.0",
        "results": {
            "tool": {"name": "fake"},
            "summary": {
                "tests": tests_array.len() as u64,
                "passed": passed,
                "failed": failed,
                "skipped": skipped,
                "pending": pending,
                "other": other,
                "start": RUN_START_MS,
                "stop": RUN_START_MS + 12
            },
            "tests": tests
        }
    })
}

fn report_with_errors(tests: Value, errors: Value) -> Value {
    let mut value = report_value(tests);
    value["results"]["errors"] = errors;
    value
}

fn minimal_report_value() -> Value {
    report_value(json!([{
        "name": "adds numbers",
        "status": "passed",
        "duration": 12
    }]))
}

fn fresh_report_json(run_start: u64, tests: Value) -> String {
    let mut value = report_value(tests);
    value["results"]["summary"]["start"] = json!(run_start);
    value["results"]["summary"]["stop"] = json!(run_start + 50);
    value.to_string()
}

fn parse_in(project: &TempDir, value: &Value) -> Result<CtrfReport, TestError> {
    parse_ctrf_report(
        "ctrf:browser",
        project.root(),
        project.root(),
        &value.to_string(),
    )
}

fn parse_raw(project: &TempDir, json: &str) -> Result<CtrfReport, TestError> {
    parse_ctrf_report("ctrf:browser", project.root(), project.root(), json)
}

fn set_mtime(path: &Path, millis: u64) {
    let file = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open file for mtime");
    file.set_times(fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_millis(millis)))
        .expect("set mtime");
}

fn provider_error_message(error: TestError) -> String {
    match error {
        TestError::Provider { message, .. } => message,
        other => panic!("expected TestError::Provider, got {other:?}"),
    }
}

fn expect_provider_error(error: TestError, fragment: &str) {
    let message = provider_error_message(error);
    assert!(
        message.contains(fragment),
        "expected '{fragment}' in provider error '{message}'"
    );
}

fn assert_bounded_error(message: &str, context: &str) {
    assert!(
        message.len() <= 512 * 1024,
        "{context}: error message is {} bytes, above 512 KiB",
        message.len()
    );
    assert!(
        message.contains(engine_testing::TRUNCATION_MARKER),
        "{context}: expected a truncation marker"
    );
}

fn assert_roots_error(provider: &CtrfProvider, project: &TempDir, fragment: &str) {
    let error = provider
        .roots(project.root())
        .expect_err("expected roots to fail");
    expect_provider_error(error, fragment);
}

fn assert_plan_error(
    provider: &CtrfProvider,
    project: &TempDir,
    root: &TestRoot,
    profile: &TestProfile,
    scope: &TestScope,
    fragment: &str,
) {
    let error = provider
        .plan(root, profile, scope, &plan_context(project))
        .expect_err("expected plan to fail");
    expect_provider_error(error, fragment);
}

fn load_root(provider: &CtrfProvider, project: &TempDir, id: &str) -> TestRoot {
    provider
        .roots(project.root())
        .expect("roots")
        .into_iter()
        .find(|root| root.id == id)
        .unwrap_or_else(|| panic!("missing root {id}"))
}

fn profile(root: &TestRoot, id: &str) -> TestProfile {
    root.profiles
        .iter()
        .find(|profile| profile.id == id)
        .unwrap_or_else(|| panic!("missing profile {id}"))
        .clone()
}

fn plan_context(project: &TempDir) -> TestPlanContext {
    TestPlanContext {
        run_id: "run-1".to_owned(),
        project_root: project.root().to_path_buf(),
        report_dir: project.path("app-data/run-reports/run-1"),
        catalog: TestCatalog {
            roots: Vec::new(),
            items: Vec::new(),
        },
    }
}

fn collect_ctrf(
    project: &TempDir,
    report_paths: &[PathBuf],
    coverage_report: Option<&Path>,
    snapshot: &engine_testing::TestArtifactSnapshot,
) -> TestArtifacts {
    collect_test_artifacts(
        CTRF_PROVIDER_ID,
        project.root(),
        "ctrf:browser",
        project.root(),
        report_paths,
        coverage_report,
        snapshot,
        RUN_START_MS,
    )
}

fn coverage_summary_value() -> Value {
    json!({
        "total": {
            "lines": {"total": 5, "covered": 4, "skipped": 0, "pct": 80},
            "statements": {"total": 7, "covered": 5, "skipped": 0, "pct": 71.42},
            "functions": {"total": 2, "covered": 1, "skipped": 0, "pct": 50},
            "branches": {"total": 4, "covered": 3, "skipped": 0, "pct": 75}
        },
        "src/a.ts": {
            "lines": {"total": 99, "covered": 0, "skipped": 0, "pct": 0},
            "statements": {"total": 99, "covered": 0, "skipped": 0, "pct": 0},
            "functions": {"total": 99, "covered": 0, "skipped": 0, "pct": 0},
            "branches": {"total": 99, "covered": 0, "skipped": 0, "pct": 0}
        }
    })
}

#[derive(Debug, Default)]
struct PanicRunner {
    calls: Mutex<usize>,
}

impl PanicRunner {
    fn calls(&self) -> usize {
        *self.calls.lock().expect("lock")
    }
}

impl engine_testing::CommandRunner for PanicRunner {
    fn capture(
        &self,
        _command: &TestCommand,
        _cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError> {
        *self.calls.lock().expect("lock") += 1;
        panic!("test commands must not be executed here");
    }
}

#[derive(Debug, Clone)]
enum FakeRoots {
    Roots(Vec<TestRoot>),
    Error(&'static str),
    OwnedError(String),
}

#[derive(Debug, Clone)]
enum FakeDiscover {
    Items(Vec<TestItem>),
    Error(&'static str),
    OwnedError(String),
}

#[derive(Debug)]
struct FakeProvider {
    id: &'static str,
    label: &'static str,
    roots: FakeRoots,
    discover: FakeDiscover,
}

impl FakeProvider {
    fn ok(id: &'static str, label: &'static str, roots: Vec<TestRoot>) -> Self {
        Self {
            id,
            label,
            roots: FakeRoots::Roots(roots),
            discover: FakeDiscover::Items(Vec::new()),
        }
    }

    fn roots_error(id: &'static str, label: &'static str, message: &'static str) -> Self {
        Self {
            id,
            label,
            roots: FakeRoots::Error(message),
            discover: FakeDiscover::Items(Vec::new()),
        }
    }

    fn roots_owned_error(id: &'static str, label: &'static str, message: String) -> Self {
        Self {
            id,
            label,
            roots: FakeRoots::OwnedError(message),
            discover: FakeDiscover::Items(Vec::new()),
        }
    }

    fn with_discovery(mut self, discover: FakeDiscover) -> Self {
        self.discover = discover;
        self
    }

    fn with_owned_discovery_error(mut self, message: String) -> Self {
        self.discover = FakeDiscover::OwnedError(message);
        self
    }
}

impl TestProvider for FakeProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn roots(&self, _project_root: &Path) -> Result<Vec<TestRoot>, TestError> {
        match &self.roots {
            FakeRoots::Roots(roots) => Ok(roots.clone()),
            FakeRoots::Error(message) => Err(TestError::Provider {
                provider: self.id.to_owned(),
                message: (*message).to_owned(),
            }),
            FakeRoots::OwnedError(message) => Err(TestError::Provider {
                provider: self.id.to_owned(),
                message: message.clone(),
            }),
        }
    }

    fn discover(
        &self,
        root: &TestRoot,
        _runner: &dyn engine_testing::CommandRunner,
    ) -> Result<TestCatalog, TestError> {
        match &self.discover {
            FakeDiscover::Items(items) => Ok(TestCatalog {
                roots: vec![root.clone()],
                items: items.clone(),
            }),
            FakeDiscover::Error(message) => Err(TestError::Provider {
                provider: self.id.to_owned(),
                message: (*message).to_owned(),
            }),
            FakeDiscover::OwnedError(message) => Err(TestError::Provider {
                provider: self.id.to_owned(),
                message: message.clone(),
            }),
        }
    }

    fn plan(
        &self,
        _root: &TestRoot,
        _profile: &TestProfile,
        _scope: &TestScope,
        _context: &TestPlanContext,
    ) -> Result<engine_testing::TestPlan, TestError> {
        Err(TestError::Provider {
            provider: self.id.to_owned(),
            message: "fake provider cannot plan".to_owned(),
        })
    }
}

fn fake_root(id: &str, provider_id: &str, runnable: bool) -> TestRoot {
    TestRoot {
        id: id.to_owned(),
        provider_id: provider_id.to_owned(),
        label: format!("{id} label"),
        cwd: PathBuf::from("/fake"),
        profiles: vec![TestProfile {
            id: "run".to_owned(),
            label: "Run".to_owned(),
            kind: TestProfileKind::Run,
            supported: runnable,
            reason: (!runnable).then(|| "run is unavailable".to_owned()),
        }],
    }
}

// ---------------------------------------------------------------------------
// Configuration and roots
// ---------------------------------------------------------------------------

#[test]
fn missing_config_and_empty_commands_list_no_roots() {
    let project = TempDir::new("missing-config");
    let provider = CtrfProvider::new(project.root());
    assert_eq!(provider.id(), CTRF_PROVIDER_ID);
    assert_eq!(provider.label(), CTRF_PROVIDER_LABEL);
    let roots = provider
        .roots(project.root())
        .expect("missing config is absence");
    assert!(roots.is_empty());

    project.write_config(r#"{"version":1,"commands":[]}"#);
    let roots = provider
        .roots(project.root())
        .expect("empty commands is valid");
    assert!(roots.is_empty());
}

#[test]
fn valid_config_lists_roots_profiles_and_declared_coverage() {
    let project = TempDir::new("valid-config");
    project.write_config(BASE_CONFIG);
    let provider = CtrfProvider::new(project.root());
    let roots = provider.roots(project.root()).expect("roots");

    assert_eq!(roots.len(), 2);
    assert_eq!(roots[0].id, "ctrf:browser");
    assert_eq!(roots[0].provider_id, "ctrf");
    assert_eq!(roots[0].label, "Browser tests");
    assert_eq!(roots[0].cwd, project.root());
    let ids: Vec<&str> = roots[0].profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["run", "watch", "coverage", "debug"]);
    assert!(profile(&roots[0], "run").supported);
    assert_eq!(profile(&roots[0], "run").kind, TestProfileKind::Run);
    assert!(profile(&roots[0], "watch").supported);
    assert_eq!(profile(&roots[0], "watch").kind, TestProfileKind::Watch);
    assert!(profile(&roots[0], "coverage").supported);
    assert!(profile(&roots[0], "coverage").reason.is_none());
    let debug = profile(&roots[0], "debug");
    assert_eq!(debug.kind, TestProfileKind::Debug);
    assert!(!debug.supported);
    assert!(debug.reason.unwrap_or_default().contains("debug adapter"));

    assert_eq!(roots[1].id, "ctrf:api");
    let coverage = profile(&roots[1], "coverage");
    assert_eq!(coverage.kind, TestProfileKind::Coverage);
    assert!(!coverage.supported);
    assert!(
        coverage
            .reason
            .unwrap_or_default()
            .contains("no coverage report")
    );

    // Listing roots never creates the dedicated report directory.
    assert!(!project.path(".engine/test-reports").exists());
}

#[test]
fn invalid_config_json_utf8_bom_and_trailing_bytes_are_visible_errors() {
    let project = TempDir::new("config-encoding");
    let provider = CtrfProvider::new(project.root());

    project.write_config("not json");
    assert_roots_error(&provider, &project, "invalid JSON");

    project.write_config([0xff_u8, 0xfe]);
    assert_roots_error(&provider, &project, "UTF-8");

    let mut bom_config = vec![0xef, 0xbb, 0xbf];
    bom_config.extend_from_slice(BASE_CONFIG.as_bytes());
    project.write_config(&bom_config);
    let error = provider.roots(project.root()).expect_err("BOM rejected");
    let message = error.to_string();
    assert!(
        message.contains("invalid JSON") || message.contains("UTF-8"),
        "unexpected BOM error: {message}"
    );

    project.write_config(format!("{BASE_CONFIG}x"));
    assert_roots_error(&provider, &project, "invalid JSON");
}

#[test]
fn config_rejects_versions_unknown_fields_duplicate_ids_and_bad_formats() {
    let project = TempDir::new("config-structure");
    let provider = CtrfProvider::new(project.root());

    project.write_config(r#"{"version":2,"commands":[]}"#);
    assert_roots_error(&provider, &project, "unsupported version 2");

    project.write_config(r#"{"version":1,"commands":[],"vendor":true}"#);
    assert_roots_error(&provider, &project, "unknown field");

    let mut command = browser_command(".", ".engine/test-reports/browser.json");
    command["shell"] = json!(true);
    project.write_config(config_with_commands(json!([command])));
    assert_roots_error(&provider, &project, "unknown field");

    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    let duplicate = json!([
        browser_command(".", ".engine/test-reports/browser.json"),
        browser_command(".", ".engine/test-reports/browser.json")
    ]);
    project.write_config(config_with_commands(duplicate));
    assert_roots_error(&provider, &project, "duplicate id");

    let mut wrong_report = browser_command(".", ".engine/test-reports/browser.json");
    wrong_report["report"]["format"] = json!("junit");
    project.write_config(config_with_commands(json!([wrong_report])));
    assert_roots_error(&provider, &project, "report.format");

    let mut wrong_coverage = browser_command(".", ".engine/test-reports/browser.json");
    wrong_coverage["coverage"] =
        json!({"format": "lcov", "path": ".engine/test-reports/coverage.info"});
    project.write_config(config_with_commands(json!([wrong_coverage])));
    assert_roots_error(&provider, &project, "coverage.format");

    let mut no_args = browser_command(".", ".engine/test-reports/browser.json");
    no_args.as_object_mut().expect("object").remove("args");
    project.write_config(config_with_commands(json!([no_args])));
    assert_roots_error(&provider, &project, "args");

    let mut empty_id = browser_command(".", ".engine/test-reports/browser.json");
    empty_id["id"] = json!("");
    project.write_config(config_with_commands(json!([empty_id])));
    assert_roots_error(&provider, &project, "id must not be empty");

    let mut empty_label = browser_command(".", ".engine/test-reports/browser.json");
    empty_label["label"] = json!("");
    project.write_config(config_with_commands(json!([empty_label])));
    assert_roots_error(&provider, &project, "label must not be empty");

    let mut empty_program = browser_command(".", ".engine/test-reports/browser.json");
    empty_program["program"] = json!("");
    project.write_config(config_with_commands(json!([empty_program])));
    assert_roots_error(&provider, &project, "program must not be empty");
}

#[test]
fn config_rejects_traversal_absolute_nul_empty_and_outside_paths() {
    let project = TempDir::new("config-paths");
    let provider = CtrfProvider::new(project.root());

    let cases: Vec<(&str, String, &str)> = vec![
        (
            "cwd parent",
            one_command_config("../outside", ".engine/test-reports/browser.json", None),
            "..",
        ),
        (
            "cwd absolute",
            one_command_config("/tmp", ".engine/test-reports/browser.json", None),
            "project-root-relative",
        ),
        (
            "report parent",
            one_command_config(".", "../browser.json", None),
            "..",
        ),
        (
            "report absolute",
            one_command_config(".", "/tmp/browser.json", None),
            "project-root-relative",
        ),
        (
            "report outside report dir",
            one_command_config(".", "reports/browser.json", None),
            ".engine/test-reports",
        ),
        (
            "report config file",
            one_command_config(".", ".engine/tests.json", None),
            ".engine/test-reports",
        ),
        (
            "report report dir itself",
            one_command_config(".", ".engine/test-reports", None),
            ".engine/test-reports",
        ),
        (
            "report trailing slash",
            one_command_config(".", ".engine/test-reports/browser/", None),
            "name a file",
        ),
        (
            "coverage outside report dir",
            one_command_config(
                ".",
                ".engine/test-reports/browser.json",
                Some(("istanbul-json-summary", "coverage/coverage-summary.json")),
            ),
            ".engine/test-reports",
        ),
        (
            "coverage parent",
            one_command_config(
                ".",
                ".engine/test-reports/browser.json",
                Some((
                    "istanbul-json-summary",
                    ".engine/test-reports/../coverage.json",
                )),
            ),
            "..",
        ),
    ];
    for (name, config, fragment) in cases {
        project.write_config(config);
        let error = provider
            .roots(project.root())
            .expect_err("path config must fail");
        let message = provider_error_message(error);
        assert!(
            message.contains(fragment),
            "case {name}: expected '{fragment}' in '{message}'"
        );
    }

    let mut null_arg = browser_command(".", ".engine/test-reports/browser.json");
    null_arg["args"] = json!(["bad\u{0000}arg"]);
    project.write_config(config_with_commands(json!([null_arg])));
    assert_roots_error(&provider, &project, "NUL");

    let mut null_cwd = browser_command(".", ".engine/test-reports/browser.json");
    null_cwd["cwd"] = json!("bad\u{0000}cwd");
    project.write_config(config_with_commands(json!([null_cwd])));
    assert_roots_error(&provider, &project, "NUL");

    let mut null_report = browser_command(".", ".engine/test-reports/browser.json");
    null_report["report"]["path"] = json!(".engine/test-reports/bad\u{0000}.json");
    project.write_config(config_with_commands(json!([null_report])));
    assert_roots_error(&provider, &project, "NUL");
}

#[test]
fn config_rejects_duplicate_artifact_paths_and_existing_directories() {
    let project = TempDir::new("config-artifacts");
    let provider = CtrfProvider::new(project.root());

    let mut first = browser_command(".", ".engine/test-reports/browser.json");
    first["coverage"] = json!({
        "format": "istanbul-json-summary",
        "path": ".engine/test-reports/coverage-summary.json"
    });
    let mut second = browser_command(".", ".engine/test-reports/browser.json");
    second["id"] = json!("api");
    second["label"] = json!("API tests");
    project.write_config(config_with_commands(json!([first, second])));
    assert_roots_error(&provider, &project, "same file");

    let mut same_report_and_coverage = browser_command(".", ".engine/test-reports/browser.json");
    same_report_and_coverage["coverage"] = json!({
        "format": "istanbul-json-summary",
        "path": ".engine/test-reports/browser.json"
    });
    project.write_config(config_with_commands(json!([same_report_and_coverage])));
    assert_roots_error(&provider, &project, "same file");

    let mut first = browser_command(".", ".engine/test-reports/browser.json");
    first["coverage"] = json!({
        "format": "istanbul-json-summary",
        "path": ".engine/test-reports/coverage-summary.json"
    });
    let mut second = browser_command(".", ".engine/test-reports/api.json");
    second["id"] = json!("api");
    second["label"] = json!("API tests");
    second["coverage"] = json!({
        "format": "istanbul-json-summary",
        "path": ".engine/test-reports/coverage-summary.json"
    });
    project.write_config(config_with_commands(json!([first, second])));
    assert_roots_error(&provider, &project, "same file");

    fs::create_dir_all(project.path(".engine/test-reports/browser.json"))
        .expect("report directory");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    assert_roots_error(&provider, &project, "directory");
}

#[test]
fn config_rejects_symlink_escapes_and_the_config_file_as_artifact() {
    let outside = TempDir::new("symlink-outside");

    // An artifact symlink that resolves outside the report directory.
    let outside_file = outside.write("escape.json", "{}");
    let project = TempDir::new("symlink-report");
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report dir");
    symlink(
        &outside_file,
        project.path(".engine/test-reports/escape.json"),
    )
    .expect("symlink");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/escape.json",
        None,
    ));
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "outside .engine/test-reports");

    // The report directory itself is a symlink outside the project root.
    let project = TempDir::new("symlink-report-dir");
    let outside_dir = TempDir::new("symlink-report-dir-outside");
    outside_dir.write("escape.json", "{}");
    fs::create_dir_all(project.path(".engine")).expect("engine dir");
    symlink(outside_dir.root(), project.path(".engine/test-reports")).expect("dir symlink");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/escape.json",
        None,
    ));
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "real directory");

    // A cwd symlink escaping the project root.
    let project = TempDir::new("symlink-cwd");
    let outside_dir = TempDir::new("symlink-cwd-outside");
    symlink(outside_dir.root(), project.path("tests")).expect("cwd symlink");
    project.write_config(one_command_config(
        "tests",
        ".engine/test-reports/browser.json",
        None,
    ));
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "cwd 'tests' resolves outside");

    // A report symlink that resolves to the config file (outside the report
    // directory) is rejected even though the config file itself exists inside
    // a real report directory's parent.
    let project = TempDir::new("symlink-config-artifact");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/tests.json",
        None,
    ));
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report dir");
    symlink(
        "../tests.json",
        project.path(".engine/test-reports/tests.json"),
    )
    .expect("config file symlink");
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "outside .engine/test-reports");
}

#[test]
fn report_directory_must_be_a_real_canonical_directory() {
    for target in [".", ".engine", "src"] {
        let project = TempDir::new("report-dir-redirect");
        if target == "src" {
            fs::create_dir_all(project.path("src")).expect("src dir");
        }
        project.write_config(one_command_config(
            ".",
            ".engine/test-reports/browser.json",
            None,
        ));
        let target_path = match target {
            "." => project.root().to_path_buf(),
            ".engine" => project.path(".engine"),
            "src" => project.path("src"),
            _ => unreachable!(),
        };
        symlink(target_path, project.path(".engine/test-reports")).expect("report dir symlink");
        let provider = CtrfProvider::new(project.root());
        let error = provider
            .roots(project.root())
            .expect_err("redirected report dir rejected");
        let message = provider_error_message(error);
        assert!(
            message.contains("real directory"),
            "target {target}: {message}"
        );
    }

    // A symlinked .engine ancestor also redirects the report directory.
    let project = TempDir::new("engine-redirect");
    fs::create_dir_all(project.path("real-engine/test-reports")).expect("real engine");
    project.write(
        "real-engine/tests.json",
        one_command_config(".", ".engine/test-reports/browser.json", None),
    );
    symlink(project.path("real-engine"), project.path(".engine")).expect(".engine symlink");
    let provider = CtrfProvider::new(project.root());
    let error = provider
        .roots(project.root())
        .expect_err("redirected .engine rejected");
    let message = provider_error_message(error);
    assert!(message.contains("real directory"), "{message}");
}

#[test]
fn missing_report_leaf_under_an_escaping_ancestor_symlink_is_rejected() {
    let project = TempDir::new("report-leaf-ancestor-escape");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/escape/missing.json",
        None,
    ));
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report dir");
    let outside = TempDir::new("report-leaf-ancestor-escape-outside");
    symlink(outside.root(), project.path(".engine/test-reports/escape"))
        .expect("escaping ancestor symlink");
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "outside .engine/test-reports");
}

#[test]
fn report_files_may_be_symlinks_only_inside_the_real_report_directory() {
    let project = TempDir::new("report-file-symlink-inside");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/link.json",
        None,
    ));
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report dir");
    project.write(
        ".engine/test-reports/target.json",
        report_value(json!([{
            "name": "inside symlink",
            "status": "passed",
            "duration": 1
        }]))
        .to_string(),
    );
    symlink(
        "target.json",
        project.path(".engine/test-reports/link.json"),
    )
    .expect("report file symlink");
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();
    let catalog = provider
        .discover(&root, &runner)
        .expect("symlinked report inside the report directory");
    assert!(
        catalog
            .items
            .iter()
            .any(|item| item.kind == TestItemKind::Test && item.label == "inside symlink")
    );
    assert_eq!(runner.calls(), 0);

    // A report symlink inside the report directory pointing to a project file
    // outside that directory is rejected.
    let project = TempDir::new("report-file-symlink-outside-dir");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/link.json",
        None,
    ));
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report dir");
    project.write(
        "report.json",
        report_value(json!([{
            "name": "outside report dir",
            "status": "passed",
            "duration": 1
        }]))
        .to_string(),
    );
    symlink(
        project.path("report.json"),
        project.path(".engine/test-reports/link.json"),
    )
    .expect("outside report dir symlink");
    let provider = CtrfProvider::new(project.root());
    assert_roots_error(&provider, &project, "outside .engine/test-reports");
}

#[test]
fn discovery_and_collection_reject_a_redirected_report_directory() {
    let project = TempDir::new("redirect-discovery");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    let report_path = project.path(".engine/test-reports/browser.json");
    project.write(
        ".engine/test-reports/browser.json",
        report_value(json!([{
            "name": "before redirect",
            "status": "passed",
            "duration": 1
        }]))
        .to_string(),
    );
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");

    let redirected = project.path("redirected");
    fs::create_dir_all(&redirected).expect("redirected dir");
    project.write(
        "redirected/browser.json",
        report_value(json!([{
            "name": "after redirect",
            "status": "passed",
            "duration": 1
        }]))
        .to_string(),
    );
    fs::remove_dir_all(project.path(".engine/test-reports")).expect("remove report dir");
    symlink(&redirected, project.path(".engine/test-reports")).expect("redirect report dir");

    let runner = PanicRunner::default();
    let error = provider
        .discover(&root, &runner)
        .expect_err("redirected report dir rejected at discovery");
    let message = provider_error_message(error);
    assert!(message.contains("real directory"), "{message}");
    assert_eq!(runner.calls(), 0);

    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    let error = artifacts.result_error.expect("collection rejected");
    assert!(error.contains("real directory"), "{error}");
    assert!(artifacts.results.is_empty());
}

#[test]
fn missing_cwd_is_listed_but_plan_is_an_error_without_creating_it() {
    let project = TempDir::new("missing-cwd");
    project.write_config(one_command_config(
        "missing-dir",
        ".engine/test-reports/browser.json",
        None,
    ));
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    assert_eq!(root.cwd, project.root().join("missing-dir"));

    assert_plan_error(
        &provider,
        &project,
        &root,
        &profile(&root, "run"),
        &TestScope::All,
        "does not exist",
    );
    assert!(!project.path("missing-dir").exists());
    assert!(!project.path(".engine/test-reports").exists());
}

#[test]
fn non_utf8_project_root_preserves_cwd_report_and_argv() {
    let base = TempDir::new("non-utf8");
    let project_root = base
        .root()
        .join(OsString::from_vec(b"project-\xff".to_vec()));
    if fs::create_dir_all(project_root.join(".engine")).is_err() {
        // macOS APFS refuses non-UTF-8 directory names.
        return;
    }
    fs::write(
        project_root.join(".engine/tests.json"),
        one_command_config(".", ".engine/test-reports/browser.json", None),
    )
    .expect("write config");
    let canonical_root = fs::canonicalize(&project_root).expect("canonical non-UTF8 root");

    let provider = CtrfProvider::new(&project_root);
    let roots = provider.roots(&project_root).expect("roots");
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, "ctrf:browser");
    assert_eq!(roots[0].label, "Browser tests");
    assert_eq!(roots[0].cwd, canonical_root);

    let context = TestPlanContext {
        run_id: "run-1".to_owned(),
        project_root: canonical_root.clone(),
        report_dir: canonical_root.join("app-data/run-reports/run-1"),
        catalog: TestCatalog {
            roots: Vec::new(),
            items: Vec::new(),
        },
    };
    let plan = provider
        .plan(
            &roots[0],
            &profile(&roots[0], "run"),
            &TestScope::All,
            &context,
        )
        .expect("plan");
    assert_eq!(plan.commands.len(), 1);
    assert_eq!(plan.commands[0].program, OsString::from("fake-runner"));
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("--out"),
            OsString::from(".engine/test-reports/browser.json")
        ]
    );
    assert_eq!(plan.commands[0].cwd, canonical_root);
    assert!(plan.commands[0].env.is_empty());
    assert_eq!(
        plan.report_paths,
        vec![canonical_root.join(".engine/test-reports/browser.json")]
    );
    assert!(plan.coverage_report.is_none());
}

#[test]
fn roots_discovery_and_plan_do_not_write_config_or_reports() {
    let project = TempDir::new("read-only");
    let config_path = project.write_config(BASE_CONFIG);
    let before = fs::read(&config_path).expect("config bytes");
    let provider = CtrfProvider::new(project.root());
    let runner = PanicRunner::default();

    let roots = provider.roots(project.root()).expect("roots");
    let root = roots
        .iter()
        .find(|root| root.id == "ctrf:browser")
        .expect("browser root");
    let discovered = provider
        .discover(root, &runner)
        .expect("missing report is root-only");
    assert_eq!(discovered.items.len(), 1);
    assert_eq!(runner.calls(), 0);

    let mut context = plan_context(&project);
    context.report_dir = project.path("custom-report-dir");
    let plan = provider
        .plan(root, &profile(root, "run"), &TestScope::All, &context)
        .expect("plan");
    assert_eq!(plan.commands.len(), 1);
    assert_eq!(runner.calls(), 0);

    assert_eq!(fs::read(&config_path).expect("config bytes"), before);
    assert!(!project.path(".engine/test-reports").exists());
    assert!(!project.path("custom-report-dir").exists());
}

// ---------------------------------------------------------------------------
// Plan and scope
// ---------------------------------------------------------------------------

#[test]
fn plan_builds_exact_literal_argv_cwd_env_and_config_report_paths() {
    let project = TempDir::new("plan");
    project.write_config(LITERAL_CONFIG);
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let mut context = plan_context(&project);
    context.report_dir = project.path("ignored-report-dir");

    let run_plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("run plan");
    assert_eq!(run_plan.commands.len(), 1);
    let command = &run_plan.commands[0];
    assert_eq!(command.program, OsString::from("fake-runner"));
    assert_eq!(
        command.args,
        vec![
            OsString::from("run"),
            OsString::from("--out"),
            OsString::from(".engine/test-reports/browser.json"),
            OsString::from("$HOME"),
            OsString::from("*.spec.ts")
        ]
    );
    assert_eq!(command.cwd, project.root());
    assert!(command.env.is_empty());
    assert_eq!(
        run_plan.report_paths,
        vec![project.path(".engine/test-reports/browser.json")]
    );
    assert!(run_plan.coverage_report.is_none());

    let watch_plan = provider
        .plan(&root, &profile(&root, "watch"), &TestScope::All, &context)
        .expect("watch plan");
    assert_eq!(watch_plan.commands, run_plan.commands);
    assert_eq!(watch_plan.report_paths, run_plan.report_paths);
    assert!(watch_plan.coverage_report.is_none());

    let coverage_plan = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::All,
            &context,
        )
        .expect("coverage plan");
    assert_eq!(coverage_plan.commands, run_plan.commands);
    assert_eq!(coverage_plan.report_paths, run_plan.report_paths);
    assert_eq!(
        coverage_plan.coverage_report,
        Some(project.path(".engine/test-reports/coverage-summary.json"))
    );
    assert!(!project.path("ignored-report-dir").exists());
    assert!(!project.path(".engine/test-reports").exists());
}

#[test]
fn plan_accepts_all_and_root_only_item_scopes() {
    let project = TempDir::new("plan-scope");
    project.write_config(BASE_CONFIG);
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let context = plan_context(&project);

    let all = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("all scope");
    let root_items = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: root.id.clone(),
                item_ids: vec![root.id.clone()],
            },
            &context,
        )
        .expect("root-only item scope");
    assert_eq!(all.commands, root_items.commands);
    assert_eq!(all.report_paths, root_items.report_paths);
    assert_eq!(all.coverage_report, root_items.coverage_report);
}

#[test]
fn plan_rejects_narrow_scopes_and_unsupported_profiles() {
    let project = TempDir::new("plan-narrow");
    project.write_config(BASE_CONFIG);
    let provider = CtrfProvider::new(project.root());
    let browser = load_root(&provider, &project, "ctrf:browser");
    let api = load_root(&provider, &project, "ctrf:api");
    let context = plan_context(&project);
    let run = profile(&browser, "run");

    let error = provider
        .plan(
            &browser,
            &run,
            &TestScope::File {
                root_id: browser.id.clone(),
                file: PathBuf::from("tests/a.test.ts"),
            },
            &context,
        )
        .expect_err("file scope rejected");
    expect_provider_error(error, "whole configured command");

    for scope in [
        TestScope::Items {
            root_id: browser.id.clone(),
            item_ids: Vec::new(),
        },
        TestScope::Items {
            root_id: browser.id.clone(),
            item_ids: vec![browser.id.clone(), format!("{}:test:x", browser.id)],
        },
        TestScope::Items {
            root_id: browser.id.clone(),
            item_ids: vec![browser.id.clone(), browser.id.clone()],
        },
    ] {
        let error = provider
            .plan(&browser, &run, &scope, &context)
            .expect_err("non-root item scope rejected");
        expect_provider_error(error, "whole configured command");
    }

    let error = provider
        .plan(
            &browser,
            &run,
            &TestScope::Failed {
                root_id: browser.id.clone(),
                item_ids: vec![format!("{}:test:x", browser.id)],
            },
            &context,
        )
        .expect_err("failed scope rejected");
    expect_provider_error(error, "rerun-failed");

    let error = provider
        .plan(
            &browser,
            &run,
            &TestScope::Items {
                root_id: api.id.clone(),
                item_ids: vec![api.id.clone()],
            },
            &context,
        )
        .expect_err("scope root mismatch");
    assert!(matches!(
        error,
        TestError::ScopeRootMismatch { ref root_id, ref scope_root_id }
            if root_id == &browser.id && scope_root_id == &api.id
    ));

    let debug = profile(&browser, "debug");
    let error = provider
        .plan(&browser, &debug, &TestScope::All, &context)
        .expect_err("debug rejected");
    assert!(matches!(
        error,
        TestError::ProfileUnsupported { ref reason, .. } if reason.contains("debug adapter")
    ));

    let mut unsupported_coverage = profile(&api, "coverage");
    let error = provider
        .plan(&api, &unsupported_coverage, &TestScope::All, &context)
        .expect_err("undeclared coverage rejected");
    assert!(matches!(
        error,
        TestError::ProfileUnsupported { ref reason, .. } if reason.contains("no coverage report")
    ));

    // Even a directly constructed supported coverage profile fails when the
    // config does not declare a coverage report.
    unsupported_coverage.supported = true;
    unsupported_coverage.reason = None;
    let error = provider
        .plan(&api, &unsupported_coverage, &TestScope::All, &context)
        .expect_err("coverage requires a declaration");
    assert!(matches!(
        error,
        TestError::ProfileUnsupported { ref reason, .. } if reason.contains("no coverage report")
    ));
}

#[test]
fn plan_rejects_removed_commands_and_changed_cwd_until_refresh() {
    let project = TempDir::new("plan-stale");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    let provider = CtrfProvider::new(project.root());
    let old_root = load_root(&provider, &project, "ctrf:browser");
    let run = profile(&old_root, "run");
    let context = plan_context(&project);

    let mut api = browser_command(".", ".engine/test-reports/api.json");
    api["id"] = json!("api");
    api["label"] = json!("API tests");
    project.write_config(config_with_commands(json!([api])));
    let error = provider
        .plan(&old_root, &run, &TestScope::All, &context)
        .expect_err("removed command rejected");
    expect_provider_error(error, "no longer configured");

    fs::create_dir_all(project.path("tests")).expect("tests dir");
    project.write_config(one_command_config(
        "tests",
        ".engine/test-reports/browser.json",
        None,
    ));
    let error = provider
        .plan(&old_root, &run, &TestScope::All, &context)
        .expect_err("cwd change requires refresh");
    expect_provider_error(error, "cwd changed");

    let new_root = load_root(&provider, &project, "ctrf:browser");
    assert_eq!(new_root.cwd, project.path("tests"));
    let plan = provider
        .plan(&new_root, &run, &TestScope::All, &context)
        .expect("fresh root plans");
    assert_eq!(plan.commands[0].cwd, project.path("tests"));
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

#[test]
fn discovery_never_runs_commands_and_missing_or_empty_report_is_root_only() {
    let project = TempDir::new("discovery");
    project.write_config(BASE_CONFIG);
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();

    let catalog = provider.discover(&root, &runner).expect("missing report");
    assert_eq!(catalog.roots, vec![root.clone()]);
    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].id, "ctrf:browser");
    assert_eq!(catalog.items[0].kind, TestItemKind::Root);
    assert!(catalog.items[0].runnable);

    project.write(
        ".engine/test-reports/browser.json",
        report_value(json!([])).to_string(),
    );
    let catalog = provider
        .discover(&root, &runner)
        .expect("empty valid report is root-only");
    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].id, "ctrf:browser");

    project.write(".engine/test-reports/browser.json", "not json");
    let error = provider
        .discover(&root, &runner)
        .expect_err("invalid report rejected");
    expect_provider_error(error, "invalid JSON");
    assert_eq!(runner.calls(), 0);
    assert_eq!(provider.roots(project.root()).expect("roots").len(), 2);
}

#[test]
fn discovery_reads_valid_existing_report_without_freshness_and_lists_no_statuses() {
    let project = TempDir::new("discovery-valid");
    project.write_config(BASE_CONFIG);
    project.write("tests/auth.spec.ts", "// test source");
    let report = report_value(json!([{
        "name": "logs in",
        "status": "failed",
        "duration": 7,
        "suite": ["Auth", "Login"],
        "filePath": "tests/auth.spec.ts",
        "line": 12
    }]));
    let report_path = project.write(".engine/test-reports/browser.json", report.to_string());
    // Discovery is not a freshness check: an old mtime and old summary start
    // still describe the current test tree.
    set_mtime(&report_path, 1);

    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();
    let catalog = provider.discover(&root, &runner).expect("discover");
    assert_eq!(runner.calls(), 0);

    let root_item = catalog
        .items
        .iter()
        .find(|item| item.id == "ctrf:browser")
        .expect("root item");
    assert_eq!(root_item.kind, TestItemKind::Root);
    assert!(root_item.runnable);
    assert_eq!(root_item.label, "Browser tests");

    let file_id = "ctrf:browser:file:tests%2Fauth.spec.ts";
    let file_item = catalog
        .items
        .iter()
        .find(|item| item.id == file_id)
        .expect("file item");
    assert_eq!(file_item.kind, TestItemKind::File);
    assert_eq!(file_item.label, "tests/auth.spec.ts");
    assert!(!file_item.runnable);
    assert_eq!(file_item.parent_id.as_deref(), Some("ctrf:browser"));

    let suite_auth = "ctrf:browser:file:tests%2Fauth.spec.ts:suite:Auth";
    let suite_login = "ctrf:browser:file:tests%2Fauth.spec.ts:suite:Auth+Login";
    let auth_item = catalog
        .items
        .iter()
        .find(|item| item.id == suite_auth)
        .expect("first suite");
    assert_eq!(auth_item.kind, TestItemKind::Suite);
    assert_eq!(auth_item.label, "Auth");
    assert_eq!(auth_item.parent_id.as_deref(), Some(file_id));
    assert!(!auth_item.runnable);
    let login_item = catalog
        .items
        .iter()
        .find(|item| item.id == suite_login)
        .expect("nested suite");
    assert_eq!(login_item.kind, TestItemKind::Suite);
    assert_eq!(login_item.label, "Login");
    assert_eq!(login_item.parent_id.as_deref(), Some(suite_auth));
    assert!(!login_item.runnable);

    let test_id = "ctrf:browser:file:tests%2Fauth.spec.ts:suite:Auth+Login:test:logs%20in";
    let test_item = catalog
        .items
        .iter()
        .find(|item| item.id == test_id)
        .expect("test item");
    assert_eq!(test_item.kind, TestItemKind::Test);
    assert_eq!(test_item.label, "logs in");
    assert_eq!(test_item.parent_id.as_deref(), Some(suite_login));
    assert!(!test_item.runnable);
    assert_eq!(
        test_item.location,
        Some(TestLocation {
            file: PathBuf::from("tests/auth.spec.ts"),
            line: Some(12),
            column: None
        })
    );
    // Discovery never attaches a result status or a synthetic "run" row.
    assert!(!catalog.items.iter().any(|item| item.id == "run"));
}

#[test]
fn discovery_lists_items_with_global_errors_without_failing_item_listing() {
    let project = TempDir::new("discovery-global-error");
    project.write_config(BASE_CONFIG);
    let report = report_with_errors(
        json!([{"name": "still listed", "status": "passed", "duration": 1}]),
        json!([{"message": "teardown failed"}]),
    );
    project.write(".engine/test-reports/browser.json", report.to_string());
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();
    let catalog = provider.discover(&root, &runner).expect("valid report");
    assert!(
        catalog
            .items
            .iter()
            .any(|item| item.label == "still listed" && item.kind == TestItemKind::Test)
    );
    assert_eq!(runner.calls(), 0);
}

// ---------------------------------------------------------------------------
// CTRF 0.3 report parsing
// ---------------------------------------------------------------------------

#[test]
fn ctrf_minimal_report_maps_one_passed_test() {
    let project = TempDir::new("parse-minimal");
    let report = parse_in(&project, &minimal_report_value()).expect("minimal report");
    assert_eq!(report.results.len(), 1);
    let result = &report.results[0];
    assert_eq!(result.status, TestStatus::Passed);
    assert_eq!(result.duration_ms, Some(12));
    assert_eq!(
        result.item_id,
        "ctrf:browser:file:@unlocated:test:adds%20numbers"
    );
    assert_eq!(
        result.parent_id.as_deref(),
        Some("ctrf:browser:file:@unlocated")
    );
    assert!(result.suite_ids.is_empty());
    assert!(result.failure_message.is_none());
    assert!(result.expected.is_none());
    assert!(result.actual.is_none());
    assert!(result.location.is_none());
    assert!(result.output.is_none());
    assert!(report.run_errors.is_empty());

    // The root item is added by discovery, not by the report parser.
    assert_eq!(report.items.len(), 2);
    assert_eq!(report.items[0].id, "ctrf:browser:file:@unlocated");
    assert_eq!(report.items[0].kind, TestItemKind::File);
    assert_eq!(report.items[0].label, "(no file)");
    assert!(!report.items[0].runnable);
    assert_eq!(report.items[0].parent_id.as_deref(), Some("ctrf:browser"));
    assert_eq!(report.items[1].id, result.item_id);
    assert_eq!(report.items[1].kind, TestItemKind::Test);
    assert_eq!(report.items[1].label, "adds numbers");
    assert_eq!(
        report.items[1].parent_id.as_deref(),
        Some("ctrf:browser:file:@unlocated")
    );
    assert!(!report.items[1].runnable);
}

#[test]
fn ctrf_status_mapping_preserves_failures_and_raw_status() {
    let project = TempDir::new("parse-statuses");
    let report = parse_in(
        &project,
        &report_value(json!([
            {"name": "p", "status": "passed", "duration": 1},
            {"name": "f", "status": "failed", "duration": 2, "message": "boom", "trace": "at x"},
            {"name": "s", "status": "skipped", "duration": 0},
            {"name": "q", "status": "pending", "duration": 0},
            {"name": "o", "status": "other", "duration": 3, "rawStatus": "xfail"}
        ])),
    )
    .expect("status report");

    let statuses: Vec<TestStatus> = report.results.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        vec![
            TestStatus::Passed,
            TestStatus::Failed,
            TestStatus::Skipped,
            TestStatus::Skipped,
            TestStatus::Errored
        ]
    );
    assert_eq!(
        report
            .results
            .iter()
            .map(|r| r.duration_ms)
            .collect::<Vec<_>>(),
        vec![Some(1), Some(2), Some(0), Some(0), Some(3)]
    );

    let failed = report.results[1]
        .failure_message
        .as_deref()
        .expect("failed message");
    assert!(failed.contains("boom"));
    assert!(failed.contains("at x"));
    let errored = report.results[4]
        .failure_message
        .as_deref()
        .expect("errored message");
    assert!(errored.contains("other"));
    assert!(errored.contains("xfail"));
    assert!(report.results[0].failure_message.is_none());
    assert!(report.results[2].failure_message.is_none());
    assert!(report.results[3].failure_message.is_none());
    assert_eq!(report.results.len(), 5);
    // One synthetic file plus five test items; no attempt/fake result rows.
    assert_eq!(report.items.len(), 6);
    assert_eq!(
        report
            .items
            .iter()
            .filter(|item| item.kind == TestItemKind::Test)
            .count(),
        5
    );
}

#[test]
fn ctrf_suite_location_assertion_and_output_mapping() {
    let project = TempDir::new("parse-location");
    project.write("tests/auth.spec.ts", "// test source");
    let report = parse_in(
        &project,
        &report_value(json!([{
            "name": "logs in",
            "status": "failed",
            "duration": 7,
            "suite": ["Auth", "Login"],
            "filePath": "tests/auth.spec.ts",
            "line": 12,
            "message": "boom",
            "trace": "at login",
            "assertionFailures": [
                {"expected": "200", "actual": "401"},
                {"expected": "x", "actual": "y"}
            ],
            "stdout": ["hello"],
            "stderr": ["warn1", "warn2"]
        }])),
    )
    .expect("location report");

    let result = &report.results[0];
    let file_id = "ctrf:browser:file:tests%2Fauth.spec.ts";
    let suite_auth = format!("{file_id}:suite:Auth");
    let suite_login = format!("{file_id}:suite:Auth+Login");
    assert_eq!(result.item_id, format!("{suite_login}:test:logs%20in"));
    assert_eq!(result.parent_id.as_deref(), Some(suite_login.as_str()));
    assert_eq!(
        result.suite_ids,
        vec![suite_auth.clone(), suite_login.clone()]
    );
    assert_eq!(result.status, TestStatus::Failed);
    assert_eq!(result.duration_ms, Some(7));
    let failure = result.failure_message.as_deref().expect("failure");
    assert!(failure.contains("boom"));
    assert!(failure.contains("at login"));
    assert_eq!(result.expected.as_deref(), Some("200"));
    assert_eq!(result.actual.as_deref(), Some("401"));
    assert_eq!(
        result.location,
        Some(TestLocation {
            file: PathBuf::from("tests/auth.spec.ts"),
            line: Some(12),
            column: None
        })
    );
    assert_eq!(result.output.as_deref(), Some("hello\nwarn1\nwarn2"));

    assert_eq!(report.items.len(), 4);
    let file_item = &report.items[0];
    assert_eq!(file_item.id, file_id);
    assert_eq!(file_item.kind, TestItemKind::File);
    assert_eq!(file_item.label, "tests/auth.spec.ts");
    assert_eq!(file_item.parent_id.as_deref(), Some("ctrf:browser"));
    assert!(!file_item.runnable);
    let auth_item = &report.items[1];
    assert_eq!(auth_item.id, suite_auth);
    assert_eq!(auth_item.kind, TestItemKind::Suite);
    assert_eq!(auth_item.label, "Auth");
    assert_eq!(auth_item.parent_id.as_deref(), Some(file_id));
    let login_item = &report.items[2];
    assert_eq!(login_item.id, suite_login);
    assert_eq!(login_item.kind, TestItemKind::Suite);
    assert_eq!(login_item.label, "Login");
    assert_eq!(login_item.parent_id.as_deref(), Some(suite_auth.as_str()));
    let test_item = &report.items[3];
    assert_eq!(test_item.id, result.item_id);
    assert_eq!(test_item.kind, TestItemKind::Test);
    assert_eq!(test_item.label, "logs in");
    assert_eq!(test_item.parent_id.as_deref(), Some(suite_login.as_str()));
    assert_eq!(
        test_item.location,
        Some(TestLocation {
            file: PathBuf::from("tests/auth.spec.ts"),
            line: Some(12),
            column: None
        })
    );
    assert!(!test_item.runnable);
}

#[test]
fn ctrf_duplicate_identity_requires_unique_non_empty_test_ids() {
    let project = TempDir::new("parse-duplicates");
    project.write("tests/a.spec.ts", "// duplicate identity file");
    project.write("a.spec.ts", "// first file");
    project.write("b.spec.ts", "// second file");
    let report = parse_in(
        &project,
        &report_value(json!([
            {"name": "same", "status": "passed", "duration": 1, "filePath": "tests/a.spec.ts", "testId": "case-a"},
            {"name": "same", "status": "failed", "duration": 2, "filePath": "tests/a.spec.ts", "testId": "case-b"}
        ])),
    )
    .expect("disambiguated duplicate identity");
    assert_eq!(report.results.len(), 2);
    let base = "ctrf:browser:file:tests%2Fa.spec.ts:test:same";
    assert_eq!(report.results[0].item_id, format!("{base}:id:case-a"));
    assert_eq!(report.results[1].item_id, format!("{base}:id:case-b"));
    assert_eq!(
        report
            .items
            .iter()
            .filter(|item| item.kind == TestItemKind::Test)
            .count(),
        2
    );

    let missing_id = report_value(json!([
        {"name": "same", "status": "passed", "duration": 1},
        {"name": "same", "status": "failed", "duration": 2}
    ]));
    let error = parse_in(&project, &missing_id).expect_err("duplicate identity without testId");
    assert!(error.to_string().contains("testId"));

    let duplicate_id = report_value(json!([
        {"name": "same", "status": "passed", "duration": 1, "testId": "same"},
        {"name": "same", "status": "failed", "duration": 2, "testId": "same"}
    ]));
    let error = parse_in(&project, &duplicate_id).expect_err("duplicate testId");
    assert!(error.to_string().contains("duplicate testId"));

    let duplicate_across_files = report_value(json!([
        {"name": "one", "status": "passed", "duration": 1, "filePath": "a.spec.ts", "testId": "global"},
        {"name": "two", "status": "passed", "duration": 1, "filePath": "b.spec.ts", "testId": "global"}
    ]));
    let error = parse_in(&project, &duplicate_across_files).expect_err("global duplicate testId");
    assert!(error.to_string().contains("duplicate testId"));

    let different_files = parse_in(
        &project,
        &report_value(json!([
            {"name": "same", "status": "passed", "duration": 1, "filePath": "a.spec.ts"},
            {"name": "same", "status": "failed", "duration": 2, "filePath": "b.spec.ts"}
        ])),
    )
    .expect("same name in different files is not a duplicate identity");
    assert_eq!(different_files.results.len(), 2);
}

#[test]
fn ctrf_accepts_known_fields_extra_and_0_3_1() {
    let project = TempDir::new("parse-known-fields");
    project.write("src/a.ts", "// source");
    let mut value = report_value(json!([{
        "name": "with extras",
        "status": "passed",
        "duration": 1,
        "id": "123e4567-e89b-12d3-a456-426614174000",
        "testId": "test-id",
        "executionId": "123e4567-e89b-12d3-a456-426614174001",
        "attemptId": "123e4567-e89b-12d3-a456-426614174002",
        "description": "desc",
        "start": 1,
        "stop": 2,
        "suite": ["A"],
        "message": "msg",
        "trace": "trace",
        "assertionFailures": [
            {"message": "m", "trace": "t", "expected": "1", "actual": "2"}
        ],
        "snippet": "snippet",
        "line": 1,
        "rawStatus": "passed",
        "tags": ["tag"],
        "type": "unit",
        "filePath": "src/a.ts",
        "retries": 0,
        "flaky": false,
        "stdout": ["line"],
        "stderr": ["err"],
        "threadId": "thread-1",
        "browser": "chrome",
        "device": "desktop",
        "screenshot": "/tmp/screenshot.png",
        "extra": {"vendor": {"x": 1}}
    }]));
    value["specVersion"] = json!("0.3.1");
    value["reportId"] = json!("123e4567-e89b-12d3-a456-426614174000");
    value["runId"] = json!("run-id");
    value["timestamp"] = json!("2023-11-14T22:13:20Z");
    value["extra"] = json!({"root": true});
    value["results"]["extra"] = json!({"results": true});
    value["results"]["tool"]["version"] = json!("1.0.0");
    value["results"]["tool"]["extra"] = json!({"tool": true});
    value["results"]["summary"]["flaky"] = json!(0);
    value["results"]["summary"]["suites"] = json!(1);
    value["results"]["summary"]["duration"] = json!(12);
    value["results"]["summary"]["extra"] = json!({"summary": true});

    let report = parse_in(&project, &value).expect("known fields and extra accepted");
    assert_eq!(report.results.len(), 1);
    assert_eq!(report.results[0].status, TestStatus::Passed);
    assert_eq!(report.results[0].output.as_deref(), Some("line\nerr"));
    assert_eq!(
        report.results[0].location,
        Some(TestLocation {
            file: PathBuf::from("src/a.ts"),
            line: Some(1),
            column: None
        })
    );
    assert!(report.run_errors.is_empty());
}

#[test]
fn ctrf_rejects_unknown_fields_and_unsupported_versions_and_format() {
    let project = TempDir::new("parse-unknown");

    let mut top_level = minimal_report_value();
    top_level["vendor"] = json!(true);
    let error = parse_in(&project, &top_level).expect_err("top-level vendor rejected");
    assert!(error.to_string().contains("vendor"));

    let mut test_column = minimal_report_value();
    test_column["results"]["tests"][0]["column"] = json!(1);
    let error = parse_in(&project, &test_column).expect_err("test column rejected");
    assert!(error.to_string().contains("column"));

    let mut wrong_format = minimal_report_value();
    wrong_format["reportFormat"] = json!("ctrf");
    let error = parse_in(&project, &wrong_format).expect_err("lowercase format rejected");
    assert!(error.to_string().contains("reportFormat"));

    for version in ["0.4.0", "0.2.0", "0.3", "0.3.0-beta"] {
        let mut value = minimal_report_value();
        value["specVersion"] = json!(version);
        let error = parse_in(&project, &value).expect_err("unsupported version");
        assert!(
            error.to_string().contains(version),
            "version error should name {version}: {error}"
        );
    }

    let mut accepted = minimal_report_value();
    accepted["specVersion"] = json!("0.3.1");
    assert!(parse_in(&project, &accepted).is_ok());
}

#[test]
fn ctrf_rejects_malformed_core_fields_and_summary_order() {
    let project = TempDir::new("parse-malformed");
    let mut cases: Vec<(&str, Value, Option<&str>)> = Vec::new();

    let mut value = minimal_report_value();
    value["results"]["summary"]
        .as_object_mut()
        .expect("summary")
        .remove("start");
    cases.push(("missing summary.start", value, None));

    let mut value = minimal_report_value();
    value["results"]["summary"]
        .as_object_mut()
        .expect("summary")
        .remove("other");
    cases.push(("missing summary.other", value, None));

    let mut value = minimal_report_value();
    value["results"]["summary"]["stop"] = json!(RUN_START_MS - 1);
    cases.push(("summary stop before start", value, Some("summary.stop")));

    for (label, replacement) in [
        ("negative summary count", json!(-1)),
        ("float summary count", json!(1.5)),
        ("string summary count", json!("1")),
    ] {
        let mut value = minimal_report_value();
        value["results"]["summary"]["tests"] = replacement;
        cases.push((label, value, None));
    }

    for (label, replacement) in [
        ("negative duration", json!(-1)),
        ("float duration", json!(1.5)),
        ("string duration", json!("1")),
    ] {
        let mut value = minimal_report_value();
        value["results"]["tests"][0]["duration"] = replacement;
        cases.push((label, value, None));
    }

    let mut value = minimal_report_value();
    value["results"]["tests"][0]
        .as_object_mut()
        .expect("test")
        .remove("duration");
    cases.push(("missing duration", value, None));

    for (label, replacement) in [
        ("string line", json!("12")),
        ("float line", json!(1.5)),
        ("bool line", json!(true)),
    ] {
        let mut value = minimal_report_value();
        value["results"]["tests"][0]["line"] = replacement;
        cases.push((label, value, None));
    }

    let mut value = minimal_report_value();
    value["results"]["tests"][0]["status"] = json!("unknown");
    cases.push(("unknown status", value, None));

    let mut value = minimal_report_value();
    value["results"]["tests"][0]["name"] = json!("");
    cases.push(("empty name", value, Some("name must not be empty")));

    let mut value = minimal_report_value();
    value["results"]["tests"][0]["suite"] = json!([]);
    cases.push(("empty suite", value, Some("suite")));

    let mut value = minimal_report_value();
    value["results"]["tool"]["name"] = json!("");
    cases.push(("empty tool name", value, Some("tool.name")));

    let mut value = minimal_report_value();
    value["results"]["errors"] = json!([]);
    cases.push(("empty errors array", value, Some("must not be empty")));

    let mut value = minimal_report_value();
    value["results"]["errors"] = json!([{}]);
    cases.push(("empty error object", value, Some("empty object")));

    let mut value = minimal_report_value();
    value["results"]["errors"] = json!([{"unexpected": true}]);
    cases.push(("unknown error field", value, None));

    let mut value = minimal_report_value();
    value["results"]["tests"] = json!({});
    cases.push(("tests not an array", value, None));

    let mut value = minimal_report_value();
    value["results"]
        .as_object_mut()
        .expect("results")
        .remove("summary");
    cases.push(("missing summary", value, None));

    let mut value = minimal_report_value();
    value.as_object_mut().expect("root").remove("results");
    cases.push(("missing results", value, None));

    for (label, value, expected) in cases {
        let error = parse_in(&project, &value)
            .err()
            .unwrap_or_else(|| panic!("case {label} should be rejected"));
        let message = error.to_string();
        if let Some(expected) = expected {
            assert!(
                message.contains(expected),
                "case {label}: expected '{expected}' in '{message}'"
            );
        }
    }
}

#[test]
fn ctrf_validates_retry_and_flaky_invariants() {
    let project = TempDir::new("parse-retries");
    let valid = report_value(json!([{
        "name": "r",
        "status": "passed",
        "duration": 30,
        "retries": 2,
        "retryAttempts": [
            {"attempt": 1, "status": "failed", "duration": 10},
            {"attempt": 2, "status": "failed", "duration": 11}
        ],
        "flaky": true
    }]));
    let report = parse_in(&project, &valid).expect("valid retries");
    assert_eq!(report.results.len(), 1);
    assert_eq!(report.results[0].status, TestStatus::Passed);
    assert_eq!(
        report
            .items
            .iter()
            .filter(|item| item.kind == TestItemKind::Test)
            .count(),
        1
    );

    // Attempt history only requires attempt/status; duration is optional and a
    // retry attempt may have any valid status. Flaky means the final status is
    // passed and at least one retry attempt failed.
    let minimal = report_value(json!([{
        "name": "minimal retry",
        "status": "passed",
        "duration": 30,
        "retries": 1,
        "retryAttempts": [{"attempt": 1, "status": "failed"}],
        "flaky": true
    }]));
    assert!(parse_in(&project, &minimal).is_ok());

    let mixed = report_value(json!([{
        "name": "mixed retry",
        "status": "passed",
        "duration": 30,
        "retries": 2,
        "retryAttempts": [
            {"attempt": 1, "status": "failed"},
            {"attempt": 2, "status": "passed"}
        ],
        "flaky": true
    }]));
    assert!(parse_in(&project, &mixed).is_ok());

    let invalid_cases = vec![
        (
            "retries length mismatch",
            json!({"name":"r","status":"passed","duration":1,"retries":1,"retryAttempts":[
                {"attempt":1,"status":"failed","duration":1},
                {"attempt":2,"status":"failed","duration":1}
            ]}),
        ),
        (
            "attempts without retries",
            json!({"name":"r","status":"passed","duration":1,"retryAttempts":[
                {"attempt":1,"status":"failed","duration":1}
            ]}),
        ),
        (
            "retries zero with attempts",
            json!({"name":"r","status":"passed","duration":1,"retries":0,"retryAttempts":[]}),
        ),
        (
            "retries greater than zero without attempts",
            json!({"name":"r","status":"passed","duration":1,"retries":1}),
        ),
        (
            "attempt numbers not contiguous",
            json!({"name":"r","status":"passed","duration":1,"retries":1,"retryAttempts":[
                {"attempt":2,"status":"failed","duration":1}
            ]}),
        ),
        (
            "flaky final failed",
            json!({"name":"r","status":"failed","duration":1,"retries":1,"retryAttempts":[
                {"attempt":1,"status":"failed","duration":1}
            ],"flaky":true}),
        ),
        (
            "flaky with a passed attempt",
            json!({"name":"r","status":"passed","duration":1,"retries":1,"retryAttempts":[
                {"attempt":1,"status":"passed","duration":1}
            ],"flaky":true}),
        ),
        (
            "flaky without attempts",
            json!({"name":"r","status":"passed","duration":1,"flaky":true}),
        ),
        (
            "0.4 retry rawStatus rejected",
            json!({"name":"r","status":"passed","duration":1,"retries":1,"retryAttempts":[
                {"attempt":1,"status":"failed","duration":1,"rawStatus":"failed"}
            ],"flaky":true}),
        ),
    ];
    for (label, test) in invalid_cases {
        let value = report_value(json!([test]));
        let error = parse_in(&project, &value)
            .err()
            .unwrap_or_else(|| panic!("case {label} should be rejected"));
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn ctrf_attempt_history_accepts_minimal_and_known_optional_fields() {
    let project = TempDir::new("parse-attempt-fields");
    let report_for_attempt = |attempt: Value| {
        report_value(json!([{
            "name": "retried",
            "status": "passed",
            "duration": 30,
            "retries": 1,
            "retryAttempts": [attempt],
            "flaky": true
        }]))
    };

    let minimal = report_for_attempt(json!({"attempt": 1, "status": "failed"}));
    let parsed = parse_in(&project, &minimal).expect("minimal attempt");
    assert_eq!(parsed.results.len(), 1);
    assert_eq!(parsed.results[0].status, TestStatus::Passed);
    assert_eq!(
        parsed
            .items
            .iter()
            .filter(|item| item.kind == TestItemKind::Test)
            .count(),
        1
    );

    let optional_fields = vec![
        ("duration", json!(10)),
        ("message", json!("attempt failed")),
        ("trace", json!("at attempt")),
        ("attemptId", json!("123e4567-e89b-12d3-a456-426614174003")),
        (
            "assertionFailures",
            json!([{"expected": "1", "actual": "2"}]),
        ),
        ("line", json!(12)),
        ("snippet", json!("assert_eq!(x, 2)")),
        ("stdout", json!(["out"])),
        ("stderr", json!(["err"])),
        ("start", json!(1)),
        ("stop", json!(2)),
        ("threadId", json!("thread-1")),
        ("attachments", json!([])),
        ("extra", json!({"attempt": {"vendor": true}})),
    ];
    for (field, value) in &optional_fields {
        let mut attempt = json!({"attempt": 1, "status": "failed"});
        attempt[*field] = value.clone();
        parse_in(&project, &report_for_attempt(attempt))
            .unwrap_or_else(|error| panic!("optional attempt field {field} rejected: {error}"));
    }

    let mut combined = json!({"attempt": 1, "status": "failed"});
    for (field, value) in optional_fields {
        combined[field] = value;
    }
    parse_in(&project, &report_for_attempt(combined))
        .expect("all attempt optional fields accepted");
}

#[test]
fn ctrf_attempt_history_rejects_unknown_fields_wrong_types_and_empty_assertions() {
    let project = TempDir::new("parse-attempt-negatives");
    let parse_attempt = |attempt: Value| {
        let report = report_value(json!([{
            "name": "retried",
            "status": "passed",
            "duration": 30,
            "retries": 1,
            "retryAttempts": [attempt],
            "flaky": true
        }]));
        parse_in(&project, &report)
    };

    let cases = vec![
        (
            "unknown rawStatus",
            json!({"attempt":1,"status":"failed","rawStatus":"failed"}),
        ),
        (
            "unknown field",
            json!({"attempt":1,"status":"failed","bogus":true}),
        ),
        (
            "duration string",
            json!({"attempt":1,"status":"failed","duration":"10"}),
        ),
        (
            "line string",
            json!({"attempt":1,"status":"failed","line":"12"}),
        ),
        (
            "start negative",
            json!({"attempt":1,"status":"failed","start":-1}),
        ),
        (
            "stdout string",
            json!({"attempt":1,"status":"failed","stdout":"out"}),
        ),
        (
            "stderr string",
            json!({"attempt":1,"status":"failed","stderr":"err"}),
        ),
        (
            "attachments string",
            json!({"attempt":1,"status":"failed","attachments":"file"}),
        ),
        ("missing status", json!({"attempt":1})),
        ("missing attempt", json!({"status":"failed"})),
    ];
    for (label, attempt) in cases {
        let error = parse_attempt(attempt)
            .err()
            .unwrap_or_else(|| panic!("case {label} should be rejected"));
        assert!(!error.to_string().is_empty());
    }

    let error = parse_attempt(json!({
        "attempt": 1,
        "status": "failed",
        "assertionFailures": []
    }))
    .expect_err("empty attempt assertion array");
    assert!(error.to_string().contains("assertionFailures"));

    let error = parse_attempt(json!({
        "attempt": 1,
        "status": "failed",
        "assertionFailures": [{}]
    }))
    .expect_err("empty attempt assertion entry");
    assert!(error.to_string().contains("empty object"));

    let error = parse_attempt(json!({
        "attempt": 1,
        "status": "failed",
        "assertionFailures": [{"type": "assert", "message": "m"}]
    }))
    .expect_err("unknown attempt assertion field");
    assert!(error.to_string().contains("type"));
}

#[test]
fn ctrf_rejects_non_0_3_string_outputs_and_assertion_shapes() {
    let project = TempDir::new("parse-shapes");
    let report_with = |field: &str, value: Value| {
        let mut test = json!({"name": "t", "status": "passed", "duration": 1});
        test[field] = value;
        report_value(json!([test]))
    };

    for (field, value) in [
        ("stdout", json!("out")),
        ("stderr", json!("err")),
        ("stdout", json!(["ok", 1])),
        ("stderr", json!([true])),
    ] {
        let error = parse_in(&project, &report_with(field, value))
            .err()
            .unwrap_or_else(|| panic!("string/non-string {field} should be rejected"));
        assert!(!error.to_string().is_empty());
    }

    let error = parse_in(&project, &report_with("assertionFailures", json!([])))
        .expect_err("empty assertion array rejected");
    assert!(error.to_string().contains("assertionFailures"));

    let error = parse_in(&project, &report_with("assertionFailures", json!([{}])))
        .expect_err("empty assertion entry rejected");
    assert!(error.to_string().contains("empty object"));

    let error = parse_in(
        &project,
        &report_with(
            "assertionFailures",
            json!([{"type": "assert", "message": "m"}]),
        ),
    )
    .expect_err("unknown assertion field rejected");
    assert!(error.to_string().contains("type"));
}

#[test]
fn ctrf_summary_counts_are_advisory_tests_win() {
    let project = TempDir::new("parse-summary");
    let mut value = report_value(json!([
        {"name": "fails", "status": "failed", "duration": 1}
    ]));
    value["results"]["summary"] = json!({
        "tests": 1,
        "passed": 1,
        "failed": 0,
        "skipped": 0,
        "pending": 0,
        "other": 0,
        "start": RUN_START_MS,
        "stop": RUN_START_MS + 1
    });
    let report = parse_in(&project, &value).expect("summary disagreement is advisory");
    assert_eq!(report.results.len(), 1);
    assert_eq!(report.results[0].status, TestStatus::Failed);
}

#[test]
fn ctrf_empty_and_global_errors_are_run_errors_not_fake_results() {
    let project = TempDir::new("parse-errors");
    let empty = parse_in(&project, &report_value(json!([]))).expect("empty report");
    assert!(empty.results.is_empty());
    assert!(empty.items.is_empty());
    assert_eq!(empty.run_errors.len(), 1);
    assert!(empty.run_errors[0].contains("no tests"));

    let collector_error = report_with_errors(
        json!([]),
        json!([{
            "message": "collector could not enumerate tests",
            "trace": "at enumerate"
        }]),
    );
    let report = parse_in(&project, &collector_error).expect("empty with errors");
    assert!(report.results.is_empty());
    assert_eq!(report.run_errors.len(), 1);
    assert!(report.run_errors[0].contains("collector could not enumerate tests"));
    assert!(report.run_errors[0].contains("at enumerate"));

    let global_error = report_with_errors(
        json!([{"name": "still passes", "status": "passed", "duration": 1}]),
        json!([{"message": "teardown failed"}]),
    );
    let report = parse_in(&project, &global_error).expect("global error");
    assert_eq!(report.results.len(), 1);
    assert_eq!(report.results[0].status, TestStatus::Passed);
    assert_eq!(report.run_errors.len(), 1);
    assert!(report.run_errors[0].contains("teardown failed"));
}

#[test]
fn ctrf_location_existence_escape_normalization_and_line_rules() {
    let project = TempDir::new("parse-locations");
    let outside = TempDir::new("parse-locations-outside");
    let outside_file = outside.write("outside.spec.ts", "// outside");
    project.write("src/a.ts", "// source");
    fs::create_dir_all(project.path("tests")).expect("tests dir");
    symlink(&outside_file, project.path("tests/link.spec.ts")).expect("escape symlink");
    symlink("../src/a.ts", project.path("tests/good.spec.ts")).expect("good symlink");
    symlink("missing-dir", project.path("tests/dangling")).expect("dangling symlink");
    let absolute_outside = outside_file.to_str().expect("utf-8 temp path").to_owned();

    let report = parse_in(
        &project,
        &report_value(json!([
            {"name": "relative normalization", "status": "passed", "duration": 1,
             "filePath": "tests/../src/a.ts", "line": 3},
            {"name": "existing via symlink", "status": "passed", "duration": 1,
             "filePath": "tests/good.spec.ts", "line": 2},
            {"name": "outside relative", "status": "passed", "duration": 1,
             "filePath": "../outside.spec.ts", "line": 1},
            {"name": "absolute outside", "status": "passed", "duration": 1,
             "filePath": absolute_outside, "line": 1},
            {"name": "symlink escape", "status": "passed", "duration": 1,
             "filePath": "tests/link.spec.ts", "line": 5},
            {"name": "line zero", "status": "passed", "duration": 1,
             "filePath": "src/a.ts", "line": 0},
            {"name": "valid no line", "status": "passed", "duration": 1,
             "filePath": "src/a.ts"},
            {"name": "missing file", "status": "passed", "duration": 1,
             "filePath": "src/missing.test.ts", "line": 2},
            {"name": "dangling ancestor", "status": "passed", "duration": 1,
             "filePath": "tests/dangling/file.ts", "line": 2}
        ])),
    )
    .expect("location report");

    let item_for = |label: &str| {
        report
            .items
            .iter()
            .find(|item| item.kind == TestItemKind::Test && item.label == label)
            .unwrap_or_else(|| panic!("missing test item {label}"))
    };
    let result_for = |label: &str| {
        let item = item_for(label);
        report
            .results
            .iter()
            .find(|result| result.item_id == item.id)
            .unwrap_or_else(|| panic!("missing result {label}"))
    };

    assert_eq!(
        result_for("relative normalization").location,
        Some(TestLocation {
            file: PathBuf::from("src/a.ts"),
            line: Some(3),
            column: None
        })
    );
    assert_eq!(
        result_for("existing via symlink").location,
        Some(TestLocation {
            file: PathBuf::from("tests/good.spec.ts"),
            line: Some(2),
            column: None
        })
    );
    assert!(result_for("outside relative").location.is_none());
    assert!(result_for("absolute outside").location.is_none());
    assert!(result_for("symlink escape").location.is_none());
    assert!(result_for("line zero").location.is_none());
    assert_eq!(
        result_for("valid no line").location,
        Some(TestLocation {
            file: PathBuf::from("src/a.ts"),
            line: None,
            column: None
        })
    );
    assert!(result_for("missing file").location.is_none());
    assert!(result_for("dangling ancestor").location.is_none());

    let source_file_id = "ctrf:browser:file:src%2Fa.ts";
    assert_eq!(
        item_for("line zero").parent_id.as_deref(),
        Some(source_file_id),
        "a bad line drops the location but keeps the existing file grouping"
    );
    let unlocated_id = "ctrf:browser:file:@unlocated";
    for label in [
        "outside relative",
        "absolute outside",
        "symlink escape",
        "missing file",
        "dangling ancestor",
    ] {
        assert_eq!(
            item_for(label).parent_id.as_deref(),
            Some(unlocated_id),
            "{label} must not be grouped under an in-project file"
        );
    }
    let unlocated = report
        .items
        .iter()
        .find(|item| item.id == unlocated_id)
        .expect("synthetic unlocated file");
    assert_eq!(unlocated.label, "(no file)");
}

#[test]
fn ctrf_names_and_outputs_are_bounded_and_count_capped() {
    let project = TempDir::new("parse-bounds");

    let long_name = "n".repeat(4097);
    let error = parse_in(
        &project,
        &report_value(json!([{"name": long_name, "status": "passed", "duration": 1}])),
    )
    .expect_err("long name rejected");
    assert!(error.to_string().contains("4096"));

    let long_suite = vec!["s".repeat(4097)];
    let error = parse_in(
        &project,
        &report_value(json!([{
            "name": "ok",
            "status": "passed",
            "duration": 1,
            "suite": long_suite
        }])),
    )
    .expect_err("long suite segment rejected");
    assert!(error.to_string().contains("4096"));

    let large_message = "a".repeat(600_000);
    let large_trace = "b".repeat(10_000);
    let large_output = "c".repeat(600_000);
    let report = parse_in(
        &project,
        &report_value(json!([{
            "name": "bounded failure",
            "status": "failed",
            "duration": 1,
            "message": large_message,
            "trace": large_trace,
            "stdout": [large_output]
        }])),
    )
    .expect("large failure is bounded, not invalid");
    let failure = report.results[0]
        .failure_message
        .as_deref()
        .expect("failure retained");
    assert!(failure.len() <= 512 * 1024);
    assert!(failure.contains(engine_testing::TRUNCATION_MARKER));
    let output = report.results[0]
        .output
        .as_deref()
        .expect("output retained");
    assert!(output.len() <= 512 * 1024);
    assert!(output.contains(engine_testing::TRUNCATION_MARKER));

    let mut bulk = String::from(
        r#"{"reportFormat":"CTRF","specVersion":"0.3.0","results":{"tool":{"name":"bulk"},"summary":{"tests":1,"passed":1,"failed":0,"skipped":0,"pending":0,"other":0,"start":1700000000000,"stop":1700000000001},"tests":["#,
    );
    for index in 0..=100_000u32 {
        if index > 0 {
            bulk.push(',');
        }
        bulk.push_str(r#"{"name":"t","status":"passed","duration":0}"#);
    }
    bulk.push_str("]}}");
    let error = parse_raw(&project, &bulk).expect_err("test-count cap");
    assert!(error.to_string().contains("100000"));
}

#[test]
fn ctrf_coverage_summary_maps_basis_points_and_ignores_extras() {
    let mut value = coverage_summary_value();
    value["total"]["lines"]["pct"] = json!("Unknown");
    value["total"]["lines"]["branchesTrue"] = json!({"total": 1, "covered": 0});
    value["total"]["extraMetric"] = json!({"total": 1, "covered": 0});
    value["total"]["lines"]["skipped"] = json!(3);
    let summary = parse_ctrf_coverage_summary(&value.to_string()).expect("coverage summary");
    assert_eq!(
        summary,
        TestCoverageSummary {
            statements_bps: Some(7_142),
            lines_bps: Some(8_000),
            branches_bps: Some(7_500),
            functions_bps: Some(5_000),
        }
    );
}

#[test]
fn ctrf_coverage_summary_zero_totals_are_none() {
    let summary = parse_ctrf_coverage_summary(
        &json!({
            "total": {
                "lines": {"total": 0, "covered": 0, "skipped": 0, "pct": 100},
                "statements": {"total": 0, "covered": 0, "skipped": 0, "pct": 100},
                "functions": {"total": 0, "covered": 0, "skipped": 0, "pct": 100},
                "branches": {"total": 0, "covered": 0, "skipped": 0, "pct": 100}
            }
        })
        .to_string(),
    )
    .expect("zero totals");
    assert_eq!(
        summary,
        TestCoverageSummary {
            statements_bps: None,
            lines_bps: None,
            branches_bps: None,
            functions_bps: None,
        }
    );
}

#[test]
fn ctrf_coverage_summary_rejects_invalid_shapes() {
    let malformed = vec![
        ("not JSON", "not json".to_owned()),
        ("top-level array", "[]".to_owned()),
        ("missing total", json!({"src/a.ts": {}}).to_string()),
        (
            "missing branches",
            json!({"total": {
                "lines": {"total": 1, "covered": 1},
                "statements": {"total": 1, "covered": 1},
                "functions": {"total": 1, "covered": 1}
            }})
            .to_string(),
        ),
        (
            "string count",
            json!({"total": {
                "lines": {"total": "5", "covered": 4},
                "statements": {"total": 5, "covered": 4},
                "functions": {"total": 5, "covered": 4},
                "branches": {"total": 5, "covered": 4}
            }})
            .to_string(),
        ),
        (
            "covered exceeds total",
            json!({"total": {
                "lines": {"total": 4, "covered": 5},
                "statements": {"total": 5, "covered": 4},
                "functions": {"total": 5, "covered": 4},
                "branches": {"total": 5, "covered": 4}
            }})
            .to_string(),
        ),
        (
            "missing covered",
            json!({"total": {
                "lines": {"total": 4},
                "statements": {"total": 5, "covered": 4},
                "functions": {"total": 5, "covered": 4},
                "branches": {"total": 5, "covered": 4}
            }})
            .to_string(),
        ),
        (
            "negative covered",
            json!({"total": {
                "lines": {"total": 4, "covered": -1},
                "statements": {"total": 5, "covered": 4},
                "functions": {"total": 5, "covered": 4},
                "branches": {"total": 5, "covered": 4}
            }})
            .to_string(),
        ),
        (
            "coverage-final shape",
            json!({"src/a.ts": {
                "path": "src/a.ts",
                "statementMap": {},
                "s": {},
                "fnMap": {},
                "f": {},
                "branchMap": {},
                "b": {}
            }})
            .to_string(),
        ),
    ];
    for (label, json) in malformed {
        assert!(
            parse_ctrf_coverage_summary(&json).is_err(),
            "case {label} should be rejected"
        );
    }
}

// ---------------------------------------------------------------------------
// Artifact snapshot, freshness and collector
// ---------------------------------------------------------------------------

#[test]
fn collector_accepts_fresh_ctrf_report_and_matches_discovery_items() {
    let project = TempDir::new("collector-fresh");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    project.write("src/a.test.ts", "// test source");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let tests = json!([
        {"name": "adds numbers", "status": "passed", "duration": 5,
         "suite": ["math"], "filePath": "src/a.test.ts", "line": 3},
        {"name": "fails", "status": "failed", "duration": 7, "message": "boom"}
    ]);
    let json = fresh_report_json(RUN_START_MS, tests);
    project.write(".engine/test-reports/browser.json", &json);
    set_mtime(&report_path, RUN_START_MS);

    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts.result_error.is_none(),
        "{:?}",
        artifacts.result_error
    );
    assert!(artifacts.coverage_error.is_none());
    assert_eq!(artifacts.coverage, None);
    assert_eq!(artifacts.results.len(), 2);
    assert_eq!(artifacts.results[0].status, TestStatus::Passed);
    assert_eq!(artifacts.results[1].status, TestStatus::Failed);
    assert_eq!(
        artifacts.results[1].failure_message.as_deref(),
        Some("boom")
    );

    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();
    let catalog = provider.discover(&root, &runner).expect("discover");
    assert_eq!(runner.calls(), 0);
    assert_eq!(artifacts.items.as_slice(), &catalog.items[1..]);
}

#[test]
fn collector_maps_global_errors_to_result_error_and_preserves_results() {
    let project = TempDir::new("collector-global-error");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let mut value = report_with_errors(
        json!([{"name": "still passes", "status": "passed", "duration": 1}]),
        json!([{"message": "teardown failed", "trace": "at teardown"}]),
    );
    value["results"]["summary"]["start"] = json!(RUN_START_MS);
    value["results"]["summary"]["stop"] = json!(RUN_START_MS + 50);
    project.write(".engine/test-reports/browser.json", value.to_string());
    set_mtime(&report_path, RUN_START_MS);

    let artifacts = collect_ctrf(&project, &[report_path], None, &snapshot);
    assert!(artifacts.coverage_error.is_none());
    assert_eq!(artifacts.results.len(), 1);
    assert_eq!(artifacts.results[0].status, TestStatus::Passed);
    assert!(!artifacts.items.is_empty());
    let error = artifacts.result_error.as_deref().expect("global error");
    assert!(error.contains("teardown failed"));
    assert!(error.contains("at teardown"));
    assert!(!error.contains("no tests"));
}

#[test]
fn collector_rejects_missing_unchanged_old_invalid_empty_and_stale_reports() {
    // Missing report.
    let project = TempDir::new("collector-missing");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("missing")
    );
    assert!(artifacts.results.is_empty());

    // Pre-existing, unchanged report.
    let project = TempDir::new("collector-unchanged");
    let report_path = project.path(".engine/test-reports/browser.json");
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "existing", "status": "passed", "duration": 1}]),
        ),
    );
    set_mtime(&report_path, RUN_START_MS);
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("not modified")
    );
    assert!(artifacts.results.is_empty());

    // Fresh content but an mtime older than the run start.
    let project = TempDir::new("collector-old");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "old", "status": "passed", "duration": 1}]),
        ),
    );
    set_mtime(&report_path, RUN_START_MS - 1);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("older than the run start")
    );
    assert!(artifacts.results.is_empty());

    // Invalid JSON report.
    let project = TempDir::new("collector-invalid");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(".engine/test-reports/browser.json", "not json");
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("invalid JSON")
    );
    assert!(artifacts.results.is_empty());

    // Empty report is a run error, never a successful empty pass.
    let project = TempDir::new("collector-empty");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, json!([])),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("no tests")
    );
    assert!(artifacts.results.is_empty());
    assert!(artifacts.items.is_empty());

    // Mtime fresh but the report's own summary says it started too early.
    let project = TempDir::new("collector-stale-summary");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let mut value = report_value(json!([{"name": "stale", "status": "passed", "duration": 1}]));
    value["results"]["summary"]["start"] = json!(RUN_START_MS - 1_001);
    value["results"]["summary"]["stop"] = json!(RUN_START_MS);
    project.write(".engine/test-reports/browser.json", value.to_string());
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("summary is stale")
    );
    assert!(artifacts.results.is_empty());
}

#[test]
fn collector_keeps_coverage_errors_separate_from_results() {
    let report_tests = json!([{"name": "passes", "status": "passed", "duration": 1}]);

    // Declared, missing coverage.
    let project = TempDir::new("collector-coverage-missing");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, report_tests.clone()),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert_eq!(artifacts.results.len(), 1);
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage.is_none());
    assert!(
        artifacts
            .coverage_error
            .as_deref()
            .unwrap_or_default()
            .contains("missing")
    );

    // Declared, invalid coverage.
    let project = TempDir::new("collector-coverage-invalid");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, report_tests.clone()),
    );
    project.write(".engine/test-reports/coverage-summary.json", "not json");
    set_mtime(&report_path, RUN_START_MS);
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert_eq!(artifacts.results.len(), 1);
    assert_eq!(artifacts.results[0].status, TestStatus::Passed);
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage.is_none());
    assert!(
        artifacts
            .coverage_error
            .as_deref()
            .unwrap_or_default()
            .contains("invalid JSON")
    );

    // Declared coverage existed before the run and did not change.
    let project = TempDir::new("collector-coverage-unchanged");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    project.write(
        ".engine/test-reports/coverage-summary.json",
        coverage_summary_value().to_string(),
    );
    set_mtime(&coverage_path, RUN_START_MS);
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, report_tests.clone()),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert_eq!(artifacts.results.len(), 1);
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage.is_none());
    assert!(
        artifacts
            .coverage_error
            .as_deref()
            .unwrap_or_default()
            .contains("not modified")
    );

    // Declared coverage older than the run start.
    let project = TempDir::new("collector-coverage-old");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, report_tests.clone()),
    );
    project.write(
        ".engine/test-reports/coverage-summary.json",
        coverage_summary_value().to_string(),
    );
    set_mtime(&report_path, RUN_START_MS);
    set_mtime(&coverage_path, RUN_START_MS - 1);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert_eq!(artifacts.results.len(), 1);
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage.is_none());
    assert!(
        artifacts
            .coverage_error
            .as_deref()
            .unwrap_or_default()
            .contains("older than the run start")
    );

    // Valid declared coverage maps to the summary.
    let project = TempDir::new("collector-coverage-valid");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(RUN_START_MS, report_tests.clone()),
    );
    project.write(
        ".engine/test-reports/coverage-summary.json",
        coverage_summary_value().to_string(),
    );
    set_mtime(&report_path, RUN_START_MS);
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage_error.is_none());
    assert_eq!(artifacts.results.len(), 1);
    assert_eq!(
        artifacts.coverage,
        Some(TestCoverageSummary {
            statements_bps: Some(7_142),
            lines_bps: Some(8_000),
            branches_bps: Some(7_500),
            functions_bps: Some(5_000),
        })
    );

    // Missing report still produces coverage errors separately from report
    // errors; valid coverage does not turn a missing report into a pass.
    let project = TempDir::new("collector-missing-report-valid-coverage");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot =
        snapshot_test_artifacts(std::slice::from_ref(&report_path), Some(&coverage_path));
    project.write(
        ".engine/test-reports/coverage-summary.json",
        coverage_summary_value().to_string(),
    );
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert!(artifacts.results.is_empty());
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("missing")
    );
    assert!(artifacts.coverage.is_some());
    assert!(artifacts.coverage_error.is_none());
}

#[test]
fn collector_rejects_snapshot_mismatches_and_outside_ctrf_paths() {
    // Snapshot path mismatch.
    let project = TempDir::new("collector-snapshot-mismatch");
    let report_path = project.path(".engine/test-reports/browser.json");
    let other_path = project.path(".engine/test-reports/other.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&other_path), None);
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "fresh", "status": "passed", "duration": 1}]),
        ),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        None,
        &snapshot,
    );
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("not recorded")
    );
    assert!(artifacts.results.is_empty());

    // Coverage snapshot mismatch is a coverage-channel error only.
    let project = TempDir::new("collector-coverage-mismatch");
    let report_path = project.path(".engine/test-reports/browser.json");
    let coverage_path = project.path(".engine/test-reports/coverage-summary.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(
        ".engine/test-reports/browser.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "fresh", "status": "passed", "duration": 1}]),
        ),
    );
    project.write(
        ".engine/test-reports/coverage-summary.json",
        coverage_summary_value().to_string(),
    );
    set_mtime(&report_path, RUN_START_MS);
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_ctrf(
        &project,
        std::slice::from_ref(&report_path),
        Some(&coverage_path),
        &snapshot,
    );
    assert_eq!(artifacts.results.len(), 1);
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage.is_none());
    assert!(
        artifacts
            .coverage_error
            .as_deref()
            .unwrap_or_default()
            .contains("not recorded")
    );

    // A report outside the dedicated directory is refused even if fresh.
    let project = TempDir::new("collector-outside");
    let report_path = project.path("report.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(
        "report.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "outside", "status": "passed", "duration": 1}]),
        ),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_ctrf(&project, &[report_path], None, &snapshot);
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains(".engine/test-reports")
    );
    assert!(artifacts.results.is_empty());

    // A symlink under the report directory that escapes the project.
    let outside = TempDir::new("collector-outside-target");
    let outside_report = outside.write(
        "escape.json",
        fresh_report_json(
            RUN_START_MS,
            json!([{"name": "escaped", "status": "passed", "duration": 1}]),
        ),
    );
    set_mtime(&outside_report, RUN_START_MS);
    let project = TempDir::new("collector-symlink-escape");
    fs::create_dir_all(project.path(".engine/test-reports")).expect("report directory");
    let report_path = project.path(".engine/test-reports/escape.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    symlink(&outside_report, &report_path).expect("escape symlink");
    let artifacts = collect_ctrf(&project, &[report_path], None, &snapshot);
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("outside .engine/test-reports")
    );
    assert!(artifacts.results.is_empty());

    // A directory at the configured report path is not a report.
    let project = TempDir::new("collector-directory");
    fs::create_dir_all(project.path(".engine/test-reports/browser.json")).expect("report dir");
    let report_path = project.path(".engine/test-reports/browser.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    let artifacts = collect_ctrf(&project, &[report_path], None, &snapshot);
    assert!(
        artifacts
            .result_error
            .as_deref()
            .unwrap_or_default()
            .contains("directory")
    );
    assert!(artifacts.results.is_empty());
}

#[test]
fn collector_dispatches_vitest_cargo_and_unknown_providers() {
    let project = TempDir::new("collector-dispatch");
    let unknown_path = project.path(".engine/test-reports/unknown.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&unknown_path), None);
    let artifacts = collect_test_artifacts(
        "custom",
        project.root(),
        "custom:root",
        project.root(),
        &[unknown_path],
        None,
        &snapshot,
        RUN_START_MS,
    );
    assert_eq!(artifacts, TestArtifacts::default());

    // Vitest report dispatch.
    let project = TempDir::new("collector-vitest");
    let report_path = project.path(".engine/test-reports/vitest.json");
    let snapshot = snapshot_test_artifacts(std::slice::from_ref(&report_path), None);
    project.write(
        ".engine/test-reports/vitest.json",
        read_fixture("vitest/run-report.json"),
    );
    set_mtime(&report_path, RUN_START_MS);
    let artifacts = collect_test_artifacts(
        VITEST_PROVIDER_ID,
        project.root(),
        "vitest",
        Path::new("/project"),
        &[report_path],
        None,
        &snapshot,
        RUN_START_MS,
    );
    assert!(
        artifacts.result_error.is_none(),
        "{:?}",
        artifacts.result_error
    );
    assert_eq!(artifacts.results.len(), 5);
    assert_eq!(
        artifacts
            .results
            .iter()
            .filter(|result| result.status == TestStatus::Passed)
            .count(),
        1
    );
    assert_eq!(
        artifacts
            .results
            .iter()
            .filter(|result| result.status == TestStatus::Failed)
            .count(),
        1
    );
    assert_eq!(
        artifacts
            .results
            .iter()
            .filter(|result| result.status == TestStatus::Skipped)
            .count(),
        3
    );
    assert!(artifacts.items.is_empty());

    // Vitest coverage dispatch.
    let project = TempDir::new("collector-vitest-coverage");
    let coverage_path = project.path(".engine/test-reports/vitest-coverage.json");
    let snapshot = snapshot_test_artifacts(&[], Some(&coverage_path));
    project.write(
        ".engine/test-reports/vitest-coverage.json",
        read_fixture("vitest/coverage-final.json"),
    );
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_test_artifacts(
        VITEST_PROVIDER_ID,
        project.root(),
        "vitest",
        project.root(),
        &[],
        Some(&coverage_path),
        &snapshot,
        RUN_START_MS,
    );
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage_error.is_none());
    assert_eq!(
        artifacts.coverage,
        Some(TestCoverageSummary {
            statements_bps: Some(6_666),
            lines_bps: Some(6_666),
            branches_bps: Some(5_000),
            functions_bps: Some(10_000),
        })
    );

    // Cargo dispatch parses only coverage_report; report_paths are ignored.
    let project = TempDir::new("collector-cargo");
    let legacy_report_path = project.path(".engine/test-reports/cargo-report.json");
    let coverage_path = project.path(".engine/test-reports/cargo-coverage.json");
    let snapshot = snapshot_test_artifacts(
        std::slice::from_ref(&legacy_report_path),
        Some(&coverage_path),
    );
    project.write(
        ".engine/test-reports/cargo-coverage.json",
        read_fixture("cargo/coverage-llvm.json"),
    );
    set_mtime(&coverage_path, RUN_START_MS);
    let artifacts = collect_test_artifacts(
        CARGO_PROVIDER_ID,
        project.root(),
        "cargo",
        project.root(),
        &[legacy_report_path],
        Some(&coverage_path),
        &snapshot,
        RUN_START_MS,
    );
    assert!(artifacts.results.is_empty());
    assert!(artifacts.result_error.is_none());
    assert!(artifacts.coverage_error.is_none());
    assert_eq!(
        artifacts.coverage,
        Some(TestCoverageSummary {
            statements_bps: Some(5_000),
            lines_bps: Some(5_000),
            branches_bps: Some(5_000),
            functions_bps: Some(5_000),
        })
    );
}

// ---------------------------------------------------------------------------
// Registry, availability and built-in wiring
// ---------------------------------------------------------------------------

#[test]
fn built_in_registry_registers_three_providers_without_running_roots() {
    let project = TempDir::new("registry-builtins");
    project.write_config(BASE_CONFIG);
    let mut registry = built_in_registry(project.root());
    assert_eq!(registry.provider_ids(), vec!["vitest", "cargo", "ctrf"]);
    assert_eq!(registry.provider("ctrf").expect("ctrf").label(), "CTRF");
    assert!(
        matches!(registry.provider_for_root("ctrf:browser"), Err(TestError::UnknownRoot(id)) if id == "ctrf:browser"),
        "the built-in registry must start with an empty root table"
    );

    let report = registry.refresh_roots(project.root());
    assert_eq!(report.providers.len(), 3);
    assert_eq!(
        report
            .providers
            .iter()
            .map(|status| status.provider_id.as_str())
            .collect::<Vec<_>>(),
        vec!["vitest", "cargo", "ctrf"]
    );
    let status = |id: &str| {
        report
            .providers
            .iter()
            .find(|status| status.provider_id == id)
            .unwrap_or_else(|| panic!("missing status {id}"))
    };
    for id in ["vitest", "cargo"] {
        let status = status(id);
        assert!(status.available);
        assert_eq!(status.root_count, 0);
        assert!(status.reason.is_none());
        assert!(status.discovery_requires_tooling);
        assert_eq!(status.file_scope_fallback, id == "cargo");
    }
    let ctrf = status("ctrf");
    assert!(ctrf.available);
    assert_eq!(ctrf.root_count, 2);
    assert!(ctrf.reason.is_none());
    assert!(!ctrf.discovery_requires_tooling);
    assert!(!ctrf.file_scope_fallback);
    assert_eq!(report.roots.len(), 2);
}

#[test]
fn built_in_registry_statuses_and_ctrf_discovery_plan_end_to_end() {
    let project = TempDir::new("registry-e2e");
    project.write_config(BASE_CONFIG);
    project.write(
        ".engine/test-reports/browser.json",
        report_value(json!([{"name": "browser test", "status": "passed", "duration": 1}]))
            .to_string(),
    );

    let mut registry = built_in_registry(project.root());
    let roots_report = registry.refresh_roots(project.root());
    let ctrf = roots_report
        .providers
        .iter()
        .find(|status| status.provider_id == "ctrf")
        .expect("ctrf status");
    assert!(ctrf.available);
    assert_eq!(ctrf.root_count, 2);
    assert!(!ctrf.discovery_requires_tooling);

    let runner = PanicRunner::default();
    let catalog_report = registry.discover_catalog(&runner);
    assert_eq!(runner.calls(), 0);
    assert!(catalog_report.errors.is_empty());
    assert_eq!(catalog_report.providers.len(), 3);
    assert_eq!(catalog_report.catalog.roots.len(), 2);
    assert!(
        catalog_report
            .catalog
            .items
            .iter()
            .any(|item| item.id == "ctrf:browser"
                && item.kind == TestItemKind::Root
                && item.runnable)
    );
    assert!(
        catalog_report
            .catalog
            .items
            .iter()
            .any(|item| item.id == "ctrf:api" && item.kind == TestItemKind::Root)
    );
    assert!(catalog_report.catalog.items.iter().any(|item| {
        item.kind == TestItemKind::Test && item.label == "browser test" && !item.runnable
    }));

    let context = plan_context(&project);
    let run_request = TestRunRequest {
        provider_id: "ctrf".to_owned(),
        root_id: "ctrf:browser".to_owned(),
        profile_id: "run".to_owned(),
        scope: TestScope::All,
    };
    let plan = registry
        .plan(&run_request, &context)
        .expect("plan through built-in registry");
    assert_eq!(plan.commands.len(), 1);
    assert_eq!(plan.commands[0].program, OsString::from("fake-browser"));
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("run"),
            OsString::from("--project"),
            OsString::from("browser")
        ]
    );
    assert_eq!(plan.commands[0].cwd, project.root());
    assert_eq!(
        plan.report_paths,
        vec![project.path(".engine/test-reports/browser.json")]
    );
    assert!(plan.coverage_report.is_none());

    let coverage_request = TestRunRequest {
        profile_id: "coverage".to_owned(),
        ..run_request.clone()
    };
    let coverage_plan = registry
        .plan(&coverage_request, &context)
        .expect("coverage plan");
    assert_eq!(
        coverage_plan.coverage_report,
        Some(project.path(".engine/test-reports/coverage-summary.json"))
    );

    let api_coverage = TestRunRequest {
        root_id: "ctrf:api".to_owned(),
        profile_id: "coverage".to_owned(),
        ..run_request.clone()
    };
    let error = registry
        .plan(&api_coverage, &context)
        .expect_err("api has no declared coverage");
    assert!(matches!(
        error,
        TestError::ProfileUnsupported { ref reason, .. } if reason.contains("no coverage report")
    ));

    let file_scope = TestRunRequest {
        scope: TestScope::File {
            root_id: "ctrf:browser".to_owned(),
            file: PathBuf::from("tests/a.test.ts"),
        },
        ..run_request.clone()
    };
    let error = registry
        .plan(&file_scope, &context)
        .expect_err("narrow CTRF scopes are visible errors");
    expect_provider_error(error, "whole configured command");

    let items_scope = TestRunRequest {
        scope: TestScope::Items {
            root_id: "ctrf:browser".to_owned(),
            item_ids: vec!["ctrf:browser:file:@unlocated:test:browser%20test".to_owned()],
        },
        ..run_request
    };
    let error = registry
        .plan(&items_scope, &context)
        .expect_err("non-root CTRF items are not runnable");
    expect_provider_error(error, "whole configured command");
}

#[test]
fn built_in_registry_marks_invalid_ctrf_config_unavailable_without_hiding_others() {
    let project = TempDir::new("registry-invalid-builtin");
    project.write_config(r#"{"version":2,"commands":[]}"#);
    let mut registry = built_in_registry(project.root());
    let report = registry.refresh_roots(project.root());
    assert!(report.roots.is_empty());
    let status = |id: &str| {
        report
            .providers
            .iter()
            .find(|status| status.provider_id == id)
            .unwrap_or_else(|| panic!("missing status {id}"))
    };
    assert!(status("vitest").available);
    assert_eq!(status("vitest").root_count, 0);
    assert!(status("cargo").available);
    assert_eq!(status("cargo").root_count, 0);
    let ctrf = status("ctrf");
    assert!(!ctrf.available);
    assert_eq!(ctrf.root_count, 0);
    assert!(
        ctrf.reason
            .as_deref()
            .unwrap_or_default()
            .contains("unsupported version 2")
    );
    assert!(!ctrf.discovery_requires_tooling);
}

#[test]
fn refresh_roots_isolates_failures_duplicates_and_mismatches() {
    let project = TempDir::new("registry-isolation");
    let mut registry = TestProviderRegistry::new();
    registry
        .register(Arc::new(FakeProvider::ok(
            "one",
            "One",
            vec![fake_root("one:root", "one", true)],
        )))
        .expect("register one");
    registry
        .register(Arc::new(FakeProvider::ok(
            "two",
            "Two",
            vec![fake_root("one:root", "two", true)],
        )))
        .expect("register two");
    registry
        .register(Arc::new(FakeProvider::ok(
            "bad",
            "Bad",
            vec![fake_root("bad:root", "other", true)],
        )))
        .expect("register bad");
    let internal = fake_root("internal:root", "internal", true);
    registry
        .register(Arc::new(FakeProvider::ok(
            "internal",
            "Internal",
            vec![internal.clone(), internal],
        )))
        .expect("register internal");
    registry
        .register(Arc::new(FakeProvider::roots_error(
            "missing",
            "Missing",
            "toolchain missing",
        )))
        .expect("register missing");
    registry
        .register(Arc::new(FakeProvider::ok("empty", "Empty", Vec::new())))
        .expect("register empty");

    let report = registry.refresh_roots(project.root());
    assert_eq!(report.roots.len(), 1);
    assert_eq!(report.roots[0].id, "one:root");
    let status = |id: &str| {
        report
            .providers
            .iter()
            .find(|status| status.provider_id == id)
            .unwrap_or_else(|| panic!("missing status {id}"))
    };
    let one = status("one");
    assert!(one.available);
    assert_eq!(one.root_count, 1);
    assert!(one.reason.is_none());
    assert!(one.discovery_requires_tooling);
    let two = status("two");
    assert!(!two.available);
    assert_eq!(two.root_count, 0);
    assert!(
        two.reason
            .as_deref()
            .unwrap_or_default()
            .contains("duplicate test root")
    );
    let bad = status("bad");
    assert!(!bad.available);
    assert!(
        bad.reason
            .as_deref()
            .unwrap_or_default()
            .contains("owned by provider 'other'")
    );
    let internal = status("internal");
    assert!(!internal.available);
    assert!(
        internal
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("duplicate test root")
    );
    let missing = status("missing");
    assert!(!missing.available);
    assert_eq!(missing.reason.as_deref(), Some("toolchain missing"));
    let empty = status("empty");
    assert!(empty.available);
    assert_eq!(empty.root_count, 0);
    assert!(empty.reason.is_none());

    // The legacy all-or-nothing roots API is unchanged.
    let mut strict = TestProviderRegistry::new();
    strict
        .register(Arc::new(FakeProvider::ok(
            "a",
            "A",
            vec![fake_root("a:root", "a", true)],
        )))
        .expect("register a");
    strict
        .register(Arc::new(FakeProvider::roots_error("b", "B", "boom")))
        .expect("register b");
    let error = strict
        .roots(project.root())
        .expect_err("strict roots still fail");
    assert_eq!(provider_error_message(error), "boom");
}

#[test]
fn refresh_roots_isolates_invalid_ctrf_config_from_fake_vitest_and_cargo_roots() {
    let project = TempDir::new("registry-isolation-ctrf");
    project.write_config(r#"{"version":2,"commands":[]}"#);
    let mut registry = TestProviderRegistry::new();
    registry
        .register(Arc::new(FakeProvider::ok(
            "vitest",
            "Vitest",
            vec![fake_root("vitest:fake", "vitest", true)],
        )))
        .expect("register fake vitest");
    registry
        .register(Arc::new(FakeProvider::ok(
            "cargo",
            "Cargo",
            vec![fake_root("cargo:fake", "cargo", true)],
        )))
        .expect("register fake cargo");
    registry
        .register_with_discovery_tooling(Arc::new(CtrfProvider::new(project.root())), false)
        .expect("register ctrf");

    let report = registry.refresh_roots(project.root());
    assert_eq!(report.roots.len(), 2);
    assert!(report.roots.iter().any(|root| root.id == "vitest:fake"));
    assert!(report.roots.iter().any(|root| root.id == "cargo:fake"));
    let status = |id: &str| {
        report
            .providers
            .iter()
            .find(|status| status.provider_id == id)
            .unwrap_or_else(|| panic!("missing status {id}"))
    };
    assert!(status("vitest").available);
    assert_eq!(status("vitest").root_count, 1);
    assert!(status("cargo").available);
    assert_eq!(status("cargo").root_count, 1);
    let ctrf = status("ctrf");
    assert!(!ctrf.available);
    assert_eq!(ctrf.root_count, 0);
    assert!(
        ctrf.reason
            .as_deref()
            .unwrap_or_default()
            .contains("unsupported version 2")
    );
    assert!(!ctrf.discovery_requires_tooling);
}

#[test]
fn discover_catalog_returns_partial_catalog_with_errors_and_root_fallbacks() {
    let project = TempDir::new("registry-partial");
    let child = TestItem {
        id: "one:root:child".to_owned(),
        root_id: "one:root".to_owned(),
        parent_id: Some("one:root".to_owned()),
        kind: TestItemKind::Test,
        label: "child".to_owned(),
        location: None,
        runnable: true,
    };
    let mut registry = TestProviderRegistry::new();
    registry
        .register(Arc::new(
            FakeProvider::ok("one", "One", vec![fake_root("one:root", "one", true)])
                .with_discovery(FakeDiscover::Items(vec![child])),
        ))
        .expect("register one");
    registry
        .register(Arc::new(
            FakeProvider::ok("two", "Two", vec![fake_root("two:root", "two", false)])
                .with_discovery(FakeDiscover::Error("discovery exploded")),
        ))
        .expect("register two");
    registry
        .register(Arc::new(FakeProvider::roots_error(
            "three",
            "Three",
            "roots exploded",
        )))
        .expect("register three");

    let roots_report = registry.refresh_roots(project.root());
    assert_eq!(roots_report.roots.len(), 2);
    assert!(
        roots_report
            .providers
            .iter()
            .any(|status| status.provider_id == "three"
                && !status.available
                && status.reason.as_deref() == Some("roots exploded"))
    );

    let runner = PanicRunner::default();
    let report = registry.discover_catalog(&runner);
    assert_eq!(runner.calls(), 0);
    assert_eq!(report.catalog.roots.len(), 2);
    assert!(
        report
            .catalog
            .roots
            .iter()
            .any(|root| root.id == "one:root")
    );
    assert!(
        report
            .catalog
            .roots
            .iter()
            .any(|root| root.id == "two:root")
    );
    assert_eq!(report.catalog.items.len(), 3);
    let item = |id: &str| {
        report
            .catalog
            .items
            .iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("missing item {id}"))
    };
    assert_eq!(item("one:root").kind, TestItemKind::Root);
    assert!(item("one:root").runnable);
    assert_eq!(item("two:root").kind, TestItemKind::Root);
    assert!(!item("two:root").runnable);
    assert_eq!(item("one:root:child").label, "child");
    assert_eq!(report.errors.len(), 1);
    assert_eq!(report.errors[0].provider_id, "two");
    assert_eq!(report.errors[0].root_id.as_deref(), Some("two:root"));
    assert_eq!(report.errors[0].message, "discovery exploded");
    assert_eq!(
        report
            .providers
            .iter()
            .find(|status| status.provider_id == "three")
            .and_then(|status| status.reason.as_deref()),
        Some("roots exploded")
    );
}

#[test]
fn ctrf_config_and_report_errors_are_bounded() {
    let huge = "f".repeat(600_000);
    let project = TempDir::new("bounded-config");
    let mut command = browser_command(".", ".engine/test-reports/browser.json");
    command["report"]["format"] = json!(huge);
    project.write_config(config_with_commands(json!([command])));
    let provider = CtrfProvider::new(project.root());
    let error = provider
        .roots(project.root())
        .expect_err("huge config field rejected");
    let message = provider_error_message(error);
    assert_bounded_error(&message, "config error");
    assert!(message.contains("report.format"));

    let project = TempDir::new("bounded-report");
    project.write_config(one_command_config(
        ".",
        ".engine/test-reports/browser.json",
        None,
    ));
    let huge = "s".repeat(600_000);
    let mut report = report_value(json!([{
        "name": "large invalid field",
        "status": "passed",
        "duration": 1
    }]));
    report["specVersion"] = json!(huge);
    let report_json = report.to_string();
    project.write(".engine/test-reports/browser.json", &report_json);
    let provider = CtrfProvider::new(project.root());
    let root = load_root(&provider, &project, "ctrf:browser");
    let runner = PanicRunner::default();
    let error = provider
        .discover(&root, &runner)
        .expect_err("large invalid report rejected");
    let message = provider_error_message(error);
    assert_bounded_error(&message, "discovery error");
    assert_eq!(runner.calls(), 0);

    let error = parse_raw(&project, &report_json).expect_err("direct parse error");
    match error {
        TestError::Parse(message) => assert_bounded_error(&message, "parser error"),
        other => panic!("expected parse error, got {other:?}"),
    }

    let mut unknown_field = report_value(json!([{
        "name": "large serde error",
        "status": "passed",
        "duration": 1
    }]));
    unknown_field["results"]["tests"][0]["k".repeat(600_000)] = json!(true);
    let error = parse_in(&project, &unknown_field).expect_err("large serde error");
    match error {
        TestError::Parse(message) => assert_bounded_error(&message, "serde error"),
        other => panic!("expected parse error, got {other:?}"),
    }
}

#[test]
fn registry_status_and_catalog_errors_are_bounded() {
    let project = TempDir::new("bounded-registry");
    let huge = "e".repeat(600_000);
    let mut registry = TestProviderRegistry::new();
    registry
        .register(Arc::new(FakeProvider::roots_owned_error(
            "huge_roots",
            "Huge roots",
            huge.clone(),
        )))
        .expect("register huge roots");
    registry
        .register(Arc::new(
            FakeProvider::ok(
                "huge_discover",
                "Huge discover",
                vec![fake_root("huge_discover:root", "huge_discover", true)],
            )
            .with_owned_discovery_error(huge),
        ))
        .expect("register huge discover");

    let roots = registry.refresh_roots(project.root());
    let status = roots
        .providers
        .iter()
        .find(|status| status.provider_id == "huge_roots")
        .expect("huge roots status");
    assert!(!status.available);
    let reason = status.reason.as_deref().expect("bounded status reason");
    assert_bounded_error(reason, "provider status reason");

    let report = registry.discover_catalog(&PanicRunner::default());
    let error = report
        .errors
        .iter()
        .find(|error| error.provider_id == "huge_discover")
        .expect("bounded catalog error");
    assert_bounded_error(&error.message, "catalog error");
    assert_eq!(error.root_id.as_deref(), Some("huge_discover:root"));
    assert!(
        report
            .catalog
            .items
            .iter()
            .any(|item| item.id == "huge_discover:root")
    );
}

#[test]
fn custom_provider_with_ctrf_id_requires_tooling_by_default() {
    let project = TempDir::new("custom-ctrf-id");
    let make = || {
        FakeProvider::ok(
            "ctrf",
            "Custom CTRF",
            vec![fake_root("ctrf:custom", "ctrf", true)],
        )
    };

    let mut registry = TestProviderRegistry::new();
    registry
        .register(Arc::new(make()))
        .expect("register custom ctrf-id provider");
    let report = registry.refresh_roots(project.root());
    assert_eq!(report.providers[0].provider_id, "ctrf");
    assert!(
        report.providers[0].discovery_requires_tooling,
        "the provider id alone must not make a custom provider report-only"
    );

    let mut registry = TestProviderRegistry::new();
    registry
        .register_with_discovery_tooling(Arc::new(make()), false)
        .expect("register explicit report-only provider");
    let report = registry.refresh_roots(project.root());
    assert!(!report.providers[0].discovery_requires_tooling);
}

#[test]
fn registry_types_serialize_camel_case_and_round_trip() {
    let status = ProviderStatus {
        provider_id: "ctrf".to_owned(),
        label: "CTRF".to_owned(),
        available: true,
        reason: None,
        root_count: 2,
        discovery_requires_tooling: false,
        file_scope_fallback: false,
    };
    let value = serde_json::to_value(&status).expect("status serializes");
    assert_eq!(value["providerId"], "ctrf");
    assert_eq!(value["label"], "CTRF");
    assert_eq!(value["available"], true);
    assert_eq!(value["reason"], Value::Null);
    assert_eq!(value["rootCount"], 2);
    assert_eq!(value["discoveryRequiresTooling"], false);
    assert_eq!(value["fileScopeFallback"], false);
    let round_trip: ProviderStatus = serde_json::from_value(value).expect("status deserializes");
    assert_eq!(round_trip, status);
    let legacy: ProviderStatus = serde_json::from_value(json!({
        "providerId": "ctrf",
        "label": "CTRF",
        "available": true,
        "reason": null,
        "rootCount": 2,
        "discoveryRequiresTooling": false
    }))
    .expect("a status without the additive fileScopeFallback field deserializes");
    assert!(!legacy.file_scope_fallback);
    assert_eq!(legacy.provider_id, "ctrf");

    let error = TestCatalogError {
        provider_id: "ctrf".to_owned(),
        root_id: Some("ctrf:browser".to_owned()),
        message: "bad report".to_owned(),
    };
    let value = serde_json::to_value(&error).expect("catalog error serializes");
    assert_eq!(value["providerId"], "ctrf");
    assert_eq!(value["rootId"], "ctrf:browser");
    assert_eq!(value["message"], "bad report");
    let round_trip: TestCatalogError =
        serde_json::from_value(value).expect("catalog error deserializes");
    assert_eq!(round_trip, error);

    let report = TestCatalogReport {
        catalog: TestCatalog {
            roots: Vec::new(),
            items: Vec::new(),
        },
        providers: vec![status],
        errors: vec![error],
    };
    let value = serde_json::to_value(&report).expect("catalog report serializes");
    assert!(value.get("catalog").is_some());
    assert!(value.get("providers").is_some());
    assert!(value.get("errors").is_some());
    assert_eq!(value["providers"][0]["providerId"], "ctrf");
    assert_eq!(value["errors"][0]["rootId"], "ctrf:browser");
    let round_trip: TestCatalogReport =
        serde_json::from_value(value).expect("catalog report deserializes");
    assert_eq!(round_trip, report);
}
