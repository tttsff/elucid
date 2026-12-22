//! Cargo provider tests: workspace/member root detection, exact package
//! `--list`/run argv, target/name grouping, libtest and nextest parsing,
//! bounded source-location scanning, compile-error handling, profile
//! capabilities (Run/Watch/Coverage/Debug) and the missing-cargo reason.

use engine_testing::{
    CancelToken, CargoLibtestParser, CargoNextestParser, CargoProvider, CommandExit, CommandOutput,
    CommandRunner, TestCatalog, TestCommand, TestError, TestItem, TestItemKind, TestOutputParser,
    TestPlanContext, TestProfile, TestProfileKind, TestProvider, TestRoot, TestScope, TestStatus,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cargo")
        .join(name)
}

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).expect("fixture readable")
}

/// Scripted runner returning captured fixture output without spawning.
#[derive(Debug)]
struct ScriptedRunner {
    stdout: &'static str,
    stderr: &'static str,
    exit_code: Option<i32>,
    commands: Mutex<Vec<TestCommand>>,
}

impl ScriptedRunner {
    fn new(stdout: &'static str, exit_code: Option<i32>) -> Self {
        Self {
            stdout,
            stderr: "",
            exit_code,
            commands: Mutex::new(Vec::new()),
        }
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
            stdout: self.stdout.to_owned(),
            stderr: self.stderr.to_owned(),
            exit_code: self.exit_code,
            truncated: false,
        })
    }
}

fn empty_catalog() -> TestCatalog {
    TestCatalog {
        roots: Vec::new(),
        items: Vec::new(),
    }
}

/// Provider with every tool resolution pinned explicitly so host state
/// (installed `cargo-nextest`/`cargo-llvm-cov`) never changes assertions.
fn pinned_provider() -> CargoProvider {
    CargoProvider::new()
        .with_nextest_program(None)
        .with_llvm_cov_program(None)
}

/// Provider whose `cargo` program is the executable fixture binary, giving
/// deterministic absolute argv in scripted tests.
fn fake_cargo_provider() -> CargoProvider {
    pinned_provider().with_cargo_program(fixture("fake-bin/cargo"))
}

fn scripted_root() -> TestRoot {
    TestRoot {
        id: "cargo:api".to_owned(),
        provider_id: "cargo".to_owned(),
        label: "api".to_owned(),
        cwd: fixture("workspace/api"),
        profiles: vec![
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
        ],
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

fn discovered_catalog(root: &TestRoot) -> TestCatalog {
    let provider = fake_cargo_provider();
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-libtest.txt").into_boxed_str()),
        Some(0),
    );
    provider.discover(root, &runner).expect("discovery")
}

// ---------------------------------------------------------------------------
// Roots: workspace member detection (offline, no auto-install)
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
    // `packages/*` expands to the two directories that contain Cargo.toml;
    // `packages/tools` (no Cargo.toml) is not a member.
    assert_eq!(ids, vec!["cargo:packages/a", "cargo:packages/b"]);
    assert_eq!(glob[0].label, "pkg-a");
    assert_eq!(glob[1].label, "pkg-b");

    let excluded = provider
        .roots(&fixture("workspace-exclude"))
        .expect("exclude roots");
    let ids: Vec<&str> = excluded.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["cargo:keep"]);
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
    let ids: Vec<&str> = root.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["run", "watch", "coverage", "debug"]);

    assert!(profile(root, "run").supported);
    assert_eq!(profile(root, "run").kind, TestProfileKind::Run);
    assert!(profile(root, "watch").supported);
    assert_eq!(profile(root, "watch").kind, TestProfileKind::Watch);

    // No cargo-llvm-cov on this host configuration: coverage is unsupported
    // with a visible reason (never silently substituted).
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

    // With an installed cargo-llvm-cov capability, coverage is supported.
    let with_cov = CargoProvider::new().with_llvm_cov_program(Some(fixture("fake-bin/cargo")));
    let roots = with_cov.roots(&fixture("simple")).expect("roots");
    let coverage = profile(&roots[0], "coverage");
    assert!(coverage.supported);
    assert!(coverage.reason.is_none());
}

// ---------------------------------------------------------------------------
// Discovery: `cargo test --package <pkg> -- --list` and nextest list
// ---------------------------------------------------------------------------

#[test]
fn discovery_list_command_is_exact_package_scoped_argv() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let runner = ScriptedRunner::new("", Some(0));
    provider.discover(&root, &runner).expect("discovery");
    let commands = runner.commands.lock().expect("lock");
    assert_eq!(commands.len(), 1);
    let command = &commands[0];
    assert_eq!(command.program, OsString::from(fixture("fake-bin/cargo")));
    assert_eq!(
        command.args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--"),
            OsString::from("--list"),
        ]
    );
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
}

#[test]
fn discovery_groups_tests_under_target_with_stable_ids() {
    let catalog = discovered_catalog(&scripted_root());
    assert_eq!(catalog.roots.len(), 1);
    assert_eq!(catalog.roots[0].id, "cargo:api");

    let root_item = item_by_id(&catalog, "cargo:api");
    assert_eq!(root_item.kind, TestItemKind::Root);
    assert_eq!(root_item.parent_id, None);
    assert!(root_item.runnable);

    // `Executable unittests src/lib.rs` maps to the lib target of package
    // `api`; `benches/bench.rs` yields a bench target with no test items.
    let target = item_by_id(&catalog, "cargo:api:api:lib");
    assert_eq!(target.kind, TestItemKind::Suite);
    assert_eq!(target.parent_id.as_deref(), Some("cargo:api"));
    assert_eq!(target.label, "api:lib");
    assert!(target.runnable);

    // Only `: test` entries become tests; `bench_throughput: benchmark` is
    // not a test item.
    let tests: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        tests,
        vec![
            "cargo:api:api:lib:generated::macro_test",
            "cargo:api:api:lib:nested::deep_test",
            "cargo:api:api:lib:tests::async_inner",
            "cargo:api:api:lib:tests::inner",
            "cargo:api:api:lib:top_level_test",
        ]
    );
    for id in &tests[..tests.len() - 1] {
        assert_eq!(
            item_by_id(&catalog, id).parent_id.as_deref(),
            Some("cargo:api:api:lib")
        );
    }
    assert_eq!(
        item_by_id(&catalog, "cargo:api:api:lib:top_level_test").label,
        "top_level_test"
    );
}

#[test]
fn discovery_attaches_source_locations_only_when_determinable() {
    let catalog = discovered_catalog(&scripted_root());

    // The scanner resolves `#[test]`/`#[tokio::test]` functions and their
    // enclosing `mod` paths to exact `fn` line numbers.
    let inner = item_by_id(&catalog, "cargo:api:api:lib:tests::inner");
    let location = inner.location.as_ref().expect("inner location");
    assert_eq!(location.file, PathBuf::from("src/lib.rs"));
    assert_eq!(location.line, Some(15));
    assert_eq!(location.column, None);

    let async_inner = item_by_id(&catalog, "cargo:api:api:lib:tests::async_inner");
    assert_eq!(
        async_inner.location.as_ref().expect("async location").line,
        Some(20)
    );

    let top = item_by_id(&catalog, "cargo:api:api:lib:top_level_test");
    assert_eq!(top.location.as_ref().expect("top location").line, Some(9));

    // `pub mod` visibility variants are tracked as module-path segments too.
    let deep = item_by_id(&catalog, "cargo:api:api:lib:nested::deep_test");
    assert_eq!(
        deep.location.as_ref().expect("deep location").line,
        Some(35)
    );

    // A macro-generated test name with no matching attributed function stays
    // in the tree under its target with an unknown location (no guess).
    let generated = item_by_id(&catalog, "cargo:api:api:lib:generated::macro_test");
    assert_eq!(generated.location, None);

    // Non-test functions (`helper`) never become items.
    assert!(
        catalog
            .items
            .iter()
            .all(|item| item.label != "helper" && !item.id.ends_with(":helper"))
    );
}

#[test]
fn discovery_ids_are_stable_across_rediscovery() {
    let root = scripted_root();
    let first = discovered_catalog(&root);
    let second = discovered_catalog(&root);
    assert_eq!(first, second);
}

#[test]
fn discovery_empty_list_is_a_valid_empty_catalog() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-libtest-empty.txt").into_boxed_str()),
        Some(0),
    );
    let catalog = provider.discover(&root, &runner).expect("discovery");
    assert_eq!(catalog.items.len(), 1);
    assert_eq!(catalog.items[0].kind, TestItemKind::Root);
}

#[test]
fn discovery_failed_list_is_an_error_not_a_green_empty_catalog() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let mut runner = ScriptedRunner::new("", Some(101));
    runner.stderr = Box::leak(read_fixture("libtest-compile-error.txt").into_boxed_str());
    let error = provider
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
fn discovery_nextest_machine_list_when_detected() {
    let provider = pinned_provider().with_nextest_program(Some(fixture("fake-bin/cargo")));
    let root = scripted_root();
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-nextest.json").into_boxed_str()),
        Some(0),
    );
    let catalog = provider.discover(&root, &runner).expect("discovery");
    let commands = runner.commands.lock().expect("lock");
    assert_eq!(
        commands[0].args,
        vec![
            OsString::from("nextest"),
            OsString::from("list"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--message-format"),
            OsString::from("json"),
        ]
    );
    // `binary-id: api:lib` yields the same target id as the libtest path;
    // `test-type: bench` entries are excluded.
    let tests: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        tests,
        vec![
            "cargo:api:api:lib:generated::macro_test",
            "cargo:api:api:lib:tests::async_inner",
            "cargo:api:api:lib:tests::inner",
        ]
    );
    // The scanner still resolves locations for names determinable from source.
    assert_eq!(
        item_by_id(&catalog, "cargo:api:api:lib:tests::inner")
            .location
            .as_ref()
            .expect("location")
            .line,
        Some(15)
    );
}

#[test]
fn discovery_nextest_list_failure_is_an_error() {
    let provider = pinned_provider().with_nextest_program(Some(fixture("fake-bin/cargo")));
    let root = scripted_root();
    let runner = ScriptedRunner::new("", Some(101));
    let error = provider
        .discover(&root, &runner)
        .expect_err("failed nextest list is visible");
    assert!(matches!(
        &error,
        TestError::Provider { provider, .. } if provider == "cargo"
    ));
    assert!(error.to_string().contains("nextest list"));
}

#[test]
fn discovery_libtest_headers_map_integration_and_bin_targets() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-libtest-targets.txt").into_boxed_str()),
        Some(0),
    );
    let catalog = provider.discover(&root, &runner).expect("discovery");

    // `Running tests/integration.rs` yields `<name>:test`; `Running
    // unittests src/bin/tool.rs` yields `<bin-name>:bin`; lib stays
    // `<package>:lib`.
    let targets: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Suite)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(
        targets,
        vec![
            "cargo:api:api:lib",
            "cargo:api:integration:test",
            "cargo:api:tool:bin",
        ]
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:api:integration:test:external_test")
            .parent_id
            .as_deref(),
        Some("cargo:api:integration:test")
    );
    assert_eq!(
        item_by_id(&catalog, "cargo:api:tool:bin:cli_test")
            .parent_id
            .as_deref(),
        Some("cargo:api:tool:bin")
    );
}

#[test]
fn discovery_and_plan_across_packages_use_each_package_name() {
    let provider = fake_cargo_provider();

    // Root package of the workspace: its real `[package] name`
    // (`engine-root`) forms the target id under root `cargo`.
    let root = TestRoot {
        id: "cargo".to_owned(),
        provider_id: "cargo".to_owned(),
        label: "engine-root".to_owned(),
        cwd: fixture("workspace"),
        profiles: scripted_root().profiles,
    };
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-root.txt").into_boxed_str()),
        Some(0),
    );
    let catalog = provider.discover(&root, &runner).expect("root discovery");
    let target = item_by_id(&catalog, "cargo:engine-root:lib");
    assert_eq!(target.label, "engine-root:lib");
    let test = item_by_id(&catalog, "cargo:engine-root:lib:main_test");
    assert_eq!(test.parent_id.as_deref(), Some("cargo:engine-root:lib"));
    // The workspace root has no `src/lib.rs`: location stays unknown.
    assert_eq!(test.location, None);

    // Member package `cli` (`cargo:cli`): `src/main.rs` maps to `cli:bin`
    // and planning filters `--package cli`.
    let cli = TestRoot {
        id: "cargo:cli".to_owned(),
        provider_id: "cargo".to_owned(),
        label: "cli".to_owned(),
        cwd: fixture("workspace/cli"),
        profiles: scripted_root().profiles,
    };
    let runner = ScriptedRunner::new(
        Box::leak(read_fixture("list-cli.txt").into_boxed_str()),
        Some(0),
    );
    let catalog = provider.discover(&cli, &runner).expect("cli discovery");
    assert_eq!(item_by_id(&catalog, "cargo:cli:cli:bin").label, "cli:bin");
    assert_eq!(
        item_by_id(&catalog, "cargo:cli:cli:bin:top_level_test")
            .parent_id
            .as_deref(),
        Some("cargo:cli:cli:bin")
    );

    let context = plan_context(&cli.cwd, "run-7", empty_catalog());
    let plan = provider
        .plan(&cli, &profile(&cli, "run"), &TestScope::All, &context)
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("cli"),
        ]
    );
}

// ---------------------------------------------------------------------------
// Run planning: exact package/target/test-name argv
// ---------------------------------------------------------------------------

#[test]
fn plan_all_scope_builds_exact_package_argv_without_update_flags() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let context = plan_context(&root.cwd, "run-1", empty_catalog());
    let plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("plan");

    assert_eq!(plan.commands.len(), 1);
    let command = &plan.commands[0];
    assert_eq!(command.program, OsString::from(fixture("fake-bin/cargo")));
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
    assert_eq!(
        command.args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
        ]
    );
    for arg in &command.args {
        assert_ne!(arg, "-u");
        assert_ne!(arg, "--update");
    }
    // The live libtest stream is authoritative: no report files planned.
    assert!(plan.report_paths.is_empty());
    assert!(plan.coverage_report.is_none());
}

#[test]
fn plan_watch_profile_uses_the_same_argv_as_run() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let context = plan_context(&root.cwd, "run-2", empty_catalog());
    let run = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("run plan");
    let watch = provider
        .plan(&root, &profile(&root, "watch"), &TestScope::All, &context)
        .expect("watch plan");
    assert_eq!(run.commands, watch.commands);
}

#[test]
fn plan_file_scope_maps_the_file_to_its_owning_target() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let catalog = discovered_catalog(&root);
    let context = plan_context(&root.cwd, "run-3", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo:api".to_owned(),
                file: PathBuf::from("src/lib.rs"),
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--test"),
            OsString::from("api"),
        ]
    );

    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::File {
                root_id: "cargo:api".to_owned(),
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
fn plan_item_scopes_use_exact_target_and_test_name_filters() {
    let provider = fake_cargo_provider();
    let root = scripted_root();
    let catalog = discovered_catalog(&root);
    let context = plan_context(&root.cwd, "run-4", catalog);

    // Test item: `--test <target> -- --exact <name>` after the package filter.
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib:tests::inner".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--test"),
            OsString::from("api"),
            OsString::from("--"),
            OsString::from("tests::inner"),
            OsString::from("--exact"),
        ]
    );

    // Failed (rerun-failed) scope maps identically to Items.
    let failed = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Failed {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib:tests::inner".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(failed.commands[0].args, plan.commands[0].args);

    // Suite (target) item: exact `--test` target filter, no name filter.
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--test"),
            OsString::from("api"),
        ]
    );

    // Root item: the unfiltered package command (same as All).
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
        ]
    );

    // Multiple items: one exact command per item.
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec![
                    "cargo:api:api:lib:tests::inner".to_owned(),
                    "cargo:api:api:lib:top_level_test".to_owned(),
                ],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(plan.commands.len(), 2);
    assert_eq!(plan.commands[0].args[8], OsString::from("tests::inner"));
    assert_eq!(plan.commands[1].args[8], OsString::from("top_level_test"));

    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib:nope".to_owned()],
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
fn plan_nextest_run_uses_exact_filter_when_nextest_detected() {
    let provider = pinned_provider().with_nextest_program(Some(fixture("fake-bin/cargo")));
    let root = scripted_root();
    let catalog = {
        let list_runner = ScriptedRunner::new(
            Box::leak(read_fixture("list-nextest.json").into_boxed_str()),
            Some(0),
        );
        provider.discover(&root, &list_runner).expect("catalog")
    };
    let context = plan_context(&root.cwd, "run-5", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib:tests::inner".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("nextest"),
            OsString::from("run"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--message-format"),
            OsString::from("libtest-json"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--test"),
            OsString::from("api"),
            OsString::from("-E"),
            OsString::from("exact(tests::inner)"),
        ]
    );
    assert_eq!(
        plan.commands[0].env,
        vec![(
            OsString::from("NEXTEST_EXPERIMENTAL_LIBTEST_JSON"),
            OsString::from("1"),
        )],
        "libtest-json output requires the documented env gate"
    );

    let plan = provider
        .plan(&root, &profile(&root, "run"), &TestScope::All, &context)
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("nextest"),
            OsString::from("run"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--message-format"),
            OsString::from("libtest-json"),
            OsString::from("--package"),
            OsString::from("api"),
        ]
    );
}

#[test]
fn plan_coverage_profile_adds_llvm_cov_flags_inside_report_dir() {
    let provider = pinned_provider().with_llvm_cov_program(Some(fixture("fake-bin/cargo")));
    let root = scripted_root();
    let catalog = discovered_catalog(&root);
    let context = plan_context(&root.cwd, "run-6", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "coverage"),
            &TestScope::Items {
                root_id: "cargo:api".to_owned(),
                item_ids: vec!["cargo:api:api:lib:tests::inner".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("llvm-cov"),
            OsString::from("test"),
            OsString::from("--color"),
            OsString::from("never"),
            OsString::from("--package"),
            OsString::from("api"),
            OsString::from("--test"),
            OsString::from("api"),
            OsString::from("--json"),
            OsString::from(format!(
                "--output-path={}",
                context.report_dir.join("run-6-0.json").display()
            )),
            OsString::from("--"),
            OsString::from("tests::inner"),
            OsString::from("--exact"),
        ]
    );
    assert_eq!(
        plan.report_paths,
        vec![context.report_dir.join("run-6-0.json")]
    );
    assert_eq!(
        plan.coverage_report,
        Some(context.report_dir.join("run-6-0.json"))
    );
}

// ---------------------------------------------------------------------------
// libtest live parser
// ---------------------------------------------------------------------------

fn feed_lines(parser: &mut CargoLibtestParser, text: &str) -> Vec<engine_testing::TestResult> {
    let mut results = Vec::new();
    for chunk in text.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    results
}

#[test]
fn libtest_feed_maps_pass_fail_and_target_attribution() {
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = feed_lines(&mut parser, &read_fixture("libtest-run.txt"));

    // Passes stream live; the FAILED line is buffered until its
    // `---- name stdout ----` block supplies the retained output.
    let ids: Vec<&str> = results.iter().map(|r| r.item_id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "cargo:api:api:lib:tests::async_inner",
            "cargo:api:api:lib:tests::inner",
            "cargo:api:api:lib:top_level_test",
        ]
    );
    assert_eq!(results[0].status, TestStatus::Passed);
    assert_eq!(results[0].parent_id.as_deref(), Some("cargo:api:api:lib"));
    assert_eq!(results[1].status, TestStatus::Passed);
    assert_eq!(results[2].status, TestStatus::Failed);
    let failure = results[2]
        .failure_message
        .as_deref()
        .expect("failure message retained");
    assert!(failure.contains("thread 'top_level_test' panicked at src/lib.rs:9:5:"));
    assert!(failure.contains("assertion `left == right` failed"));

    let exit = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    // Failures were observed: no fabricated run-level result.
    assert!(exit.is_empty());
}

#[test]
fn libtest_feed_maps_ignored_with_reason() {
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = feed_lines(&mut parser, &read_fixture("libtest-ignored.txt"));
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].item_id, "cargo:api:api:lib:slow_test");
    assert_eq!(results[0].status, TestStatus::Skipped);
    assert_eq!(
        results[0].output.as_deref(),
        Some("requires network"),
        "ignored message is retained"
    );
    assert_eq!(results[1].item_id, "cargo:api:api:lib:fast_test");
    assert_eq!(results[1].status, TestStatus::Passed);
}

#[test]
fn libtest_feed_attributes_results_to_latest_target_header() {
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = feed_lines(&mut parser, &read_fixture("libtest-run-multi.txt"));
    assert_eq!(
        results
            .iter()
            .map(|result| (
                result.item_id.as_str(),
                result.parent_id.as_deref().unwrap()
            ))
            .collect::<Vec<_>>(),
        vec![
            ("cargo:api:api:lib:top_level_test", "cargo:api:api:lib",),
            (
                "cargo:api:integration:test:external_test",
                "cargo:api:integration:test",
            ),
        ]
    );
    for result in &results {
        assert_eq!(result.status, TestStatus::Passed);
    }
}

#[test]
fn libtest_error_lines_inside_failure_block_are_retained() {
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = feed_lines(&mut parser, &read_fixture("libtest-error-in-failure.txt"));
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "cargo:api:api:lib:top_level_test");
    assert_eq!(results[0].status, TestStatus::Failed);
    let failure = results[0]
        .failure_message
        .as_deref()
        .expect("failure message retained");
    // `error:` inside `---- name stdout ----` is the test's output, not a
    // compile diagnostic.
    assert!(failure.contains("error: child process exited abnormally"));
    assert!(failure.contains("thread 'top_level_test' panicked at src/lib.rs:9:5:"));

    let exit = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    // Tests were observed: no run-level error despite the `error:` line.
    assert!(exit.is_empty());
}

#[test]
fn libtest_compile_error_finish_is_run_level_errored() {
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    // cargo writes compile diagnostics to stderr; the service feeds both
    // streams into the same parser.
    feed_lines(&mut parser, &read_fixture("libtest-compile-error.txt"));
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
    // Compile output is preserved in the error, never a green empty run.
    assert!(message.contains("error[E0433]"));
    assert!(message.contains("could not compile"));
}

#[test]
fn libtest_finish_never_fabricates_success() {
    // Zero observed tests, signal exit (cancel path): run-level Errored.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = parser
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "run");
    assert_eq!(results[0].status, TestStatus::Errored);

    // Pending FAILED buffered before a crash is still emitted at finish.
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

    // Clean zero exit: no run-level result.
    let mut parser = CargoLibtestParser::new("cargo:api".to_owned(), "api".to_owned());
    parser.feed("test a ... ok\n");
    let results = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(results.is_empty());
}

// ---------------------------------------------------------------------------
// nextest JSON parser
// ---------------------------------------------------------------------------

#[test]
fn nextest_json_events_map_to_normalized_results() {
    let mut parser = CargoNextestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = feed_lines_static(&mut parser, &read_fixture("nextest-run.json"));

    let by_id = |id: &str| {
        results
            .iter()
            .find(|result| result.item_id == id)
            .unwrap_or_else(|| panic!("missing result {id}"))
            .clone()
    };
    let passed = by_id("cargo:api:api:lib:tests::inner");
    assert_eq!(passed.status, TestStatus::Passed);
    assert_eq!(passed.parent_id.as_deref(), Some("cargo:api:api:lib"));
    assert_eq!(passed.duration_ms, Some(250));

    let ignored = by_id("cargo:api:api:lib:top_level_test");
    assert_eq!(ignored.status, TestStatus::Skipped);
    assert_eq!(ignored.output.as_deref(), Some("manual test"));

    let failed = by_id("cargo:api:api:lib:failing_test");
    assert_eq!(failed.status, TestStatus::Failed);
    let failure = failed
        .failure_message
        .as_deref()
        .expect("failure output retained");
    assert!(failure.contains("thread 'failing_test' panicked at src/lib.rs:12:5:"));
    assert!(failure.contains("assertion failed"));

    let exit = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert!(exit.is_empty());
}

fn feed_lines_static(
    parser: &mut dyn TestOutputParser,
    text: &str,
) -> Vec<engine_testing::TestResult> {
    let mut results = Vec::new();
    for chunk in text.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    results
}

#[test]
fn nextest_finish_never_fabricates_success() {
    let mut parser = CargoNextestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = parser
        .finish(&CommandExit {
            exit_code: Some(101),
        })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "run");
    assert_eq!(results[0].status, TestStatus::Errored);
    assert!(
        results[0]
            .failure_message
            .as_deref()
            .expect("message")
            .contains("exited with code 101")
    );

    let mut parser = CargoNextestParser::new("cargo:api".to_owned(), "api".to_owned());
    let results = parser
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(results[0].status, TestStatus::Errored);
}

// ---------------------------------------------------------------------------
// Coverage summary (cargo-llvm-cov `--json` export)
// ---------------------------------------------------------------------------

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
