# Editor-Style Test Explorer Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver a native Test Explorer that discovers and runs Vitest, Cargo and generic CTRF tests without an active preview session, shows tree/gutter/result status, records each run as project evidence, and exposes approval-gated test access to the agent.

**Architecture:** A new `engine-testing` crate owns normalized test models, providers and a streaming, process-group-isolated runner. The Engine owns a project-scoped Test Service that coordinates discovery, concurrent runs, engine-managed watches, Actions and Tauri events. The React test workspace sits at EditorPane level and shares the phase-2A bottom panel and editor shell; CodeMirror gets a test-only gutter/inline extension. Debug/DAP remains out of scope.

**Tech Stack:** Rust 2024, `serde`/`serde_json`, `nix` process groups, Cargo/Vitest CLI output parsers, Tauri Channels, React 19, TypeScript, CodeMirror 6, Vitest/Testing Library, Tauri command tests.

**Spec:** [Editor-style Test Explorer — phase 2B design](../specs/2026-12-21-test-explorer-design.md)

**Program context:** [Elucid workspace program design](../specs/2026-12-21-elucid-workspace-program-design.md)

**Status (2026-12-23, Revision 5):** Tasks 1–10 are accepted; final scoped reviews A and C accepted `d5169ba`, final review B accepted `4e54f35`, and final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs (`3909413`). **Final 2B sign-off is recorded; phase 2B is closed.** The final package remains `target/post-0.1-bundle/2026-12-23-9b67661/`, unsigned and not published; phases 3–9 and phase 10 remain pending. The previous blocking selected/rerun-scope issue was fixed by `4e54f35` and live-verified (Run Selected 1 passed/1 test; Rerun Failed 1 failed/1 test); the earlier `b7dc3e5`/`15acbeb` records are history. The checkboxes below record completed implementation steps; see the [final release record](../../release/2026-12-21-test-explorer.md) and [live check](../../research/2026-12-21-test-explorer-live-check.md).

## Global Constraints

- Work only on branch `build/engine-0.1` in the existing worktree. Do not create branches/worktrees; do not push, merge, sign or publish.
- Phase 2B consumes the phase-2A `BottomPanel` and EditorPane terminal work; do not reimplement that panel or add the session daemon/remote access.
- Tests must run in the project without requiring or creating an active preview/run session, run-session node or Story action belonging to that session. Never write test runs into `run_sessions`.
- Each test run is recorded as a project-linked Command Action/evidence, with a synthetic test-session id and the project root set explicitly. The interactive results are app-session memory; no test-result database table.
- No debugger/DAP implementation. The Debug profile type and capability checks exist, but no Debug action is shown without a configured adapter; never fake Debug by running normal tests.
- No embedded Vitest UI, no per-line coverage, no auto-install of Vitest/Cargo/nextest, no network package resolution, no snapshot update flags (`-u`, `--update`), and no test generation/retry/sharding features.
- Shell interpolation is forbidden for provider commands, test names, file names and arguments. Use exact argv. Project/package roots and CTRF report paths are canonical project paths; `.engine/tests.json` is read-only. Existing project files must not be deleted or overwritten by the service.
- Test output/failure retention is bounded (8 MiB tail per run, 512 KiB per failure, explicit truncation marker). Persisted evidence follows existing redaction/bounds; UI output is never HTML-injected.
- New dependencies require licence review/notices/SBOM. Vitest and CTRF are MIT; Cargo/nextest are user/project tools. The package version remains `0.1.0` unless approved.
- Gates: `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `(cd ui && npm exec tsc -- -b)`, `npm --prefix ui test -- --run`, `npm --prefix ui run lint`, `npm --prefix ui run build`.

## Review Focus

- A test run must work with no active preview session and must not create a session, node or active-session Story entry; stopping/cancelling tests must not touch preview processes.
- A compile/collect/runner failure, denied approval, cancelled run or report error must never appear as a pass; a late completion from an older run must not overwrite the latest-started run's item status.
- Discovery and test runs must not modify project files, execute test bodies during discovery, auto-install tools or update snapshots; only the configured project toolchain is used.
- Project switch, EditorPane teardown, app exit and Stop must terminate test/watch process groups and leave no orphan child; watch reruns must be debounced/coalesced and must not overlap themselves.
- Agent `run_tests` must pass the existing per-call approval gate, must not silently skip requested tests, and must report a denied/cancelled/failed run truthfully.
- Test names, failure text and stdout must be rendered as text, source links validated, and path/argument values kept as argv; no test-controlled value may become a shell command or HTML.
- Gutter markers only appear at catalog locations, and a click/reveal must open the correct project-relative file/line; unknown Cargo locations have no guessed marker.

## File Structure

- `crates/testing/Cargo.toml`, `src/lib.rs`, `src/model.rs`, `src/process.rs`, `src/provider.rs` — normalized models, process-group runner, provider registry and test-output parsers contract.
- `crates/testing/src/vitest.rs`, `cargo.rs`, `ctrf.rs` and tests/fixtures — built-in providers/config.
- `crates/engine/src/testing.rs` — project-scoped Test Service, runs/watches, Actions and event stream.
- `crates/engine/src/engine.rs`, `crates/engine/src/lib.rs`, `crates/engine/src/agent.rs` — Engine wiring, public methods, Agent tools.
- `crates/store/src/lib.rs` — explicit-project Action insertion method.
- `apps/desktop/src-tauri/src/commands.rs`, `apps/desktop/src-tauri/src/lib.rs` — Tauri test commands/registration.
- `ui/src/api.ts`, `ui/src/types.ts` — Tauri wrappers and UI test types; `ui/src/testing/` — client, state/tree/status ownership.
- `ui/src/components/TestExplorer.tsx`, `TestTree.tsx`, `TestResultsPanel.tsx`, `testDecorations.ts`, `EditorPane.tsx`, `CodeEditor.tsx`, `BottomPanel` integration, `App.tsx`, `styles.css`.
- `crates/testing/tests/...`, `crates/engine/tests/testing.rs`, UI test files, Agent tests, live-check/release docs, notices/SBOM.

## Task 1: New testing crate: normalized models, process runner and provider contract

**Files:**
- Create: `crates/testing/Cargo.toml`, `crates/testing/src/lib.rs`, `crates/testing/src/model.rs`, `crates/testing/src/process.rs`, `crates/testing/src/provider.rs`
- Test: modules under `crates/testing/src/` and `crates/testing/tests/process.rs`
- Modify: workspace `Cargo.toml` members; `crates/engine/Cargo.toml` dependency on `engine-testing` (only when Task 5 wires it)

**Interfaces:**
- Normalized public types: `TestItemKind` (`Provider|Root|File|Suite|Test`), `TestProfileKind` (`Run|Watch|Coverage|Debug`), `TestStatus` (`NotRun|Queued|Running|Passed|Skipped|Failed|Cancelled|Errored`), `TestLocation { file: PathBuf, line: Option<u32>, column: Option<u32> }`, `TestRoot { id, provider_id, label, cwd, profiles }`, `TestProfile { id, label, kind, supported, reason }`, `TestItem { id, root_id, parent_id, kind, label, location, runnable }`, `TestCatalog { roots, items }`, `TestScope` (`All`, `File { root_id, file }`, `Items { root_id, item_ids }`, `Failed { root_id, item_ids }`), `TestRunRequest { root_id, profile_id, scope }`, `TestResult`, `TestRunSummary` and `TestCoverageSummary`.
- `TestCommand { program: OsString, args: Vec<OsString>, cwd: PathBuf, env: Vec<(OsString, OsString)> }`; `TestPlan { commands: Vec<TestCommand>, parser: Box<dyn TestOutputParser>, report_paths: Vec<PathBuf>, coverage_report: Option<PathBuf> }`.
- `TestProvider` trait: `id() -> &'static str`, `label() -> &'static str`, `roots(project_root: &Path) -> Result<Vec<TestRoot>, TestError>`, `discover(root: &TestRoot, runner: &dyn CommandRunner) -> Result<TestCatalog, TestError>`, `plan(root: &TestRoot, profile: &TestProfile, scope: &TestScope, context: &TestPlanContext) -> Result<TestPlan, TestError>`.
- `CommandRunner` has `capture(command: &TestCommand, cancel: &CancelToken) -> Result<CommandOutput, TestError>`; `CommandOutput` carries stdout/stderr/exit code. `TestPlanContext` carries `run_id`, `project_root`, `report_dir` and `catalog`. `TestOutputParser` has `feed(chunk: &str) -> Vec<TestResult>` and `finish(exit: &CommandExit) -> Result<Vec<TestResult>, TestError>`.
- `TestProviderRegistry` registers providers, reports roots, dispatches discovery/planning and owns provider lookup by root/provider id.
- Process runner interface: `run_capture(command, cancel) -> CommandOutput` and `stream(command, callbacks, cancel) -> ProcessHandle` with a child process group, bounded output events and an explicit terminate/kill grace path. It must set no session env and must not use a shell.

- [x] **Step 1: Write failing process-runner tests**

Add tests that spawn a long-running child plus a grandchild, cancel it, and assert the process group is gone within the grace window; separate tests assert stdout/stderr chunks and exit codes are delivered, that cancellation is idempotent, and that output beyond the configured cap yields a truncation marker rather than unbounded memory. Use `/bin/sh -c` only in tests; product commands are argv arrays.

Run: `cargo test -p engine-testing --test process`
Expected: FAIL because the crate/modules do not exist.

- [x] **Step 2: Implement the crate, models, process runner and registry**

Create the crate and model types deriving `Debug`, `Clone`, `PartialEq`, `Eq`, `Serialize`, `Deserialize`, `Serialize` field renaming as `camelCase` where the UI will consume it. Implement Unix process-group spawning (`process_group(0)`), signal/grace/kill cancellation, output reader threads and bounded capture; mirror the repository's existing process-group safety patterns but do not use the run-session supervisor. The registry accepts trait objects and rejects duplicate provider ids; tests use a fake provider to pin dispatch and unknown-root errors.

- [x] **Step 3: Add the provider-contract tests**

Test a fake provider's `roots`, `discover` and `plan` dispatch through the registry, a missing provider/root error, and a parser's `feed`/`finish` sequence with duplicate/late result handling left to the service (the parser returns only observed results). Add serialization tests for statuses/locations and `TestRunRequest` scope shapes.

Run: `cargo test -p engine-testing`
Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add Cargo.toml crates/testing
git commit -m "feat: add the testing crate models and process runner"
```

## Task 2: Vitest provider

**Files:**
- Create: `crates/testing/src/vitest.rs`
- Create: `crates/testing/tests/vitest_provider.rs`
- Create fixtures under `crates/testing/tests/fixtures/vitest/` (captured list/JSON/TAP outputs and a minimal package with a fake local `node_modules/.bin/vitest` runner in tests)
- Test: `crates/testing/tests/vitest_provider.rs`

**Interfaces:**
- `VitestProvider` implements `TestProvider`; `roots` finds the project root and nested packages with a `vitest` config or dependency, excluding `node_modules`, `target`, `.git` and `.engine`. Provider id `vitest`, label `Vitest`.
- Discovery command shape: local Vitest binary + `list --json --includeTaskLocation`; resolve from the package's `node_modules/.bin/vitest` (direct executable), never `npx`/network. Parse the known JSON array of `{name, file, location:{line,column}}`; split `describe > test` into suites/test items and preserve file/line/column. When the installed version cannot list locations, use a bounded source-scan fallback and mark locations unknown.
- Run command shape: local Vitest + `run --reporter=tap --reporter=json --outputFile.json=<run temp path> --includeTaskLocation`; scope as the exact source file plus a fully anchored regex-escaped literal full name via `-t` (line/column are navigation metadata only; Vitest 5 has no line filter); never add snapshot-update flags. Profiles: Run and Watch (Engine-managed) always; Coverage only when the installed project has a Vitest coverage package; Debug unsupported with a reason.
- `VitestReportParser` maps JSON/TAP results to normalized status/name/location/duration/failure message; assertion failures are `Failed`, skips/todos are `Skipped`, and runner/collector errors are run-level `Errored`.

- [x] **Step 1: Write failing parser and command tests**

Assert the provider builds the exact `list` and `run` argv (including JSON report output and no update flag), discovers file/line/column from `list --json --includeTaskLocation`, splits nested describe names, maps TAP/JSON pass/fail/skip/runner-error samples, detects nested roots, and marks coverage unsupported when no provider package is installed. Assert a fake runner that returns a discovery failure yields a visible provider error and never silently produces zero tests.

Run: `cargo test -p engine-testing vitest`
Expected: FAIL.

- [x] **Step 2: Implement discovery and command planning**

Implement root detection and local binary resolution, the list command/parser, location fallback, the JSON/TAP output parsers, scope-to-argv mapping, and profile capability detection from the package/installed modules. Use the `CommandRunner` for discovery. Do not execute test bodies during discovery. For a file/line item command, use the exact source location; otherwise use a safely escaped literal `-t` argument (argv, not a shell). Ensure the temp report directory is supplied by the service context and is not inside the project.

- [x] **Step 3: Add fixture tests for real-shaped outputs**

Capture fixtures for a Vitest 5-style list, JSON result with assertion failures/skips, TAP stream, and a collector error. Assert normalized ids remain stable across rediscovery and that failure messages/output are retained (bounded). Test the source-scan fallback with a fixture file that has `describe`/`it` and no list locations.

Run: `cargo test -p engine-testing --test vitest_provider`
Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add crates/testing/src/vitest.rs crates/testing/tests/vitest_provider.rs crates/testing/tests/fixtures/vitest
git commit -m "feat: add the Vitest test provider"
```

## Task 3: Cargo provider

**Files:**
- Create: `crates/testing/src/cargo.rs`
- Create: `crates/testing/tests/cargo_provider.rs`
- Create fixtures under `crates/testing/tests/fixtures/cargo/` (captured `cargo test --list`, libtest output, nextest JSON samples, minimal Rust source with test attributes)

**Interfaces:**
- `CargoProvider` implements `TestProvider`; roots are workspace members detected from `Cargo.toml`/metadata; provider id `cargo`, label `Cargo`. It uses the installed `cargo`, and optionally uses an already-installed `cargo-nextest`; it never installs either.
- Discovery uses `cargo test --workspace -- --list` (or nextest's machine-readable list when nextest is detected) to get target/test names. A bounded Rust source scanner locates `#[test]`/common async-test functions so file/line is attached when determinable; unresolved tests remain in the tree without a gutter marker. No test bodies run during listing.
- Run command uses exact package/target/name filters and `cargo test` (or nextest when used for discovery); the parser reads live `test ... ok/FAILED/ignored` and summary lines, or nextest JSON. Build failures and runner errors become run-level errors, never passes. Profiles: Run and Watch; Coverage only when an installed coverage tool capability is available; Debug unsupported with a reason.

- [x] **Step 1: Write failing Cargo tests**

Assert target/name grouping, exact package/target filters, ignored/failed/pass statuses, compile-error handling, nextest JSON mapping, source-location discovery for a test function, and that a failed `cargo test --list` does not yield a green empty catalog. Include a test that a missing cargo tool produces an unavailable provider reason rather than a panic.

Run: `cargo test -p engine-testing cargo`
Expected: FAIL.

- [x] **Step 2: Implement the provider and source scanner**

Implement workspace/package detection, the two discovery paths, argument planning for package/target/test-name scopes, live and report parsers, and a bounded `.rs` source scanner that records only functions matching a discovered test name/attribute. Keep unknown locations `None`; do not guess a line. Compile/run output is retained for failure display. Test the scanner with test modules and non-test functions to avoid false markers.

- [x] **Step 3: Run parser/provider tests**

Run: `cargo test -p engine-testing --test cargo_provider`
Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add crates/testing/src/cargo.rs crates/testing/tests/cargo_provider.rs crates/testing/tests/fixtures/cargo
git commit -m "feat: add the Cargo test provider"
```

## Task 4: Generic CTRF provider and provider registry wiring

**Files:**
- Create: `crates/testing/src/ctrf.rs`
- Test: `crates/testing/tests/ctrf_provider.rs`
- Modify: `crates/testing/src/lib.rs` / `provider.rs`

**Interfaces:**
- `CtrfProvider` reads `.engine/tests.json` version-1 commands:
  `{"version":1,"commands":[{"id","label","program","args":["..."],"cwd":"...", "report":{"format":"ctrf","path":"..."}, "coverage":{"format":"istanbul-json-summary","path":"..."}}]}`.
  `coverage` is optional. Ids are unique; argv is literal; cwd/report/coverage paths must resolve inside the project root; no shell/network resolution. The Engine never writes this file.
- Discovery lists configured commands and may read a valid existing report; a command run reads the report only after the command exits, requires it to be valid and newer than the run start, and treats missing/invalid/stale as a run error. CTRF 0.3 parsing maps tests/suites/locations/durations/messages; optional locations are used when present. Profiles: Run and Watch; Coverage only with a declared, valid coverage report; Debug unavailable.
- A `built_in_registry(project_root)` registers `VitestProvider`, `CargoProvider` and `CtrfProvider` for the service. Provider availability reasons are surfaced, not hidden.

- [x] **Step 1: Write failing CTRF/config tests**

Use a temp project with a valid `.engine/tests.json` and report fixture. Assert the command argv/cwd/report path validation, rejection of path traversal/absolute escape, duplicate ids, invalid JSON, missing report, stale report, and CTRF pass/fail/skip/suite mapping; assert a report with no tests is not reported as a successful non-empty pass. Assert a declared `istanbul-json-summary` coverage file maps to the summary and that an undeclared/missing coverage file leaves the coverage profile unavailable or errors the coverage run without changing test pass/fail. Assert the registry exposes all three built-ins and the CTRF provider does not run during discovery.

Run: `cargo test -p engine-testing ctrf`
Expected: FAIL.

- [x] **Step 2: Implement CTRF and registry**

Implement strict config parsing/validation, CTRF test extraction, report freshness validation based on the run-start timestamp, and provider registration. Keep the config read-only. Build the report path only from a validated relative path; canonicalize after resolution and reject outside-root paths. Add parser tests for command/report errors and unknown formats.

- [x] **Step 3: Run the full crate tests**

Run: `cargo test -p engine-testing`
Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add crates/testing/src/ctrf.rs crates/testing/tests/ctrf_provider.rs crates/testing/src/lib.rs crates/testing/src/provider.rs
git commit -m "feat: add generic CTRF test commands"
```

## Task 5: Engine Test Service, Actions and Tauri commands

> **Status/historical wording:** Task 5 is accepted. The interface summary below is the original planning summary and is retained as history; the controlling accepted contract adds `TestRunRequest.provider_id` (addendum C-2) and the Task 5 API/file/event additions recorded in the accepted-decisions addendum §5.2.

**Files:**
- Create: `crates/engine/src/testing.rs` (keep provider parsing out of Engine)
- Modify: `crates/engine/src/lib.rs`, `crates/engine/src/engine.rs`, `crates/engine/Cargo.toml`, `crates/store/src/lib.rs`
- Modify: `apps/desktop/src-tauri/src/commands.rs`, `apps/desktop/src-tauri/src/lib.rs`
- Test: `crates/engine/tests/testing.rs`, `crates/store` tests, Tauri command unit tests where patterns exist

**Interfaces:**
- Engine methods: `discover_tests(refresh: bool) -> TestCatalog`, `start_test_run(request: TestRunRequest, on_event: impl Fn(TestServiceEvent) + Send + 'static) -> TestRunInfo`, `cancel_test_run(run_id)`, `start_test_watch(request, on_event) -> TestWatchInfo`, `stop_test_watch(watch_id)`, `recent_test_runs()`. A run requires an open project, not a session; no `run_sessions` rows are created. `TestServiceEvent` carries monotonic sequence plus run/watch ids and started/result/output/finished/watch events.
- Tauri commands `test_discover`, `test_start_run`, `test_cancel_run`, `test_start_watch`, `test_stop_watch`, `test_recent_runs`; run/watch start take `Channel<TestServiceEvent>`. Register them in `generate_handler!`. The UI `api.ts` mirrors them.
- The service supports concurrent runs; item status ownership is latest-started in the UI/service event consumers. Active runs/watches are cancelled and in-memory state cleared on project switch and app teardown. A project-change watcher triggers active watch scopes with debounce/coalescing; generated/dependency directories are excluded. The first implementation may use the project watcher's any-included-project-change signal; dependency-scoped filtering is only used when the index exposes it.
- `Store::insert_action_for_project(action, project_root)` (new method; do not place test runs in `run_sessions`) shares insertion logic with `insert_action`. Each completed/cancelled/failed test run writes a Command Action with a synthetic session id, project root, trace, Process step, command/exit/summary/coverage and bounded normalized result evidence through existing redaction/bounds.

- [x] **Step 1: Write failing store and Engine tests**

Add a store test that an Action inserted with an explicit project root appears in `list_actions_for_project` without a `run_sessions` row. In `crates/engine/tests/testing.rs`, open a fixture project, discover tests, run a fake/fixture provider, assert events/statuses, a stored test Action/Step, no session/run-session/node creation, no active-session requirement, latest-sequence metadata, project-switch cancellation and cleanup, watch coalescing, cancellation of child process groups, and failure of a runner/compile error (not a pass).

Run: `cargo test -p engine --test testing`, then the focused store test.
Expected: FAIL.

- [x] **Step 2: Implement the project-scoped Test Service**

Construct the service in Engine with the store, project root, provider registry, report temp directory under app data, and a project watcher. Implement discovery caching, provider plan execution, streaming output, output bounds, process-group cancellation, concurrent runs, watch scheduling with debounce/coalescing, in-memory recent-run retention (bounded, e.g. 20), and project-switch/app cleanup. Use the testing crate's process runner; do not call the run-session node supervisor or inject session env/OTLP variables. Ensure a run started from a test service cannot mutate the active preview session; tests prove one can be active independently.

- [x] **Step 3: Implement Action evidence and Tauri commands**

Add store insertion with explicit project root. Build a synthetic session id per test run, command Action, root trace, Process step and bounded raw evidence; redact with the existing helpers. Add Engine public methods and Tauri commands/channel wiring. Record failed/cancelled runs as their true status. Return/publish run events with a start sequence; never drop a terminal event merely because a test is hidden. Add command-registration and channel tests.

- [x] **Step 4: Run the Engine, store and command tests**

Run: `cargo test -p engine --test testing`, and the focused store/Tauri tests.
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/engine/src/testing.rs crates/engine/src/lib.rs crates/engine/src/engine.rs crates/engine/Cargo.toml crates/store/src/lib.rs crates/engine/tests/testing.rs apps/desktop/src-tauri/src/commands.rs apps/desktop/src-tauri/src/lib.rs
git commit -m "feat: add the project-scoped test service"
```

## Task 6: UI test client and test workspace state

**Files:**
- Create: `ui/src/testing/types.ts`, `ui/src/testing/testClient.ts`, `ui/src/testing/testWorkspace.ts`
- Test: `ui/src/testing/testWorkspace.test.ts`, `ui/src/testing/testClient.test.ts`
- Modify: `ui/src/types.ts`, `ui/src/api.ts`

**Interfaces:**
- UI `TestClient` mirrors the Task-5 commands: `discover(refresh: boolean): Promise<TestCatalog>`, `startRun(request, onEvent): Promise<TestRunInfo>`, `cancelRun(runId)`, `startWatch(...)`, `stopWatch(watchId)`, `recentRuns()`. Tauri start functions use `Channel<TestServiceEvent>` and are unit-tested like the terminal wrappers.
- `useTestWorkspace({client, projectRoot, onActivityChange?})` owns catalog/loading/error, selected test, filters, runs (bounded), result map, active runs, watches, selected run and profiles. It passes through `TestServiceEvent` to a pure reducer that applies results with latest-started ownership (a result from a run whose start sequence is older than the owning run is retained in that run but does not overwrite the tree), marks running/queued states, cancels, and bounded output. It exposes `discover`, `refresh`, `runAll`, `runFile`, `runItem`, `rerunFailed`, `cancelRun`, `startWatch`, `stopWatch`, `selectTest`, `selectRun`, and `tree`.
- The tree is built from the flat catalog using `provider -> root -> file -> suite -> test`, omitting trivial provider/root levels. Test ids remain provider/root/file/full-name based. A catalog discovery may populate source locations; Cargo items without a location have no gutter marker. `ProjectActions` evidence is not used to hydrate the live result panel.

- [x] **Step 1: Write failing client tests**

Mock Tauri `invoke`/Channel as the terminal API tests do. Assert exact command names/arguments, channel event forwarding for run/watch starts, cancel/stop ids, discover refresh flag, and rejection propagation. Assert recent-run results are bounded.

Run: `(cd ui && ./node_modules/.bin/vitest run src/testing/testClient.test.ts)`
Expected: FAIL.

- [x] **Step 2: Write failing workspace/tree/status tests**

With a fake TestClient and controlled events assert:
- discovery errors and empty catalogs produce distinct states; opening the Tests view triggers one discovery and Refresh triggers another;
- tree grouping and filter never change the runnable scope; selecting/filtering does not drop results;
- two overlapping runs: latest-started status wins; older completion still appears in that run's results but cannot overwrite a newer status;
- a cancelled run marks cancelled/unfinished results, not passed; a failed compile with zero test results is a run error, not an empty success;
- output is capped with a truncation marker; recent runs are bounded;
- watch start/stop updates watched state and coalesces reruns; rerun-failed uses only failed test ids.

Run: `(cd ui && ./node_modules/.bin/vitest run src/testing/testWorkspace.test.ts)`
Expected: FAIL.

- [x] **Step 3: Implement the client, reducer and hook**

Implement typed command wrappers and a pure reducer for runs/results/watches, then the React hook. Listen for run events from the start command; maintain a map by run id and start sequence; keep a bounded run history. On unmount/project switch cancel active runs/watches and ignore late events. Report `{activeRuns, activeWatches}` to the caller. The reducer must be independently testable without Tauri or xterm.

- [x] **Step 4: Run the tests and typecheck**

Run: `(cd ui && ./node_modules/.bin/vitest run src/testing/testClient.test.ts src/testing/testWorkspace.test.ts && npm exec tsc -- -b)`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add ui/src/testing ui/src/types.ts ui/src/api.ts
git commit -m "feat: add a test client and workspace state model"
```

## Task 7: Test Explorer, Test Results and EditorPane integration

**Files:**
- Create: `ui/src/components/TestExplorer.tsx`, `TestTree.tsx`, `TestResultsPanel.tsx`
- Modify: `ui/src/components/EditorPane.tsx`, `EditorPane.test.tsx`, `BottomPanel` usage, `ui/src/styles.css`
- Test: `ui/src/components/TestExplorer.test.tsx`, `TestResultsPanel.test.tsx`, extended EditorPane tests

**Interfaces:**
- The Editor sidebar has a persisted `Explorer | Tests` view switch; Tests renders `TestExplorer` with Run All, Rerun Failed, Stop, Refresh, provider filter, name/status filter, profile actions, tree status/counts/durations and shared selection. Switching view never unmounts the test workspace; Tests first open lazily discovers.
- BottomPanel tab ids become `terminal` and `test-results` at EditorPane level; a run start opens the panel on Test Results (`openTab('test-results')`) without unmounting the Terminal tab. `TestResultsPanel` shows selected/latest run summary, failure/questionable status, message/stack, expected/actual/diff when parseable, stdout/stderr, bounded output, coverage summary, and recent-run selection. Failure/source links call an `onOpenLocation(path,line,column)` callback.
- Test state lives at EditorPane level so the Tests sidebar, Test Results and CodeEditor gutter share one workspace. UI selection is not a run scope.

- [x] **Step 1: Write failing UI tests**

With the fake TestClient assert:
- view switch shows/hides Explorer vs Tests without losing file tree or test state; first Tests open calls discover once; Refresh calls again;
- tree grouping, filters, statuses, counts/durations, Run All/Run Selected/Rerun Failed/Stop, profile availability and provider errors;
- a run start auto-opens the Test Results tab; Terminal tab content remains mounted; panel close/hide never cancels tests;
- failure detail is text/static (not HTML), links are accessible, click calls `onOpenLocation`, coverage appears only for a coverage run, recent runs are selectable and bounded;
- no active preview session is required.
Run: `(cd ui && ./node_modules/.bin/vitest run src/components/TestExplorer.test.tsx src/components/TestResultsPanel.test.tsx src/components/EditorPane.test.tsx)`
Expected: FAIL.

- [x] **Step 2: Implement the Tests sidebar and tree**

Add the persisted view switch and `TestExplorer`; render the flattened/lazy tree with tree/treeitem semantics, expand/collapse, accessible status labels, profile menus, filter fields and toolbars. Use existing Button/icons/tokens. Keep tree results out of run scope. Make the Tests view available without an active session. Ensure a project switch clears test state.

- [x] **Step 3: Add the Test Results bottom tab and EditorPane workspace**

Extend the phase-2A bottom panel tab list with `test-results`. Pass `TestWorkspace` state to the sidebar, results panel, and editor. Run start opens the Test Results tab; Stop/cancel does not close the terminal or panel. Render bounded output and the failure/diff detail with safe text. Source links use the EditorPane file-opening callback.

- [x] **Step 4: Run UI tests, typecheck and build**

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/TestExplorer.test.tsx src/components/TestResultsPanel.test.tsx src/components/EditorPane.test.tsx && npm exec tsc -- -b && npm run build)`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add ui/src/components/TestExplorer.tsx ui/src/components/TestTree.tsx ui/src/components/TestResultsPanel.tsx ui/src/components/EditorPane.tsx ui/src/components/EditorPane.test.tsx ui/src/components/TestExplorer.test.tsx ui/src/components/TestResultsPanel.test.tsx ui/src/styles.css
git commit -m "feat: add the Test Explorer and Test Results views"
```

## Task 8: Gutter/inline markers, source navigation and command access

**Files:**
- Create: `ui/src/components/testDecorations.ts`
- Modify: `ui/src/components/CodeEditor.tsx`, `CodeEditor.test.tsx` (or create), `ui/src/components/EditorPane.tsx`, `ui/src/App.tsx`, `ui/src/App.test.tsx`, `ui/src/keymap.ts`, `ui/src/components/KeymapDialog.tsx`, `ui/src/styles.css`
- Test: extension/component tests and App tests

**Interfaces:**
- `CodeEditorProps` gains `testDecorations?: TestEditorDecoration[]` where `TestEditorDecoration = { id, label, line, column?, status, profiles }`, `onRunTest?: (itemId, profileId) => void`, `onCursorLineChange?: (line: number) => void`, and `reveal?: { line: number; column?: number; token: number } | null`. `EditorOpenRequest` adds optional `line` and `column` only; `revealToken` is **not** added. EditorPane mints a fresh local reveal token per navigation and adds the `onOpenTest`/`onRevealHandled` decoration bridge (accepted addendum UI-15). The test gutter shows a run action/status only at known test lines; inline decoration shows failure/status; the extension uses a CodeMirror `Gutter`/`StateField` or `ViewPlugin` and doesn't use LSP.
- Clicking a failed result/source link opens the file at the provider's line when known and scrolls/selects that target; no reveal is attempted for an unknown location. Test at cursor uses the active editor's reported cursor line and the catalog for the active file; if no test is at the cursor, it explains rather than guessing.
- App commands `test.show`, `test.runAll`, `test.runFile`, `test.rerunFailed`, `test.stop`, `test.runAtCursor` are palette entries with empty default keymap entries (users may bind them) that route through a `TestCommandRequest` nonce to EditorPane. The gutter marker's action menu is the editor-side test context action for the test at that location; the command palette provides the same run-at-cursor and run-file actions. The App confirms a project switch when tests are active/watched; no confirmation is shown when none are active.

- [x] **Step 1: Write failing decoration/reveal tests**

Use the CodeMirror test setup to assert markers appear at exactly the known lines, none for unknown locations or provider/suite items without runnable definitions; click calls the run callback with the test id/profile; failed lines get the inline decoration; switching files/updates does not leak markers; reveal scrolls/selects the requested line; no test run is triggered merely by opening a file. Run the extension tests and observe failure.
Run: `(cd ui && ./node_modules/.bin/vitest run src/components/testDecorations.test.ts src/components/CodeEditor.test.tsx)`
Expected: FAIL.

- [x] **Step 2: Implement the test decoration extension and reveal**

Add a test-only CodeMirror extension driven by props; use a compartment/state field so catalog/result updates don't recreate the editor. Gutter click runs the default profile; a menu exposes supported Run/Watch/Coverage profiles; keyboard access via the "Run test at cursor" command and accessible gutter labels. Add inline failed-test decoration. Keep source locations from the catalog/results; no LSP.

- [x] **Step 3: Implement command palette and App integration**

Add the App test command request state and palette commands, a project-switch test-activity guard (tests active/watched), and EditorPane handlers to open Tests, run all, run the active file's tests, rerun failed, stop, and run at cursor. Ensure commands are disabled without a project/no test at cursor as appropriate. The editor renders only decorations for the active file and switches markers on file/source updates.

- [x] **Step 4: Run UI/App tests and typecheck**

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/testDecorations.test.ts src/components/CodeEditor.test.tsx src/App.test.tsx src/components/EditorPane.test.tsx && npm exec tsc -- -b)`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add ui/src/components/testDecorations.ts ui/src/components/CodeEditor.tsx ui/src/components/EditorPane.tsx ui/src/App.tsx ui/src/keymap.ts ui/src/components/KeymapDialog.tsx ui/src/components/testDecorations.test.ts ui/src/components/CodeEditor.test.tsx ui/src/App.test.tsx ui/src/styles.css
git commit -m "feat: add test gutter markers and commands"
```

## Task 9: Approval-gated agent test access

**Files:**
- Modify: `crates/engine/src/agent.rs`
- Modify: `ui/src/types.ts`, `ui/src/components/AgentPanel.tsx`, `ui/src/styles.css`
- Test: `crates/engine/tests/agent.rs`, `crates/engine/src/agent.rs` unit tests, `ui/src/components/AgentPanel.test.tsx`

**Interfaces:**
- Add Agent tools: `list_tests` (read-only view of current catalog; if discovery would execute project tooling and no catalog exists, request the existing per-call approval before discovering), `run_tests` (always mutating/approval-gated; arguments provider/root/profile/scope; awaits bounded completion and returns structured pass/fail/results plus evidence action id), and `get_test_results` (read-only bounded results by run id/latest).
- `run_tests` uses the Engine Test Service, never directly `run_command`; its approval details name provider/root/profile/scope and the command program/args. Denied, cancelled, failed-to-start and compile errors are reported truthfully; requested tests are not silently skipped. Tool outcomes are bounded and include failing test names/messages/output excerpts. Update `AGENT_TOOLS` count and the system prompt's test guidance to prefer `run_tests`; keep the existing run_command approval behavior.
- Approval events use structured `runTests`/`discoverTests` details: preview/label/provider/root/profile/scope, every command's exact program/args/cwd/envKeys, preview expiry, discovery providers/roots with availability, root-provider mapping and tooling flags, and the discovery notice. `AgentPanel` renders every field in a typed `TestApprovalDetails` before the raw-JSON fallback; environment values are never shown.

- [x] **Step 1: Write failing agent tests**

Script a model tool call for each tool. Assert:
- `run_tests` blocks on the existing approval UI; denied means no process starts; approved starts a run and returns its real status/action id;
- a compile failure returns failure, not an empty pass; a cancelled run reports cancelled; no tests are skipped to make a suite pass;
- the test run does not require/create an active preview session;
- `list_tests` without a catalog requests approval before running discovery; `get_test_results` reads only bounded results;
- unavailable provider/tool and missing project paths return clear tool errors; the tools do not bypass project path guards.
- In `ui/src/components/AgentPanel.test.tsx`, script `runTests`/`discoverTests` approvals and assert every field and command, env-key-only display, scope ids, expiry, Approve/Deny wiring, the unknown-kind JSON fallback and axe.
Run: `cargo test -p engine --test agent` and `cargo test -p engine --lib agent::tests`.
Expected: FAIL.

- [x] **Step 2: Implement the tools and approvals**

Add the three `AgentToolSpec` entries (12 total), handler dispatch, argument validation, approval request for `run_tests` and discovery, Engine service calls, result/action formatting, and prompt updates. Reuse the existing `agent_request_approval` and cancellation path. Do not add any approval-bypass or direct command path. Bound returned output.

- [x] **Step 3: Run agent tests**

Run: `cargo test -p engine --test agent`, `cargo test -p engine --lib agent::tests`, `(cd ui && npx vitest run src/components/AgentPanel.test.tsx)` and `(cd ui && npm exec tsc -- -b)`.
Expected: PASS.

- [x] **Step 4: Commit**

```bash
git add crates/engine/src/agent.rs crates/engine/tests/agent.rs ui/src/types.ts ui/src/components/AgentPanel.tsx ui/src/components/AgentPanel.test.tsx ui/src/styles.css docs/superpowers/plans/2026-12-21-test-explorer.md
git commit -m "feat: expose approval-gated test tools to the agent"
```

## Task 10: Verification, live checks, docs and package evidence

**Files:**
- Modify: `README.md`, phase-2B/phase-2 status records, `docs/release/2026-12-21-test-explorer.md` (new), `docs/research/2026-12-21-test-explorer-live-check.md` (new), `docs/release/third-party-notices.md`, `docs/release/sbom/`, the candidate package manifests, and the spec/plan/addendum records.
- No new product behavior except fixes for review findings.

- [x] **Step 1: Run the complete gates**

Run in order:
1. `cargo fmt --all -- --check`
2. `cargo test --workspace`
3. `cargo clippy --workspace --all-targets -- -D warnings`
4. `(cd ui && npm exec tsc -- -b)`
5. `npm --prefix ui test -- --run`
6. `npm --prefix ui run lint`
7. `npm --prefix ui run build`

Record exact counts and all warnings; do not claim skipped tests as passes.

- [x] **Step 2: Run provider and real-window live checks**

Use isolated project/data copies. Verify a project with Vitest and a project with Cargo tests (plus a configured CTRF report example) discover tests, show root/file/suite/test tree, gutter markers at known lines, run a selected test and all tests, stop/cancel, rerun failed, watch a file change, show a failure with source navigation, and optionally run coverage when installed. Run one check while a preview session is active and prove the preview stays healthy and the test run does not become a session action/node. Verify a compile error path and an approval-denied Agent run. Capture screenshots/logs and unsupported-tool limitations; missing shells/tools are explicit skips.

- [x] **Step 3: Package and inspect evidence**

Build the package through the established path, refresh SBOM/notices for any new dependency, verify hashes/installed launch, and record unsigned/not-published status. Do not sign/publish/push.

- [x] **Step 4: Write docs and release record**

Document Test Explorer use, provider support/limitations, CTRF config, watch/coverage semantics, no Debug/DAP, no active-session requirement, project-switch cleanup, in-memory results vs Action evidence, and the Agent approval contract. Record phase-2B status separately and do not claim the program is complete. Link the spec/plan/live-check.

- [x] **Step 5: Commit**

```bash
git add README.md docs/release/2026-12-21-test-explorer.md docs/release/third-party-notices.md docs/release/sbom docs/research/2026-12-21-test-explorer-live-check.md docs/research/screenshots docs/superpowers/notes/2026-12-21-test-explorer docs/superpowers/specs/2026-12-21-test-explorer-design.md docs/superpowers/specs/2026-12-21-terminal-workspace-design.md docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md docs/superpowers/plans/2026-12-21-test-explorer.md docs/release/2026-12-21-terminal-workspace.md
git commit -m "docs: record Test Explorer verification"
```
