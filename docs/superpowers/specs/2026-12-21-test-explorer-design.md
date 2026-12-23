# Editor-style Test Explorer — phase 2B design

Date: 2026-12-21. Status: design approved by the user; implementation delivered
on branch `build/engine-0.1` for phase 2B, with the final Task 10 package and
verification recorded in the [Test Explorer release record](../../release/2026-12-21-test-explorer.md)
and [live check](../../research/2026-12-21-test-explorer-live-check.md). Final
scoped reviews A and C accepted `d5169ba`; final review B accepted `4e54f35`;
final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs
(`3909413`), and final 2B sign-off is recorded; phase 2B is closed. The previous
blocking selected/rerun-scope finding was fixed by `4e54f35` and live-verified;
the previous `b7dc3e5` package is history. The package remains `9b67661`,
unsigned and not published; phases 3–9 and phase 10 remain pending. Implementation plan:
[Test Explorer plan](../plans/2026-12-21-test-explorer.md). This is phase 2B of the
[Elucid workspace program](2026-12-21-elucid-workspace-program-design.md), in
the existing `build/engine-0.1` worktree. It consumes the bottom panel and
shared editor shell defined by the
[phase 2A terminal workspace](2026-12-21-terminal-workspace-design.md).

The user's explicit direction is that tests must work the way established
editors present them. A terminal button that runs a test command is not the
product target. The product target is a native Test Explorer with a tree,
editor gutter markers, profile-driven runs, failure output and source
navigation.

## Purpose and success criteria

A user opens a project with tests and gets:

- a **Test Explorer** view listing tests by root, file, suite and test;
- **gutter markers** at test definitions, with status and run actions;
- **Run, Watch and Coverage profiles** where the provider supports them;
- a **Test Results / Output** bottom panel with live status, failure
  details, source links and bounded output;
- tests that run **without an active preview/run session**, and that do not
  disturb a running preview session or its nodes;
- provider support for **Vitest**, **Cargo**, and a **generic CTRF command**
  fallback, with a normalized provider contract for Jest, Playwright, pytest
  and others later;
- structured test access for the agent through the existing approval policy;
- each run recorded as a project-linked command Action/evidence.

Phase 2B deliberately does not ship a debugger. The profile type and provider
capability exist, but Debug is offered only when a provider has a configured
DAP debug adapter; no DAP implementation is part of this phase.

## Editor and industry references

The UX follows the patterns documented in the approved
[program research record](../../research/2026-12-21-elucid-workspace-program-research.md):

- **VS Code Testing API:** a test controller/provider publishes a `TestItem`
  tree; profiles describe Run, Debug and Coverage kinds; the Test Explorer,
  editor decorations, run commands and result output all reflect provider
  results.
- **JetBrains:** test icons at definitions show pass/fail state, tests can be
  run from the gutter, and the test-results tool window shows a tree, output,
  durations and rerun-failed.
- **neotest:** adapters provide discovery/build/command/result parsing;
  consumers provide summary, watch, output and navigation.
- **Zed:** syntax queries and tasks provide go-to-test/test-run actions.
- **Vitest:** native CLI has `vitest list`, built-in JSON/TAP/JUnit/verbose
  reporters, multiple simultaneous reporters and coverage options. The
  installed Engine UI uses Vitest 5.1.2. `vitest list --json` with location
  data is the preferred discovery path; it is not a reason to embed the Vitest
  web UI.
- **CTRF:** Common Test Report Format 0.3 is an MIT JSON report with a clear
  tool/summary/tests shape. It is the cross-framework fallback and
  interchange format, not the UI's only model.
- **Cargo:** `cargo test -- --list` gives target/test names and compiles the
  tests; `cargo nextest` offers machine-readable list/run output when the user
  has installed it. The initial Cargo provider uses the installed toolchain
  and never auto-installs nextest.

## Non-goals

- Debugger/DAP implementation in phase 2B. The Debug profile is a reserved
  capability; it appears only when a compatible adapter is configured.
- Embedded Vitest UI, or any web test UI as the primary surface.
- Per-line coverage decoration or a coverage report browser. Coverage is a
  summary in this phase; line coverage is a later editor feature.
- Test generation, automatic test fixing, test impact analysis, retries/flaky
  detection, sharding, or test authoring UI.
- Jest, Playwright and pytest providers in this phase. The provider contract
  and CTRF adapter must let them be added without rewriting the UI.
- Session daemon, remote access or test execution after window close.
- Persisting full per-test results/history across an app restart. The runs
  remain project Actions as evidence; the Test Results panel is an app-session
  view.
- Windows-specific test tooling assumptions; provider commands are resolved
  from the project/toolchain and reported unavailable when absent.

## Current code seams

- `ui/src/components/EditorPane.tsx` owns the Explorer sidebar, editor tabs,
  CodeMirror surface and the phase-2A bottom panel. The Test Explorer belongs
  in that sidebar; the Test Results tab belongs in the shared bottom panel.
- `ui/src/components/CodeEditor.tsx` uses CodeMirror 6. Gutter/inline test
  markers will be a CodeMirror extension driven by the test catalog and
  result/status state.
- At design time no test subsystem existed. Tests are not a first-class
  source of Actions; the engine currently records interactive terminal commands
  (`run_terminal_command`) and run-session nodes, and has an Agent
  `run_command` path requiring approval. The Test Service must be a separate
  project-scoped execution path: no active preview session required, no
  session-node registration, and no effect on the active Story.
- `crates/launch` has process-group supervision primitives used by the run
  supervisor and Agent command path. Test runs need a streaming variant with
  process-group cancellation, not the readiness/session-node supervisor.
- The Action store is project-linked (`actions.project_root`) and the
  `list_actions` command returns the active project's actions. A test run
  Action needs an explicit project root because it has no `run_sessions` row;
  the store's current `insert_action` derives the root only from
  `run_sessions`.
- The phase-2A bottom panel and explorer view switch are the frontend
  integration points. The Test Workspace belongs at the EditorPane level so
  the sidebar, CodeMirror markers and Test Results tab share one state
  manager while the Editor tab is mounted.

## Architecture

```
Tauri UI
  TestWorkspace (sidebar tree + Test Results + gutter bridge)
       │  TestClient / Tauri channel
       ▼
Engine TestService (project-scoped, in-process for phase 2B)
  ├─ ProviderRegistry: Vitest, Cargo, Generic CTRF command
  ├─ Discovery/result parsers and TestRun/Watch coordinator
  ├─ streaming process supervisor (process groups, cancellation, bounded output)
  └─ project Action/evidence writer
       │
       ├─ project root / package roots / watchers
       ├─ installed Vitest · Cargo/nextest · configured CTRF commands
       └─ Action/step/raw-evidence store
```

The UI never constructs or parses provider-specific commands. Providers live
behind the Engine and expose only normalized catalog, profile, run and result
events. The UI can add a provider only by adding a backend adapter (and a
small descriptor), not by adding provider-specific logic to the tree, gutter
or result views.

The Test Service is in-process and project-scoped in phase 2B. It is not tied
to the active run session and it is not remote. The phase 6 daemon may later
host the service; the design keeps a transport boundary through `TestClient`
and the Engine service rather than leaking Tauri calls into the UI.

## Provider contract

The Testing crate (`engine-testing`, new `crates/testing`) defines provider
adapters, normalized types and parsers. The Engine owns lifecycle,
project/session integration and evidence.

Each provider has:

- a stable id, display label, language/tool family;
- one or more **test roots** (the project root, or detected package/workspace
  roots; bounded discovery excludes `node_modules`, `target`, `.git` and
  generated output);
- a discovery method returning `TestItem`s with stable ids, parent/child
  relationships, labels and, when available, project-relative file/line/column
  locations;
- profile capabilities (Run, Watch, Coverage, Debug);
- a run planner producing an exact `program + args + cwd` command for a
  selected scope/profile;
- a report parser producing normalized results and summary;
- an optional command capability for discovery if the framework cannot be
  enumerated from source.

The normalized model is:

- **TestCatalog**: provider/root metadata plus a tree of test items. Item kinds
  are provider/root/file/suite/test; suites/files may be runnable. Locations
  are optional but required for gutter markers.
- **TestRunRequest**: provider id, test root, profile id, and a scope
  (provider/all, root/project, file, suite, test ids, rerun-failed set).
- **TestRun**: run id, provider/root/profile/scope, command label, state,
  timestamps, selected/queued counts, summary, output, coverage summary, error.
- **TestResult**: item id, parent/suite ids, status, duration, failure message,
  optional expected/actual diff fields, source location, captured output.
- **TestRunEvent**: started, item-queued/started/result, suite status, output
  chunk, coverage, finished. Events carry a monotonic run sequence so stale
  completions never overwrite a newer run's item status.
- **TestProfile**: id, label, kind (`run`, `watch`, `coverage`, `debug`),
  supported flag and reason.
- **CTRF conversion**: `TestReport`/normalized results map to and from CTRF
  0.3 (tool, summary, tests) with app extras for source locations and
  hierarchy.

Test ids must survive rediscovery and result/report reloads. Use provider id +
root + project-relative test file/target + full test name; do not use array
indexes or display order. Dynamic test names that appear only in a report are
merged into the catalog.

## Built-in providers

### Vitest

- Detection: a project/package root with a Vitest config or a `vitest`
  devDependency and an installed local Vitest binary. No auto-install and no
  network package resolution.
- Discovery: use the installed Vitest's `list --json` with
  `--includeTaskLocation` from the package root. Vitest 5 returns objects with
  name, file and `location.line/column`; the implementation uses that data.
  Older versions that do not support the command get a bounded source-scan
  fallback and a visible "locations unavailable" state. The shipped state is a
  conservative UI-derived note naming the affected provider/root when a
  non-empty root has no located test/suite items (no new model field; see the
  accepted-decisions addendum §3); it never replaces "No tests" and never
  invents a location or marker. This and the Cargo file-scope fallback were
  finalized by the C I-1/C I-2 fixes and the controller option-(b) ruling
  recorded in the addendum §3.6/§8.
- Execution: `vitest run` with local binary/package-manager resolution; never
  `npx` auto-download. The run command emits a machine-readable result file
  (Vitest JSON reporter) and a streaming TAP reporter, with an exact file plus fully anchored name-filter (`-t`) item scope; line and
  column are navigation/gutter metadata only because Vitest has no line filter.
  Do not pass `--update`/snapshot update flags.
- Report parsing: Vitest JSON mapped to `TestResult`; TAP parsed live for
  per-test status; failure messages and stack/source locations retained;
  coverage summary parsed from the provider's coverage output when coverage
  is enabled.
- Roots: discover the project's root Vitest package and nested Vitest package
  roots with their own config/dependency; run each with its own cwd. The
  Engine's own `ui/` Vitest project and a root-level Next.js project must both
  work.

### Cargo

- Detection: `Cargo.toml` and an installed `cargo`. Workspace packages are
  enumerated from Cargo metadata/workspace files. `cargo-nextest` is optional
  and used only if already installed.
- Discovery: `cargo test --workspace --no-run`/`-- --list` (or nextest's
  machine-readable list) to obtain target and test names. A bounded source
  scan locates test functions (`#[test]`, and common async/test attributes) in
  Rust files so the tree can attach file/line where determinable. Tests whose
  source location cannot be resolved remain in the tree under their target
  and have no gutter marker.
- Execution: `cargo test` (or `cargo nextest run` when present) with exact
  package/target/name filters. Build output is preserved for compile/runner
  failures; a failed build must not manufacture a passing test result.
- Report parsing: Cargo's live `test ... ok/FAILED/ignored` lines and summary
  lines; nextest JSON when available. Map pass/fail/ignored and capture failure
  output and source hints.
- The initial Cargo provider must work without nextest being installed; nextest
  is an optimization, not a prerequisite.

### Generic CTRF command (fallback)

Projects without a built-in provider can opt in with a read-only project file
`.engine/tests.json` (the Engine never creates or modifies it). The planned
version-1 shape is:

```json
{
  "version": 1,
  "commands": [
    {
      "id": "browser",
      "label": "Browser tests",
      "program": "npm",
      "args": ["run", "test:e2e"],
      "cwd": ".",
      "report": { "format": "ctrf", "path": ".engine/test-reports/browser.json" }
    }
  ]
}
```

- The config is parsed with strict validation: unique ids, exact argv arrays,
  a project-relative cwd and a report path inside the project root. No shell
  interpolation or path traversal.
- The command is run as a normal test run. Its report is read after the
  process completes; a missing, invalid or stale (older than the run start)
  report is a run error, not a pass. Existing project files are not deleted
  by the Engine.
- Discovery can show commands without a report and can populate items from a
  valid existing report; after a run, CTRF tests populate the tree. Optional
  CTRF `filePath`/line extras supply locations.
- The command provider exposes Run and Watch; Coverage is exposed only if the
  config declares a coverage report, otherwise unavailable. Debug is not
  available.

Provider detection must be cheap and offline. The UI shows available providers
and reasons when a provider/tool is unavailable. A project with no supported
provider gets a helpful empty state pointing at the provider contract and
`.engine/tests.json`.

## Test Service and process model

- The Test Service lives in the Engine and is project-scoped. It requires an
  open project but **not** an active run/preview session. Starting a test must
  not create a run session, preview node or Story action belonging to the
  active session.
- The service spawns each provider command in its own process group with the
  project/package cwd and inherited user environment. It must not inject the
  active run session's `ENGINE_SESSION_ID`, preview/OTLP endpoint or extra
  session env. It must not pass user input through a shell.
- A streaming process supervisor provides stdout/stderr chunks, exit status,
  cancellation (terminate the process group, then an explicit kill path after
  a short grace period) and cleanup on project switch/app teardown. It reuses
  the existing process-group safety patterns; it does not use the run-session
  readiness/node registry.
- Output and failure messages are bounded (for example, an 8 MiB tail per run
  and 512 KiB per test failure, with an explicit truncation marker). Old runs
  are retained in memory up to a bounded recent-run window (for example 20)
  and their Actions remain in the evidence store subject to its retention.
- `TestRun` ids and test item ids are stable within a project run. The service
  reports run start sequence so the UI can implement latest-started ownership
  of item status.
- Discovery is user-visible and lazy: opening Tests starts discovery if the
  catalog is absent, and Refresh forces it. A tests-view state shows
  discovering/progress/errors. Test files saved while the view is open can
  trigger a debounced rediscovery; it must not start a test run. Discovery
  commands still execute project tooling and must never be presented as
  already-completed tests.
- File watching for Watch profiles uses the project's file events with
  generated/dependency exclusions. When dependency information is available
  from the index, a watch scope reruns for changes in its test and dependency
  files; otherwise any relevant source change in the project triggers the
  watch scope. Watch runs are coalesced/debounced and do not overlap
  themselves; multiple providers can run independently. A watch subscription
  is stopped explicitly or by project teardown.
- Multiple test runs may be active. The UI's item status is owned by the most
  recently started run containing the item. Older runs still appear in their
  own run record/output/evidence and never overwrite a newer item's status.
- Project switch/app teardown cancels active runs and watches and clears the
  in-memory catalog/results. No test process is left behind. Like the terminal,
  this is an in-process lifetime until the session daemon work; tests are not
  claimed to survive a window close.

## Profiles, watch and coverage

- **Run** is the default. Run All, Run File, Run Selected and Rerun Failed map
  to exact provider scopes.
- **Watch** is an Engine-managed subscription that starts the scope again on
  matching project changes. It starts with an initial run, has a visible
  watching state, and is stopped explicitly. It is provider-independent;
  framework-native watch mode is not required (and is not used through a
  non-interactive fallback).
- **Coverage** is shown only when the provider reports coverage support and
  the required installed tool/package exists. Vitest uses its installed
  coverage provider and a summary reporter; Cargo uses an installed
  `cargo-llvm-cov`/nextest coverage capability when present. The result panel
  shows a bounded summary (statements/lines/branches/functions) and the run
  still reports test pass/fail. Per-line coverage is a later feature.
- **Debug** is a capability-gated profile type. Phase 2B ships no debug
  adapter and therefore no Debug action. A provider must not fake Debug by
  running a normal test with a debugger URL; a later DAP integration is a
  separate spec.
- The tree profiles and the gutter run menu use the same provider capability
  data. Unsupported profiles are either omitted or explained, never silently
  substituted.

## Evidence and project Actions

- Each test run is recorded as a project-linked `ActionKind::Command` with a
  synthetic test-session id (not a `run_sessions` row), the project root set
  explicitly, a generated trace id, and one `Process` step containing the
  command, exit status, duration and bounded test summary/output.
- The Action is inserted/ended through a new store API that sets project root
  explicitly; no test run is placed into the run-session table or active
  session registry. Its label identifies the provider/profile/scope (for
  example `Tests: Vitest · ui/src/args.test.ts`). The project action list and
  Story can therefore show it as evidence without pretending it is a preview
  session.
- The normalized report in raw evidence is bounded by the existing evidence
  limits and redaction rules. The Test Explorer's in-memory results are the
  interactive surface; the Action is the durable record. The full result panel
  is not rehydrated from an Action in phase 2B.
- A test run failure (compile error, bad command, unsupported report, timeout/
  cancel) still records its failed Action and never reports a passing result.

## UI

### Test Explorer view

- The Editor sidebar gets a view switch with **Explorer** and **Tests**
  (activity-style buttons at the top of the sidebar; the phase-2A sidebar and
  terminal panel remain intact). Switching away from Tests does not unmount
  test state; the test workspace is mounted at EditorPane level.
- The Tests view header has Run All, Rerun Failed, Stop, Refresh, provider
  filter and a name/status filter. The Run action uses the selected profile.
- The tree is provider/root → file → suite → test, omitting trivial levels
  when only one provider/root exists. It shows pass/fail/skipped/running/
  queued/not-run status, duration, counts, collapse/expand and source
  location (when known). It uses a keyboard-accessible tree pattern with
  selection and Enter to run/open. Large trees lazily render expanded
  branches.
- Selection is shared with the Test Results panel and the editor: selecting a
  test can reveal its file/line in the editor; clicking a failure opens the
  failing source location when the provider gives one.
- The tree exposes per-scope Run/Watch/Coverage actions through the provider
  profiles. The provider/test filters do not change actual test selection.
- Test discovery is lazy when Tests is first opened; Refresh forces it. The
  view shows discovery errors and provider/tool availability rather than an
  empty tree that looks like no tests.

### Test Results / Output

- Add a **Test Results** tab to the shared phase-2A bottom panel. It opens
  automatically when a run starts (from the tree or gutter) and shows the
  selected/latest run, its profile, scope, state, elapsed time and counts.
- The panel shows failure message, stack, expected/actual text or diff when the
  provider supplies parseable expected/actual data, stdout/stderr, failures
  with source links, and bounded raw output. Running output streams as it
  arrives. Cancelled/compile-error runs are clearly marked, not shown as
  all-pass.
- Recent runs retained by the service are selectable; the run selector is
  bounded and in-memory. Coverage runs add the summary section. The panel can
  be hidden without stopping a run.
- Output uses a readable monospace surface with ANSI handling consistent with
  the terminal; long output is tailed/truncated with a clear marker. Test
  result messages never inject HTML.

### Gutter and inline markers

- A CodeMirror extension renders a test gutter marker at known test/suite
  definitions: a play/run action when idle, a spinner while running, and
  pass/fail/skip status after a run. Activating the gutter action runs the
  default profile for that test; the action menu exposes the supported
  Run/Watch/Coverage profiles (and Debug only if a future adapter exists).
- The gutter marker knows the provider/test item id and the current status;
  it is keyboard reachable through the editor command/menu and does not rely
  on hover alone. The editor context menu and command palette provide “Run
  test at cursor” / “Run tests in file” when the cursor/path identifies a
  test. (Command-palette wiring is part of the phase-2B plan; the tree and
  gutter remain primary.)
- Failed test lines get a visible inline/failure decoration and a click target
  for the failure detail; passed/skipped state is represented without
  claiming a test ran that has not. Markers do not move when the file changes
  until the catalog is refreshed.
- The gutter and inline markers are a test-specific CodeMirror extension, not
  an LSP integration. The phase-4 editor work may share the decoration
  machinery.

## Agent access

- The Test Service exposes structured test catalog, run and result access to
  the Agent. The phase-2B agent tools are planned as:
  - `list_tests` — provider/root/catalog summary; uses the current catalog or
    runs discovery lazily. If discovery executes project tooling, it obeys the
    same approval policy as command execution.
  - `run_tests` — runs a selected scope/profile through the Test Service and
    is approval-gated for every call (the user sees the provider command and
    scope); it never bypasses the existing per-call approval path.
  - `get_test_results` — returns bounded structured results/failures for a
    run id or the latest run, with source locations and output excerpts.
- The Agent must not claim a requested test ran if the run was canceled,
  denied or failed to start. Test failures are context for fixes; the Agent
  does not silently skip tests to make a suite pass.
- UI-initiated runs are user actions and do not need a second confirmation;
  Agent-initiated runs use the existing approval UI. Both paths use the same
  service and evidence recording.

## Security and safety

- Test commands execute untrusted/project code. The UI Run action is explicit;
  no tests are started automatically by opening a project, and discovery is
  lazy/user-visible.
- Provider command argv is constructed by the Engine; program/args/cwd are not
  interpolated through a shell. Generic CTRF config is validated and confined
  to the project; report paths are canonical project paths. Existing project
  files are not deleted or overwritten by the service.
- Inherit the user's test environment but not the active run session's secret/
  OTLP environment. Test output is bounded and persisted evidence uses the
  existing redaction rules. The UI never renders provider output as HTML.
- Cancel/project-switch/app-close cleans up child process groups. A failed
  kill is reported; it is not treated as success.
- The provider registry does not auto-install runners or fetch reports. The
  test tools obey the Agent's approval policy and project path guards.
- Tests do not change snapshots. The Vitest provider must not pass update
  flags; tests that intentionally write files are the project's own behavior.

## Persistence and settings

- Test catalog, run results and UI selection live in memory for the current
  app session; project Actions are the durable evidence. A restart
  rediscovers tests and has no fabricated previous run statuses.
- Expanded tree/filter/preferred profile and the Test Results panel layout may
  be stored as UI preferences; no test result is persisted there.
- Provider availability and reason are derived from installed project tools.
  The generic CTRF config is project data and remains user-authored.
- No external provider settings screen is required; the Tests view and
  `.engine/tests.json` are the phase-2B surfaces. A complete editor settings
  area belongs to the phase-4 editor work.

## Dependencies and licensing

- No test framework is bundled or installed by Elucid. Vitest (MIT), Cargo
  (MIT/Apache-2.0), optionally cargo-nextest (MIT/Apache-2.0) and the
  project's other test tools remain user/project dependencies. CTRF is an MIT
  report format/specification (0.3.0).
- The new testing crate uses workspace primitives where possible. Any new Rust
  or JavaScript dependency needed by the test service/UI requires the normal
  licence review, notices and SBOM refresh; no new network service or remote
  runner is added.
- The terminal phase's xterm search/link add-ons are MIT and are accounted for
  in that phase's package review.

## Accessibility

- The tree has `tree`, `treeitem`, expanded/selected state, keyboard
  navigation and accessible status/duration/count labels.
- Buttons have explicit names (Run, Stop, Rerun failed, Refresh, provider/
  profile), and run start/finish/cancel are announced without being noisy.
- The Test Results panel is keyboard reachable; failure output is selectable
  and source links are real buttons/links with visible labels. Gutter actions
  have a keyboard path through the editor menu/command.
- Status is not conveyed by color alone, and the new surfaces pass axe checks
  in dark, light and contrast themes.

## Testing and live checks

- Provider parser tests using captured Vitest list/JSON/TAP, Cargo libtest/
  nextest and CTRF fixtures: statuses, names, locations, failures, compile
  errors, skips, summaries and truncation.
- Test Service tests: discovery, command construction, process streaming,
  cancel kills the process group, project-switch cleanup, no session creation,
  latest-started status ownership, watch debounce/coalescing, bounded output
  and action/evidence recording.
- Real provider tests against a small Vitest fixture and a Cargo fixture; the
  Engine repo's own UI tests and Rust tests are live-check targets. Missing
  tools are skipped explicitly, not falsely passed.
- UI tests: Tests/Explorer switch, tree grouping and filters, Run All/Selected/
  Rerun Failed/Stop, profile availability, result panel failures/diffs/output,
  source navigation, gutter markers and keyboard actions, watch/coverage
  states, provider/discovery errors and project-switch cleanup.
- Agent tests with a scripted provider: approval denied/approved, structured
  result tool, no false pass on a failed run.
- A live window check on the user's Next.js project or the Engine project:
  discover tests, run a selected Vitest suite and Cargo fixture, see status
  in the tree/gutter/results, click a failure, rerun failed, stop a run, and
  verify a preview session is unnecessary/unaffected. Screenshots/evidence.
- Package/SBOM/notices update for any new dependencies; no regression of the
  phase-1 package and the phase-2A terminal behavior.

## Out of scope

- DAP/Debug integration (reserved profile type only), embedded Vitest UI,
  per-line coverage, test impact analysis, retries/sharding, test generation/
  fixing, Jest/Playwright/pytest implementations in this phase, remote/daemon,
  and test history beyond project Actions and the bounded in-memory run list.
- Editing test files through the test panel; the editor remains the editor.

## Acceptance summary

A project with Vitest, Cargo or configured CTRF tests can open Tests, see a
source-linked tree and gutter markers, run/watch/coverage from the provider
profiles, and inspect failures, output and coverage without starting a preview
session. Each run is a project Action/evidence, all processes are cancellable
and cleaned up, and the agent can inspect/run tests only through the normal
approval policy. Debug is not faked; the profile appears only when an adapter
exists in a later phase.

## Sources

- [VS Code Testing API](https://code.visualstudio.com/api/extension-guides/testing)
- [Vitest CLI](https://vitest.dev/guide/cli), [reporters](https://vitest.dev/guide/reporters)
  and [coverage](https://vitest.dev/guide/coverage).
- [cargo-nextest listing](https://nexte.st/docs/listing/) and
  [machine-readable output](https://nexte.st/docs/machine-readable/).
- [Common Test Report Format](https://ctrf.io/) (spec 0.3.0).
- [neotest](https://github.com/nvim-neotest/neotest), [Zed tasks](https://zed.dev/blog/zed-decoded-tasks)
  and JetBrains' test-runner documentation, as summarized in the
  [program research record](../../research/2026-12-21-elucid-workspace-program-research.md).
