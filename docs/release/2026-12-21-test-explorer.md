# Elucid (Engine 0.1 codebase) — Test Explorer final Task 10 build

Status: **final 2B sign-off (phase 2B closure) and local, unsigned Linux package
build** of branch `build/engine-0.1` at release-tree commit
`9b676612b7497da8b23c5393e29de7589eab0bf8` (`9b67661`; SBOM-only commit on the
final code/design `4e54f35a1136826874292a088726c0854a70214a`). Final scoped
reviews A and C accepted `d5169ba`; final review B accepted `4e54f35`;
**final review D accepted the final package (`9b67661`), code (`4e54f35`) and
docs (`3909413`) with residual non-blocking evidence-record corrections folded
into this sign-off docs commit. Phase 2B is signed off and closed; this sign-off
docs commit is the phase 3 closure baseline.** This is not a new approved Engine
release version and not whole-program completion. The package version remains
`0.1.0`; artifacts are unsigned, not published, not pushed and not in the AUR.
The Engine licence/public-source decision and macOS signing/notarization remain
open/external. The package README was frozen before D acceptance; its
"Not final 2B sign-off" line and its gate parenthetical are superseded by this
final record, with package bytes and hashes unchanged.

The blocking finding in the previous Task 10 package (`b7dc3e5`: Vitest Run
Selected and Rerun Failed included filtered-out sibling tests as skipped) was
fixed by `4e54f35` and is live-verified on this package: Run Selected is **1
passed / 1 test** and Rerun Failed is **1 failed / 1 test**. Final review D
accepted this final package and code. The earlier Task 10 package `b7dc3e5` and
docs commit `15acbeb` are history, as are candidate `8a9e98f`/`e0233a8` and the
stale SBOM commit `52f4ac8`.

Phase 2B is the Test Explorer increment on top of phases 1 and 2A. Phases 3–9
and the deferred remote-access phase 10 are not complete. Links:
[Test Explorer plan](../superpowers/plans/2026-12-21-test-explorer.md),
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md),
[Elucid workspace program](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md),
[final live-check record](../research/2026-12-21-test-explorer-live-check.md),
[accepted-decisions addendum (Revision 4)](../superpowers/notes/2026-12-21-test-explorer/test-explorer-accepted-decisions.md).

## Scope and history

- Product range: `a7c0e3e..4e54f35` (Tasks 1–9 plus the accepted design pass
  `57e46f5`/`5aaa20a`, live-check fixes `3c7fc19`, final-review fixes `6f6015d`,
  A/C Cargo-file-fallback fix `d5169ba`, and the selected-scope result fix
  `4e54f35`). Release-tree commit `9b67661` adds only the refreshed final SBOM;
  no product/design code after `4e54f35`.
- History, not the final release tree/package: `b7dc3e5` (release-tree commit
  for `d5169ba`) and docs `15acbeb`, which recorded the earlier final Task 10
  run and its selected/rerun finding; candidate release tree `8a9e98f`,
  product `deb223e`, docs `e0233a8`; stale intermediate SBOM commit `52f4ac8`
  (on `6f6015d`). Do not present any of those as the final package.
- Delivered: Tests view/tree (provider → root → file → suite → test), filters,
  lazy discovery, explicit Refresh, visible locations-unavailable note, gutter/
  inline markers, source navigation, command palette actions, selected-test
  strip; Test Results tab with Run All/Rerun Failed/Stop/Show Test Results,
  recent runs, failure detail, bounded output and coverage summary; Vitest,
  Cargo (optional installed nextest) and CTRF providers; Engine-managed Watch
  and capability-gated Coverage; project-scoped in-process Test Service that
  requires an open project but no preview session and never writes
  `run_sessions`; approval-gated agent tools `list_tests`, `run_tests`,
  `get_test_results` (12 tools total) and structured `runTests`/`discoverTests`
  approval details. No Debug/DAP, embedded Vitest UI, per-line coverage,
  auto-install or snapshot-update flags.
- Accepted design pass: `57e46f5` refined topbar/statusbar (48px/24px,
  identity/context/session → command bar → tool icons → quiet status; chrome
  tokens for all themes; accessible names/shortcuts retained); `5aaa20a` applied
  the top-five audit follow-ups (typography floor, left rail, pane headers/code
  tabs, empty states, Tests toolbar). The
  [design audit](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-elucid-design-audit.md)
  is committed. Agent-approval density, remaining dialog/radii/motion
  consolidation and dark/light/contrast paint-level axe coverage are carries.
- Terminal automatic titles use manual > OSC > cwd/shell basename > `Terminal N`; phase 5 implements the deferred shell/cwd-basename
  preference is deferred to **phase 5** (ledger R8), not 2B.

## Gates and evidence (final, 4e54f35)

Run in the disposable Ubuntu 24.04.5 build rootfs (Rust 1.100.1, Node 24.24.0
with npm 11.21.3, Tauri CLI 2.13.0, WebKitGTK 2.52.6; clean worktree). Evidence:
`/home/elam/tmp/elucid-t10-final-4e54f35/evidence/logs/gates-*.log`.

| Gate | Command | Verified result |
| --- | --- | --- |
| Format | `cargo fmt --all -- --check` | exit 0. |
| Rust tests | `cargo test --workspace` | exit 0; **926 passed, 0 failed, 0 ignored**. The log has **100 lines containing `test result:`**: 98 actual Cargo summary lines (**73 test binaries + 17 doc-test suites + 8 shell-integration child re-execution summaries**) and 2 embedded test-output matches. No warnings. The previous `d5169ba` count was 920/0/0. |
| Clippy | `cargo clippy --workspace --all-targets -- -D warnings` | exit 0; no warnings. |
| UI typecheck | `(cd ui && npm exec tsc -- -b)` | exit 0. |
| UI tests | `npm --prefix ui test -- --run` | **59 files, 650 tests passed**, 0 failed. |
| UI lint | `npm --prefix ui run lint` | 0 errors; **4 pre-existing warnings** (`LanguageServersPanel.tsx`; `StructurePane.tsx` ×2; `AiSheet.tsx`). |
| UI build | `npm --prefix ui run build` | exit 0; existing large-chunk warning. |

The final run used the full Playwright browser and `libnspr4`/`libnss3` in the
disposable build rootfs. Dependency/licence checks: the lockfile adds only
first-party `engine-testing`; `engine` gains the existing `rusqlite` as a
dev-dependency; UI package files are unchanged. `cargo deny check` passes
advisories/bans/licences/sources; both npm audits report zero vulnerabilities.
Evidence in the final root: `logs/dependency-diff.txt`,
`logs/cargo-lock-added-names.txt`, `logs/cargo-deny.log`,
`logs/npm-audit-all.log`, `logs/npm-audit-prod.log`. These audit logs were copied
from the `d5169ba` final-run evidence root because the dependency inputs are
unchanged across `d5169ba`, `4e54f35` and `9b67661` (identical hashes of
`Cargo.lock`, `Cargo.toml`, `ui/package.json`, `ui/package-lock.json`;
`git diff --name-only d5169ba..4e54f35 -- Cargo.toml Cargo.lock ui/package.json
ui/package-lock.json crates apps` lists only `crates/engine/src/testing.rs`; the
source proof is `logs/dependency-audit-SOURCE.txt`). They were not rerun in the
final root (docs-only evidence-record correction; no dependency change).

## Provider support and limitations

| Provider | Run | Watch | Coverage | Debug |
| --- | --- | --- | --- | --- |
| Vitest | installed local binary; exact file + anchored `-t` item scope | Engine-managed | only with an installed coverage package (absent: explicit skip) | unavailable |
| Cargo | installed cargo; optional already-installed nextest (absent: explicit skip) | Engine-managed | only with installed `cargo-llvm-cov` (absent: explicit skip) | unavailable |
| CTRF | configured commands from `.engine/tests.json` | Engine-managed | only when a report/coverage is declared | unavailable |

- **Vitest.** Discovery uses local `list --json --includeTaskLocation`; runs
  use TAP + JSON reports. Vitest 5.1.2 has no line filter; item scope is the
  exact source file plus a fully anchored, regex-escaped literal full name via
  `-t`; line/column are navigation/gutter metadata. Identical full names in one
  file collapse. Older versions without locations use a bounded source scan
  with no locations and a visible locations-unavailable state. Explicit scopes
  now drop provider-reported filtered-out siblings (see the selected-scope fix
  below).
- **Cargo.** Per-package roots; `cargo test ... -- --list`; exact target-kind
  selectors. Targetless Run All appends `--no-fail-fast` for libtest, nextest
  and coverage targetless plans so bin/integration targets run after a failing
  lib target; selected target/test scopes keep the exact single-binary argv and
  omit it. This was verified live by F2's 7 results (5/1/1) and by the agent
  approval card showing `cargo test --color never --package t10-fixture
  --no-fail-fast`. Macro-generated tests have no marker; source-scan locations
  are used only where determinable. nextest remains optional and is never
  installed.
- **CTRF.** `.engine/tests.json` v1 is read-only and strictly validated;
  reports/coverage are confined to `.engine/test-reports/`. Reports must be
  valid and fresh after exit; missing/invalid/stale/empty reports and non-zero
  exits are errors, never passes. Report-only items are non-runnable; narrow
  scopes are visible errors with no whole-command fallback; coverage is only a
  declared `istanbul-json-summary`; CTRF 0.3.x is accepted and unknown keys
  rejected. Engine never writes `.engine/tests.json`. Root-only command
  catalogs are visible and runnable. Coverage summary is only shown for a
  coverage-profile run.
- **Coverage** is summary-only and never changes test pass/fail; no
  auto-install. **Debug** has no DAP implementation and is never faked.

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
pre-flight ownership checks. Final review B accepted the implementation at
`4e54f35`. The final live check verified the fallback path on
`t10-cargo-unlocated/src/lib.rs` (Action completed, 1 passed/1 test), the
fallback-only palette label, the unmapped `README.md` visible error with Tests
inactive, and the overlapping `t10-cargo-overlap` member file run (only the
located member root, 1 passed, no spurious no-owner error).

## Selected-scope result fix (final review D blocking finding on b7dc3e5)

The final live check on the previous package `b7dc3e5` found that Vitest Run
Selected and Rerun Failed labeled an Action as 1 test but ingested the
filtered-out sibling tests of the same file as skipped (`1 passed/3 skipped/4
tests` and `1 failed/3 skipped/4 tests`). `4e54f35` restricts explicit-scope
result ingestion in the shared Test Service path: for `Items`/`Failed` scopes
only selected leaf tests and descendants of selected suites are accepted;
provider-reported filtered-out siblings are dropped before catalog-item
resolution, record mutation or result-event emission. Broad `All`/`File`/root
scopes remain unfiltered; run-level error sentinels are retained; missing
selected items still synthesize `NotRun`; dropped results emit no events. The
fix includes tests for TAP/leaf/Failed/suite/artifact/run-level/Run All
behavior.

Live verification on this package:
- **Run Selected** on leaf `calculator > addition > adds two numbers`:
  Action `Tests: Vitest · 1 test`, completed, summary `passed:1, skipped:0,
  total:1` (1 passed/1 test).
- **Rerun Failed**: Action `Tests: Vitest · rerun failed (1 test)`, failed,
  summary `failed:1, skipped:0, total:1` (1 failed/1 test).
- Run All remains 7 results (5 passed/1 failed/1 skipped); discovery remains 6.
Evidence: `db/final-test-action-summaries.txt`, the genuine Run Selected and
Rerun Failed attributes in `db/final-run-selected-attributes.txt` and
`db/final-rerun-failed-attributes.txt` (the previous mislabeled Run All capture is
retained as `db/final-run-selected-attributes-wrong-run-all.txt`), and committed
screenshots `2026-12-23-test-explorer-final-9b67661-07-f1-run-selected.png` and
`-08-f1-rerun-failed.png`. No new blocking live finding was observed. Final
review D accepted this final package and code; final 2B sign-off is recorded.

## Watch and coverage semantics

Run is the default. Watch is Engine-managed (initial run, visible Watching
state, explicit Stop, debounce/coalescing, no overlap; only included project
files; generated/dependency directories and `.engine/test-reports/` excluded;
`.engine/tests.json` changes invalidate the catalog and stop watches without
auto-executing commands). Dependency-scoped filtering is deferred; the
accepted fallback is any included project-file change when dependency metadata
is unavailable. Live Watch on F1 started, showed Watching, reran once after a
project-file change ("Last trigger: project change (1 file)"), and stopped with
no further Action after a later edit. Coverage is a summary, not per-line; the
live CTRF coverage profile showed statements 75.0%, lines 80.0%, branches 25.0%
and functions 66.7% (basis points 7500/8000/2500/6666).

## No active-session requirement and evidence timing

Tests require an open project, not Start/preview/run-session/Story. Test runs
create no `run_sessions` row, preview node or session Story action, and do not
inherit preview-session `ENGINE_SESSION_ID`/OTLP variables. The service inserts
a project-linked `ActionKind::Command` with a synthetic session id and explicit
project root, then inserts one `Process` step **before the Action is ended**
(not before run start); the step records the run outcome and bounded output.
Failed, cancelled, compile-error, missing-tool and denied paths never fabricate
success. The final live check verified `run_sessions` = 0 with no preview and
1 (preview only) while preview was active; the test Action used a distinct
synthetic session id and the preview stayed ready and served HTTP. The preview
was stopped afterward (state `stopped`, port closed).

## Project-switch cleanup and app exit

Opening another project with live-observed active runs/watches is guarded by
`window.confirm`; the guard sees only runs/watches observed in this window (the
accepted single-window caveat). An idle switch shows no test-specific
confirmation. The final live check cancelled a slow run by an active project
switch (Action failed at 4.5 s; no test child in the post-switch snapshot) and
showed no test-specific dialog for idle switches. The native guard dialog itself
was not captured: the synthetic Enter that submitted the project path was also
absorbed by the confirmation, so the switch proceeded; the dialog path rests on
UI tests. Graceful app-exit cleanup was **not** live-verified in this run:
`xdotool windowclose` destroys the X window and previously produced a GDK
BadDrawable crash; the Openbox/Xvfb harness did not deliver Alt+F4
(`_NET_ACTIVE_WINDOW` unsupported), so the app was stopped with the harness.
The prior failed-attempt evidence and harness limitation remain recorded; no
app-exit pass is claimed.

## In-memory results vs Action evidence and locations-unavailable contract

Catalogs, results, watches and recent runs are bounded app-session memory.
Restart rediscovers and does not fabricate statuses or rehydrate results from
Actions. Durable evidence is the project-linked Command Action + Process step;
there is no test-result DB table. The final live check verifies discovery makes
no Action, Run All/Run Selected/Rerun Failed/Watch/Stop/agent runs each make
Actions with explicit project roots and synthetic session ids, and no
`run_sessions` row beyond the preview. The visible locations-unavailable
contract is implemented (C I-1) and live-verified on a Cargo lib whose only
test is macro-generated: the Tests view lists the root/test and shows "Source
locations unavailable" naming `Cargo / t10-unlocated`; no location or gutter
marker is invented. The genuine Run Selected attributes are in
`evidence/db/final-run-selected-attributes.txt` (Action
`01MAJ87VQH1RPWZY3A2ZQPG25K`, completed, summary 1 passed/0 skipped/1 total);
the previous mislabeled Run All capture is retained only as
`final-run-selected-attributes-wrong-run-all.txt`. Rerun Failed is documented in
`final-rerun-failed-attributes.txt` (Action `01MAJ88F554X3QN7Z2PQ1PVK9N`, failed,
1 failed/0 skipped/1 total).

## Agent approval contract

`run_tests` is approval-gated on every call through the existing per-call UI;
its structured details name provider/root/profile/scope and every command's
program, args, cwd and env **keys** (never values), plus preview/run ids and
expiry. `list_tests` reads an existing catalog without approval, joins an
existing discovery, and requests approval only when available-root discovery
would execute tooling (Build only); CTRF report reads/status-only reads need
no approval. `get_test_results` is read-only/bounded. Denial starts no process
and creates no run/Action; approved previewed runs start only after the service
consumes the preview. The final live check used the scripted local provider
`live-t10` and Cargo tool arguments: the approval card showed the exact
`cargo test --color never --package t10-fixture --no-fail-fast` command,
working directory and no env keys; Approve created a second Cargo Action
(failed test state truthfully reported); Deny showed the denial message and no
third Cargo Action was created. Real-model and remote-consent behavior was not
evaluated. The final tool count is 12.

## Final live-check result

The final installed `.deb` was exercised in the isolated Ubuntu 24.04.5 clean
rootfs with the prepared fixtures plus the final unlocated/overlap Cargo
fixtures. Full environments, matrices, skips and evidence paths are in the
[final live-check record](../research/2026-12-21-test-explorer-live-check.md).
The 165-file host evidence tree is hash-recorded in
[2026-12-23-final-9b67661-evidence-sha256.txt](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-9b67661-evidence-sha256.txt).

Verified: no-session first run/project open; F1 discovery 6 and Run All **7
results (5 passed/1 failed/1 skipped)**; static skip result-only; failure detail
and source navigation to `src/calc.test.ts:15:3`; Run Selected **1 passed/1
test**; Rerun Failed **1 failed/1 test**; Watch initial/rerun/stop; Cargo F2
discovery 7 and Run All **7 (5/1/1)** with `--no-fail-fast`; Cargo compile error
E0308; C I-1 visible locations-unavailable note; C I-2 fallback label/run
(1 passed/1 test), unmapped README visible error with Tests inactive, and
overlapping root/member suppression (1 passed, no spurious error); CTRF
root-only commands, unit root **3 tests (1/1/1)**, coverage root **3 tests
(2/1)** with functions **66.7% (6666 bps)**, and six error canaries all
failed/errored; stop/cancel with running Vitest node/worker/watchdog and no
child after; active switch cancellation; preview-active isolation (preview
ready + HTTP, distinct synthetic test session id, `run_sessions` 1 preview row,
stopped afterward); agent Cargo approval/approval result/denial; file/config
invariants; 35 final screenshots. No new blocking live finding.

Explicit skips/limits: graceful app-exit cleanup not live-verified (X11 harness,
as above); native active-switch guard dialog auto-accepted by the synthetic
Enter; CTRF smoke root visible/enabled but not separately run (unit and coverage
roots ran); separate `list_tests` discovery-approval live card not captured;
real-model agent not evaluated; nextest/cargo-llvm-cov/Vitest coverage packages
absent; AT-SPI bus present but no screen-reader automation; RPM/AppImage/Arch
not live-launched. None is claimed as a pass.

## Packaging, SBOM and notices

- **Final code/design:** `4e54f35a1136826874292a088726c0854a70214a`.
- **Final release-tree commit:** `9b676612b7497da8b23c5393e29de7589eab0bf8`
  (`9b67661`; SBOM-only commit on `4e54f35`; clean worktree;
  `SOURCE_DATE_EPOCH=1798034443`). Package built from this commit in the Ubuntu
  24.04.5 build rootfs.
- **Final package:** `target/post-0.1-bundle/2026-12-23-9b67661/`
  (`.deb`, `.rpm`, AppImage, pacman source tarball, `.SRCINFO`, `PKGBUILD`,
  locally built Arch package, `third-party-notices.md`, aggregate
  `engine-0.1.cdx.json`, `README.md`, `SHA256SUMS`). `.SRCINFO` was verified
  byte-identical to the build rootfs's generated file. The package README was
  frozen before D acceptance; its pending-D text is superseded by this sign-off
  record and the package bytes are unchanged.
- **Hashes (SHA-256):** deb
  `32c711dbfaa42da1cddfea37871033ec85eea094a724ee82d143f2d4b9948348`,
  rpm `377eedf2c6d0b64733ec3431127d5ea515bee0a718c2b6f16020a99d877e1442`,
  AppImage `1ccb063fba4df3c488dbd0e754d0f35c1f6e41e7492c05c99fcbd4234349caee`,
  pacman source `89ea4a4fe4227d06de40f9af5099a4527f3b274e55f1d13529a7f72b69c3d5f5`,
  `PKGBUILD` `f00f1e8902150238e30c030d930836c81a6d298f4ba2a9192c3bd7f3f2ae2b94`,
  `.SRCINFO` `fbdc68079740abb0cd6824c3ae3bfad78afd2adaa93be16ba7a092dc1bbc421c`,
  Arch package `ec4751246f111827d9c7c0ba538c3f7830d811cb532fbf0da62da8f3f78be1dd`,
  notices `545275ba188472c781bb60532587d1e2213086ca8a4d52b8c4b34ee9507b68f2`,
  aggregate SBOM `d1c3af806a99932175ec876ada3780c9e44cbc354a630eadc1ff7670fff116f9`,
  bundle README `948a87ac5dfed6d891784d53765b7a608ec190b6ec507fb9241f4c3844d032dd`;
  `SHA256SUMS` `944f9c3b67efd0fdd8118ff74f9c5f8eec27f9230e68bc5381f1f25435d68d1e`;
  all entries verify (`evidence/logs/package-sha256-check.log`). The Arch
  package used the established local copy-only ownership workaround. The
  package README hash remains `948a87ac5dfed6d891784d53765b7a608ec190b6ec507fb9241f4c3844d032dd`;
  it was frozen before D acceptance. Its "Not final 2B sign-off" line and its
  parenthetical gate accounting (73 test binaries + 17 doc-test suites) are
  superseded by this final sign-off record: 100 raw matches = 98 actual summary
  lines (73 test binaries + 17 doc-test suites + 8 shell-integration child
  re-execution summaries) + 2 embedded matches; 926 total. Package bytes and
  hashes were not changed for these docs-only corrections.
- **SBOM refresh (2026-12-23, source `4e54f35`):** Rust **701**, UI **312**, JVM
  extension **19** (unchanged), OTel agent **64** (unchanged), aggregate
  **1,100** recursively. Generated with cargo-cyclonedx 0.5.10 and `npm sbom`
  (Node 24.24.0/npm 11.21.3); merged and all five BOMs validated with CycloneDX
  CLI 0.33.1 (output spec 1.6; UI spec 1.5). The final provenance log
  `evidence/logs/sbom-provenance.txt` records cargo-cyclonedx **0.5.10**
  (corrected from a blank capture using the generated Rust BOM metadata; no SBOM
  bytes changed). Hashes: Rust
  `3f145c2adffb005f292168822a08398be4de76800641410ae29723f3144df169`,
  UI `f5a819efb010fbe630fc98d0098665d9bb610debca7ac54f963d2c0c329751b8`,
  aggregate `d1c3af80…ff116f9`. `docs/release/sbom/README.md` and notices were
  updated for final 2B wording/counts; `engine-testing` is first-party and not
  a third-party row; the aggregate does not assert an Engine licence. Tools are
  cargo-cyclonedx 0.5.10 and CycloneDX CLI 0.33.1.
- **Clean install:** in the disposable Ubuntu 24.04.5 rootfs, `dpkg -r engine`
  (2A) exit 0; `apt-get install` of this `.deb` exited 100 because the rootfs's
  unrelated `openssh-client` postinst fails under single-UID `bwrap` and leaves
  **`openssh-client 1:9.6p1-3ubuntu13.20 install ok half-configured`**;
  `dpkg -C` reports that half-configured package. `engine 0.1.0` is
  `install ok installed`; `ldd` shows no missing libraries; the installed
  binary equals the deb payload
  (`abbec380b3aba436d1a41bd208eb99b2c280647082f4e6b76406c26c82ff493b`);
  installed notices, aggregate SBOM, OTel licence report and both JVM agent
  JARs match the release tree. Desktop entry: `Name=Elucid`,
  `Exec=engine-desktop`. **Do not read this as `dpkg -C` clean.**
- **Other formats:** RPM, AppImage, pacman tarball and Arch package were built
  and hashed; only the `.deb` was clean-installed/live-driven.
- **Retention/rollback:** 2A `2026-12-22-e8991aa/`, previous Task 10 package
  `2026-12-23-b7dc3e5/` and candidate `2026-12-23-8a9e98f/` are retained; final,
  2A, previous Task 10 and candidate were copied off-target to
  `/home/elam/tmp/elucid-t10-final-4e54f35/packages-backup/` with verified
  `SHA256SUMS`. 2A remains the rollback package.
- **Status:** local, unsigned, not published/pushed/AUR; package `0.1.0`;
  licence/public-source and macOS signing open/external. Final 2B sign-off is
  accepted by final review D; the package remains final and unchanged. Phases
  3–9 and phase 10 remain pending.

## Final-review status and known limitations

- Final scoped reviews: **A accepted** `d5169ba`; **C accepted** `d5169ba` (C
  I-1/I-2 closed; design pass accepted; its three-theme/contrast axe carry
  remains noted); **B accepted** `4e54f35` (the selected-scope fix and the
  Cargo file-fallback resolution); **D accepted** the final package `9b67661`,
  code `4e54f35` and docs `3909413` (residual non-blocking evidence-record
  corrections folded into this sign-off docs commit). **Final 2B sign-off is
  recorded; phase 2B is closed.** The selected/
  rerun-scope finding from the `b7dc3e5` live check is resolved by `4e54f35`
  and verified live; no new blocking live finding.
- Accepted carries: 2A terminal-title preference to phase 5; generic 2A and
  Task 1–4 ledger residuals; LC-1 Vitest 6-discovery/7-run static skip accepted
  by final review B; no Debug/DAP; coverage summary-only; no auto-install;
  single-window project-guard caveat; no per-file Cargo ownership pre-flight;
  scripted agent only; no graceful app-exit live pass; no separate
  `list_tests` discovery-approval live card; no dark/light/contrast axe
  paint-level coverage; vendor `node_modules` is not committed (lockfile + SHA
  manifest and usage notes are).
- This package was built from `9b67661` after the selected-scope fix and was
  accepted by final review D; the package remains final and unchanged. Any
  further code fix would require a new release-tree commit, gates, SBOM,
  package, clean install and focused live rerun. Do not overwrite 2A or history
  packages.
- Final D evidence-record corrections (docs/evidence only): dependency-audit logs
  copied from the `d5169ba` root with an unchanged-input source note; genuine
  Run Selected/Rerun Failed attributes written and the mislabeled capture
  retained as such; gate accounting corrected; SBOM provenance cargo-cyclonedx
  0.5.10 recorded; historical plan/addendum Task 5/interface wording marked
  historical; SBOM README's old 3f8407e paragraph marked historical. None changed
  product code, design, package bytes or hashes.

## Rollback

Rollback package: phase 2A at
`target/post-0.1-bundle/2026-12-22-e8991aa/` (also copied off-target with
verified hashes). Reinstall explicitly with `sudo apt install --reinstall
./Engine_0.1.0_amd64.deb` (same 0.1.0 version). Source rollback target is
`e8991aa` (docs `a7c0e3e`); do not rewrite shared branch history. No
test-result table or `run_sessions` row was added for Test Explorer; the final
check confirms `run_sessions` contains only the preview session (stopped).
