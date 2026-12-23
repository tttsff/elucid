# Phase 2B Task 10 — isolated live-check fixtures

Preparation date: 2026-12-22.

This is the durable repository copy of the Task 10 fixture set (2026-12-23),
committed under `docs/superpowers/notes/2026-12-21-test-explorer/` for review and
reproducibility. It contains no Elucid product code. At preparation time
(2026-12-22) it had not been opened in the app; the final Task 10 live checks
used the prepared host copy at `/home/elam/tmp/elucid-livechecks/` staged inside
a fresh disposable Ubuntu 24.04.5 rootfs with the phase-2A X11 wrappers. This
committed copy excludes the ~44 MB `node_modules` tree; its 598 files are listed
in `vendor/vitest/node_modules.sha256` (relative to `vendor/vitest/node_modules`)
and the tree can be recreated offline from the committed lockfile with Node
24.24.0 and the local npm cache. The two final live-check fixtures
`t10-cargo-unlocated` and `t10-cargo-overlap` are included (C I-1/C I-2 and the
overlapping-root fix). Nothing in the original preparation set was written into
the repository; this committed copy is evidence, not a disposable run stage.

## Layout

```text
fixtures/
  t10-vitest/                    primary Vitest + preview fixture
  t10-vitest-slow/               8 s cancellation/watch probe
  t10-vitest-collector-error/    missing-module collection error
  t10-vitest-missing/            same Vitest project, no local binary
  t10-cargo/                     std-only lib + bin + integration crate
  t10-cargo-compile-error/       type error at discovery
  t10-cargo-empty/               lib + bin + integration, zero tests
  t10-cargo-slow/                8 s cancellation probe
  t10-ctrf/                      three CTRF commands (mixed/pass/coverage)
  t10-ctrf-errors/               invalid/stale/missing/empty/nonzero/missing-tool canaries
  t10-ctrf-approval/             marker-writing fake test command for approval checks
  t10-cargo-unlocated/           macro-only Cargo test (locations-unavailable + file fallback)
  t10-cargo-overlap/             Cargo workspace root + member (overlapping roots)
harness/
  preflight.sh                   read-only tool inventory; installs/starts nothing
  stage-fixtures.sh              copy fixtures + vendor into a fresh stage root
  verify-fixtures.sh             fixture-only self-check; never opens the app
  agent_stub.py                  scripted OpenAI-compatible SSE endpoint
  agent-tool-args-*.json         run_tests arguments for the stub
vendor/vitest/
  package.json                   provenance for the fixture-local Vitest 5.1.2
  package-lock.json
  node_modules.sha256            598-file manifest of the excluded node_modules tree
  node_modules/                  one shared, ~44 MB Vitest 5.1.2 tree (not committed)
README.md
```

The fixture-local Vitest tree is shared. The Vitest fixtures contain:

```text
node_modules -> ../../vendor/vitest/node_modules
```

The two path components matter: the staged layout must be
`<stage-root>/projects/<fixture>` next to
`<stage-root>/vendor/vitest/node_modules`. Node resolves symlinks to their real
path and needs the real module directory to be named `node_modules`; a shared
directory named `vendor/vitest-node_modules` does not work as a `node_modules`
symlink target (Vitest then cannot resolve `std-env` and other dependencies).
The harness scripts use the working layout.

The vendor was installed offline with Node 24.24.0 and the existing local npm
cache. Do not replace it with a network install during a live check.

## Isolation rules

- **Copy per run; never use live data.** The source fixtures are read-only
  reference copies. Stage a fresh copy for each app data instance or scenario.
  Never open the live project or the live Engine data directory in the check
  app; nothing in this set reads or writes either.
- **Do not bind this directory from the host into the rootfs.** The 2A harness
  found host binds rendered WebKit blank in this environment. Copy the staged
  tree inside the disposable rootfs.
- **Do not run the source fixtures directly.** Cargo `target/`, Vite caches, and
  CTRF reports would accumulate in the source tree. Running the self-check
  copies everything into a temporary work directory first.
- **The CTRF config is intentionally read-only.** Every `.engine/tests.json` in
  the CTRF fixtures is mode 0444. The Engine and the fixture commands must not
  modify it. Keep a before/after hash and stat as evidence. Only the fixture's
  own commands write under `.engine/test-reports/`.
- **Preserve the stale report.** In `t10-ctrf-errors`, the pre-existing
  `.engine/test-reports/stale.json` is a valid all-pass report with a fixed
  2024-01-01 timestamp and mtime. The `stale-report` command exits 0 without
  touching it. Do not regenerate it for the stale case.
- **Use fresh copies for the error canaries.** CTRF discovery reads an existing
  report when one is present. After the invalid or empty canary has run, a reused
  copy has a malformed or zero-test report that will be seen by discovery. Run
  each `t10-ctrf-errors` canary in a fresh project copy (or reset the copy) so the
  previous report does not change the next case's discovery state.
- **No network.** The crates have no dependencies; the CTRF scripts use the
  Python standard library; the preview server and agent stub bind loopback. Do
  not install provider tools during a check.
- **Use exact PIDs/PGIDs for process checks.** Do not use broad `pkill` patterns.
  Unique fixture names (`t10-fixture`, `t10-cargo-slow`, `t10-vitest`, and the
  `T10_LONGRUN` test name) help identify only harness processes.
- The agent stub logs request bodies when asked, but never request headers.
  Treat captured conversation bodies as evidence that may contain the prompts
  typed into the disposable app; there are no API keys or tokens in this set.

## Tool prerequisites

| Need | Used for | State in the preparation environment |
| --- | --- | --- |
| Cargo / rustc 1.100.1 | Cargo fixture discovery and runs | Present |
| Node 24.24.0 (pinned) | Vitest, UI/package gates, clean rootfs | Present; the default host `node` may be a different version, so use the pinned Node 24 |
| Python 3 (stdlib) | CTRF fixture commands, agent stub | Present |
| Vitest 5.1.2 | Local fixture binary | Included in `vendor/vitest/node_modules` |
| Xvfb, openbox, xdotool | Task 10 X11 UI harness | **Missing on the host PATH**; per the plan these are available inside the existing phase-2A clean rootfs. That rootfs was not copied or verified here. |
| ImageMagick `import` | Screenshot capture | Present on the host |
| `bwrap` | Disposable rootfs isolation | Present on the host |
| `sqlite3` | Action/run-session evidence | Present on the host |
| `cargo-nextest` | Optional Cargo discovery/run branch | **Missing**; the Cargo provider works without it. Do not install. |
| `cargo-llvm-cov` | Cargo coverage | **Missing**; Cargo coverage is unavailable. Do not install. |
| `@vitest/coverage-v8` or `@vitest/coverage-istanbul` | Vitest coverage | **Missing** from the vendor tree; Vitest coverage is unavailable. Do not install. |
| Fresh disposable rootfs, X11 wrappers, Cargo-enabled wrapper, new package | Full Task 10 live UI and package check | **Not prepared here**; these are execution-phase prerequisites. |

The host `node` used for the self-check can be overridden with `NODE_BIN` (see
below). The truthfulness of missing provider branches still belongs in the
live-check evidence: if nextest or coverage tools are absent, record the exact
unavailable reason; never call a skipped branch a pass.

## Setup and use

Run commands from this directory. Use a fresh stage root per run.

```sh
# Read-only tool inventory (installs and starts nothing)
harness/preflight.sh

# Fixture-only self-check. No app, X11, browser, container, or agent server
# is started. Use the pinned Node 24; if it is not the default `node`:
NODE_BIN=/path/to/node24/bin/node harness/verify-fixtures.sh --with-slow

# Copy the fixtures and the shared Vitest tree into a fresh stage root.
# The target must not already contain projects/ or vendor/.
harness/stage-fixtures.sh <fresh-stage-root>
```

`stage-fixtures.sh` refuses to write into a git worktree (including the Elucid
repository), refuses an existing stage, copies `<fixture>` directories to
`<fresh-stage-root>/projects/`, and copies the Vitest tree to
`<fresh-stage-root>/vendor/vitest/node_modules`. It makes no network requests,
does not mount anything, and does not start any process.

Inside the disposable rootfs, open
`<fresh-stage-root>/projects/<fixture>` as the project path. That path is the
path as seen inside the rootfs, not the host path. Never mount the live project
or live Engine data. Clear app data inside the rootfs between scenarios.

The self-check creates a temporary work directory under this tree, copies the
fixtures into it through `stage-fixtures.sh`, and removes it unless
`--keep-work` is given. At preparation time it printed:

- Cargo: the three valid crates compile with `cargo test --no-run`; the
  compile-error variant fails with `E0308`; the discovery lists have 7 base
  tests, 0 empty-crate tests, and 1 slow test.
- Vitest: `vitest list --json --includeTaskLocation` returns 6 entries;
  `vitest run` with the provider-style reporters returns 7 tests = 5 passed,
  1 failed, 1 skipped; the collector-error run fails with the missing-module
  error; the slow test passes after 8 s; the missing-binary copy has no
  `node_modules`.
- CTRF: all three primary commands produce valid 0.3.0 reports, the coverage
  summary matches the checked-in example, the six error commands behave as
  described below, the stale report is unchanged, and every
  `.engine/tests.json` stays byte-identical.
- The Node preview server and the Python agent stub pass syntax/static checks;
  neither server was started.

### Scripted agent stub (execution phase; not started by this preparation)

```sh
python3 harness/agent_stub.py \
  --port 18094 \
  --tool-args-file harness/agent-tool-args-vitest.json \
  --log <evidence>/agent-stub.log \
  --requests <evidence>/agent-stub-requests.jsonl
```

- It binds `127.0.0.1` only. `/models` and `/v1/models` return
  `scripted-model`; `/chat/completions` and `/v1/chat/completions` return SSE.
- It alternates a fenced `engine-tool` `run_tests` call and a final assistant
  message. Start a fresh stub or reset the sequence between approval cases; a
  denied sequence may otherwise be consumed:

  ```sh
  curl -fsS -X POST http://127.0.0.1:18094/reset
  ```
- The tool arguments are the Task 9 design schema: top-level `provider_id`,
  `root_id`, `profile_id` and an object `scope`. They are deliberately **not**
  the older `provider`/`root`/`profile`/`scope.kind` sketch in the Task 10 plan.
  Re-read the final Task 9 implementation before executing; adjust the JSON files
  if the shipped schema has changed.
- `agent-tool-args-vitest.json` targets the base `t10-vitest` project
  (`provider_id: vitest`, `root_id: vitest`). `agent-tool-args-cargo.json` targets
  the base Cargo project (`cargo` / `cargo`). The CTRF files target
  `ctrf:approval` and `ctrf:unit`. The IDs must match the catalog the app has
  open.
- `run_tests` requires a current catalog. Open/discover the Tests view once
  before the scripted call, or the Task 9 handler will correctly return a
  pre-approval "no catalog" error.
- The stub's final prose is intentionally generic and does not parse the tool
  result. Verify denial/approval from the tool result, the Test Results panel,
  Actions and `run_sessions` rows, not from the stub's words.
- Seed the disposable app's OpenAI-compatible provider with base URL
  `http://127.0.0.1:18094` and model `scripted-model`; no API key is needed for
  loopback. Database seeding is execution-phase work and is not part of this
  fixture set. No real model is involved.

## Fixture expectations

### Vitest fixtures

**`t10-vitest`** — primary Vitest, preview, and nested-suite fixture.

Files: `package.json`, `vitest.config.ts`, `server.js`, `src/calc.ts`,
`src/calc.test.ts`, `src/space name.test.ts`, `src/session-env.test.ts`, and the
`node_modules` symlink.

Discovery command (cwd = project root):

```sh
node_modules/.bin/vitest list --json --includeTaskLocation
```

Vitest 5.1.2 lists these six discoverable tests (the statically skipped test is
not listed):

| Full name | Source |
| --- | --- |
| `calculator > addition > adds two numbers` | `src/calc.test.ts:6` |
| `calculator > subtracts two numbers` | `src/calc.test.ts:11` |
| `calculator > fails on purpose` | `src/calc.test.ts:15` |
| `does not inherit preview session environment` | `src/session-env.test.ts:3` |
| `handles $HOME and ; safely` | `src/space name.test.ts:3` |
| `renders <b>not HTML</b> and $(touch T10_SHELL_PROBE) literally` | `src/space name.test.ts:7` |

`calculator > addition` is the nested suite. `calculator > is skipped for later`
(`src/calc.test.ts:19`) is **not** returned by `vitest list`; it only appears in
the run report (TAP and JSON) as skipped. Do not expect a discovered tree item or
a discovery-based gutter marker for it without a provider/UI fix; record the
actual final behavior.

Run All with the provider-style reporters
(`vitest run --reporter=tap --reporter=json --outputFile.json=<app-data
path> --includeTaskLocation`) yields **7 tests: 5 passed, 1 failed, 1 skipped**
— the count includes the skipped test. The failed test is
`calculator > fails on purpose` (`expected 4 to be 5`).

- The plan's old expected name `calculator > adds two numbers` is now
  `calculator > addition > adds two numbers` because of the nested suite; the
  counts stay 7/5/1/1.
- The gutter source lines are the `it(...)` declaration lines for the six
  listed tests, provided the final provider uses the `list` locations. The
  nested `addition` suite itself has no explicit location in the current list
  output.
- `server.js` is the preview facility: `package.json` has
  `"dev": "node server.js --port 3217"`. It serves a tiny local HTML page on
  `127.0.0.1:3217` containing `T10_VITEST_PREVIEW`. It is not started by this
  preparation. If port 3217 is occupied at execution time, change the port in
  both the fixture copy's script and the expected evidence consistently.
- `src/session-env.test.ts` asserts that `ENGINE_SESSION_ID`,
  `ENGINE_OTLP_ENDPOINT`, `ENGINE_OTLP_TOKEN`, and
  `ENGINE_OTLP_GRPC_ENDPOINT` are absent. It is meaningful only when the app is
  launched with the harness's clean environment.
- The test name containing `$(touch T10_SHELL_PROBE)` must not create that file.
  The self-check verified its absence.

**`t10-vitest-slow`** — one test, `T10_LONGRUN slow cancellation probe`, at
`src/slow.test.ts:3`; it sleeps 8 s and passes (fixture test timeout 20 s). Use
for Stop/cancel and watch-timing cases. It is listed by the Vitest discovery
command.

**`t10-vitest-collector-error`** — only `src/collector.test.ts`, which imports
`./definitely-missing-module` and contains `never collected` at line 4. With
Vitest 5.1.2 `list` still returns the test with a location; the failure occurs
at run time (`vitest run` exits 1 and reports
`Cannot find module './definitely-missing-module'`). An Engine
run-level/collector error is expected, never a pass. If a different Vitest
version makes discovery fail instead, the plan accepts that as a visible provider
error; record which path occurred.

**`t10-vitest-missing`** — the same package/config/test files without the
`node_modules` symlink. It has no local Vitest binary. Expect a truthful
no-root/unavailable-provider state, not an empty green pass. Do not install a
binary to make this case pass.

### Cargo fixtures

**`t10-cargo`** — std-only crate `t10-fixture`, edition 2021, no dependencies,
with an explicit `[lib]`, `[[bin]]` `t10-fixture`, and `[[test]]` `integration`.
The lib and bin targets share the target name but have different kinds, which
also exercises Task 3's target-kind handling.

Discovery (no nextest) is:

```sh
cargo test --color never --package t10-fixture -- --list
```

The discovery lists **7 tests** across three targets:

| Target/suite | Test | Source |
| --- | --- | --- |
| `t10-fixture:lib` | `tests::adds_numbers` (pass) | `src/lib.rs:10` |
| `t10-fixture:lib` | `tests::fails_on_purpose` (fail) | `src/lib.rs:15` |
| `t10-fixture:lib` | `tests::is_ignored_for_later` (ignored) | `src/lib.rs:21` |
| `t10-fixture:lib` | `tests::shell_name_is_plain_identifier` (pass) | `src/lib.rs:26` |
| `t10-fixture:lib` | `macro_generated_test` (pass) | no literal `#[test] fn` source line; no marker unless the final scanner resolves a real expansion line |
| `t10-fixture:bin` | `tests::bin_smoke_passes` (pass) | `src/main.rs:8` |
| `integration:test` | `integration_pass` (pass) | `tests/integration.rs:2` |

Expected Run All without nextest: **7 tests = 5 passed, 1 failed, 1 ignored**.
The failed test is `tests::fails_on_purpose`; the ignored test is
`tests::is_ignored_for_later`. Adding the bin target raises the plan's original
6-test/4-pass/1-fail/1-skip expectations by one passing test. The macro-generated
test must not get a guessed line or marker; the source scanner sees only the
macro-invocation form.

The crate has `Cargo.lock`; use `--offline --locked` when testing it directly.
A first discovery compiles the targets; Cargo writes under `target/` in the
disposable copy, which is expected tool-owned output. The Cargo provider does
not auto-install nextest; with `cargo-nextest` installed, the nextest branch is
separate and must be recorded rather than assumed, and the bin test is also the
place where Task 3's target-kind selection matters.

**`t10-cargo-compile-error`** — package `t10-cargo-compile-error`, lib only, with
`pub fn broken() -> i32 { "not an integer" }` and a test attribute present.
`cargo test --no-run` and discovery fail with `E0308` mismatched types. Expect a
provider error with the command, exit, and compiler excerpt; never a green or
empty success. It intentionally does not compile.

**`t10-cargo-empty`** — package `t10-cargo-empty` with lib + bin + integration
targets and no tests (the integration file contains only a comment). Cargo's
`-- --list` output has zero tests for every target. Expect an explicit no-tests
result/empty state, never a fabricated pass. This variant is additional to the
plan's fixture table.

**`t10-cargo-slow`** — package `t10-cargo-slow`, lib only, one
`slow_cancellation_probe` at `src/lib.rs:3` that sleeps 8 s. Discovery lists it;
the run sleeps. Use for Stop/cancel and process-group cleanup evidence.

### CTRF fixture (`t10-ctrf`)

`t10-ctrf/.engine/tests.json` is a read-only (0444), version-1 configuration with
three commands. It follows the Task 4 rules: exact argv arrays, cwd `.`, and
report/coverage paths confined to `.engine/test-reports/`.

| Command id | Label | Mode | Report(s) |
| --- | --- | --- | --- |
| `unit` | CTRF unit tests | mixed | `.engine/test-reports/unit.json` |
| `smoke` | CTRF smoke tests | pass | `.engine/test-reports/smoke.json` |
| `coverage` | CTRF coverage run | pass | `.engine/test-reports/coverage.json` + `.engine/test-reports/coverage-summary.json` |

The fixture itself has `src/calc.py` with function definitions on lines 1, 5 and
9, and a `scripts/run_ctrf.py` stdlib command that writes valid CTRF 0.3.0
reports. Discovery inside the Engine must never execute these commands; it reads
the config and any existing valid reports. Before the first run, expect three
CTRF command roots and no test items claimed as passed.

Expected command results when run through the Engine:

- **`unit`** exits 1 deliberately (a test failed). The report has 3 tests:
  `adds two numbers` passed (`src/calc.py:1`), `rejects a bad input` failed
  (`src/calc.py:5`, message `expected 0, got 1`, trace `at src/calc.py:5`,
  expected/actual `0`/`1`), and `skipped for later` skipped (`src/calc.py:9`).
  The summary is 1 passed / 1 failed / 1 skipped. The Engine run must be Failed,
  not Passed.
- **`smoke`** exits 0. The report has `smoke starts` and `smoke responds`
  passed, and `skipped for later` skipped (3 tests = 2 passed, 1 skipped), under
  suite `smoke` at lines 1, 5 and 9.
- **`coverage`** exits 0 and writes the same pass-shaped test report plus the
  Istanbul JSON summary. The Coverage profile is available because the config
  declares it; Debug is not.

CTRF report rules reflected in the fixture:

- Root `reportFormat` is exactly `CTRF`, `specVersion` is `0.3.0`, and only
  known 0.3.0 fields are used (no `column` outside `extra`). The Task 4 parser
  accepts 0.3.x only; 0.4.0 is out of scope.
- `filePath` values are project-relative (`src/calc.py`), lines are positive
  integers, and the report tests are flat with ordered `suite` arrays.
- Coverage summary totals are lines 8/10 (`pct` 80), statements 9/12 (`pct`
  75), functions 2/3 (`pct` 66.67), branches 1/4 (`pct` 25). The Task 4 parser
  ignores `pct` and `skipped` and floors to basis points: 8000, 7500, 6666,
  and 2500 respectively. **Functions therefore compute to 6666 bps (66.66%),
  not the JSON's 66.67.** Record the final UI formatting; do not use the static
  `pct` as the truth.
- `examples/coverage-summary.json` is the checked-in illustrative summary. The
  coverage command's generated file is byte-equivalent in JSON document (the
  self-check compares them).
- CTRF file/suite/test items are report-only. Under Task 4/Task 6–8 they are
  non-runnable and cannot be narrowed; only the whole configured command can run.
  Rerun Failed is not available for CTRF report items. The Engine must never
  rewrite `.engine/tests.json` or delete these reports.
- The fixture command creates `.engine/test-reports/` itself. The Engine must
  not create the directory or any report.

### CTRF error canaries (`t10-ctrf-errors`)

This fixture has a valid, read-only `.engine/tests.json` and six commands. The
point is the Engine's run truth, not the fixture's exit codes. Use a fresh
project copy for each canary (see isolation notes).

| Command id | Fixture behavior | Required live observation |
| --- | --- | --- |
| `invalid-report` | exits 0, writes malformed JSON to `.engine/test-reports/invalid.json` | Invalid-report error, no pass; Action failed |
| `stale-report` | exits 0, does not touch the pre-existing all-pass `stale.json` | Reject as stale (not modified during the run and its summary starts in 2024); no pass |
| `missing-report` | exits 0 without creating `.engine/test-reports/missing.json` | Missing-report run error; no pass |
| `empty-report` | exits 0, writes valid CTRF with `tests: []` and zero summary | Errored/empty-report error, never `NoTests` or a successful non-empty pass (Task 4) |
| `nonzero-exit` | writes a fresh all-pass 2-test report, then exits 1 | Run reflects the non-zero exit; not an unqualified pass |
| `missing-tool` | program `t10-missing-tool` cannot be spawned | Start/run error naming the missing program; no pass |

The pre-created stale report has two passed tests, summary starts at epoch ms
`1704067200000` (2024-01-01T00:00:00Z), and its mtime is fixed to that instant.
The `stale-report` command exits 0 without modifying it. This fixture's
`.engine/tests.json` is valid by design; invalid config/path traversal is covered
by the provider tests, not these commands.

### Approval fake command (`t10-ctrf-approval`)

This fixture is a CTRF-only project with one command, `approval`:

```text
python3 scripts/approval_probe.py \
  --report .engine/test-reports/approval.json \
  --marker .engine/test-reports/approval-marker.txt \
  --sleep 3
```

`approval_probe.py` writes a JSON marker immediately on start, prints
`APPROVAL_PROBE_STARTED`, sleeps 3 s, writes a valid one-test CTRF report
(`approval probe passes`), prints `APPROVAL_PROBE_FINISHED`, and exits 0.

Use it for a fast Task 9 approval/no-process check without Vitest or Cargo:

- Use `harness/agent-tool-args-ctrf-approval.json` with the agent stub. Its root
  id is `ctrf:approval`.
- **Denied:** the marker and report must not appear, no test Action is created,
  and no process starts. Check the process snapshot as well.
- **Approved:** the marker and report appear; the run shows the real state and
  the Action/test result. The preview-session isolation check still applies.
- Ensure a catalog exists before `run_tests` (open Tests once; CTRF discovery is
  read-only). The approval card must show the exact program, args and cwd.
- The marker is inside `.engine/test-reports/` by default, which is excluded
  from test watches. If an out-of-project marker is preferred, edit the args only
  in the disposable copy and record the change; the marker file is a
  process-start canary, not an Engine product file.

## Known preparation findings to reconcile with the Task 10 plan

1. **Vitest 5.1.2 omits statically skipped tests from `list`.** The base fixture
   has 7 run results (5 passed / 1 failed / 1 skipped) but only 6 discovery
   entries. The plan's expected discovered `is skipped for later` item and its
   discovery-time gutter marker will not be present without a provider/UI change.
   Verify and record what the final implementation actually shows.
2. **The Cargo base fixture has an extra bin target** (plus its passing test).
   Expected Run All counts are 7 total / 5 passed / 1 failed / 1 ignored, not the
   plan's 6 / 4 / 1 / 1. The target-kind and lib-vs-bin selection checks remain
   mandatory.
3. **The shared Vitest directory must be named `node_modules`** at the real path.
   Use `<stage-root>/vendor/vitest/node_modules`; the plan's originally sketched
   `vendor/vitest-node_modules` path breaks Node's dependency resolution for
   Vitest's own imports. `stage-fixtures.sh` implements the working layout.
4. **CTRF coverage functions compute to 6666 bps.** The JSON summary's
   `pct: 66.67` is advisory; the Task 4 parser stores basis points using
   `floor(covered * 10000 / total)`. Expect the UI's final formatted value, not
   the JSON `pct` string.
5. **Task 9 argument names**: the stub uses the Task 9 design's top-level
   `provider_id` / `root_id` / `profile_id` / `scope` (camelCase scope fields).
   The live-check plan's §6.1 schematic (`provider`, `root`, `profile`,
   `scope.kind`) is stale. Re-check against the final Task 9 code before
   executing.
6. **CTRF error canaries share one configured project.** Because discovery reads
   existing reports, use a fresh copy for each canary; otherwise an earlier
   malformed/empty report will affect later discovery. The stale report must be
   preserved for its own case.

## What is intentionally not in this preparation

- No Elucid product code, repository changes, or commits.
- No app binary, new package, cleaned rootfs copy, or copy of the 2A X11/bwrap
  wrappers. Those are execution-phase work and were not started here.
- No installed Xvfb/Openbox/xdotool, nextest, cargo-llvm-cov, or Vitest coverage
  packages. Missing tools must be reported as unavailable, not installed by the
  product or by a check.
- No database seeding for the scripted agent provider and no live approval run.
- No live project or live app data was read or written.

The fixture self-check is **not** the Task 10 live check. It cannot prove Engine
service states, UI labels/status ownership, approval gating, preview isolation,
process-group cleanup, or package/SBOM behavior. Those remain in the live-check
runbook.
