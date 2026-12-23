# Elucid (Engine 0.1 codebase) — Test Explorer final Task 10 build

Status: **final Task 10 verification and local, unsigned Linux package build**
of branch `build/engine-0.1` at release-tree commit
`b7dc3e5ba890c03ceb7497299f26bf3c6ada4076` (`b7dc3e5`; code/design head
`d5169ba2d8977f6f4674f35006768e9892e1c0e3` plus the refreshed final SBOM).
Final scoped reviews A, B and C accepted `d5169ba`; **final review D and the
final 2B sign-off remain pending**, and the final installed-package live check
found one blocking selected/rerun-scope issue (below) that D must adjudicate.
This is **not** final 2B sign-off, not a new approved Engine release version
and not whole-program completion. The package version remains `0.1.0`; the
artifacts are unsigned, not published, not pushed and not in the AUR. The
Engine licence/public-source decision and macOS signing/notarization remain
open/external.

Phase 2B is the Test Explorer increment on top of phases 1 and 2A. Phases 3–9
and the deferred remote-access phase 10 are not complete. Links:
[Test Explorer plan](../superpowers/plans/2026-12-21-test-explorer.md),
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md),
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md),
[final live-check record](../research/2026-12-21-test-explorer-live-check.md),
[accepted-decisions addendum (Revision 3)](../superpowers/notes/2026-12-21-test-explorer/test-explorer-accepted-decisions.md).

## Scope and history

- Product range: `a7c0e3e..d5169ba` (Tasks 1–9 plus the final-review fixes
  `6f6015d` and `d5169ba`, the live-check fix `3c7fc19`, and the accepted design
  pass `57e46f5`/`5aaa20a`). The release-tree commit `b7dc3e5` adds only the
  refreshed final SBOM; no product/design code after `d5169ba`.
- Earlier Task 10 candidate history: release tree `8a9e98f` / product `deb223e`
  / docs `e0233a8`, and the stale intermediate SBOM commit `52f4ac8` (on
  `6f6015d`, before the A/C fallback fix). These are history and must not be
  presented as the final release tree or package. `52f4ac8` was not collected
  into a package.
- Delivered: Tests view/tree (provider → root → file → suite → test), filters,
  lazy discovery, explicit Refresh, visible locations-unavailable note, gutter/
  inline markers, source navigation, command palette actions, selected-test
  strip; Test Results tab with Run All/Rerun Failed/Stop/Show Test Results,
  recent runs, failure detail, bounded output and coverage summary; Vitest,
  Cargo (optional installed nextest) and CTRF providers; Engine-managed Watch
  and capability-gated Coverage; a project-scoped in-process Test Service that
  requires an open project but no preview session and never writes
  `run_sessions`; approval-gated agent tools `list_tests`, `run_tests`,
  `get_test_results` (12 tools total) and structured `runTests`/`discoverTests`
  approval details. No Debug/DAP, embedded Vitest UI, per-line coverage,
  auto-install or snapshot-update flags.
- Accepted design pass: `57e46f5` refined the topbar/statusbar (48px/24px,
  identity/context/session → command bar → tool icons → quiet status; chrome
  tokens for all themes; accessible names/shortcuts retained) and `5aaa20a`
  applied the top-five audit follow-ups (typography floor, left rail, pane
  headers/code tabs, empty states, Tests toolbar). The
  [design audit](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-elucid-design-audit.md)
  is committed; agent-approval density, remaining dialog/radii/motion
  consolidation and dark/light/contrast paint-level axe coverage are carries.
- Terminal automatic titles remain `Terminal N`; the shell/cwd-basename
  preference is deferred to **phase 5** (ledger ruling R8), not 2B.

## Gates and evidence

Run at `d5169ba` in the disposable Ubuntu 24.04.5 build rootfs (Rust 1.100.1,
Node 24.24.0 with npm 11.21.3, Tauri CLI 2.13.0 from `ui/node_modules`,
WebKitGTK 2.52.6; clean worktree). Evidence:
`/home/elam/tmp/elucid-t10-final-run/evidence/logs/gates-*.log`.

| Gate | Command | Verified result |
| --- | --- | --- |
| Format | `cargo fmt --all -- --check` | exit 0. |
| Rust tests | `cargo test --workspace` | exit 0; **920 passed, 0 failed, 0 ignored** across 98 `test result:` lines (73 test binaries + 17 doc-test suites); no warnings. |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0; no warnings. |
| UI typecheck | `(cd ui && npm exec tsc -- -b)` | exit 0. |
| UI tests | `npm --prefix ui test -- --run` | **59 files, 650 tests passed**, 0 failed. |
| UI lint | `npm --prefix ui run lint` | 0 errors; **4 pre-existing warnings** (`LanguageServersPanel.tsx` set-state-in-effect; `StructurePane.tsx` set-state-in-effect and missing `focusNode` dependency; `AiSheet.tsx` immutability). |
| UI build | `npm --prefix ui run build` | exit 0; existing large-chunk warning (index 1,292.89 kB, RapiDoc 737.39 kB). |

The final run used the full Playwright browser and `libnspr4`/`libnss3` in the
disposable build rootfs, so `fixture_e2e` passed. The earlier candidate counts
(915 passed/100 result lines in the rootfs; 917/102 in the host cross-check)
were candidate evidence and are **not** the final counts; the final
`d5169ba` rootfs run above is the release evidence. Dependency/licence checks:
the lockfile adds only first-party `engine-testing`; `engine` gains the
existing `rusqlite` as a dev-dependency; UI package files are unchanged.
`cargo deny check` passes advisories/bans/licences/sources; both
`npm --prefix ui audit` and `npm --prefix ui audit --omit=dev` report zero
vulnerabilities. Evidence: `dependency-diff.txt`,
`cargo-lock-added-names.txt`, `cargo-deny.log`, `npm-audit-*.log`.

## Provider support and limitations

| Provider | Run | Watch | Coverage | Debug |
| --- | --- | --- | --- | --- |
| Vitest | installed local binary; exact file + anchored `-t` item scope | Engine-managed | only with an installed coverage package (absent: explicit skip) | unavailable |
| Cargo | installed cargo; optional already-installed nextest (absent: explicit skip) | Engine-managed | only with installed `cargo-llvm-cov` (absent: explicit skip) | unavailable |
| CTRF | configured commands from `.engine/tests.json` | Engine-managed | only when a report/coverage is declared | unavailable |

- **Vitest.** Discovery uses local `list --json --includeTaskLocation`; runs
  use TAP + JSON reports. Vitest 5.1.2 has no line filter; item scope is the
  exact source file plus a fully anchored, regex-escaped literal full name via
  `-t`; line/column are navigation/gutter metadata. Identical full names in
  one file collapse. Older versions without locations use a bounded source
  scan with no locations and a visible locations-unavailable state.
- **Cargo.** Per-package roots; `cargo test ... -- --list`; exact target-kind
  selectors. Targetless Run All (including the root item) now appends
  `--no-fail-fast` for libtest, nextest and coverage targetless plans so bin/
  integration targets run after a failing lib target; selected target/test
  scopes keep the exact single-binary argv and omit it. This was verified live
  by F2's 7 results (5/1/1) and by the agent approval card showing
  `cargo test --color never --package t10-fixture --no-fail-fast`. Macro-
  generated tests have no marker; source-scan locations are used only where
  determinable. nextest remains optional and is never installed.
- **CTRF.** `.engine/tests.json` v1 is read-only and strictly validated;
  reports/coverage are confined to `.engine/test-reports/`. Reports must be
  valid and fresh after exit; missing/invalid/stale/empty reports and
  non-zero exits are errors, never passes. Report-only items are non-runnable;
  narrow scopes are visible errors with no whole-command fallback; coverage is
  only a declared `istanbul-json-summary`; CTRF 0.3.x is accepted and unknown
  keys rejected. Engine never writes `.engine/tests.json`. Root-only command
  catalogs are visible and runnable (the candidate bug is fixed by
  `3c7fc19`).
- **Coverage** is summary-only and never changes test pass/fail; no
  auto-install. **Debug** has no DAP implementation and is never faked.

The accepted limitation/ruling for the Cargo file-scope fallback is recorded
below and in the addendum.

## Watch and coverage semantics

Run is the default. Watch is Engine-managed (initial run, visible Watching
state, explicit Stop, debounce/coalescing, no overlap; only included project
files; generated/dependency directories and `.engine/test-reports/` excluded;
`.engine/tests.json` changes invalidate the catalog and stop watches without
auto-executing commands). Dependency-scoped filtering is deferred; the
accepted fallback is any included project-file change when dependency
metadata is unavailable. Live Watch on F1 started, showed Watching, reran once
after a project-file change ("Last trigger: project change (1 file)"), and
stopped with no further rerun on a later edit. Coverage is a summary, not
per-line; the live CTRF coverage run showed statements 75.0%, lines 80.0%,
branches 25.0% and functions 66.7% (parser basis points 8000/7500/2500/6666).

## No active-session requirement and evidence timing

Tests require an open project, not Start/preview/run-session/Story. Test runs
create no `run_sessions` row, preview node or session Story action, and do not
inherit preview-session `ENGINE_SESSION_ID`/OTLP variables. The service inserts
a project-linked `ActionKind::Command` with a synthetic session id and explicit
project root, then inserts one `Process` step **before the Action is ended**
(not before run start); the step records the run outcome and bounded output.
Failed, cancelled, compile-error, missing-tool and denied paths never fabricate
success. The live final check verified `run_sessions` = 0 without preview and
1 (preview only) while preview was active; the test Action used a distinct
synthetic session id and the preview stayed ready and served HTTP. The preview
was stopped afterward (state `stopped`).

## Project-switch and app-exit cleanup

Opening another project with live-observed active runs/watches is guarded by
`window.confirm`; the guard sees only runs/watches observed in this window
(the accepted single-window caveat — recent runs from another window are not
guarded). An idle switch shows no test-specific confirmation. Switch cancels
active runs/watches and leaves no test process group. The live check verified
an active slow run was cancelled by a project switch (Action failed at 3.6–4.2
s, no test child in the post-switch snapshot) and that idle switches show no
test-specific confirmation. The native guard dialog itself was not captured:
the synthetic Enter that submitted the project path was also absorbed by the
confirmation, so the switch proceeded; the dialog path rests on UI tests.
Graceful app-exit cleanup was **not** live-verified: `xdotool windowclose`
destroys the X window and the app died with a GDK BadDrawable error (not a
valid user exit); the Openbox/Xvfb harness did not deliver Alt+F4
(`_NET_ACTIVE_WINDOW` unsupported), so the app was stopped with the harness.
That failed attempt is retained (`processes/final-app-exit-crash-windowclose.txt`
and `processes/final-app-exit-note.txt`); the backend shutdown path and
process-group cleanup rest on unit/integration tests and the active-switch
cancellation evidence.

## In-memory results vs Action evidence and unknown-location contract

Catalogs, results, watches and recent runs are bounded app-session memory.
Restart rediscovers and does not fabricate statuses or rehydrate results from
Actions. Durable evidence is the project-linked Command Action + Process step;
there is no test-result DB table. The final live check verifies discovery makes
no Action, Run All/Rerun/Selected/Stop each make Actions with explicit project
roots and synthetic session ids, and no `run_sessions` row. The visible
locations-unavailable contract is implemented (C I-1) and live-verified on a
Cargo lib whose only test is macro-generated: the Tests view lists the root/
test and shows "Source locations unavailable" naming `Cargo / t10-unlocated`;
no location or gutter marker is invented. The final review A/C accepted the
fix; an item with no location opens no source link and is never given a marker.

## Cargo file-command fallback (controller ruling option b)

The final review A/C rejected `6f6015d` because the Cargo owning-target file
fallback was selected too broadly. `d5169ba` implements the controller's option
(b) ruling:

- fallback-capable roots are included only when **no** located runnable
  file/test target matches globally/provider-wide; overlapping workspace
  root/member roots do not add fallback roots when located targets exist;
- "Run tests in this file" may submit the provider's documented File-scope
  fallback for a capable root with no located target; the provided file target
  is authoritative and may run owning targets without located per-test items;
- the editor menu and command palette label it "Cargo owning-target fallback"
  instead of "No runnable test in this file";
- if no owning target exists (including non-Rust/unmapped files) the provider
  error is visibly surfaced even when the Tests view is inactive; no silent
  retry, whole-command/root broadening or fabricated tests;
- providers without a fallback keep the old no-target/no-action behavior;
  cursor, Watch, Coverage and whole-command scopes are not broadened;
- C I-2 adds the additive `ProviderStatus.file_scope_fallback` wire field
  (`fileScopeFallback`; Cargo true, Vitest/CTRF false), with `#[serde(default)]`
  and a tolerant legacy AgentPanel validator; the field is propagated through
  provider status and agent discovery/approval details.

**Accepted 2B limitation:** the UI cannot determine file→target ownership for
an arbitrary Cargo file without provider planning; no per-file
resolution/preview API is added in 2B. Provider errors are shown rather than
hidden. A future per-file provider resolution/preview API is required for
pre-flight ownership checks. The final live check verified the fallback path on
`t10-cargo-unlocated/src/lib.rs` (Action completed, 1 passed/1 test), the
fallback-only palette label, the unmapped `README.md` visible error with Tests
inactive, and overlapping `t10-cargo-overlap` member file run (only the located
member root, 1 passed, no spurious no-owner error).

## Agent approval contract

`run_tests` is approval-gated on every call through the existing per-call UI;
its structured details name provider/root/profile/scope and every command's
program, args, cwd and env **keys** (never values), plus preview/run ids and
expiry. `list_tests` reads an existing catalog without approval, joins an
existing discovery, and requests approval only when available-root discovery
would execute tooling (Build only); CTRF report reads/status-only reads need
no approval. `get_test_results` is read-only/bounded. Denial starts no process
and creates no run/Action; approved previewed runs start only after the
service consumes the preview. The final live check used the scripted local
provider `live-t10` and the Cargo tool arguments: the approval card showed the
exact `cargo test --color never --package t10-fixture --no-fail-fast` command,
working directory and no env keys; Approve created a second Cargo Action
(completed with an agent-reported failed test state); Deny showed "Denied test
run — The user denied this test run. It was not started; no process, test run
or Action was created." and the Cargo Action count stayed at 2. Real-model and
remote-consent behavior was not evaluated. The final tool count is 12.

## Final live-check result and blocking finding

The final installed `.deb` was exercised in the isolated Ubuntu 24.04.5 clean
rootfs with the prepared fixtures plus local unlocated/overlap Cargo fixtures.
Full environment, matrices, skips and evidence paths are in the
[final live-check record](../research/2026-12-21-test-explorer-live-check.md).
The 188-file host evidence tree is hash-recorded in
[2026-12-23-final-evidence-sha256.txt](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-evidence-sha256.txt).
The task's previously blocking findings are fixed and verified live:

1. Vitest Run All now gives **7 results (5 passed, 1 failed, 1 skipped)**;
   discovery remains **6** listed items (Vitest 5.1.2 static skip is
   result-only; it appears in the run counts/summary, not as a fabricated
   discovery item/gutter marker).
2. Cargo F2 Run All now gives **7 results (5 passed, 1 failed, 1 ignored/skip)**
   with `--no-fail-fast`; F2 compile-error discovery shows the `E0308` error
   and no pass.
3. CTRF root-only command catalogs are visible and runnable; unit run gave
   3 tests (1 passed/1 failed/1 skipped), coverage gave 3 tests (2 passed/
   1 skipped) and functions 66.7% (6666 bps); the six error canaries all came
   back failed/errored with no pass (invalid JSON, stale report, empty report,
   missing report, missing tool, non-zero exit with a fresh all-pass report).
4. C I-1/C I-2 and the option-(b) fallback paths were live-verified as above.

**BLOCKING live finding (new at `d5169ba`, final package `b7dc3e5`):**
Selected and Rerun Failed Vitest scopes include the filtered-out sibling tests
of the same file as skipped results. Run Selected on the leaf
`calculator > addition > adds two numbers` produced Action
`Tests: Vitest · 1 test` (completed) with summary `passed:1, skipped:3,
total:4`; the UI shows "1 passed · 3 skipped · 4 tests" and marks the other
`calc.test.ts` tests skipped. Rerun Failed on `calculator > fails on purpose`
produced Action `Tests: Vitest · rerun failed (1 test)` (failed) with summary
`failed:1, skipped:3, total:4`. The Task 10 live plan expected the selected/
rerun scope to reflect 1 selected test. The Action label says 1 test while the
summary contains 4. No product code was changed in Task 10 after observing
this; final review D must adjudicate it, and a fix requires a new package.
Evidence: `screenshots/2026-12-23-test-explorer-final-30-run-selected-siblings.png`,
`screenshots/2026-12-23-test-explorer-final-07-f1-rerun-failed.png`, `db/final-f1-action-attributes.txt`,
`db/final-test-action-summaries.txt`, `final-live-findings.txt`.

Other verified live paths: installed first run/no-session project open; F1
failure detail and source navigation to `src/calc.test.ts:15:3`; Rerun Failed;
Watch initial/rerun/stop; Stop/cancel with a running-process snapshot (Vitest
node/worker/watchdog present while running; none after cancel) and truthful
Stopped state, 0 tests, failed Action; preview-active isolation (preview
health + HTTP 200, distinct test session id, `run_sessions` unchanged); agent
approval/approval result/denial; active switch cancellation; process and file
before/after hashes; CTRF config/stale-report invariants; design screenshots.
Not live-verified/skipped: graceful app-exit cleanup (X11 harness limit, as
above), the native active-switch guard dialog (synthetic-Enter auto-accept),
a separately run CTRF smoke root (visible/enabled; unit and coverage roots
were run), a separate `list_tests` discovery-approval live card (the
`fileScopeFallback` wire field is covered by Rust/UI tests; C I-2 behavior was
live-verified), AT-SPI screen-reader automation (bus present, no client used),
nextest/cargo-llvm-cov/Vitest coverage packages (absent), and real-model agent
behavior. None is claimed as a pass.

## Packaging, SBOM and notices

- **Final release-tree commit:** `b7dc3e5` (SBOM-only commit on `d5169ba`;
  clean worktree; `SOURCE_DATE_EPOCH=1798031553`). Package built from this
  commit in the Ubuntu 24.04.5 build rootfs. Candidate `8a9e98f`/`52f4ac8` are
  history and not this package.
- **Final package:** `target/post-0.1-bundle/2026-12-23-b7dc3e5/`
  (`.deb`, `.rpm`, AppImage, pacman source tarball, `PKGBUILD`, `.SRCINFO`,
  locally built Arch package, `third-party-notices.md`, aggregate
  `engine-0.1.cdx.json`, `README.md`, `SHA256SUMS`). README documents the
  blocking live finding and pending D review.
- **Hashes (SHA-256):** deb
  `419e3339ac7a6a2f9669695a27abf3a9dd59439eed8782ae81e37a9786e5f920`,
  rpm `5051ed1dd0ef92503d4c9b8ab676835498c4d3da1bc581c84b322f534635993d`,
  AppImage `ad7eb241c2f16133b41620e183cb11b5ad704ef578e4b89dac36f48a2690eb98`,
  pacman source `bf6f04b053f6a014c8a2186d0a78b63975a53ba3acca50983b9dabbcea525738`,
  `PKGBUILD` `8c018db8e74d77770548b25053a835a81433bc647274931c66fa6665dc954792`,
  `.SRCINFO` `4c7d7f2f892022210a28d492d5700459304150a56531bc57bdb562e343e3c9d1`,
  Arch package `6e887562e5691007013e473e9c8d568440d8761c7acec794dfb63de7fdaf376c`,
  notices `545275ba188472c781bb60532587d1e2213086ca8a4d52b8c4b34ee9507b68f2`,
  aggregate SBOM `233bcca2dbbcdf17bccaa4cbde76c9c1acca52d3fcde0d8ee8f242c7d321a2a6`,
  bundle README `268e829edfdf4c11ece73389c9d69833b18db59ebf2f7958cb909b43e25d1d0e`;
  `SHA256SUMS` `b3d6866531dfedbd32b12e012d05a1e0280cdfceab36de28a6c366a07afc1da2`;
  all entries verify (`evidence/logs/package-sha256-check.log`).
  Arch package used the established local copy-only ownership workaround
  (`cp -a --no-preserve=ownership`); `.SRCINFO` is the generated file.
- **SBOM refresh (2026-12-23, source `d5169ba`, epoch 1798031308):** Rust
  **701**, UI **312**, JVM extension **19** (unchanged), OTel agent **64**
  (unchanged), aggregate **1,100** recursively. Generated with
  cargo-cyclonedx 0.5.10 and `npm sbom` (Node 24.24.0/npm 11.21.3); merged and
  all five BOMs validated with CycloneDX CLI 0.33.1 (output spec 1.6; UI spec
  1.5). Hashes: Rust `82ef1765e1f052942eea3457e463d5e1d6437ed88c9a40b5e800269e3254ab93`,
  UI `145a3663bfae3ec7a50147db44e8646b4f5290e681fbbc6bfd301d528e2d36a6`,
  aggregate `233bcca2…21a2a6`. `docs/release/sbom/README.md` and notices were
  updated for final 2B wording/counts; `engine-testing` is first-party and not
  a third-party row; the aggregate does not assert an Engine licence. Tools are
  cargo-cyclonedx 0.5.10 and CycloneDX CLI 0.33.1 (not "CLI 1.6").
- **Clean install:** in the disposable Ubuntu 24.04.5 rootfs, `dpkg -r engine`
  (2A) exit 0; `apt-get install` of this `.deb` exited 100 because the rootfs's
  unrelated `openssh-client` postinst fails under single-UID `bwrap` and leaves
  **`openssh-client 1:9.6p1-3ubuntu13.20 install ok half-configured`**;
  `dpkg -C` reports that half-configured package. `engine 0.1.0` is
  `install ok installed`; `ldd` shows no missing libraries; the installed
  binary equals the deb payload
  (`489989d1e721dcd44f53d9939f5f63f9f8cccc484962c31fded8bdbb6bad2100`); the
  installed notices, aggregate SBOM, OTel licence report and both JVM agent JARs
  match the release tree. Desktop entry: `Name=Elucid`,
  `Exec=engine-desktop`. **Do not read this as `dpkg -C` clean.**
- **Other formats:** RPM, AppImage, pacman tarball and Arch package were built
  and hashed; only the `.deb` was clean-installed/live-driven. Their embedded
  resource/binary launch depth is not claimed.
- **Retention/rollback:** 2A `2026-12-22-e8991aa/` and candidate
  `2026-12-23-8a9e98f/` are retained; final, 2A and candidate were copied
  off-target to `/home/elam/tmp/elucid-t10-final-run/packages-backup/` with
  verified `SHA256SUMS`. 2A remains the rollback package.
- **Status:** local, unsigned, not published/pushed/AUR; package `0.1.0`;
  licence/public-source and macOS signing open/external. Final 2B sign-off is
  not claimed; final review D is pending.

## Final-review status and known limitations

- Final scoped reviews: **A accepted** `d5169ba`; **B accepted** `d5169ba`
  (B-M1/B-M2/B-M3 closed; B-M4 id-map safe); **C accepted** `d5169ba` (C I-1/I-2
  closed; design pass accepted; its three-theme/contrast axe carry remains
  noted; its two finalization gates — addendum option-(b) ruling and
  52f4ac8-as-history — are addressed here and in the addendum). **Final review
  D is pending.**
- The new selected/rerun skipped-siblings finding above is blocking for
  Task 10/2B acceptance until D adjudicates or a fix/repackage occurs.
- Accepted carries: 2A terminal-title preference to phase 5; generic 2A and
  Task 1–4 ledger residuals (process/parser/CTRF/watch/provider limits);
  LC-1 Vitest 6-discovery/7-run static skip accepted by final review B; no
  Debug/DAP; coverage summary-only; no auto-install; single-window
  project-guard/recent-run caveat; no per-file Cargo ownership pre-flight;
  scripted agent only; no process snapshots for graceful app exit; no
  dark/light/contrast axe paint-level coverage; vendor `node_modules` is not
  committed (lockfile + SHA manifest and usage notes are).
- Final package was built before the selected/rerun finding was observed; any
  code fix invalidates it and requires a new release-tree commit, gates, SBOM,
  package, clean install and focused live rerun. Do not overwrite 2A or the
  candidate/final history.

## Rollback

Rollback package: phase 2A at
`target/post-0.1-bundle/2026-12-22-e8991aa/` (also copied off-target with
verified hashes). Reinstall explicitly with `sudo apt install --reinstall
./Engine_0.1.0_amd64.deb` (same 0.1.0 version). Source rollback target is
`e8991aa` (docs `a7c0e3e`); do not rewrite shared branch history. No
test-result table or `run_sessions` row was added for Test Explorer; the final
check confirms `run_sessions` contains only the preview session (stopped). The
ungraceful X11 windowclose attempt left an Action Running in the disposable DB;
that attempt is not a normal user exit.
