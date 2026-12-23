# Phase 2B Task 10 — live-check fixture preparation report

**Date:** 2026-12-22
**Status:** preparation complete; the Task 10 live check itself was not executed
**Fixture root:** `/home/elam/tmp/elucid-livechecks/`
**Fixture documentation:** `README.md` in that directory
**This report:** `/home/elam/tmp/elucid-drafts/2026-12-22-phase2b-livecheck-fixtures-report.md`

## Bottom line

Prepared eleven isolated fixture projects, one shared offline Vitest 5.1.2
vendor tree, harness scripts, a scripted agent stub, and a README under the
requested fixture root. A fixture-only self-check passed **21/21 groups** with
Node 24.24.0. No Elucid repository file was modified; the Elucid app, live
project, live app data, container, daemon, Xvfb display, preview server, agent
stub server, and packaged build were not used or started by this task. The only
tool-side installation was a fixture-local npm dependency tree created from the
pre-existing offline cache; no system tools were installed.

Three findings need reconciling before the live check is signed off:

1. **Vitest 5.1.2 `list` omits the statically skipped test.** The discovery
   command returns 6 items while the run reports 7 tests (5 passed, 1 failed,
   1 skipped). The plan's expected discovery tree and discovery-time gutter
   marker for the skipped test are therefore not satisfied by the current
   provider behaviour.
2. **The Cargo base fixture now has a bin target**, per the requested
   lib+bin+integration coverage. Its extra passing test changes the expected
   Run All count from the plan's 6 tests (4 passed, 1 failed, 1 ignored) to
   **7 tests (5 passed, 1 failed, 1 ignored)**.
3. **The shared Vitest directory must be named `node_modules` at its real
   path.** The plan's sketched `<stage>/vendor/vitest-node_modules` target
   breaks Vitest's own ESM dependency resolution. Use
   `<stage>/vendor/vitest/node_modules`; the staging script implements this.

## Scope and guardrails

- All fixture writes are under the requested `elucid-livechecks` tree; this
  report is the only other file written.
- The Elucid worktree was used read-only. No product code, docs, lockfiles, or
  other repository files were edited. The shared worktree already contained
  uncommitted changes when this task began; those were left untouched. Only
  read commands (`git status`, file reads, searches) were run against it.
- The Elucid app, a live check, Xvfb/Openbox, a container, a build/package, the
  preview server, and the agent stub server were not started. No live project
  or live Engine data directory was opened or written.
- No subagents were dispatched. No system tools were installed.
- Fixture-level commands were executed only in disposable copies under the
  fixture tree: Cargo compile/`--list` checks (no test bodies), Vitest fixture
  list/run commands, CTRF fixture commands, and the 3-second approval probe.
  These validate the fixtures, not the Elucid product.
- No host paths or credentials are embedded in the fixture projects, harness
  scripts, or README. The agent stub never logs request headers. The only
  absolute locations in this report are the requested deliverable paths above.
- The worktree already contained Task 4/5-era uncommitted work at read time.
  The CTRF config/report shape and provider root-id conventions were aligned to
  the current read-only source where they were visible; this task did not run
  that code.

## Inputs reviewed

- Task 10 live-check plan (all sections, including the fixture set, harness
  prerequisites, evidence naming, and acceptance criteria).
- Phase 2B Test Explorer design (provider sections, CTRF fallback, security,
  persistence, accessibility, testing) and implementation plan (Task 10 plus
  the provider task descriptions).
- Task 4 CTRF interface design and CTRF 0.3 schema research notes.
- Task 3 Cargo provider audit and fix design (target-kind selection, nextest
  formats, fixtures, source-location and macro limitations).
- Task 5 Engine Test Service interface design.
- Task 6–8 UI interface design (runnable/CTRF gating, results, wrapper labels).
- Task 9 approval-gated agent interface design (tool argument schema and
  approval semantics) for the scripted stub.
- Phase 2A terminal-workspace release and live-check records for the
  isolation/rootfs/X11 conventions and known harness limits.
- Current read-only seams used for shape alignment: Vitest root/list detection,
  Cargo target discovery/source-scanner line rules, and the CTRF parser's
  strict 0.3.0 fields, report-dir rule, freshness, and coverage basis-point
  conversion.

## Created

### Fixture projects

| Fixture | Purpose |
| --- | --- |
| `t10-vitest` | Primary Vitest + preview + nested-suite fixture; pass/fail/skip tests, a space in a file name, shell-metacharacter names, session-env probe, local preview server. |
| `t10-vitest-slow` | One 8-second passing test (`T10_LONGRUN slow cancellation probe`) for stop/watch timing. |
| `t10-vitest-collector-error` | Missing-module import; discovery lists the test, the run fails at collection. |
| `t10-vitest-missing` | Same Vitest project files with no local binary; truthful unavailable state. |
| `t10-cargo` | std-only `t10-fixture` crate with lib, bin, and integration tests; pass/fail/ignored plus a macro-generated test. |
| `t10-cargo-compile-error` | Lib-only crate with an `E0308` type error and a test attribute; discovery must fail. |
| `t10-cargo-empty` | Lib + bin + integration targets with zero tests (additional to the plan's table). |
| `t10-cargo-slow` | One 8-second `slow_cancellation_probe` for stop/process-group checks. |
| `t10-ctrf` | Read-only config with `unit` (mixed), `smoke` (pass), and `coverage` (pass + Istanbul summary) commands. |
| `t10-ctrf-errors` | Valid read-only config with invalid/stale/missing/empty/nonzero/missing-tool canaries and a preserved stale all-pass report. |
| `t10-ctrf-approval` | One CTRF command that writes a start marker, sleeps 3 seconds, writes a one-test pass report; a fast Task 9 approval probe. |

The Vitest fixtures share a relative `node_modules -> ../../vendor/vitest/node_modules`
symlink (except the deliberately missing variant). Cargo fixtures include
offline-generated `Cargo.lock` files with no third-party packages. CTRF fixtures
have mode-0444 `.engine/tests.json` files and write only under
`.engine/test-reports/`.

### Harness scripts

- `harness/preflight.sh` — read-only tool inventory; installs/starts nothing.
- `harness/stage-fixtures.sh` — copies fixtures and the vendor into a fresh
  stage root; refuses existing stage contents and git worktrees; no mounts and
  no processes.
- `harness/verify-fixtures.sh` — fixture-only self-check in a temporary copy
  under the fixture tree; no app, X11, browser, container, or agent server.
- `harness/agent_stub.py` — loopback OpenAI-compatible SSE endpoint that
  alternates a fenced `engine-tool` `run_tests` call and a final message;
  supports `--tool-args-file`, request/log files, `/models`, `/health`, and
  `POST /reset`. It never logs headers.
- `harness/agent-tool-args-{vitest,cargo,ctrf-approval,ctrf-unit}.json` — Task 9
  design-schema arguments for the stub.

### Vendor

- `vendor/vitest/node_modules`: Vitest 5.1.2, 35 packages, approximately 44 MB,
  installed offline with Node 24.24.0 from the existing npm cache. The vendor's
  `package.json` and `package-lock.json` preserve provenance.
- This is one shared tree, not per-fixture duplication. The whole fixture root
  is about 45 MB including the vendor.

### README

The fixture-root README documents the exact setup/use commands, isolation
rules, expected observations per fixture, prerequisite status, the two
CTRF/config report-dir rules, the read-only config invariant, the agent stub
usage and limits, and the plan deviations listed below.

## Verification evidence

The final self-check command (run from the fixture root) was:

```sh
NODE_BIN=<pinned Node 24.24.0 binary> harness/verify-fixtures.sh --with-slow
```

It reported:

- Node v24.24.0, Cargo 1.100.1, Python 3.14.10.
- **Fixture self-check groups: 21 passed, 0 failed.**
- `stage-fixtures.sh` created a fresh projects/vendor stage; the Vitest
  symlinks resolved inside it.
- Cargo: `cargo test --no-run` passed for `t10-cargo`, `t10-cargo-empty`, and
  `t10-cargo-slow`; `t10-cargo-compile-error` failed as expected with
  `E0308`/`could not compile`. Discovery lists had 7 base tests, 0 tests for the
  empty crate, and 1 slow test. No Cargo test bodies were executed.
- Vitest: `list --json --includeTaskLocation` exited 0 with 6 entries;
  provider-style `run --reporter=tap --reporter=json ...` exited 1 with
  **7 total tests: 5 passed, 1 failed, 1 skipped**. No `T10_SHELL_PROBE` file
  was created. The collector-error list returned `never collected` and its run
  exited 1 with `Cannot find module './definitely-missing-module'`. The slow
  test passed after 8 seconds. The missing variant had no local binary.
- Node `server.js` passed `node --check`; it was not started.
- The Python agent stub passed syntax, tool-block, and argument-file checks; it
  was not started.
- CTRF `unit` exited 1 with 3 tests = 1 passed, 1 failed, 1 skipped and the
  expected failure name/file/line/message/expected-actual; `smoke` exited 0 with
  3 tests = 2 passed, 1 skipped; `coverage` exited 0, and its summary matched the
  checked-in example with 8/10 lines, 9/12 statements, 2/3 functions, and 1/4
  branches.
- CTRF error canaries behaved exactly as the fixture intends: malformed JSON
  with exit 0; stale report untouched (hash and mtime unchanged); missing report
  with no file; valid zero-test report; fresh all-pass report while exiting 1;
  missing-tool spawn failure and no report. Every `.engine/tests.json` remained
  mode 0444 and byte-identical.
- The approval probe wrote its marker and valid one-test report after 3 seconds.
- The Node preview server and agent stub were deliberately not started.

The fixture-level Vitest runs used Node 24.24.0 as the runtime. The Cargo checks
used `--offline --locked`. No live-check or product test was run.

## Findings and deviations from the plan

### 1. Vitest discovery omits static skips (highest-priority reconciliation)

The plan expects the F1 tree to contain a not-run `calculator > is skipped for
later` item and gutter markers for all `it(...)` declarations. With Vitest 5.1.2:

- `vitest list --json --includeTaskLocation` returns **6** entries and omits the
  statically skipped test.
- The run's TAP output still contains `ok 4 - is skipped for later # SKIP`, and
  the JSON report has `numTotalTests=7`, `numPendingTests=1` (5 passed, 1 failed,
  1 skipped).
- The current read-only provider construction uses the `list` entries when the
  list command succeeds; it does not add the skipped item from a scan. Unless
  the final provider/UI/service merges report-only skipped results into the tree
  or discovery is supplemented, the skipped test will have no discovery item or
  discovery-time gutter marker.

This is a provider/plan expectation gap, not a fixture defect. The fixture keeps
the skipped test so the live check records the real behavior. The plan's
discovery count, gutter expectations, and UI/tree assertions should be updated
or the provider should be fixed before sign-off.

### 2. Cargo base now has an extra bin target

The requested lib+bin+integration coverage adds `src/main.rs` with
`tests::bin_smoke_passes`. The target suites are `t10-fixture:lib`,
`t10-fixture:bin`, and `integration:test`. The plan's original expectation of
6 tests (4 passed, 1 failed, 1 ignored) becomes **7 tests (5 passed, 1 failed,
1 ignored)**. The extra passing test also exercises Task 3's target-kind
handling and nextest's lib/bin same-prefix case if nextest is staged later. No
product target-selection behaviour was changed or claimed here.

### 3. Vitest shared-tree path correction

The plan's `<stage>/vendor/vitest-node_modules` directory name is not usable as
the real target of a fixture `node_modules` symlink. Node resolves the symlink to
the real path and requires a real `node_modules` directory for package lookup;
with the `vitest-node_modules` name, Vitest fails to resolve `std-env` and other
dependencies. The fixture layout therefore uses
`<stage>/vendor/vitest/node_modules`, with fixture symlinks of
`../../vendor/vitest/node_modules`. `stage-fixtures.sh` creates and checks this
layout. The execution plan/rootfs staging instructions need the same correction.

### 4. CTRF coverage functions use basis points, not `pct`

The fixture's Istanbul summary declares functions `2/3` with `pct: 66.67`. Task
4's parser ignores `pct`/`skipped` and computes basis points with
`floor(covered * 10000 / total)`: lines 8000, statements 7500, functions 6666
(66.66%), branches 2500. The live check should record the UI's actual formatted
value; it must not treat the JSON `pct` string as authoritative. The fixture's
checked-in example and generated summary agree.

### 5. Agent stub uses Task 9's schema, not the plan's old sketch

The stub's default `run_tests` arguments are:

```json
{"provider_id":"vitest","root_id":"vitest","profile_id":"run","scope":{"type":"all"}}
```

The Task 10 plan's §6.1 sketch (`provider`/`root`/`profile`/`scope.kind`) is
stale. The fixtures use the Task 9 design's top-level `provider_id`, `root_id`,
`profile_id`, and scope object. The provider/root IDs align with current provider
root-id construction (`vitest` for the project-root Vitest root, `cargo` for the
project-root Cargo root, `ctrf:<encoded command id>` for CTRF). Re-check the
final Task 9 implementation before executing; adjust the JSON files if the
shipped schema differs. The stub's final prose is deliberately generic and does
not parse the tool result; verify approval/denial through the tool result, Test
Results, Actions and `run_sessions` rows.

### 6. CTRF error canaries need fresh project copies

Discovery reads an existing report for each configured CTRF root. After the
invalid or empty canary, a reused copy contains a malformed/zero-test report that
will appear in discovery. Use a fresh project copy for each error canary (and
fresh app data) so the previous report cannot influence the next case. Preserve
the pre-existing stale report for its own case. The fixture README states this
explicitly.

### 7. Other aligned points

- The CTRF fixture configs follow Task 4's strict version-1 rules and confine
  report/coverage paths to `.engine/test-reports/`; `.engine/tests.json` is
  read-only by contract and mode 0444 in the fixture.
- CTRF report roots include `reportFormat: "CTRF"` and `specVersion: "0.3.0"`,
  use only known 0.3.0 fields, and keep test results flat with ordered suite
  arrays. Unknown fields such as `column` outside `extra` are not used.
- CTRF file/suite/test items remain report-only/non-runnable; the fixtures are
  suitable for verifying that only whole configured commands can be selected and
  that CTRF Rerun Failed is unavailable.
- The Cargo macro-generated test is present without a literal
  `#[test] fn macro_generated_test` source line; no guessed location should be
  emitted. The fixture's compile-error, empty-test, and slow variants are
  distinct and small.

## Missing prerequisites

| Item | State |
| --- | --- |
| Xvfb, openbox, xdotool (and `xvfb-run`) on the host PATH | **Missing.** The plan reports Xvfb/openbox/xdotool inside the existing phase-2A clean rootfs; that rootfs was not copied or verified in this task. |
| cargo-nextest | **Missing.** The Cargo provider's no-nextest path is prepared; the nextest branch is an execution-time conditional skip unless staged. |
| cargo-llvm-cov | **Missing.** Cargo coverage is unavailable unless staged. |
| `@vitest/coverage-v8` / `@vitest/coverage-istanbul` | **Missing.** Vitest coverage is unavailable; the CTRF declared-coverage path is the always-available coverage fixture. |
| Fresh disposable Ubuntu 24.04.5 rootfs, 2A X11/bwrap wrapper copies, Cargo-enabled wrapper | **Not prepared.** Execution-phase work. |
| A package containing Tasks 4–9 | **Not present/prepared here.** The live checks require the new package and gates; this task did not build or package anything. |
| Scripted-provider DB seeding and approval runs | **Not prepared/run.** The stub and its argument files are ready; seeding must use the final schema and a disposable app data directory. |
| Node 24.24.0, Cargo/rustc 1.100.1, npm, Python 3.14.10, `import`, `bwrap`, `sqlite3` | Present. The host's default `node` is not Node 24, so use the pinned Node 24 for the live checks and the fixture self-check. |
| Fixture-local Vitest 5.1.2 | Present under `vendor/vitest/node_modules`; no global `vitest` is required. |

Do not install any missing system/provider tools to turn a skip into a pass. If
nextest, Cargo coverage, or Vitest coverage are not staged for execution, record
the exact unavailable reason and explicit skip.

## Recommended next actions

1. Reconcile the Vitest skipped-test discovery gap: either fix the provider/UI
   merge so the catalog contains the skipped item with a real location, or update
   the Task 10 discovery/gutter acceptance expectations and record the actual
   behavior. This is the most likely product finding before live sign-off.
2. Update the expected Cargo counts to 7/5/1/1 for the base fixture, or decide to
   drop the added bin target if the Task 10 count contract must stay 6/4/1/1.
   Keep the lib/bin target-kind check regardless.
3. Use `<fresh-stage-root>/vendor/vitest/node_modules` in the execution plan and
   stage via `harness/stage-fixtures.sh` into the disposable rootfs. Do not mount
   host fixtures or live project/data.
4. Run the fixture self-check once more with the pinned Node 24 before the live
   run, then execute the Task 10 runbook on the installed package, including
   provider availability, CTRF canaries on fresh copies, the approval probe (or
   the Vitest agent cases with the final Task 9 schema), preview coexistence, and
   process/file invariants.
5. If nextest or coverage tools are staged, exercise and record those branches;
   otherwise record the explicit skips. No product code was changed by this
   preparation, so any provider/UI fix still requires the normal gates, package,
   and repeated checks.

## Deliverable references

- Fixture root: `/home/elam/tmp/elucid-livechecks/`
- Fixture README: `/home/elam/tmp/elucid-livechecks/README.md`
- This report: `/home/elam/tmp/elucid-drafts/2026-12-22-phase2b-livecheck-fixtures-report.md`
