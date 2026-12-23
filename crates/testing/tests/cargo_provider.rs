//! Cargo provider tests: offline workspace/member detection (including
//! auto-members and path globs), manifest/conventional target identity,
//! libtest discovery from real stderr/stdout captures, target-aware
//! project-relative source locations, target-kind-aware exact planning,
//! file-scope exactness/fallback, coverage gating, libtest/nextest live
//! parsers and the missing-cargo reason.
//!
//! Parser samples are captured from real cargo/nextest output unless a
//! fixture is explicitly labelled synthetic in `fixtures/cargo/README.md`.

use engine_testing::{
    CancelToken, CargoLibtestParser, CargoNextestParser, CargoProvider, CommandExit, CommandOutput,
    CommandRunner, ProcessRunner, TestCatalog, TestCommand, TestError, TestItem, TestItemKind,
    TestOutputParser, TestPlanContext, TestProfile, TestProfileKind, TestProvider, TestResult,
    TestRoot, TestScope, TestStatus,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cargo")
        .join(name)
}

fn read_fixture(name: &str) -> String {
    fs::read_to_string(fixture(name)).expect("fixture readable")
}

fn test_profiles() -> Vec<TestProfile> {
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
            reason: Some("no debug adapter (DAP) is configured".to_owned()),
        },
    ]
}

fn test_root(id: &str, label: &str, cwd: PathBuf) -> TestRoot {
    TestRoot {
        id: id.to_owned(),
        provider_id: "cargo".to_owned(),
        label: label.to_owned(),
        cwd,
        profiles: test_profiles(),
    }
}

fn api_root() -> TestRoot {
    test_root("cargo:api", "api", fixture("workspace/api"))
}

fn targets_root() -> TestRoot {
    test_root("cargo", "targets", fixture("targets"))
}

fn nextest_sample_root() -> TestRoot {
    test_root("cargo", "nextest-sample", fixture("nextest-sample"))
}

fn proc_macro_root() -> TestRoot {
    test_root("cargo", "proc-macro-pkg", fixture("proc-macro-pkg"))
}

/// Provider with every tool resolution pinned explicitly so host state
/// (installed cargo/nextest/cargo-llvm-cov) never changes assertions. The
/// `cargo` program is the executable fixture binary; its existence is checked
/// offline and the scripted runner never spawns it.
fn pinned_provider() -> CargoProvider {
    CargoProvider::new()
        .with_cargo_program(fixture("fake-bin/cargo"))
        .with_nextest_program(None)
        .with_llvm_cov_program(None)
}

fn fake_cargo_provider() -> CargoProvider {
    pinned_provider()
}

fn nextest_provider() -> CargoProvider {
    pinned_provider().with_nextest_program(Some(fixture("fake-bin/cargo")))
}

fn coverage_provider() -> CargoProvider {
    pinned_provider().with_llvm_cov_program(Some(fixture("fake-bin/cargo")))
}

/// Scripted runner returning fixture output without spawning.
#[derive(Debug)]
struct ScriptedRunner {
    stdout: String,
    stderr: String,
    exit_code: Option<i32>,
    truncated: bool,
    commands: Mutex<Vec<TestCommand>>,
}

impl ScriptedRunner {
    fn new(stdout: impl Into<String>, exit_code: Option<i32>) -> Self {
        Self {
            stdout: stdout.into(),
            stderr: String::new(),
            exit_code,
            truncated: false,
            commands: Mutex::new(Vec::new()),
        }
    }

    fn with_stderr(mut self, stderr: impl Into<String>) -> Self {
        self.stderr = stderr.into();
        self
    }

    fn with_truncated(mut self) -> Self {
        self.truncated = true;
        self
    }
}

impl CommandRunner for ScriptedRunner {
    fn capture(
        &self,
        command: &TestCommand,
        _cancel: &CancelToken,
    ) -> Result<CommandOutput, TestError> {
        self.commands.lock().expect("lock").push(command.clone());
        Ok(CommandOutput {
            stdout: self.stdout.clone(),
            stderr: self.stderr.clone(),
            exit_code: self.exit_code,
            truncated: self.truncated,
        })
    }
}

fn plan_context(project_root: &Path, run_id: &str, catalog: TestCatalog) -> TestPlanContext {
    TestPlanContext {
        run_id: run_id.to_owned(),
        project_root: project_root.to_path_buf(),
        report_dir: project_root.join(".engine-run-reports").join(run_id),
        catalog,
    }
}

fn profile(root: &TestRoot, id: &str) -> TestProfile {
    root.profiles
        .iter()
        .find(|profile| profile.id == id)
        .expect("profile present")
        .clone()
}

fn item_by_id<'a>(catalog: &'a TestCatalog, id: &str) -> &'a TestItem {
    catalog
        .items
        .iter()
        .find(|item| item.id == id)
        .unwrap_or_else(|| panic!("missing item {id}"))
}

fn arg_strings(command: &TestCommand) -> Vec<String> {
    command
        .args
        .iter()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn env_pairs(command: &TestCommand) -> Vec<(String, String)> {
    command
        .env
        .iter()
        .map(|(key, value)| {
            (
                key.to_string_lossy().into_owned(),
                value.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn discover_with(
    provider: &CargoProvider,
    root: &TestRoot,
    stdout: impl Into<String>,
    stderr: impl Into<String>,
    exit_code: Option<i32>,
) -> TestCatalog {
    let runner = ScriptedRunner::new(stdout, exit_code).with_stderr(stderr);
    provider.discover(root, &runner).expect("discovery")
}

fn api_catalog() -> TestCatalog {
    discover_with(
        &fake_cargo_provider(),
        &api_root(),
        read_fixture("list-api.stdout"),
        read_fixture("list-api.stderr"),
        Some(0),
    )
}

fn targets_catalog() -> TestCatalog {
    discover_with(
        &fake_cargo_provider(),
        &targets_root(),
        read_fixture("list-targets.stdout"),
        read_fixture("list-targets.stderr"),
        Some(0),
    )
}

fn nextest_sample_catalog() -> TestCatalog {
    discover_with(
        &nextest_provider(),
        &nextest_sample_root(),
        read_fixture("list-nextest.json"),
        "",
        Some(0),
    )
}

fn assert_parent_integrity(catalog: &TestCatalog) {
    let mut ids = BTreeSet::new();
    for item in &catalog.items {
        assert!(
            ids.insert(item.id.as_str()),
            "duplicate item id {}",
            item.id
        );
    }
    for item in &catalog.items {
        if let Some(parent_id) = &item.parent_id {
            let parent = catalog
                .items
                .iter()
                .find(|candidate| candidate.id == *parent_id)
                .unwrap_or_else(|| panic!("item {} has dangling parent_id {parent_id}", item.id));
            match item.kind {
                TestItemKind::Test => assert_eq!(
                    parent.kind,
                    TestItemKind::Suite,
                    "test {} parent {parent_id} must be a suite",
                    item.id
                ),
                TestItemKind::Suite => assert_eq!(
                    parent.kind,
                    TestItemKind::Root,
                    "suite {} parent {parent_id} must be the root",
                    item.id
                ),
                _ => {}
            }
        } else {
            assert_eq!(item.kind, TestItemKind::Root, "only the root has no parent");
        }
    }
}

fn feed_all(parser: &mut dyn TestOutputParser, text: &str) -> Vec<TestResult> {
    let mut results = Vec::new();
    for chunk in text.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    results
}

fn result_by_id<'a>(results: &'a [TestResult], id: &str) -> &'a TestResult {
    results
        .iter()
        .find(|result| result.item_id == id)
        .unwrap_or_else(|| panic!("missing result {id}; got {:?}", result_ids(results)))
}

fn result_ids(results: &[TestResult]) -> Vec<&str> {
    results
        .iter()
        .map(|result| result.item_id.as_str())
        .collect()
}

fn root_item(id: &str, label: &str) -> TestItem {
    TestItem {
        id: id.to_owned(),
        root_id: id.to_owned(),
        parent_id: None,
        kind: TestItemKind::Root,
        label: label.to_owned(),
        location: None,
        runnable: true,
    }
}

fn suite_item(id: &str, root_id: &str, label: &str) -> TestItem {
    TestItem {
        id: id.to_owned(),
        root_id: root_id.to_owned(),
        parent_id: Some(root_id.to_owned()),
        kind: TestItemKind::Suite,
        label: label.to_owned(),
        location: None,
        runnable: true,
    }
}

fn test_item(id: &str, root_id: &str, parent_id: Option<&str>, label: &str) -> TestItem {
    TestItem {
        id: id.to_owned(),
        root_id: root_id.to_owned(),
        parent_id: parent_id.map(str::to_owned),
        kind: TestItemKind::Test,
        label: label.to_owned(),
        location: None,
        runnable: true,
    }
}

// ---------------------------------------------------------------------------
// Roots and workspace detection
// ---------------------------------------------------------------------------

#[test]
fn roots_detect_workspace_members_and_root_package() {
    let provider = pinned_provider();
    let roots = provider.roots(&fixture("workspace")).expect("roots");
    let ids: Vec<&str> = roots.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["cargo", "cargo:api", "cargo:cli"]);
    assert_eq!(roots[0].provider_id, "cargo");
    assert_eq!(roots[0].label, "engine-root");
    assert_eq!(roots[0].cwd, fixture("workspace"));
    assert_eq!(roots[1].label, "api");
    assert_eq!(roots[1].cwd, fixture("workspace/api"));
    assert_eq!(roots[2].label, "cli");
    assert_eq!(roots[2].cwd, fixture("workspace/cli"));
}

#[test]
fn roots_expand_member_globs_and_honor_exclude() {
    let provider = pinned_provider();
    let glob = provider
        .roots(&fixture("workspace-glob"))
        .expect("glob roots");
    let ids: Vec<&str> = glob.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["cargo:packages/a", "cargo:packages/b"]);
    assert_eq!(glob[0].label, "pkg-a");
    assert_eq!(glob[1].label, "pkg-b");

    let excluded = provider
        .roots(&fixture("workspace-exclude"))
        .expect("exclude roots");
    let ids: Vec<&str> = excluded.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["cargo:keep"]);

    // Cargo's `exclude` filters glob-expanded members but not a literal
    // `members` entry.
    let literal = provider
        .roots(&fixture("workspace-exclude-literal"))
        .expect("literal member roots");
    let ids: Vec<&str> = literal.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["cargo:keep", "cargo:skipme"]);
}

#[test]
fn roots_expand_multi_segment_and_question_mark_globs() {
    let provider = pinned_provider();
    let roots = provider
        .roots(&fixture("workspace-glob-deep"))
        .expect("deep glob roots");
    let ids: Vec<&str> = roots.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "cargo:crates/a/one",
            "cargo:crates/b/two",
            "cargo:tools/pkg-a",
        ]
    );
    let labels: Vec<&str> = roots.iter().map(|root| root.label.as_str()).collect();
    assert_eq!(labels, vec!["one", "two", "pkg-a"]);
}

#[test]
fn roots_include_recursive_auto_members_without_a_members_key() {
    let provider = pinned_provider();
    let roots = provider
        .roots(&fixture("workspace-auto"))
        .expect("auto-member roots");
    let ids: Vec<&str> = roots.iter().map(|root| root.id.as_str()).collect();
    // `[workspace]` has no `members` array. `included` is a path dependency of
    // the root package, `included/nested` is inherited from
    // `[workspace.dependencies]`; `excluded` is excluded.
    assert_eq!(
        ids,
        vec!["cargo", "cargo:included", "cargo:included/nested"]
    );
    let labels: Vec<&str> = roots.iter().map(|root| root.label.as_str()).collect();
    assert_eq!(labels, vec!["auto-root", "included", "nested"]);
}

#[test]
fn roots_single_package_reports_project_root() {
    let provider = pinned_provider();
    let roots = provider.roots(&fixture("simple")).expect("roots");
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, "cargo");
    assert_eq!(roots[0].label, "simple");
    assert_eq!(roots[0].cwd, fixture("simple"));
}

#[test]
fn roots_are_empty_for_a_non_rust_project() {
    let provider = pinned_provider();
    let roots = provider.roots(&fixture("non-rust")).expect("roots");
    assert!(roots.is_empty());
}

#[test]
fn missing_cargo_produces_unavailable_provider_reason_not_a_panic() {
    let provider = CargoProvider::new().with_cargo_program(fixture("missing-bin/cargo"));
    let error = provider
        .roots(&fixture("workspace"))
        .expect_err("missing cargo is a visible reason");
    match error {
        TestError::Provider {
            provider: id,
            message,
        } => {
            assert_eq!(id, "cargo");
            assert!(message.contains("cargo"));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[test]
fn profiles_gate_coverage_by_installed_llvm_cov_and_debug_by_reason() {
    let provider = pinned_provider();
    let roots = provider.roots(&fixture("simple")).expect("roots");
    let root = &roots[0];
    let ids: Vec<&str> = root
        .profiles
        .iter()
        .map(|profile| profile.id.as_str())
        .collect();
    assert_eq!(ids, vec!["run", "watch", "coverage", "debug"]);

    assert!(profile(root, "run").supported);
    assert_eq!(profile(root, "run").kind, TestProfileKind::Run);
    assert!(profile(root, "watch").supported);
    assert_eq!(profile(root, "watch").kind, TestProfileKind::Watch);

    let coverage = profile(root, "coverage");
    assert!(!coverage.supported);
    assert_eq!(coverage.kind, TestProfileKind::Coverage);
    let reason = coverage.reason.expect("coverage reason");
    assert!(reason.contains("cargo-llvm-cov"));

    let debug = profile(root, "debug");
    assert!(!debug.supported);
    assert_eq!(debug.kind, TestProfileKind::Debug);
    let reason = debug.reason.expect("debug reason");
    assert!(reason.contains("debug") && reason.contains("adapter"));

    let with_cov = pinned_provider().with_llvm_cov_program(Some(fixture("fake-bin/cargo")));
    let roots = with_cov.roots(&fixture("simple")).expect("roots");
    let coverage = profile(&roots[0], "coverage");
    assert!(coverage.supported);
    assert!(coverage.reason.is_none());
}

// ---------------------------------------------------------------------------
// Discovery: libtest (real stdout/stderr captures)
// ---------------------------------------------------------------------------

#[test]
fn discovery_list_command_is_exact_package_scoped_argv() {
    let provider = fake_cargo_provider();
    let root = api_root();
    let runner = ScriptedRunner::new("", Some(0));
    provider.discover(&root, &runner).expect("discovery");
    let commands = runner.commands.lock().expect("lock");
    assert_eq!(commands.len(), 1);
    let command = &commands[0];
    assert_eq!(command.program, OsString::from(fixture("fake-bin/cargo")));
    assert_eq!(
        arg_strings(command),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "api",
            "--",
            "--list",
        ]
    );
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
}

#[test]
fn discovery_groups_tests_under_target_with_stable_ids() {
    let catalog = api_catalog();
    assert_eq!(catalog.roots.len(), 1);
    assert_eq!(catalog.roots[0].id, "cargo:api");

    let root = item_by_id(&catalog, "cargo:api");
    assert_eq!(root.kind, TestItemKind::Root);
    assert_eq!(root.parent_id, None);
    assert!(root.runnable);

    let suite = item_by_id(&catalog, "cargo:api:api:lib");
    assert_eq!(suite.kind, TestItemKind::Suite);
    assert_eq!(suite.parent_id.as_deref(), Some("cargo:api"));
    assert_eq!(suite.label, "api:lib");
    assert!(suite.runnable);

    let tests: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        tests,
        vec![
            "cargo:api:api:lib:extra::nested_test",
            "cargo:api:api:lib:nested::deep_test",
            "cargo:api:api:lib:tests::async_inner",
            "cargo:api:api:lib:tests::inner",
            "cargo:api:api:lib:top_level_test",
        ]
    );
    for id in &tests {
        assert_eq!(
            item_by_id(&catalog, id).parent_id.as_deref(),
            Some("cargo:api:api:lib")
        );
    }
    assert_eq!(
        item_by_id(&catalog, "cargo:api:api:lib:top_level_test").label,
        "top_level_test"
    );
    assert_parent_integrity(&catalog);
}

#[test]
fn discovery_attaches_project_relative_source_locations() {
    let catalog = api_catalog();
    let location = |id: &str| {
        item_by_id(&catalog, id)
            .location
            .clone()
            .unwrap_or_else(|| panic!("missing location for {id}"))
    };
    let top = location("cargo:api:api:lib:top_level_test");
    assert_eq!(top.file, PathBuf::from("api/src/lib.rs"));
    assert_eq!(top.line, Some(9));
    assert_eq!(top.column, None);
    assert_eq!(location("cargo:api:api:lib:tests::inner").line, Some(16));
    assert_eq!(
        location("cargo:api:api:lib:tests::async_inner").line,
        Some(21)
    );
    assert_eq!(
        location("cargo:api:api:lib:extra::nested_test").line,
        Some(29)
    );
    assert_eq!(
        location("cargo:api:api:lib:nested::deep_test").line,
        Some(36)
    );
    for item in catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
    {
        let file = &item.location.as_ref().expect("api location").file;
        assert!(
            file.starts_with("api/"),
            "member location must be project-relative, got {file:?}"
        );
    }
}

#[test]
fn discovery_ids_are_stable_across_rediscovery() {
    let first = api_catalog();
    let second = api_catalog();
    assert_eq!(first, second);
}

#[test]
fn discovery_empty_list_is_a_valid_empty_catalog() {
    let root = test_root("cargo", "empty", fixture("empty"));
    let catalog = discover_with(
        &fake_cargo_provider(),
        &root,
        read_fixture("list-empty.stdout"),
        read_fixture("list-empty.stderr"),
        Some(0),
    );
    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].kind, TestItemKind::Root);
}

#[test]
fn discovery_failed_list_is_an_error_not_a_green_empty_catalog() {
    let root = test_root("cargo", "compile-error", fixture("compile-error"));
    let runner = ScriptedRunner::new(read_fixture("list-compile-error.stdout"), Some(101))
        .with_stderr(read_fixture("list-compile-error.stderr"));
    let error = fake_cargo_provider()
        .discover(&root, &runner)
        .expect_err("failed --list never yields a green empty catalog");
    match error {
        TestError::Provider {
            provider: id,
            message,
        } => {
            assert_eq!(id, "cargo");
            assert!(message.contains("--list"));
            assert!(message.contains("error[E0433]"));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[test]
fn discovery_truncated_output_is_a_visible_error() {
    let runner = ScriptedRunner::new("", Some(0)).with_truncated();
    let error = fake_cargo_provider()
        .discover(&api_root(), &runner)
        .expect_err("truncated discovery must not become a partial catalog");
    assert!(error.to_string().contains("truncated"));
}

#[test]
fn discovery_keeps_lib_bin_and_integration_suites_with_the_same_name() {
    let catalog = targets_catalog();
    assert_parent_integrity(&catalog);
    let suites: BTreeSet<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Suite)
        .map(|item| item.id.as_str())
        .collect();
    assert!(suites.contains("cargo:targets:lib"));
    assert!(suites.contains("cargo:targets:bin"));
    assert!(suites.contains("cargo:targets:test"));
    assert!(suites.contains("cargo:server:bin"));
    assert!(suites.contains("cargo:tool:bin"));
    assert!(suites.contains("cargo:contract:test"));
    assert!(suites.contains("cargo:generated:test"));
    assert!(suites.contains("cargo:nested:test"));
    // The example target is not run by default `cargo test`; doctests are
    // ignored explicitly.
    assert_eq!(suites.len(), 8);

    assert!(
        item_by_id(&catalog, "cargo:targets:lib:lib_top_test")
            .parent_id
            .is_some()
    );
    assert!(
        item_by_id(&catalog, "cargo:targets:bin:bin_top_test")
            .parent_id
            .is_some()
    );
    assert!(
        item_by_id(&catalog, "cargo:targets:test:integration_test")
            .parent_id
            .is_some()
    );
}

#[test]
fn discovery_uses_manifest_identity_for_nested_and_custom_target_paths() {
    let catalog = targets_catalog();
    // [[bin]] name = "server" path = "src/server.rs"
    assert_eq!(
        item_by_id(&catalog, "cargo:server:bin:server_test")
            .parent_id
            .as_deref(),
        Some("cargo:server:bin")
    );
    // [[test]] name = "contract" path = "custom/contract.rs"
    assert_eq!(
        item_by_id(&catalog, "cargo:contract:test:contract_test")
            .parent_id
            .as_deref(),
        Some("cargo:contract:test")
    );
    // tests/nested/main.rs => integration target "nested".
    assert_eq!(
        item_by_id(&catalog, "cargo:nested:test:nested_test")
            .parent_id
            .as_deref(),
        Some("cargo:nested:test")
    );
    // src/bin/tool.rs => bin target "tool".
    assert_eq!(
        item_by_id(&catalog, "cargo:tool:bin:tool_test")
            .parent_id
            .as_deref(),
        Some("cargo:tool:bin")
    );
    // Doctest names never become catalog items.
    assert!(
        catalog
            .items
            .iter()
            .all(|item| !item.id.contains("src/lib.rs - documented"))
    );
}

#[test]
fn discovery_rejects_unrecognized_target_headers() {
    let runner = ScriptedRunner::new("some_test: test\n\n1 test, 0 benchmarks\n", Some(0))
        .with_stderr("     Running unittests src/unknown.rs (target/debug/deps/unknown)\n");
    let error = fake_cargo_provider()
        .discover(&api_root(), &runner)
        .expect_err("unknown target headers must not inherit the previous target");
    assert!(error.to_string().contains("unknown.rs"));
}

#[test]
fn discovery_locations_are_target_aware_for_duplicate_test_names() {
    let catalog = targets_catalog();
    let lib_shared = item_by_id(&catalog, "cargo:targets:lib:shared_name");
    let integration_shared = item_by_id(&catalog, "cargo:targets:test:shared_name");
    assert_eq!(
        lib_shared.location.as_ref().expect("lib location").file,
        PathBuf::from("src/lib.rs")
    );
    assert_eq!(
        lib_shared.location.as_ref().expect("lib location").line,
        Some(22)
    );
    assert_eq!(
        integration_shared
            .location
            .as_ref()
            .expect("integration location")
            .file,
        PathBuf::from("tests/targets.rs")
    );
    assert_eq!(
        integration_shared
            .location
            .as_ref()
            .expect("integration location")
            .line,
        Some(2)
    );
    assert_ne!(lib_shared.parent_id, integration_shared.parent_id);
}

#[test]
fn discovery_locations_track_out_of_line_nested_modules_and_pub_self() {
    let catalog = targets_catalog();
    let location = |id: &str| {
        item_by_id(&catalog, id)
            .location
            .clone()
            .unwrap_or_else(|| panic!("missing location for {id}"))
    };
    // `mod tests;` => src/tests.rs with module prefix `tests`.
    let tests_inner = location("cargo:targets:lib:tests::tests_inner");
    assert_eq!(tests_inner.file, PathBuf::from("src/tests.rs"));
    assert_eq!(tests_inner.line, Some(6));
    let async_inner = location("cargo:targets:lib:tests::async_inner");
    assert_eq!(async_inner.file, PathBuf::from("src/tests.rs"));
    assert_eq!(async_inner.line, Some(11));
    // `mod outer { mod inner; }` => src/outer/inner.rs.
    let nested = location("cargo:targets:lib:outer::inner::inner_test");
    assert_eq!(nested.file, PathBuf::from("src/outer/inner.rs"));
    assert_eq!(nested.line, Some(2));
    // `pub(self) mod private_mod { ... }` is tracked as a module segment.
    let private = location("cargo:targets:lib:private_mod::private_test");
    assert_eq!(private.file, PathBuf::from("src/lib.rs"));
    assert_eq!(private.line, Some(32));
}

#[test]
fn discovery_macro_generated_tests_have_no_location() {
    let catalog = targets_catalog();
    assert_eq!(
        item_by_id(&catalog, "cargo:targets:lib:tests::macro_generated").location,
        None
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:generated:test:generated_test").location,
        None
    );
}

// ---------------------------------------------------------------------------
// Discovery: nextest list contract
// ---------------------------------------------------------------------------

#[test]
fn discovery_nextest_machine_list_when_detected() {
    let provider = nextest_provider();
    let root = nextest_sample_root();
    let runner = ScriptedRunner::new(read_fixture("list-nextest.json"), Some(0));
    let catalog = provider.discover(&root, &runner).expect("discovery");
    let commands = runner.commands.lock().expect("lock");
    assert_eq!(
        arg_strings(&commands[0]),
        vec![
            "nextest",
            "list",
            "--color",
            "never",
            "--package",
            "nextest-sample",
            "--message-format",
            "json",
        ]
    );
    let tests: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        tests,
        vec![
            "cargo:integration:test:integration_ignored",
            "cargo:integration:test:integration_pass",
            "cargo:nextest-sample:lib:tests::unit_fails",
            "cargo:nextest-sample:lib:tests::unit_ignored",
            "cargo:nextest-sample:lib:tests::unit_pass",
            "cargo:tool:bin:tests::bin_ignored",
            "cargo:tool:bin:tests::bin_pass",
        ]
    );
    let suites: BTreeSet<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Suite)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        suites,
        BTreeSet::from([
            "cargo:integration:test",
            "cargo:nextest-sample:lib",
            "cargo:tool:bin"
        ])
    );
    assert_parent_integrity(&catalog);
}

#[test]
fn discovery_nextest_skips_bench_suites() {
    let catalog = discover_with(
        &nextest_provider(),
        &nextest_sample_root(),
        read_fixture("list-nextest-synthetic-bench.json"),
        "",
        Some(0),
    );
    assert!(
        catalog
            .items
            .iter()
            .all(|item| item.label != "bench_case" && item.id != "cargo:perf:bench")
    );
    assert_parent_integrity(&catalog);
}

#[test]
fn discovery_nextest_proc_macro_is_canonical_lib_and_matches_libtest_ids() {
    let libtest = discover_with(
        &fake_cargo_provider(),
        &proc_macro_root(),
        read_fixture("list-proc-macro.stdout"),
        read_fixture("list-proc-macro.stderr"),
        Some(0),
    );
    let nextest = discover_with(
        &nextest_provider(),
        &proc_macro_root(),
        read_fixture("list-nextest-proc-macro.json"),
        "",
        Some(0),
    );
    assert_eq!(
        item_by_id(&nextest, "cargo:proc-macro-pkg:lib:tests::proc_test")
            .parent_id
            .as_deref(),
        Some("cargo:proc-macro-pkg:lib")
    );
    assert_eq!(libtest.items, nextest.items);
}

#[test]
fn discovery_nextest_list_failure_is_an_error() {
    let runner = ScriptedRunner::new("", Some(101)).with_stderr("error: nextest failed");
    let error = nextest_provider()
        .discover(&nextest_sample_root(), &runner)
        .expect_err("failed nextest list is visible");
    assert!(matches!(
        &error,
        TestError::Provider { provider, .. } if provider == "cargo"
    ));
    assert!(error.to_string().contains("nextest list"));
}

#[test]
fn discovery_nextest_ignores_stale_binary_id_and_uses_kind_fields() {
    // Synthetic list sample: `binary-id` predates the current schema and
    // `binary-name` differs from the package; the current fields must win.
    let list = r#"{"test-count":1,"rust-suites":{"api":{"package-name":"api","binary-id":"api:lib","binary-name":"api_lib","package-id":"path+file:///project/api#0.1.0","kind":"lib","testcases":{"top":{}}}}}"#;
    let catalog = discover_with(&nextest_provider(), &api_root(), list, "", Some(0));
    assert_eq!(
        item_by_id(&catalog, "cargo:api:api:lib:top")
            .parent_id
            .as_deref(),
        Some("cargo:api:api:lib")
    );
}

#[test]
fn discovery_nextest_list_fixture_matches_current_capture_shape() {
    let list: Value = serde_json::from_str(&read_fixture("list-nextest.json")).expect("list JSON");
    assert!(list.get("schema-version").is_none());
    let suites = list["rust-suites"].as_object().expect("rust-suites");
    assert!(!suites.is_empty());
    for (key, suite) in suites {
        assert_eq!(
            suite["binary-id"].as_str(),
            Some(key.as_str()),
            "binary-id must equal the suite key"
        );
    }
    let lib = &suites["nextest-sample"];
    assert_eq!(lib["kind"].as_str(), Some("lib"));
    assert_eq!(lib["binary-name"].as_str(), Some("nextest_sample"));
    let proc_macro: Value = serde_json::from_str(&read_fixture("list-nextest-proc-macro.json"))
        .expect("proc-macro list JSON");
    let proc_suite = &proc_macro["rust-suites"]["proc-macro-pkg"];
    assert_eq!(proc_suite["kind"].as_str(), Some("proc-macro"));
    assert!(proc_macro.get("schema-version").is_none());
}

#[test]
fn discovery_and_plan_across_packages_use_each_package_name() {
    let provider = fake_cargo_provider();

    let root = test_root("cargo", "engine-root", fixture("workspace"));
    let catalog = discover_with(
        &provider,
        &root,
        read_fixture("list-root.stdout"),
        read_fixture("list-root.stderr"),
        Some(0),
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:engine-root:lib:root_test")
            .parent_id
            .as_deref(),
        Some("cargo:engine-root:lib")
    );

    let cli = test_root("cargo:cli", "cli", fixture("workspace/cli"));
    let catalog = discover_with(
        &provider,
        &cli,
        read_fixture("list-cli.stdout"),
        read_fixture("list-cli.stderr"),
        Some(0),
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:cli:cli:bin:tests::cli_test")
            .parent_id
            .as_deref(),
        Some("cargo:cli:cli:bin")
    );
    let context = plan_context(&fixture("workspace"), "run-7", catalog);
    let plan = provider
        .plan(&cli, &profile(&cli, "run"), &TestScope::All, &context)
        .expect("plan");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "cli",
            "--no-fail-fast",
        ]
    );
}

// ---------------------------------------------------------------------------
// Planning: target kinds, exact item/file scopes, coverage, nextest argv
// ---------------------------------------------------------------------------

#[test]
fn plan_all_scope_builds_exact_package_argv_without_update_flags() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let catalog = targets_catalog();
    let context = plan_context(&fixture("targets"), "run-1", catalog);
    let plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("plan");

    assert_eq!(plan.commands.len(), 1);
    let command = &plan.commands[0];
    assert_eq!(command.program, OsString::from(fixture("fake-bin/cargo")));
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
    assert_eq!(
        arg_strings(command),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--no-fail-fast",
        ]
    );
    for arg in &command.args {
        assert_ne!(arg, "-u");
        assert_ne!(arg, "--update");
    }
    assert!(plan.report_paths.is_empty());
    assert!(plan.coverage_report.is_none());
}

#[test]
fn plan_watch_profile_uses_the_same_argv_as_run() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let context = plan_context(&fixture("targets"), "run-2", targets_catalog());
    let run = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("run plan");
    let watch = provider
        .plan(&root, &profile(&root, "watch"), &TestScope::All, &context)
        .expect("watch plan");
    assert_eq!(run.commands, watch.commands);
}

#[test]
fn plan_item_scopes_use_parent_target_kind_and_exact_filters() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let catalog = targets_catalog();
    let context = plan_context(&fixture("targets"), "run-4", catalog);

    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:tests::tests_inner".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--lib",
            "--",
            "tests::tests_inner",
            "--exact",
        ]
    );

    let failed = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Failed {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:tests::tests_inner".to_owned()],
            },
            &context,
        )
        .expect("failed plan");
    assert_eq!(failed.commands[0].args, plan.commands[0].args);

    let bin = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:server:bin:server_test".to_owned()],
            },
            &context,
        )
        .expect("bin plan");
    assert_eq!(
        arg_strings(&bin.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--bin",
            "server",
            "--",
            "server_test",
            "--exact",
        ]
    );

    let integration = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:test:integration_test".to_owned()],
            },
            &context,
        )
        .expect("integration plan");
    assert_eq!(
        arg_strings(&integration.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--test",
            "targets",
            "--",
            "integration_test",
            "--exact",
        ]
    );

    let suite = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib".to_owned()],
            },
            &context,
        )
        .expect("suite plan");
    assert_eq!(
        arg_strings(&suite.commands[0]),
        vec!["test", "--color", "never", "--package", "targets", "--lib",]
    );

    let root_plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo".to_owned()],
            },
            &context,
        )
        .expect("root plan");
    assert_eq!(
        arg_strings(&root_plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--no-fail-fast",
        ]
    );

    let multi = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec![
                    "cargo:targets:lib:tests::tests_inner".to_owned(),
                    "cargo:targets:lib:lib_top_test".to_owned(),
                ],
            },
            &context,
        )
        .expect("multi plan");
    assert_eq!(multi.commands.len(), 2);

    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:nope".to_owned()],
            },
            &context,
        )
        .expect_err("unknown item id fails visibly");
    assert!(matches!(
        &error,
        TestError::Provider { provider, .. } if provider == "cargo"
    ));
}

#[test]
fn plan_malformed_parent_ids_are_visible_errors() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let project_root = fixture("targets");

    let missing_parent = TestCatalog {
        roots: Vec::new(),
        items: vec![
            root_item("cargo", "targets"),
            test_item(
                "cargo:targets:lib:orphan",
                "cargo",
                Some("cargo:targets:lib"),
                "orphan",
            ),
        ],
    };
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:orphan".to_owned()],
            },
            &plan_context(&project_root, "run-missing-parent", missing_parent),
        )
        .expect_err("missing parent suite must be a visible provider error");
    assert!(error.to_string().contains("not in the catalog"));

    let wrong_parent = TestCatalog {
        roots: Vec::new(),
        items: vec![
            root_item("cargo", "targets"),
            TestItem {
                id: "cargo:file".to_owned(),
                root_id: "cargo".to_owned(),
                parent_id: Some("cargo".to_owned()),
                kind: TestItemKind::File,
                label: "file".to_owned(),
                location: None,
                runnable: false,
            },
            test_item(
                "cargo:targets:lib:bad-parent",
                "cargo",
                Some("cargo:file"),
                "bad-parent",
            ),
        ],
    };
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:bad-parent".to_owned()],
            },
            &plan_context(&project_root, "run-wrong-parent", wrong_parent),
        )
        .expect_err("non-suite parent must be a visible provider error");
    assert!(error.to_string().contains("not a target suite"));

    let no_parent = TestCatalog {
        roots: Vec::new(),
        items: vec![
            root_item("cargo", "targets"),
            test_item("cargo:targets:lib:no-parent", "cargo", None, "no-parent"),
        ],
    };
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:no-parent".to_owned()],
            },
            &plan_context(&project_root, "run-no-parent", no_parent),
        )
        .expect_err("test without a parent must be a visible provider error");
    assert!(error.to_string().contains("no target suite parent"));
}

#[test]
fn plan_file_scope_is_exact_per_file_and_uses_target_kind() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let catalog = targets_catalog();
    let context = plan_context(&fixture("targets"), "run-file", catalog);
    let file_plan = |file: &str| {
        provider
            .plan(
                &root,
                &profile(&root, "run"),
                &TestScope::File {
                    root_id: "cargo".to_owned(),
                    file: PathBuf::from(file),
                },
                &context,
            )
            .expect("file plan")
    };

    // Only the tests located in src/tests.rs are selected, each with an
    // exact `--lib -- <name> --exact` command; the macro-generated test has
    // no source location and is therefore not exactly selectable.
    let tests_file = file_plan("src/tests.rs");
    assert_eq!(tests_file.commands.len(), 3);
    let mut names = Vec::new();
    for command in &tests_file.commands {
        let args = arg_strings(command);
        assert_eq!(
            args[..7],
            [
                "test",
                "--color",
                "never",
                "--package",
                "targets",
                "--lib",
                "--"
            ]
        );
        assert_eq!(args[8], "--exact");
        names.push(args[7].clone());
    }
    assert_eq!(
        names,
        vec![
            "tests::async_inner",
            "tests::ignored_test",
            "tests::tests_inner"
        ]
    );

    let lib_file = file_plan("src/lib.rs");
    let lib_names: Vec<String> = lib_file
        .commands
        .iter()
        .map(|command| arg_strings(command)[7].clone())
        .collect();
    assert_eq!(
        lib_names,
        vec!["lib_top_test", "private_mod::private_test", "shared_name"]
    );
    assert!(
        lib_file
            .commands
            .iter()
            .all(|command| arg_strings(command).contains(&"--lib".to_owned()))
    );

    // An integration-target file selects its own tests (same target name as
    // the lib/bin, different kind).
    let integration_file = file_plan("tests/targets.rs");
    assert_eq!(integration_file.commands.len(), 2);
    for command in &integration_file.commands {
        let args = arg_strings(command);
        assert_eq!(
            args[..8],
            [
                "test",
                "--color",
                "never",
                "--package",
                "targets",
                "--test",
                "targets",
                "--"
            ]
        );
        assert_eq!(args[9], "--exact");
    }

    let bin_file = file_plan("src/main.rs");
    assert_eq!(
        arg_strings(&bin_file.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--bin",
            "targets",
            "--",
            "bin_top_test",
            "--exact",
        ]
    );

    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo".to_owned(),
                file: PathBuf::from("src/missing.rs"),
            },
            &context,
        )
        .expect_err("unknown file is a visible error");
    assert!(matches!(
        &error,
        TestError::Provider { provider, .. } if provider == "cargo"
    ));
}

#[test]
fn plan_file_scope_falls_back_to_owning_target_when_locations_are_unknown() {
    let provider = fake_cargo_provider();
    let root = targets_root();
    let context = plan_context(&fixture("targets"), "run-generated", targets_catalog());
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo".to_owned(),
                file: PathBuf::from("tests/generated.rs"),
            },
            &context,
        )
        .expect("generated test file plan");
    assert_eq!(plan.commands.len(), 1);
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--test",
            "generated",
        ]
    );
}

#[test]
fn plan_file_scope_uses_project_relative_member_locations() {
    let provider = fake_cargo_provider();
    let root = api_root();
    let context = plan_context(&fixture("workspace"), "run-member-file", api_catalog());
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo:api".to_owned(),
                file: PathBuf::from("api/src/lib.rs"),
            },
            &context,
        )
        .expect("member file plan");
    assert_eq!(plan.commands.len(), 5);
    let mut names = Vec::new();
    for command in &plan.commands {
        let args = arg_strings(command);
        assert_eq!(args[4], "api");
        assert_eq!(args[5], "--lib");
        assert_eq!(args[6], "--");
        assert_eq!(args[8], "--exact");
        names.push(args[7].clone());
    }
    assert_eq!(
        names,
        vec![
            "extra::nested_test",
            "nested::deep_test",
            "tests::async_inner",
            "tests::inner",
            "top_level_test",
        ]
    );

    // The package-relative spelling is not the model contract for member
    // locations; it must not silently resolve to the wrong target.
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo:api".to_owned(),
                file: PathBuf::from("src/lib.rs"),
            },
            &context,
        )
        .expect_err("package-relative member path is not a project-relative location");
    assert!(error.to_string().contains("no discovered tests in file"));
}

#[test]
fn plan_nextest_run_uses_libtest_json_plus_and_valid_filterset() {
    let provider = nextest_provider();
    let root = nextest_sample_root();
    let catalog = nextest_sample_catalog();
    let context = plan_context(&fixture("nextest-sample"), "run-5", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:nextest-sample:lib:tests::unit_pass".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "nextest",
            "run",
            "--color",
            "never",
            "--message-format",
            "libtest-json-plus",
            "--message-format-version",
            "0.1",
            "--package",
            "nextest-sample",
            "--lib",
            "-E",
            "test(=tests::unit_pass)",
        ]
    );
    assert_eq!(
        env_pairs(&plan.commands[0]),
        vec![(
            "NEXTEST_EXPERIMENTAL_LIBTEST_JSON".to_owned(),
            "1".to_owned()
        )]
    );
    assert!(
        plan.commands[0]
            .args
            .iter()
            .all(|arg| !arg.to_string_lossy().contains("exact(")),
        "no invalid nextest exact() filter may be emitted"
    );

    let all = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("all plan");
    assert_eq!(
        arg_strings(&all.commands[0]),
        vec![
            "nextest",
            "run",
            "--color",
            "never",
            "--message-format",
            "libtest-json-plus",
            "--message-format-version",
            "0.1",
            "--package",
            "nextest-sample",
            "--no-fail-fast",
        ]
    );
    assert_eq!(env_pairs(&all.commands[0]).len(), 1);
}

#[test]
fn plan_target_kind_selectors_for_libtest_and_nextest() {
    let root = targets_root();
    let project_root = fixture("targets");
    let catalog = TestCatalog {
        roots: Vec::new(),
        items: vec![
            root_item("cargo", "targets"),
            suite_item("cargo:targets:lib", "cargo", "targets:lib"),
            suite_item("cargo:targets:bin", "cargo", "targets:bin"),
            suite_item("cargo:server:bin", "cargo", "server:bin"),
            suite_item("cargo:targets:test", "cargo", "targets:test"),
            suite_item("cargo:demo:example", "cargo", "demo:example"),
            suite_item("cargo:perf:bench", "cargo", "perf:bench"),
        ],
    };
    let cases = [
        ("cargo:targets:lib", vec!["--lib"]),
        ("cargo:targets:bin", vec!["--bin", "targets"]),
        ("cargo:server:bin", vec!["--bin", "server"]),
        ("cargo:targets:test", vec!["--test", "targets"]),
        ("cargo:demo:example", vec!["--example", "demo"]),
        ("cargo:perf:bench", vec!["--bench", "perf"]),
    ];
    for (suite, selector) in &cases {
        let libtest = fake_cargo_provider()
            .plan(
                &root,
                &profile(&root, "run"),
                &TestScope::Items {
                    root_id: "cargo".to_owned(),
                    item_ids: vec![(*suite).to_owned()],
                },
                &plan_context(&project_root, "run-kind-libtest", catalog.clone()),
            )
            .expect("libtest kind plan");
        let args = arg_strings(&libtest.commands[0]);
        assert_eq!(
            &args[5..],
            selector.as_slice(),
            "libtest selector for {suite}"
        );

        let nextest = nextest_provider()
            .plan(
                &root,
                &profile(&root, "run"),
                &TestScope::Items {
                    root_id: "cargo".to_owned(),
                    item_ids: vec![(*suite).to_owned()],
                },
                &plan_context(&project_root, "run-kind-nextest", catalog.clone()),
            )
            .expect("nextest kind plan");
        let args = arg_strings(&nextest.commands[0]);
        assert_eq!(
            &args[10..],
            selector.as_slice(),
            "nextest selector for {suite}"
        );
        assert_eq!(
            env_pairs(&nextest.commands[0]),
            vec![(
                "NEXTEST_EXPERIMENTAL_LIBTEST_JSON".to_owned(),
                "1".to_owned()
            )]
        );
    }
}

#[test]
fn plan_nextest_filter_escapes_metacharacters_and_keeps_default_semantics() {
    let root = targets_root();
    let name = "a,b)c\\d";
    let catalog = TestCatalog {
        roots: Vec::new(),
        items: vec![
            root_item("cargo", "targets"),
            suite_item("cargo:targets:lib", "cargo", "targets:lib"),
            test_item(
                &format!("cargo:targets:lib:{name}"),
                "cargo",
                Some("cargo:targets:lib"),
                name,
            ),
        ],
    };
    let plan = nextest_provider()
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec![format!("cargo:targets:lib:{name}")],
            },
            &plan_context(&fixture("targets"), "run-escape", catalog),
        )
        .expect("escaped plan");
    let args = arg_strings(&plan.commands[0]);
    assert_eq!(&args[args.len() - 2..], ["-E", "test(=a\\,b\\)c\\\\d)"]);
    for forbidden in [
        "--ignore-default-filter",
        "--run-ignored",
        "--no-fail-fast",
        "--skip",
        "--retries",
        "--features",
    ] {
        assert!(
            !args.iter().any(|arg| arg == forbidden),
            "selection-changing flag {forbidden} must not be added"
        );
    }
}

#[test]
fn plan_coverage_profile_adds_llvm_cov_flags_and_kind_selector() {
    let provider = coverage_provider();
    let root = targets_root();
    let context = plan_context(&fixture("targets"), "run-6", targets_catalog());
    let plan = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:tests::tests_inner".to_owned()],
            },
            &context,
        )
        .expect("coverage plan");
    let expected_report = context.report_dir.join("run-6-0.json");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "llvm-cov",
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--lib",
            "--json",
            &format!("--output-path={}", expected_report.display()),
            "--",
            "tests::tests_inner",
            "--exact",
        ]
    );
    assert_eq!(plan.report_paths, vec![expected_report]);
    assert_eq!(
        plan.coverage_report,
        Some(context.report_dir.join("run-6-0.json"))
    );

    let all = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::All,
            &context,
        )
        .expect("coverage all plan");
    let all_report = context.report_dir.join("run-6-0.json");
    assert_eq!(
        arg_strings(&all.commands[0]),
        vec![
            "llvm-cov",
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--no-fail-fast",
            "--json",
            &format!("--output-path={}", all_report.display()),
        ]
    );
    assert_eq!(all.report_paths, vec![all_report]);
}

#[test]
fn plan_coverage_output_path_preserves_non_utf8_os_string_bytes() {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let root = targets_root();
    let catalog = targets_catalog();
    let report_dir = fixture("targets").join(OsString::from_vec(vec![b'r', b'e', b'p', 0x80]));
    let context = TestPlanContext {
        run_id: "run-non-utf8".to_owned(),
        project_root: fixture("targets"),
        report_dir: report_dir.clone(),
        catalog,
    };
    let plan = coverage_provider()
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:tests::tests_inner".to_owned()],
            },
            &context,
        )
        .expect("coverage plan");
    let expected = report_dir.join("run-non-utf8-0.json");
    let arg = plan.commands[0]
        .args
        .iter()
        .find(|arg| arg.as_bytes().starts_with(b"--output-path="))
        .expect("output path argument");
    assert!(
        arg.as_bytes().ends_with(expected.as_os_str().as_bytes()),
        "the output path argv must preserve the non-UTF-8 report path bytes"
    );
    assert_eq!(plan.report_paths, vec![expected]);
}

#[test]
fn plan_coverage_rejects_multiple_commands() {
    let provider = coverage_provider();
    let root = targets_root();
    let project_root = fixture("targets");

    // Two selected test items would produce two llvm-cov reports.
    let error = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec![
                    "cargo:targets:lib:lib_top_test".to_owned(),
                    "cargo:targets:lib:shared_name".to_owned(),
                ],
            },
            &plan_context(&project_root, "run-cov-items", targets_catalog()),
        )
        .expect_err("multi-command coverage must be rejected visibly");
    assert!(error.to_string().contains("coverage"));
    assert!(error.to_string().contains("one coverage report"));

    // A file resolving to tests in more than one target is also multiple
    // commands and must not expose only the first report.
    let mut catalog = targets_catalog();
    catalog.items.push(test_item(
        "cargo:targets:bin:bin_in_lib_file",
        "cargo",
        Some("cargo:targets:bin"),
        "bin_in_lib_file",
    ));
    if let Some(item) = catalog
        .items
        .iter_mut()
        .find(|item| item.id == "cargo:targets:bin:bin_in_lib_file")
    {
        item.location = Some(engine_testing::TestLocation {
            file: PathBuf::from("src/lib.rs"),
            line: Some(1),
            column: None,
        });
    }
    let error = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::File {
                root_id: "cargo".to_owned(),
                file: PathBuf::from("src/lib.rs"),
            },
            &plan_context(&project_root, "run-cov-file", catalog),
        )
        .expect_err("multi-target file coverage must be rejected visibly");
    assert!(error.to_string().contains("coverage"));
}

// ---------------------------------------------------------------------------
// nextest live parser (real libtest-json-plus captures + synthetic cases)
// ---------------------------------------------------------------------------

#[test]
fn nextest_plus_interleaved_suites_map_to_catalog_targets() {
    let catalog = nextest_sample_catalog();
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned())
        .with_catalog(&catalog);
    let results = feed_all(&mut parser, &read_fixture("nextest-plus-pass.json"));

    assert_eq!(
        result_ids(&results),
        vec![
            "cargo:nextest-sample:lib:tests::unit_pass",
            "cargo:integration:test:integration_pass",
            "cargo:tool:bin:tests::bin_pass",
        ]
    );
    for result in &results {
        assert_eq!(result.status, TestStatus::Passed);
        let parent = result.parent_id.as_ref().expect("parent");
        assert_eq!(result.suite_ids, vec![parent.clone()]);
        assert!(result.duration_ms.is_some());
    }
    assert!(
        results
            .iter()
            .all(|result| !result.item_id.contains("unit_ignored")),
        "a started-only ignored test must not become a fabricated result"
    );
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(finish.is_empty());
}

#[test]
fn nextest_plus_all_fail_capture_maps_statuses_and_ignored_event() {
    let catalog = nextest_sample_catalog();
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned())
        .with_catalog(&catalog);
    let results = feed_all(&mut parser, &read_fixture("nextest-plus-all-fail.json"));

    let passed = result_by_id(&results, "cargo:nextest-sample:lib:tests::unit_pass");
    assert_eq!(passed.status, TestStatus::Passed);
    let failed = result_by_id(&results, "cargo:nextest-sample:lib:tests::unit_fails");
    assert_eq!(failed.status, TestStatus::Failed);
    let message = failed.failure_message.as_deref().expect("failure stdout");
    assert!(message.contains("intentional failure from unit_fails"));
    assert!(message.contains("tests::unit_fails"));
    let ignored = result_by_id(&results, "cargo:nextest-sample:lib:tests::unit_ignored");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(
        ignored.output, None,
        "real ignored event carries no message"
    );
    assert!(results.iter().any(|result| result.item_id
        == "cargo:integration:test:integration_pass"
        && result.status == TestStatus::Passed));
    assert!(
        results
            .iter()
            .any(|result| result.item_id == "cargo:tool:bin:tests::bin_pass"
                && result.status == TestStatus::Passed)
    );
    let finish = parser
        .finish(&CommandExit {
            exit_code: Some(100),
        })
        .expect("finish");
    assert!(finish.is_empty());
}

#[test]
fn nextest_fail_only_and_all_pass_captures_parse() {
    let catalog = nextest_sample_catalog();
    let mut fail = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned())
        .with_catalog(&catalog);
    let results = feed_all(&mut fail, &read_fixture("nextest-plus-fail.json"));
    assert_eq!(
        result_ids(&results),
        vec!["cargo:nextest-sample:lib:tests::unit_fails"]
    );
    assert_eq!(results[0].status, TestStatus::Failed);
    assert!(
        results[0]
            .failure_message
            .as_deref()
            .expect("failure message")
            .contains("intentional failure from unit_fails")
    );
    assert!(
        fail.finish(&CommandExit {
            exit_code: Some(100)
        })
        .expect("finish")
        .is_empty()
    );

    let mut pass = CargoNextestParser::new("cargo".to_owned(), "nextest-all-pass".to_owned());
    let results = feed_all(&mut pass, &read_fixture("nextest-plus-all-pass.json"));
    let mut ids = result_ids(&results);
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec![
            "cargo:nextest-all-pass:lib:tests::doubles_three",
            "cargo:nextest-all-pass:lib:tests::doubles_two",
        ]
    );
    assert!(
        results
            .iter()
            .all(|result| result.status == TestStatus::Passed)
    );
    assert!(
        pass.finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );
}

#[test]
fn nextest_failure_reason_fallback_and_ignored_message_field() {
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "targets".to_owned());
    let mut text = String::new();
    text.push_str(r#"{"type":"suite","event":"started","test_count":2,"nextest":{"crate":"targets","test_binary":"targets","kind":"lib"}}"#);
    text.push('\n');
    text.push_str(
        r#"{"type":"test","event":"failed","name":"targets::targets$timeout_case","exec_time":0.01,"reason":"time limit exceeded"}"#,
    );
    text.push('\n');
    text.push_str(
        r#"{"type":"test","event":"ignored","name":"targets::targets$ignored_case","message":"skip this","reason":"not the ignore message"}"#,
    );
    text.push('\n');
    let results = feed_all(&mut parser, &text);
    let failed = result_by_id(&results, "cargo:targets:lib:timeout_case");
    assert_eq!(failed.status, TestStatus::Failed);
    assert_eq!(
        failed.failure_message.as_deref(),
        Some("time limit exceeded")
    );
    let ignored = result_by_id(&results, "cargo:targets:lib:ignored_case");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(ignored.output.as_deref(), Some("skip this"));

    let mut ignored_fixture =
        CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let results = feed_all(
        &mut ignored_fixture,
        &read_fixture("nextest-ignored-message.json"),
    );
    let ignored = result_by_id(&results, "cargo:nextest-sample:lib:tests::unit_ignored");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(ignored.output.as_deref(), Some("skip this"));
}

#[test]
fn nextest_retry_and_stress_suffixes_are_stripped() {
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let results = feed_all(&mut parser, &read_fixture("nextest-retry.json"));
    assert_eq!(
        result_ids(&results),
        vec![
            "cargo:nextest-sample:lib:tests::unit_pass",
            "cargo:nextest-sample:lib:tests::unit_fails",
        ]
    );
    assert_eq!(results[0].status, TestStatus::Passed);
    assert_eq!(results[1].status, TestStatus::Failed);
    let finish = parser
        .finish(&CommandExit {
            exit_code: Some(100),
        })
        .expect("finish");
    assert!(finish.is_empty());

    let mut stress = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let results = feed_all(&mut stress, &read_fixture("nextest-stress.json"));
    assert_eq!(results.len(), 2);
    for result in &results {
        assert_eq!(result.item_id, "cargo:nextest-sample:lib:tests::unit_pass");
        assert_eq!(result.status, TestStatus::Passed);
    }
    let finish = stress
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(finish.is_empty());
}

#[test]
fn nextest_ambiguous_and_malformed_names_fail_closed() {
    // No catalog: two suite descriptors share crate::binary, so the name
    // prefix cannot identify the target kind. Fail closed.
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "targets".to_owned());
    let results = feed_all(&mut parser, &read_fixture("nextest-ambiguous.json"));
    assert!(results.is_empty());
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("ambiguous")
    );

    // With the catalog, only the lib target contains shared_name; resolve it.
    let mut resolved = CargoNextestParser::new("cargo".to_owned(), "targets".to_owned())
        .with_catalog(&targets_catalog());
    let results = feed_all(&mut resolved, &read_fixture("nextest-ambiguous.json"));
    assert_eq!(result_ids(&results), vec!["cargo:targets:lib:shared_name"]);
    assert_eq!(results[0].status, TestStatus::Passed);
    let finish = resolved
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(finish.is_empty());

    // A name without the `$` prefix is a protocol error, never an item id.
    let mut malformed = CargoNextestParser::new("cargo".to_owned(), "targets".to_owned());
    let mut text = String::from(
        r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"targets","test_binary":"targets","kind":"lib"}}"#,
    );
    text.push('\n');
    text.push_str(r#"{"type":"test","event":"ok","name":"no_prefix"}"#);
    text.push('\n');
    let results = feed_all(&mut malformed, &text);
    assert!(results.is_empty());
    let finish = malformed
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
}

#[test]
fn nextest_plain_output_without_suite_metadata_fails_visibly() {
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let results = feed_all(&mut parser, &read_fixture("nextest-plain-no-metadata.json"));
    assert!(results.is_empty());
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    let message = finish[0].failure_message.as_deref().unwrap();
    assert!(message.contains("no suite metadata"));
}

#[test]
fn nextest_started_only_and_suite_only_runs_never_fabricate_results() {
    let suite_line = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"nextest-sample","test_binary":"nextest_sample","kind":"lib"}}"#;
    let suite_ok = r#"{"type":"suite","event":"ok","passed":0,"failed":0,"ignored":1,"measured":0,"filtered_out":0,"exec_time":0,"nextest":{"crate":"nextest-sample","test_binary":"nextest_sample","kind":"lib"}}"#;
    let started_ignored = r#"{"type":"test","event":"started","name":"nextest-sample::nextest_sample$tests::unit_ignored"}"#;

    // Suite events but no finished test events: valid filtered/ignored-only
    // run, no fabricated Skipped result.
    let mut suite_only = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite_line);
    text.push('\n');
    text.push_str(suite_ok);
    text.push('\n');
    assert!(feed_all(&mut suite_only, &text).is_empty());
    assert!(
        suite_only
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    // Started event for an ignored test with no ignored event: same rule.
    let mut ignored_only = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite_line);
    text.push('\n');
    text.push_str(started_ignored);
    text.push('\n');
    text.push_str(suite_ok);
    text.push('\n');
    assert!(feed_all(&mut ignored_only, &text).is_empty());
    assert!(
        ignored_only
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    // A nonzero exit without a finished test is a run-level error.
    let mut failed_start = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite_line);
    text.push('\n');
    text.push_str(started_ignored);
    text.push('\n');
    feed_all(&mut failed_start, &text);
    let finish = failed_start
        .finish(&CommandExit { exit_code: Some(4) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
}

#[test]
fn nextest_finish_classifies_exit_codes_without_fabricating_success() {
    let suite = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"nextest-sample","test_binary":"nextest_sample","kind":"lib"}}"#;
    let ok = r#"{"type":"test","event":"ok","name":"nextest-sample::nextest_sample$tests::unit_pass","exec_time":0.001}"#;
    let failed = r#"{"type":"test","event":"failed","name":"nextest-sample::nextest_sample$tests::unit_fails","exec_time":0.001,"stdout":"boom"}"#;

    // exit 0 with no protocol events at all is a protocol error.
    let mut no_events = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let finish = no_events
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("no libtest-json-plus events")
    );

    // Exit 0 with a finished test: no run-level error.
    let mut passing = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite);
    text.push('\n');
    text.push_str(ok);
    text.push('\n');
    let results = feed_all(&mut passing, &text);
    assert_eq!(
        result_ids(&results),
        vec!["cargo:nextest-sample:lib:tests::unit_pass"]
    );
    assert!(
        passing
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    // Exit 101 after passing results is not explained by a test failure.
    let mut unexplained = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let results = feed_all(&mut unexplained, &text);
    assert_eq!(results.len(), 1);
    let finish = unexplained
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("code 101")
    );

    // Exit 100 with an observed failed result is explained.
    let mut failing = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut failing_text = String::from(suite);
    failing_text.push('\n');
    failing_text.push_str(failed);
    failing_text.push('\n');
    let results = feed_all(&mut failing, &failing_text);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, TestStatus::Failed);
    assert!(
        failing
            .finish(&CommandExit {
                exit_code: Some(100)
            })
            .expect("finish")
            .is_empty()
    );

    // A signal exit is always a run-level error, even after results.
    let mut cancelled = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    feed_all(&mut cancelled, &text);
    let finish = cancelled
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
}

#[test]
fn nextest_trailing_event_without_newline_is_flushed_and_malformed_json_fails() {
    let suite = r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"nextest-sample","test_binary":"nextest_sample","kind":"lib"}}"#;
    let ok = r#"{"type":"test","event":"ok","name":"nextest-sample::nextest_sample$tests::unit_pass","exec_time":0.001}"#;

    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite);
    text.push('\n');
    assert!(parser.feed(&text).is_empty());
    assert!(parser.feed(ok).is_empty());
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(
        result_ids(&finish),
        vec!["cargo:nextest-sample:lib:tests::unit_pass"]
    );

    let mut malformed = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned());
    let mut text = String::from(suite);
    text.push('\n');
    parser.feed(&text);
    malformed.feed(&text);
    malformed.feed("{\"type\":\"test\",\"event\":\"ok\",\"name\":\"truncated");
    let finish = malformed
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
}

#[test]
fn nextest_target_missing_from_catalog_fails_closed() {
    let catalog = nextest_sample_catalog();
    let mut parser = CargoNextestParser::new("cargo".to_owned(), "nextest-sample".to_owned())
        .with_catalog(&catalog);
    let mut text = String::from(
        r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"nextest-sample","test_binary":"perf","kind":"bench"}}"#,
    );
    text.push('\n');
    text.push_str(
        r#"{"type":"test","event":"ok","name":"nextest-sample::perf$bench_case","exec_time":0.001}"#,
    );
    text.push('\n');
    let results = feed_all(&mut parser, &text);
    assert!(results.is_empty());
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("not in the catalog")
    );
}

// ---------------------------------------------------------------------------
// libtest live parser (real combined captures)
// ---------------------------------------------------------------------------

#[test]
fn libtest_pass_capture_maps_targets_kinds_and_attributes() {
    let catalog = targets_catalog();
    let mut parser = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "targets".to_owned(),
        &fixture("targets"),
    )
    .with_catalog(&catalog);
    let results = feed_all(&mut parser, &read_fixture("libtest-pass-combined.txt"));

    assert_eq!(results.len(), 16);
    let expect_passed = [
        "cargo:targets:lib:lib_top_test",
        "cargo:targets:lib:outer::inner::inner_test",
        "cargo:targets:lib:private_mod::private_test",
        "cargo:targets:lib:shared_name",
        "cargo:targets:lib:tests::async_inner",
        "cargo:targets:lib:tests::macro_generated",
        "cargo:targets:lib:tests::tests_inner",
        "cargo:server:bin:server_test",
        "cargo:targets:bin:bin_top_test",
        "cargo:tool:bin:tool_test",
        "cargo:contract:test:contract_test",
        "cargo:generated:test:generated_test",
        "cargo:nested:test:nested_test",
        "cargo:targets:test:integration_test",
        "cargo:targets:test:shared_name",
    ];
    for id in expect_passed {
        assert_eq!(
            result_by_id(&results, id).status,
            TestStatus::Passed,
            "status for {id}"
        );
    }
    let ignored = result_by_id(&results, "cargo:targets:lib:tests::ignored_test");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(ignored.output.as_deref(), Some("requires network"));
    assert!(
        results
            .iter()
            .all(|result| !result.item_id.contains("src/lib.rs - documented")),
        "doctest results must not be attributed to a target"
    );
    for result in &results {
        let parent = result.parent_id.as_ref().expect("parent");
        assert_eq!(result.suite_ids, vec![parent.clone()]);
        assert!(item_by_id(&catalog, parent).kind == TestItemKind::Suite);
    }
    let finish = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(finish.is_empty());
}

#[test]
fn libtest_failure_capture_retains_nested_markers_and_matches_duplicate_failures() {
    let mut parser = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "failing".to_owned(),
        &fixture("failing"),
    );
    let results = feed_all(&mut parser, &read_fixture("libtest-fail-combined.txt"));
    assert_eq!(results.len(), 4);

    let lib_failure = result_by_id(&results, "cargo:failing:lib:shared_failure");
    assert_eq!(lib_failure.status, TestStatus::Failed);
    let message = lib_failure.failure_message.as_deref().expect("lib failure");
    assert!(message.contains("error: child process exited abnormally"));
    assert!(message.contains("failures:"));
    assert!(
        message.contains("test result: FAILED. 0 passed; 1 failed; 0 ignored"),
        "nested summary-like test output must be retained, not treated as the run summary"
    );
    assert!(message.contains("lib failure from shared_failure"));
    assert!(
        !message.contains("test result: FAILED. 1 passed; 1 failed"),
        "the real closing failure list/summary must not become part of the message"
    );

    let integration_failure = result_by_id(&results, "cargo:integration:test:shared_failure");
    assert_eq!(integration_failure.status, TestStatus::Failed);
    assert!(
        integration_failure
            .failure_message
            .as_deref()
            .expect("integration failure")
            .contains("integration failure from shared_failure")
    );
    assert_eq!(
        result_by_id(&results, "cargo:failing:lib:lib_pass").status,
        TestStatus::Passed
    );
    let ignored = result_by_id(&results, "cargo:failing:lib:ignored_test");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(ignored.output.as_deref(), Some("requires network"));

    let finish = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    // Normal test failures explain cargo's exit 101; cargo's own
    // "error: test failed" / "targets failed" summaries are not compile
    // diagnostics and must not add a second run-level error.
    assert!(finish.is_empty());
}

#[test]
fn libtest_nonzero_exit_after_passing_tests_is_a_run_level_error() {
    let header = "     Running unittests src/lib.rs (target/debug/deps/api-1)\n";
    let passing = "test top_level_test ... ok\n";

    // Runner/compile failure after a passing test.
    let mut parser = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    );
    let mut text = String::from(header);
    text.push_str(passing);
    text.push_str(
        "error[E0432]: unresolved import `nope`\nerror: could not compile `api` (lib test)\n",
    );
    let results = feed_all(&mut parser, &text);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].status, TestStatus::Passed);
    let finish = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    let message = finish[0].failure_message.as_deref().unwrap();
    assert!(message.contains("exited with code 101"));
    assert!(message.contains("error[E0432]"));
    assert!(message.contains("could not compile"));

    // A process crash after passes (no compile diagnostics) is also an error.
    let mut crashed = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    );
    let mut text = String::from(header);
    text.push_str(passing);
    feed_all(&mut crashed, &text);
    let finish = crashed
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("passing")
    );

    // A signal exit is always run-level, even when all observed tests passed.
    let mut signalled = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    );
    let mut text = String::from(header);
    text.push_str(passing);
    feed_all(&mut signalled, &text);
    let finish = signalled
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);

    // A failed test plus a compile diagnostic: the nonzero exit is not fully
    // explained by the test failure, so the compile diagnostic must be
    // retained in a run-level error alongside the failed result.
    let mut mixed = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    );
    let mut text = String::from(header);
    text.push_str("test tests::inner ... FAILED\n");
    text.push_str("error[E0432]: unresolved import `nope`\n");
    assert!(feed_all(&mut mixed, &text).is_empty());
    let finish = mixed
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(finish.len(), 2);
    assert!(
        finish
            .iter()
            .any(|result| result.status == TestStatus::Failed)
    );
    let run_error = finish
        .iter()
        .find(|result| result.status == TestStatus::Errored)
        .expect("run-level error");
    assert!(
        run_error
            .failure_message
            .as_deref()
            .expect("run-level message")
            .contains("error[E0432]")
    );
}

#[test]
fn libtest_unknown_headers_and_doctests_never_inherit_the_previous_target() {
    let catalog = api_catalog();
    let mut parser = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    )
    .with_catalog(&catalog);
    let mut text = String::from(
        "     Running unittests src/lib.rs (target/debug/deps/api-1)\n\ntest top_level_test ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n\n     Running unittests src/unknown.rs (target/debug/deps/unknown)\n\ntest mystery ... ok\n",
    );
    let results = feed_all(&mut parser, &text);
    assert_eq!(
        result_ids(&results),
        vec!["cargo:api:api:lib:top_level_test"]
    );
    assert!(
        results
            .iter()
            .all(|result| result.item_id != "cargo:api:api:lib:mystery")
    );
    assert!(
        parser
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    let mut doctests = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    )
    .with_catalog(&catalog);
    text.clear();
    text.push_str("   Doc-tests api\n\nrunning 1 test\ntest src/lib.rs - helper (line 4) ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n");
    assert!(feed_all(&mut doctests, &text).is_empty());
    assert!(
        doctests
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );
}

#[test]
fn libtest_headers_buffered_ahead_still_pair_with_stdout_sections() {
    let combined = read_fixture("libtest-pass-combined.txt");
    let mut headers = String::new();
    let mut body = String::new();
    for line in combined.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("Running ")
            || trimmed.starts_with("Executable ")
            || trimmed.starts_with("Doc-tests ")
        {
            headers.push_str(line);
            headers.push('\n');
        } else {
            body.push_str(line);
            body.push('\n');
        }
    }
    assert!(headers.contains("Doc-tests targets"));
    assert!(headers.matches("Running ").count() >= 8);

    let mut expected_parser = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "targets".to_owned(),
        &fixture("targets"),
    )
    .with_catalog(&targets_catalog());
    let expected = feed_all(&mut expected_parser, &combined);

    // Simulate a service that buffers stderr and stdout separately: all
    // target headers arrive before the test sections. Target headers must be
    // queued and paired with the stdout sections in order, including the
    // duplicate `shared_name` in the lib and integration targets.
    let mut buffered = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "targets".to_owned(),
        &fixture("targets"),
    )
    .with_catalog(&targets_catalog());
    let mut results = feed_all(&mut buffered, &headers);
    results.extend(feed_all(&mut buffered, &body));

    let sorted = |results: &[TestResult]| {
        let mut pairs: Vec<(String, String)> = results
            .iter()
            .map(|result| (result.item_id.clone(), format!("{:?}", result.status)))
            .collect();
        pairs.sort();
        pairs
    };
    assert_eq!(sorted(&results), sorted(&expected));
    assert!(
        results
            .iter()
            .any(|result| result.item_id == "cargo:targets:lib:shared_name")
    );
    assert!(
        results
            .iter()
            .any(|result| result.item_id == "cargo:targets:test:shared_name")
    );
    assert!(
        buffered
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );
}

#[test]
fn libtest_catalog_index_resolves_unique_names_and_rejects_ambiguous_duplicates() {
    let mut parser = CargoLibtestParser::for_package(
        "cargo:api".to_owned(),
        "api".to_owned(),
        &fixture("workspace/api"),
    )
    .with_catalog(&api_catalog());
    let results = feed_all(&mut parser, "test tests::inner ... ok\n");
    assert_eq!(result_ids(&results), vec!["cargo:api:api:lib:tests::inner"]);
    assert!(
        parser
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    let mut ambiguous = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "targets".to_owned(),
        &fixture("targets"),
    )
    .with_catalog(&targets_catalog());
    let results = feed_all(&mut ambiguous, "test shared_name ... ok\n");
    assert!(results.is_empty());
    let finish = ambiguous
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert_eq!(finish.len(), 1);
    assert_eq!(finish[0].status, TestStatus::Errored);
    assert!(
        finish[0]
            .failure_message
            .as_deref()
            .unwrap()
            .contains("multiple catalog targets")
    );
}

#[test]
fn libtest_compile_error_finish_is_run_level_errored() {
    let mut parser = CargoLibtestParser::for_package(
        "cargo".to_owned(),
        "compile-error".to_owned(),
        &fixture("compile-error"),
    );
    feed_all(&mut parser, &read_fixture("list-compile-error.stderr"));
    let results = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "run");
    assert_eq!(results[0].status, TestStatus::Errored);
    let message = results[0]
        .failure_message
        .as_deref()
        .expect("run-level message");
    assert!(message.contains("exited with code 101"));
    assert!(message.contains("error[E0433]"));
    assert!(message.contains("could not compile"));
}

#[test]
fn libtest_finish_never_fabricates_success() {
    // Zero observed tests, signal exit: run-level Errored.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = parser
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "run");
    assert_eq!(results[0].status, TestStatus::Errored);

    // Pending FAILED before a crash is still emitted at finish.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    parser.feed("test tests::inner ... FAILED\n");
    let results = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "cargo:api:api:lib:tests::inner");
    assert_eq!(results[0].status, TestStatus::Failed);

    // Clean zero exit with zero test lines is a valid empty selection; the
    // service (Task 5) owns scope-completeness. Never fabricate a result.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    assert!(
        parser
            .finish(&CommandExit { exit_code: Some(0) })
            .expect("finish")
            .is_empty()
    );

    // Clean zero exit after a pass: no run-level result.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    parser.feed("test a ... ok\n");
    let results = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(results.is_empty());
}

// ---------------------------------------------------------------------------
// Real cargo / optional real nextest integration
// ---------------------------------------------------------------------------

fn cargo_available() -> bool {
    StdCommand::new("cargo")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

struct TempProject {
    root: PathBuf,
}

impl Drop for TempProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn temp_project(name: &str) -> TempProject {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let root = std::env::temp_dir().join(format!(
        "elucid-cargo-{name}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&root).expect("temp project root");
    TempProject { root }
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).expect("create copied directory");
    for entry in fs::read_dir(src).expect("read source directory") {
        let entry = entry.expect("directory entry");
        let name = entry.file_name();
        if name == "target" || name == ".git" || name == "Cargo.lock" {
            continue;
        }
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        if entry.file_type().expect("file type").is_dir() {
            copy_dir(&src_path, &dst_path);
        } else {
            fs::copy(&src_path, &dst_path).expect("copy fixture file");
        }
    }
}

#[test]
fn real_cargo_discovery_and_selected_run_against_compilable_fixture() {
    if !cargo_available() {
        eprintln!("SKIP: cargo is not available; real Cargo integration test not run");
        return;
    }
    let temp = temp_project("real");
    copy_dir(&fixture("targets"), &temp.root.join("targets"));
    copy_dir(&fixture("fake-tokio"), &temp.root.join("fake-tokio"));
    let project_root = temp.root.join("targets");

    let provider = CargoProvider::new()
        .with_nextest_program(None)
        .with_llvm_cov_program(None);
    let mut roots = provider.roots(&project_root).expect("real roots");
    assert_eq!(roots.len(), 1);
    let root = roots.remove(0);
    assert_eq!(root.id, "cargo");
    assert_eq!(root.label, "targets");

    let runner = ProcessRunner::default();
    let catalog = provider.discover(&root, &runner).expect("real discovery");
    // The scripted catalog was captured from this same fixture; real cargo
    // must produce the same ids, labels, parents and project-relative
    // locations (the real run also proves the fixture compiles and that
    // target headers are paired with the right stdout sections).
    assert_eq!(catalog.items, targets_catalog().items);
    assert_parent_integrity(&catalog);
    assert_eq!(
        item_by_id(&catalog, "cargo:targets:lib:tests::tests_inner")
            .location
            .as_ref()
            .expect("real location")
            .file,
        PathBuf::from("src/tests.rs")
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:generated:test:generated_test").location,
        None
    );

    let context = plan_context(&project_root, "real-run", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo".to_owned(),
                item_ids: vec!["cargo:targets:lib:tests::tests_inner".to_owned()],
            },
            &context,
        )
        .expect("real plan");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "targets",
            "--lib",
            "--",
            "tests::tests_inner",
            "--exact",
        ]
    );
    let output = runner
        .capture(&plan.commands[0], &CancelToken::new())
        .expect("real cargo run");
    assert_eq!(
        output.exit_code,
        Some(0),
        "real cargo run failed:\n{}\n{}",
        output.stdout,
        output.stderr
    );
    let mut parser = plan.parser;
    let mut results = parser.feed(&output.stderr);
    results.extend(parser.feed(&output.stdout));
    let finish = parser
        .finish(&CommandExit {
            exit_code: output.exit_code,
        })
        .expect("real parser finish");
    results.extend(finish);
    assert_eq!(
        result_ids(&results),
        vec!["cargo:targets:lib:tests::tests_inner"]
    );
    assert_eq!(results[0].status, TestStatus::Passed);
}

#[test]
fn real_cargo_run_all_without_fail_fast_reports_every_target_after_a_failure() {
    if !cargo_available() {
        eprintln!("SKIP: cargo is not available; real Cargo integration test not run");
        return;
    }
    let temp = temp_project("failing-multi-target");
    copy_dir(
        &fixture("failing-multi-target"),
        &temp.root.join("failing-multi-target"),
    );
    let project_root = temp.root.join("failing-multi-target");

    let provider = CargoProvider::new()
        .with_nextest_program(None)
        .with_llvm_cov_program(None);
    let mut roots = provider.roots(&project_root).expect("real roots");
    assert_eq!(roots.len(), 1);
    let root = roots.remove(0);
    assert_eq!(root.label, "failing-multi-target");

    let runner = ProcessRunner::default();
    let catalog = provider.discover(&root, &runner).expect("real discovery");
    assert_parent_integrity(&catalog);
    let discovered = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .count();
    assert_eq!(
        discovered, 7,
        "lib, bin and integration tests are discovered"
    );

    let context = plan_context(&project_root, "real-failing-all", catalog);
    let plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("real all plan");
    assert_eq!(
        arg_strings(&plan.commands[0]),
        vec![
            "test",
            "--color",
            "never",
            "--package",
            "failing-multi-target",
            "--no-fail-fast",
        ]
    );
    let output = runner
        .capture(&plan.commands[0], &CancelToken::new())
        .expect("real cargo run");
    assert_eq!(
        output.exit_code,
        Some(101),
        "the lib failure must still make the run fail:\n{}\n{}",
        output.stdout,
        output.stderr
    );
    let mut parser = plan.parser;
    let mut results = parser.feed(&output.stderr);
    results.extend(parser.feed(&output.stdout));
    results.extend(
        parser
            .finish(&CommandExit {
                exit_code: output.exit_code,
            })
            .expect("real parser finish"),
    );

    assert_eq!(results.len(), 7, "all targets must run: {results:#?}");
    assert_eq!(
        results
            .iter()
            .filter(|result| result.status == TestStatus::Passed)
            .count(),
        5
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result.status == TestStatus::Failed)
            .count(),
        1
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result.status == TestStatus::Skipped)
            .count(),
        1
    );
    assert_eq!(
        result_by_id(
            &results,
            "cargo:failing-multi-target:lib:tests::lib_fails_on_purpose"
        )
        .status,
        TestStatus::Failed
    );
    assert_eq!(
        result_by_id(
            &results,
            "cargo:failing-multi-target:lib:tests::lib_is_ignored_for_later"
        )
        .status,
        TestStatus::Skipped
    );
    // The bin and integration binaries run after the failing lib binary.
    assert_eq!(
        result_by_id(
            &results,
            "cargo:failing-multi-target:bin:tests::bin_after_lib_failure"
        )
        .status,
        TestStatus::Passed
    );
    assert_eq!(
        result_by_id(
            &results,
            "cargo:integration:test:integration_after_lib_failure"
        )
        .status,
        TestStatus::Passed
    );
}

#[test]
fn real_nextest_roundtrip_when_binary_is_provided() {
    let Some(nextest) = std::env::var_os("ELUCID_NEXTEST_BIN").map(PathBuf::from) else {
        eprintln!("SKIP: ELUCID_NEXTEST_BIN is not set; real nextest integration test not run");
        return;
    };
    let version = StdCommand::new(&nextest)
        .arg("nextest")
        .arg("--version")
        .output();
    if !version
        .map(|output| output.status.success())
        .unwrap_or(false)
    {
        eprintln!(
            "SKIP: {} is not an executable cargo-nextest; real nextest integration test not run",
            nextest.display()
        );
        return;
    }

    let temp = temp_project("nextest");
    copy_dir(
        &fixture("nextest-sample"),
        &temp.root.join("nextest-sample"),
    );
    let project_root = temp.root.join("nextest-sample");

    let nextest_dir = nextest
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let provider = CargoProvider::new()
        .with_nextest_program(Some(nextest.clone()))
        .with_llvm_cov_program(None);
    let mut roots = provider.roots(&project_root).expect("real nextest roots");
    assert_eq!(roots.len(), 1);
    let root = roots.remove(0);
    let runner = ProcessRunner::default();
    let catalog = provider
        .discover(&root, &runner)
        .expect("real nextest list");
    assert_parent_integrity(&catalog);
    assert!(
        item_by_id(&catalog, "cargo:nextest-sample:lib:tests::unit_pass")
            .parent_id
            .is_some()
    );

    let context = plan_context(&project_root, "real-nextest", catalog);
    let plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("real nextest plan");
    assert_eq!(
        arg_strings(&plan.commands[0])[..10],
        [
            "nextest",
            "run",
            "--color",
            "never",
            "--message-format",
            "libtest-json-plus",
            "--message-format-version",
            "0.1",
            "--package",
            "nextest-sample",
        ]
    );
    // The provider plans `cargo nextest run`; for this verification the
    // checksum-verified binary is outside PATH, so expose its directory to
    // the child cargo process. Normal detection finds `cargo-nextest` on PATH.
    let mut command = plan.commands[0].clone();
    let mut path = OsString::from(nextest_dir.as_os_str());
    if let Some(existing) = std::env::var_os("PATH") {
        path.push(":");
        path.push(existing);
    }
    command.env.push((OsString::from("PATH"), path));
    let output = runner
        .capture(&command, &CancelToken::new())
        .expect("real nextest run");
    assert_eq!(
        output.exit_code,
        Some(100),
        "expected the fixture's intentional failure:\n{}\n{}",
        output.stdout,
        output.stderr
    );
    let mut parser = plan.parser;
    let mut results = parser.feed(&output.stdout);
    let finish = parser
        .finish(&CommandExit {
            exit_code: output.exit_code,
        })
        .expect("real nextest parser finish");
    results.extend(finish);

    let by_id = |id: &str| {
        results
            .iter()
            .find(|result| result.item_id == id)
            .unwrap_or_else(|| {
                panic!(
                    "missing real nextest result {id}: {:?}",
                    result_ids(&results)
                )
            })
    };
    assert_eq!(
        by_id("cargo:nextest-sample:lib:tests::unit_pass").status,
        TestStatus::Passed
    );
    assert_eq!(
        by_id("cargo:nextest-sample:lib:tests::unit_fails").status,
        TestStatus::Failed
    );
    assert_eq!(
        by_id("cargo:integration:test:integration_pass").status,
        TestStatus::Passed
    );
    assert_eq!(
        by_id("cargo:tool:bin:tests::bin_pass").status,
        TestStatus::Passed
    );
    assert!(
        results
            .iter()
            .all(|result| !result.item_id.contains("$")
                && !result.item_id.contains("nextest-sample::")),
        "no raw nextest name may leak into item ids"
    );
    assert!(
        results
            .iter()
            .all(|result| result.status != TestStatus::Errored),
        "normal test failure must not add a run-level error"
    );
}

#[test]
fn coverage_summary_parses_llvm_cov_json_as_basis_points() {
    let summary = CargoProvider::parse_coverage_summary(&read_fixture("coverage-llvm.json"))
        .expect("coverage summary");
    assert_eq!(summary.statements_bps, Some(5_000));
    assert_eq!(summary.lines_bps, Some(5_000));
    assert_eq!(summary.branches_bps, Some(5_000));
    assert_eq!(summary.functions_bps, Some(5_000));
}

#[test]
fn coverage_summary_malformed_json_is_a_visible_parse_error() {
    let error = CargoProvider::parse_coverage_summary("not json")
        .expect_err("malformed coverage fails visibly");
    assert!(matches!(error, TestError::Parse(_)));
}
