//! Vitest provider tests: exact `list`/`run` argv, JSON list discovery with
//! `describe > test` splitting and locations, bounded source-scan fallback,
//! TAP/JSON report mapping, nested roots, profile capabilities and stable ids.

use engine_testing::{
    CancelToken, CommandExit, CommandOutput, CommandRunner, TestCatalog, TestCommand, TestError,
    TestItemKind, TestOutputParser, TestPlanContext, TestProfileKind, TestProvider, TestRoot,
    TestScope, TestStatus, VitestProvider, VitestReportParser,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vitest")
        .join(name)
}

/// Scripted runner returning captured fixture output without spawning.
#[derive(Debug)]
struct ScriptedRunner {
    stdout: &'static str,
    exit_code: Option<i32>,
    commands: Mutex<Vec<TestCommand>>,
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
            stderr: String::new(),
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

fn read_fixture(name: &str) -> String {
    std::fs::read_to_string(fixture(name)).expect("fixture readable")
}

fn scripted_root() -> TestRoot {
    TestRoot {
        id: "vitest".to_owned(),
        provider_id: "vitest".to_owned(),
        label: "Vitest".to_owned(),
        cwd: PathBuf::from("/project"),
        profiles: vec![
            engine_testing::TestProfile {
                id: "run".to_owned(),
                label: "Run".to_owned(),
                kind: TestProfileKind::Run,
                supported: true,
                reason: None,
            },
            engine_testing::TestProfile {
                id: "watch".to_owned(),
                label: "Watch".to_owned(),
                kind: TestProfileKind::Watch,
                supported: true,
                reason: None,
            },
            engine_testing::TestProfile {
                id: "coverage".to_owned(),
                label: "Coverage".to_owned(),
                kind: TestProfileKind::Coverage,
                supported: true,
                reason: None,
            },
            engine_testing::TestProfile {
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

fn profile(root: &TestRoot, id: &str) -> engine_testing::TestProfile {
    root.profiles
        .iter()
        .find(|profile| profile.id == id)
        .expect("profile present")
        .clone()
}

// ---------------------------------------------------------------------------
// Roots and local binary resolution
// ---------------------------------------------------------------------------

#[test]
fn roots_detect_vitest_config_or_dependency_and_local_binary() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0].id, "vitest");
    assert_eq!(roots[0].provider_id, "vitest");
    assert_eq!(roots[0].label, "fake-vitest-app");
    assert_eq!(roots[0].cwd, fixture("fake"));

    // A package with a vitest config but no installed local binary is not
    // reported (no auto-install, no network resolution).
    let missing = provider.roots(&fixture("not-installed")).expect("roots");
    assert!(missing.is_empty());
}

#[test]
fn roots_detect_nested_packages_and_exclude_generated_dirs() {
    let provider = VitestProvider::new();
    let project = fixture("fake-nested");

    // Seed a vitest package under `.git/` at runtime: git itself cannot
    // track a directory named `.git`, so this seed stays untracked on disk
    // while `target/`, `.engine/` and nested `node_modules/` seeds are
    // committed fixtures. All four must be excluded from the walk.
    let git_pkg = project.join(".git").join("pkg");
    std::fs::create_dir_all(&git_pkg).expect("seed dir");
    std::fs::write(
        git_pkg.join("package.json"),
        b"{ \"name\": \"fake-vitest-nested-git\", \"devDependencies\": { \"vitest\": \"5.1.2\" } }",
    )
    .expect("seed file");

    let roots = provider.roots(&project).expect("roots");
    let ids: Vec<&str> = roots.iter().map(|root| root.id.as_str()).collect();
    assert_eq!(ids, vec!["vitest", "vitest:ui"]);
    assert_eq!(roots[1].cwd, project.join("ui"));
    assert_eq!(roots[1].label, "fake-vitest-nested-ui");

    // node_modules, target, .git and .engine are never descended into.
    let fake = provider.roots(&fixture("fake")).expect("roots");
    assert_eq!(fake.len(), 1);
    assert_eq!(fake[0].id, "vitest");
}

#[test]
fn profiles_gate_coverage_by_installed_package_and_debug_by_reason() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let root = &roots[0];
    let ids: Vec<&str> = root.profiles.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, vec!["run", "watch", "coverage", "debug"]);

    assert!(profile(root, "run").supported);
    assert_eq!(profile(root, "run").kind, TestProfileKind::Run);
    assert!(profile(root, "watch").supported);
    assert_eq!(profile(root, "watch").kind, TestProfileKind::Watch);

    // @vitest/coverage-v8 is installed under node_modules in the fixture.
    let coverage = profile(root, "coverage");
    assert!(coverage.supported);
    assert_eq!(coverage.kind, TestProfileKind::Coverage);
    assert!(coverage.reason.is_none());

    let debug = profile(root, "debug");
    assert!(!debug.supported);
    assert_eq!(debug.kind, TestProfileKind::Debug);
    let reason = debug.reason.expect("debug reason");
    assert!(reason.contains("debug") && reason.contains("adapter"));

    // Without an installed coverage package, coverage is unsupported with a
    // visible reason (never silently substituted).
    let fallback = provider.roots(&fixture("fake-fallback")).expect("roots");
    let coverage = profile(&fallback[0], "coverage");
    assert!(!coverage.supported);
    let reason = coverage.reason.expect("coverage reason");
    assert!(reason.contains("@vitest/coverage-v8"));
    assert!(reason.contains("@vitest/coverage-istanbul"));
}

// ---------------------------------------------------------------------------
// Discovery: list --json --includeTaskLocation and fallback
// ---------------------------------------------------------------------------

#[test]
fn discovery_uses_local_binary_list_json_include_task_location() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let runner = engine_testing::ProcessRunner::default();
    let catalog = provider.discover(&roots[0], &runner).expect("discovery");

    assert_eq!(catalog.roots.len(), 1);
    assert_eq!(catalog.roots[0].id, "vitest");

    // Root + 2 files + 2 suites + 3 tests from the fake local runner.
    let kinds: Vec<TestItemKind> = catalog.items.iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds.iter().filter(|k| **k == TestItemKind::Root).count(),
        1
    );
    assert_eq!(
        kinds.iter().filter(|k| **k == TestItemKind::File).count(),
        2
    );
    // `outer` on example.test.ts + `outer` and `outer > nested` on nested.test.ts.
    assert_eq!(
        kinds.iter().filter(|k| **k == TestItemKind::Suite).count(),
        3
    );
    assert_eq!(
        kinds.iter().filter(|k| **k == TestItemKind::Test).count(),
        3
    );
}

#[test]
fn discovery_splits_describe_names_and_preserves_file_line_column() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &runner).expect("discovery");

    let by_id = |id: &str| {
        catalog
            .items
            .iter()
            .find(|item| item.id == id)
            .unwrap_or_else(|| panic!("missing item {id}"))
            .clone()
    };

    let root_item = by_id("vitest");
    assert_eq!(root_item.kind, TestItemKind::Root);
    assert_eq!(root_item.parent_id, None);
    assert!(root_item.runnable);

    let file = by_id("vitest:tests/example.test.ts");
    assert_eq!(file.kind, TestItemKind::File);
    assert_eq!(file.parent_id.as_deref(), Some("vitest"));
    assert!(file.runnable);

    // `describe > test` splits into a suite node parented by the file.
    let suite = by_id("vitest:tests/example.test.ts:outer");
    assert_eq!(suite.kind, TestItemKind::Suite);
    assert_eq!(
        suite.parent_id.as_deref(),
        Some("vitest:tests/example.test.ts")
    );
    assert!(suite.runnable);

    // Nested describes chain suite parents: file > outer > nested.
    let nested = by_id("vitest:tests/nested.test.ts:outer > nested");
    assert_eq!(nested.kind, TestItemKind::Suite);
    assert_eq!(
        nested.parent_id.as_deref(),
        Some("vitest:tests/nested.test.ts:outer")
    );

    let test = by_id("vitest:tests/example.test.ts:outer > inner test");
    assert_eq!(test.kind, TestItemKind::Test);
    assert_eq!(
        test.parent_id.as_deref(),
        Some("vitest:tests/example.test.ts:outer")
    );
    assert_eq!(test.label, "outer > inner test");
    assert!(test.runnable);
    let location = test.location.expect("test location");
    assert_eq!(location.file, PathBuf::from("tests/example.test.ts"));
    assert_eq!(location.line, Some(8));
    assert_eq!(location.column, Some(3));

    let deep = by_id("vitest:tests/nested.test.ts:outer > nested > deep test");
    let location = deep.location.expect("deep location");
    assert_eq!(location.file, PathBuf::from("tests/nested.test.ts"));
    assert_eq!(location.line, Some(12));
    assert_eq!(location.column, Some(5));
}

#[test]
fn discovery_ids_are_stable_across_rediscovery() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let first = provider.discover(&root, &runner).expect("first discovery");
    let second = provider.discover(&root, &runner).expect("second discovery");
    assert_eq!(first, second);
}

#[test]
fn discovery_failure_falls_back_to_bounded_source_scan_without_locations() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake-fallback")).expect("roots");
    let runner = engine_testing::ProcessRunner::default();
    let catalog = provider
        .discover(&roots[0], &runner)
        .expect("fallback discovery succeeds");

    let names: Vec<&str> = catalog
        .items
        .iter()
        .filter(|item| item.kind == TestItemKind::Test)
        .map(|item| item.label.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "scan suite > first scan test",
            "scan suite > nested > second scan test",
            "top level test",
        ]
    );
    // Locations stay unknown (None) — the scanner never guesses line numbers.
    for item in catalog
        .items
        .iter()
        .filter(|i| i.kind == TestItemKind::Test)
    {
        assert_eq!(item.location, None, "fallback never guesses locations");
    }
    let suite = catalog
        .items
        .iter()
        .find(|item| item.id == "vitest:tests/scan.test.ts:scan suite > nested")
        .expect("nested suite");
    assert_eq!(suite.kind, TestItemKind::Suite);
    assert_eq!(suite.location, None);
}

#[test]
fn discovery_failure_without_tests_yields_visible_provider_error() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake-empty")).expect("roots");
    let runner = engine_testing::ProcessRunner::default();
    let error = provider
        .discover(&roots[0], &runner)
        .expect_err("never a silent zero-test success");
    match error {
        TestError::Provider {
            provider: id,
            message,
        } => {
            assert_eq!(id, "vitest");
            assert!(message.contains("list"));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[test]
fn discovery_list_parse_failure_is_a_visible_error() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let runner = ScriptedRunner {
        stdout: "not json",
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let error = provider
        .discover(&root, &runner)
        .expect_err("malformed list output fails visibly");
    assert!(matches!(error, TestError::Parse(_)));
}

#[test]
fn discovery_list_command_is_exact_local_binary_argv() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let runner = ScriptedRunner {
        stdout: "[{\"name\":\"a\",\"file\":\"/project/tests/a.test.ts\"}]",
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    provider.discover(&root, &runner).expect("discovery");
    let commands = runner.commands.lock().expect("lock");
    assert_eq!(commands.len(), 1);
    let command = &commands[0];
    assert_eq!(
        command.program,
        OsString::from("/project/node_modules/.bin/vitest")
    );
    assert_eq!(
        command.args,
        vec![
            OsString::from("list"),
            OsString::from("--json"),
            OsString::from("--includeTaskLocation"),
        ]
    );
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
}

// ---------------------------------------------------------------------------
// Run planning: exact argv, scopes and report paths
// ---------------------------------------------------------------------------

#[test]
fn plan_all_scope_builds_exact_run_argv_without_update_flags() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let root = &roots[0];
    let context = plan_context(&root.cwd, "run-1", empty_catalog());
    let plan = provider
        .plan(root, &profile(root, "run"), &TestScope::All, &context)
        .expect("plan");

    assert_eq!(plan.commands.len(), 1);
    let command = &plan.commands[0];
    assert_eq!(
        command.program,
        OsString::from(fixture("fake").join("node_modules/.bin/vitest"))
    );
    assert_eq!(command.cwd, root.cwd);
    assert!(command.env.is_empty());
    assert_eq!(
        command.args,
        vec![
            OsString::from("run"),
            OsString::from("--reporter=tap"),
            OsString::from("--reporter=json"),
            OsString::from(format!(
                "--outputFile.json={}",
                context.report_dir.join("run-1-0.json").display()
            )),
            OsString::from("--includeTaskLocation"),
        ]
    );
    // Never snapshot-update flags.
    for arg in &command.args {
        assert_ne!(arg, "-u");
        assert_ne!(arg, "--update");
    }
    assert_eq!(
        plan.report_paths,
        vec![context.report_dir.join("run-1-0.json")]
    );
    assert!(plan.coverage_report.is_none());
}

#[test]
fn plan_file_scope_adds_exact_source_file_filter() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let root = &roots[0];
    let context = plan_context(&root.cwd, "run-2", empty_catalog());
    let plan = provider
        .plan(
            root,
            &profile(root, "run"),
            &TestScope::File {
                root_id: "vitest".to_owned(),
                file: PathBuf::from("tests/example.test.ts"),
            },
            &context,
        )
        .expect("plan");
    let args = &plan.commands[0].args;
    assert_eq!(
        args,
        &vec![
            OsString::from("run"),
            OsString::from("--reporter=tap"),
            OsString::from("--reporter=json"),
            OsString::from(format!(
                "--outputFile.json={}",
                context.report_dir.join("run-2-0.json").display()
            )),
            OsString::from("--includeTaskLocation"),
            OsString::from("tests/example.test.ts"),
        ]
    );
}

#[test]
fn plan_item_scope_uses_file_filter_plus_anchored_escaped_literal_name() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    let context = plan_context(Path::new("/project"), "run-3", catalog);

    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/example.test.ts:outer > inner test".to_owned()],
            },
            &context,
        )
        .expect("plan");
    let args = &plan.commands[0].args;
    assert_eq!(
        &args[5..],
        &[
            OsString::from("tests/example.test.ts"),
            OsString::from("-t"),
            OsString::from("^outer > inner test$"),
        ]
    );

    // Failed (rerun-failed) scope maps identically to Items.
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Failed {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/example.test.ts:outer > inner test".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(&plan.commands[0].args[5..], &args[5..]);
}

#[test]
fn plan_item_scope_escapes_every_regex_metacharacter() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let catalog = TestCatalog {
        roots: vec![root.clone()],
        items: vec![engine_testing::TestItem {
            id: "vitest:tests/a.test.ts:a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned(),
            root_id: "vitest".to_owned(),
            parent_id: Some("vitest:tests/a.test.ts".to_owned()),
            kind: TestItemKind::Test,
            label: "a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned(),
            location: None,
            runnable: true,
        }],
    };
    let context = plan_context(Path::new("/project"), "run-4", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/a.test.ts:a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args[7],
        OsString::from("^a\\.b\\*c\\(d\\[e\\]f\\{g\\}\\|h\\^i\\$j\\+k\\?l\\\\m$")
    );
}

#[test]
fn plan_multiple_items_emit_one_exact_command_per_item() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    let context = plan_context(Path::new("/project"), "run-5", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec![
                    "vitest:tests/example.test.ts:adds numbers".to_owned(),
                    "vitest:tests/nested.test.ts:outer > nested > deep test".to_owned(),
                ],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(plan.commands.len(), 2);
    assert!(plan.commands[0].args.iter().any(|arg| arg
        == &OsString::from(format!(
            "--outputFile.json={}",
            context.report_dir.join("run-5-0.json").display()
        ))));
    assert!(plan.commands[1].args.iter().any(|arg| arg
        == &OsString::from(format!(
            "--outputFile.json={}",
            context.report_dir.join("run-5-1.json").display()
        ))));
    assert_eq!(
        &plan.commands[0].args[5..],
        &[
            OsString::from("tests/example.test.ts"),
            OsString::from("-t"),
            OsString::from("^adds numbers$"),
        ]
    );
    assert_eq!(
        &plan.commands[1].args[5..],
        &[
            OsString::from("tests/nested.test.ts"),
            OsString::from("-t"),
            OsString::from("^outer > nested > deep test$"),
        ]
    );
    // Each command writes its own JSON report (never overwriting).
    assert_eq!(
        plan.report_paths,
        vec![
            context.report_dir.join("run-5-0.json"),
            context.report_dir.join("run-5-1.json"),
        ]
    );
}

#[test]
fn plan_watch_profile_uses_the_same_engine_managed_run_argv() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let root = &roots[0];
    let context = plan_context(&root.cwd, "run-6", empty_catalog());
    let run = provider
        .plan(root, &profile(root, "run"), &TestScope::All, &context)
        .expect("run plan");
    let watch = provider
        .plan(root, &profile(root, "watch"), &TestScope::All, &context)
        .expect("watch plan");
    assert_eq!(run.commands, watch.commands);
}

#[test]
fn plan_coverage_profile_adds_coverage_flags_and_outside_project_paths() {
    let provider = VitestProvider::new();
    let roots = provider.roots(&fixture("fake")).expect("roots");
    let root = &roots[0];
    let context = plan_context(&root.cwd, "run-7", empty_catalog());
    let plan = provider
        .plan(root, &profile(root, "coverage"), &TestScope::All, &context)
        .expect("plan");
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("run"),
            OsString::from("--coverage"),
            OsString::from("--coverage.reporter=json"),
            OsString::from(format!(
                "--coverage.reportsDirectory={}",
                context.report_dir.display()
            )),
            OsString::from("--reporter=tap"),
            OsString::from("--reporter=json"),
            OsString::from(format!(
                "--outputFile.json={}",
                context.report_dir.join("run-7-0.json").display()
            )),
            OsString::from("--includeTaskLocation"),
        ]
    );
    assert_eq!(
        plan.coverage_report,
        Some(context.report_dir.join("coverage-final.json"))
    );
    assert_eq!(
        plan.report_paths,
        vec![context.report_dir.join("run-7-0.json")]
    );
}

#[test]
fn plan_unknown_item_is_a_visible_provider_error() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let context = plan_context(Path::new("/project"), "run-8", empty_catalog());
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/x.test.ts:nope".to_owned()],
            },
            &context,
        )
        .expect_err("unknown item id fails visibly");
    assert!(matches!(
        &error,
        TestError::Provider { provider, .. } if provider == "vitest"
    ));
}

#[test]
fn plan_root_item_in_items_scope_plans_unfiltered_root_command() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    let context = plan_context(Path::new("/project"), "run-9", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(plan.commands.len(), 1);
    // Same argv as the All scope: no file filter, no `-t`.
    assert_eq!(
        plan.commands[0].args,
        vec![
            OsString::from("run"),
            OsString::from("--reporter=tap"),
            OsString::from("--reporter=json"),
            OsString::from(format!(
                "--outputFile.json={}",
                context.report_dir.join("run-9-0.json").display()
            )),
            OsString::from("--includeTaskLocation"),
        ]
    );
    assert_eq!(
        plan.report_paths,
        vec![context.report_dir.join("run-9-0.json")]
    );
}

#[test]
fn plan_file_item_in_items_scope_adds_exact_file_filter_only() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    let context = plan_context(Path::new("/project"), "run-10", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/example.test.ts".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        &plan.commands[0].args[5..],
        &[OsString::from("tests/example.test.ts")]
    );
    assert!(!plan.commands[0].args.iter().any(|a| a == "-t"));
}

#[test]
fn plan_provider_item_in_items_scope_is_not_runnable() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let catalog = TestCatalog {
        roots: vec![root.clone()],
        items: vec![engine_testing::TestItem {
            id: "vitest".to_owned(),
            root_id: "vitest".to_owned(),
            parent_id: None,
            kind: TestItemKind::Provider,
            label: "Vitest".to_owned(),
            location: None,
            runnable: false,
        }],
    };
    let context = plan_context(Path::new("/project"), "run-11", catalog);
    let error = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest".to_owned()],
            },
            &context,
        )
        .expect_err("provider item is never runnable");
    match error {
        TestError::Provider {
            provider: id,
            message,
        } => {
            assert_eq!(id, "vitest");
            assert!(message.contains("not runnable"));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[test]
fn plan_suite_item_uses_file_filter_plus_anchored_literal_prefix() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    let context = plan_context(Path::new("/project"), "run-12", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/example.test.ts:outer".to_owned()],
            },
            &context,
        )
        .expect("plan");
    // Start-anchored literal prefix runs every test under the describe.
    assert_eq!(
        &plan.commands[0].args[5..],
        &[
            OsString::from("tests/example.test.ts"),
            OsString::from("-t"),
            OsString::from("^outer > "),
        ]
    );
}

#[test]
fn plan_suite_item_escapes_metacharacters_in_the_prefix() {
    let provider = VitestProvider::new();
    let root = scripted_root();
    let catalog = TestCatalog {
        roots: vec![root.clone()],
        items: vec![engine_testing::TestItem {
            id: "vitest:tests/a.test.ts:a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned(),
            root_id: "vitest".to_owned(),
            parent_id: Some("vitest:tests/a.test.ts".to_owned()),
            kind: TestItemKind::Suite,
            label: "a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned(),
            location: None,
            runnable: true,
        }],
    };
    let context = plan_context(Path::new("/project"), "run-13", catalog);
    let plan = provider
        .plan(
            &root,
            &profile(&root, "run"),
            &TestScope::Items {
                root_id: "vitest".to_owned(),
                item_ids: vec!["vitest:tests/a.test.ts:a.b*c(d[e]f{g}|h^i$j+k?l\\m".to_owned()],
            },
            &context,
        )
        .expect("plan");
    assert_eq!(
        plan.commands[0].args[7],
        OsString::from("^a\\.b\\*c\\(d\\[e\\]f\\{g\\}\\|h\\^i\\$j\\+k\\?l\\\\m > ")
    );
}

// ---------------------------------------------------------------------------
// JSON report parser
// ---------------------------------------------------------------------------

#[test]
fn json_report_maps_pass_fail_skip_and_todo_with_stable_ids() {
    let json = read_fixture("run-report.json");
    let results = VitestReportParser::parse_json_report("vitest", Path::new("/project"), &json)
        .expect("json report parses");

    let by_id = |id: &str| {
        results
            .iter()
            .find(|result| result.item_id == id)
            .unwrap_or_else(|| panic!("missing result {id}"))
            .clone()
    };

    let passed = by_id("vitest:tests/example.test.ts:adds numbers");
    assert_eq!(passed.status, TestStatus::Passed);
    assert_eq!(passed.duration_ms, Some(5));
    assert_eq!(
        passed.parent_id.as_deref(),
        Some("vitest:tests/example.test.ts")
    );
    assert!(passed.failure_message.is_none());
    let location = passed.location.expect("location");
    assert_eq!(location.file, PathBuf::from("tests/example.test.ts"));
    assert_eq!(location.line, Some(4));
    assert_eq!(location.column, Some(1));

    let failed = by_id("vitest:tests/example.test.ts:outer > fails assertion");
    assert_eq!(failed.status, TestStatus::Failed);
    assert_eq!(failed.duration_ms, Some(8));
    assert_eq!(failed.suite_ids, vec!["vitest:tests/example.test.ts:outer"]);
    let message = failed.failure_message.expect("failure message");
    assert!(message.contains("AssertionError: expected 1 to be 2"));
    assert!(message.contains("at /project/tests/example.test.ts:9:4"));

    let skipped = by_id("vitest:tests/example.test.ts:skipped one");
    assert_eq!(skipped.status, TestStatus::Skipped);
    assert_eq!(skipped.duration_ms, None);

    let todo = by_id("vitest:tests/example.test.ts:todo one");
    assert_eq!(todo.status, TestStatus::Skipped);

    // `pending` (only/run) is reported as Skipped, never as Passed.
    let pending = by_id("vitest:tests/nested.test.ts:outer > nested > deep test");
    assert_eq!(pending.status, TestStatus::Skipped);

    // Ids match the discovery ids exactly (survive report reloads).
    let provider = VitestProvider::new();
    let root = scripted_root();
    let list_runner = ScriptedRunner {
        stdout: Box::leak(read_fixture("list-locations.json").into_boxed_str()),
        exit_code: Some(0),
        commands: Mutex::new(Vec::new()),
    };
    let catalog = provider.discover(&root, &list_runner).expect("catalog");
    assert!(
        catalog
            .items
            .iter()
            .any(|item| item.id == "vitest:tests/nested.test.ts:outer > nested > deep test")
    );
}

#[test]
fn json_report_collector_error_is_run_level_errored() {
    let json = read_fixture("run-report-collector-error.json");
    let results = VitestReportParser::parse_json_report("vitest", Path::new("/project"), &json)
        .expect("json parses");
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result.item_id, "run");
    assert_eq!(result.status, TestStatus::Errored);
    let message = result.failure_message.as_ref().expect("collector message");
    assert!(message.contains("Failed to load url ./missing.test.ts"));
}

#[test]
fn json_report_failure_messages_are_bounded_but_retained() {
    let huge = "x".repeat(600 * 1024);
    let json = format!(
        r#"{{ "success": false, "testResults": [ {{ "name": "/project/tests/big.test.ts",
        "status": "failed", "message": "", "assertionResults": [ {{
        "ancestorTitles": [], "title": "huge", "status": "failed",
        "failureMessages": ["{huge}"] }} ] }} ] }}"#
    );
    let results = VitestReportParser::parse_json_report("vitest", Path::new("/project"), &json)
        .expect("json parses");
    let message = results[0]
        .failure_message
        .as_ref()
        .expect("bounded message");
    assert!(message.starts_with("xxxx"));
    assert!(message.len() <= 512 * 1024 + engine_testing::TRUNCATION_MARKER.len() + 1);
    assert!(message.ends_with(engine_testing::TRUNCATION_MARKER));
}

// ---------------------------------------------------------------------------
// TAP stream parser
// ---------------------------------------------------------------------------

fn tap_parser() -> VitestReportParser {
    VitestReportParser::new("vitest".to_owned(), PathBuf::from("/project"))
}

#[test]
fn tap_feed_maps_nested_suites_pass_fail_skip_and_todo() {
    let stream = read_fixture("run-stream.tap");
    let mut parser = tap_parser();
    let mut results = Vec::new();
    for chunk in stream.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    let exit = CommandExit { exit_code: Some(1) };
    results.extend(parser.finish(&exit).expect("finish"));

    let by_id = |id: &str| {
        results
            .iter()
            .find(|result| result.item_id == id)
            .unwrap_or_else(|| panic!("missing tap result {id}"))
            .clone()
    };

    let passed = by_id("vitest:tests/example.test.ts:adds numbers");
    assert_eq!(passed.status, TestStatus::Passed);
    assert_eq!(passed.duration_ms, Some(1));
    assert_eq!(
        passed.parent_id.as_deref(),
        Some("vitest:tests/example.test.ts")
    );

    let failed = by_id("vitest:tests/example.test.ts:outer > fails assertion");
    assert_eq!(failed.status, TestStatus::Failed);
    assert_eq!(failed.suite_ids, vec!["vitest:tests/example.test.ts:outer"]);
    // The error block's name, message AND stack text are retained.
    let message = failed.failure_message.expect("tap failure message");
    assert!(message.contains("AssertionError: expected 1 to be 2"));
    assert!(message.contains("/project/tests/example.test.ts:9:4"));
    assert_eq!(failed.expected.as_deref(), Some("2"));
    assert_eq!(failed.actual.as_deref(), Some("1"));
    let location = failed.location.expect("tap at: location");
    assert_eq!(location.file, PathBuf::from("tests/example.test.ts"));
    assert_eq!(location.line, Some(9));
    assert_eq!(location.column, Some(4));

    assert_eq!(
        by_id("vitest:tests/example.test.ts:skipped one").status,
        TestStatus::Skipped
    );
    assert_eq!(
        by_id("vitest:tests/example.test.ts:todo one").status,
        TestStatus::Skipped
    );

    // Suite blocks reconstruct the same full-name ids as list/JSON.
    let deep = by_id("vitest:tests/nested.test.ts:outer > deep test");
    assert_eq!(deep.status, TestStatus::Passed);
    assert_eq!(deep.duration_ms, Some(46));
    assert_eq!(deep.suite_ids, vec!["vitest:tests/nested.test.ts:outer"]);

    // Failures were observed; a non-zero exit adds no run-level result.
    assert_eq!(results.iter().filter(|r| r.item_id == "run").count(), 0);
}

#[test]
fn tap_real_vitest_5_file_and_suite_lines_are_not_tests() {
    // Captured from Vitest 5.1.2 (`--reporter=tap`) for the t10-vitest live
    // fixture. File and suite lines carry `# time=… {`; they must open/close
    // blocks instead of becoming test results, and nested suite names must
    // survive in the reconstructed ids.
    let stream = read_fixture("run-stream-vitest-5.1.2.tap");
    let mut parser = VitestReportParser::new(
        "vitest".to_owned(),
        PathBuf::from("/home/elam/t10/stage/main/projects/t10-vitest"),
    );
    let mut results = Vec::new();
    for chunk in stream.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    results.extend(
        parser
            .finish(&CommandExit { exit_code: Some(1) })
            .expect("finish"),
    );

    assert_eq!(
        results.len(),
        7,
        "real TAP must yield the 7 tests: {results:#?}"
    );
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
        results
            .iter()
            .filter(|result| result.status == TestStatus::Errored)
            .count(),
        0
    );

    let by_id = |id: &str| {
        results
            .iter()
            .find(|result| result.item_id == id)
            .unwrap_or_else(|| panic!("missing tap result {id}"))
            .clone()
    };

    let adds = by_id("vitest:src/calc.test.ts:calculator > addition > adds two numbers");
    assert_eq!(adds.status, TestStatus::Passed);
    assert_eq!(adds.duration_ms, Some(1));
    assert_eq!(
        adds.suite_ids,
        vec![
            "vitest:src/calc.test.ts:calculator",
            "vitest:src/calc.test.ts:calculator > addition",
        ]
    );

    let subtracts = by_id("vitest:src/calc.test.ts:calculator > subtracts two numbers");
    assert_eq!(subtracts.status, TestStatus::Passed);
    assert_eq!(subtracts.duration_ms, Some(0));
    assert_eq!(
        subtracts.suite_ids,
        vec!["vitest:src/calc.test.ts:calculator"]
    );

    let failed = by_id("vitest:src/calc.test.ts:calculator > fails on purpose");
    assert_eq!(failed.status, TestStatus::Failed);
    assert_eq!(failed.duration_ms, Some(2));
    assert_eq!(
        failed.failure_message.as_deref(),
        Some("AssertionError: expected 4 to be 5 // Object.is equality")
    );
    assert_eq!(failed.expected.as_deref(), Some("5"));
    assert_eq!(failed.actual.as_deref(), Some("4"));
    let location = failed.location.expect("failure location");
    assert_eq!(location.file, PathBuf::from("src/calc.test.ts"));
    assert_eq!(location.line, Some(16));
    assert_eq!(location.column, Some(23));

    let skipped = by_id("vitest:src/calc.test.ts:calculator > is skipped for later");
    assert_eq!(skipped.status, TestStatus::Skipped);

    assert_eq!(
        by_id("vitest:src/session-env.test.ts:does not inherit preview session environment")
            .duration_ms,
        Some(1)
    );
    assert_eq!(
        by_id("vitest:src/space name.test.ts:handles $HOME and ; safely").duration_ms,
        Some(1)
    );
    assert_eq!(
        by_id(
            "vitest:src/space name.test.ts:renders <b>not HTML</b> and $(touch T10_SHELL_PROBE) literally"
        )
        .duration_ms,
        Some(0)
    );

    // File/suite lines never become results, and 7 observed tests mean a
    // non-zero exit adds no run-level result.
    assert!(
        results
            .iter()
            .all(|result| !result.item_id.ends_with(":src/calc.test.ts")
                && !result.item_id.ends_with(":calculator")
                && !result.item_id.ends_with(":addition")
                && !result.item_id.ends_with(":src/session-env.test.ts")
                && !result.item_id.ends_with(":src/space name.test.ts")),
        "suite/file lines must not be emitted as tests: {results:#?}"
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result.item_id == "run")
            .count(),
        0
    );
}

#[test]
fn tap_collector_error_finish_is_run_level_errored() {
    let stream = read_fixture("run-stream-collector-error.tap");
    let mut parser = tap_parser();
    let mut results = Vec::new();
    for chunk in stream.split_inclusive('\n') {
        results.extend(parser.feed(chunk));
    }
    results.extend(
        parser
            .finish(&CommandExit { exit_code: Some(1) })
            .expect("finish"),
    );
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result.item_id, "run");
    assert_eq!(result.status, TestStatus::Errored);
    let message = result.failure_message.as_ref().expect("collector message");
    assert!(message.contains("Failed to load url ./missing.test.ts"));
}

#[test]
fn tap_finish_never_fabricates_success() {
    // Non-zero exit without any observed tests → run-level Errored.
    let mut parser = tap_parser();
    let results = parser
        .finish(&CommandExit { exit_code: Some(2) })
        .expect("finish");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].item_id, "run");
    assert_eq!(results[0].status, TestStatus::Errored);
    assert!(
        results[0]
            .failure_message
            .as_deref()
            .expect("message")
            .contains("code 2")
    );

    // Signal/timeout exit without results → Errored, never Passed.
    let mut parser = tap_parser();
    let results = parser
        .finish(&CommandExit { exit_code: None })
        .expect("finish");
    assert_eq!(results[0].status, TestStatus::Errored);

    // Zero exit with observed tests → no run-level result (no fabricated pass).
    let mut parser = tap_parser();
    parser.feed("TAP version 13\n1..1\nok 1 - /project/tests/a.test.ts {\n");
    parser.feed("  1..1\n  ok 1 - a test # time=1.00ms\n}\n");
    let results = parser
        .finish(&CommandExit { exit_code: Some(0) })
        .expect("finish");
    assert!(results.is_empty());
}

// ---------------------------------------------------------------------------
// Coverage summary
// ---------------------------------------------------------------------------

#[test]
fn coverage_summary_parses_istanbul_totals_as_basis_points() {
    let json = read_fixture("coverage-final.json");
    let summary = VitestReportParser::parse_coverage_summary(&json).expect("coverage parses");
    assert_eq!(summary.statements_bps, Some(2 * 10_000 / 3));
    assert_eq!(summary.lines_bps, Some(2 * 10_000 / 3));
    assert_eq!(summary.branches_bps, Some(10_000 / 2));
    assert_eq!(summary.functions_bps, Some(10_000));
}

#[test]
fn source_scan_reads_the_word_before_a_call_on_lines_with_non_ascii_text() {
    let dir = std::env::temp_dir().join(format!("elucid-vitest-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("unicode.test.ts"),
        "// räksmörgås describe('bakverk', () => {\n  it('är god', () => {})\n})\n",
    )
    .unwrap();
    let provider = VitestProvider::new();
    let runner = ScriptedRunner {
        stdout: "not json",
        exit_code: Some(1),
        commands: Mutex::new(Vec::new()),
    };
    let mut root = scripted_root();
    root.cwd = dir.clone();
    let catalog = provider.discover(&root, &runner);
    let _ = std::fs::remove_dir_all(&dir);
    let catalog = catalog.expect("fallback discovery succeeds");
    assert!(
        catalog
            .items
            .iter()
            .any(|item| item.label == "bakverk > är god"),
        "{catalog:?}"
    );
}
