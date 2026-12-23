# Test Explorer live check — final Task 10 package, 2026-12-23

Live-window verification of phase 2B on the final Task 10 package built from
release-tree commit `b7dc3e5` (code/design head `d5169ba`), following the
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md).
This is the Task 10 evidence record for the final package; final review D and
the final 2B sign-off are **not** claimed. The final live check found a
blocking selected/rerun-scope issue documented below.

## Environment and isolation

- **Package:** `target/post-0.1-bundle/2026-12-23-b7dc3e5/Engine_0.1.0_amd64.deb`,
  SHA-256 `419e3339ac7a6a2f9669695a27abf3a9dd59439eed8782ae81e37a9786e5f920`,
  clean-installed in the disposable Ubuntu 24.04.5 rootfs
  (`/home/elam/tmp/elucid-t10-final-run/rootfs-ubuntu2404`). Installed
  `/usr/bin/engine-desktop` SHA-256
  `489989d1e721dcd44f53d9939f5f63f9f8cccc484962c31fded8bdbb6bad2100`,
  byte-identical to the deb payload. Tools: Rust 1.100.1, Node 24.24.0, Tauri
  CLI 2.13.0, WebKitGTK `2.52.6-0ubuntu0.24.04.2`, Xvfb `:98` (1600×1000×24,
  TCP), Openbox, xdotool and ImageMagick `import`. WebKit flags:
  `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`,
  `WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
  `LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`.
- **Isolation:** all runs used the disposable rootfs copy inside
  `bwrap --unshare-user --uid 0 --gid 0`; the live project and live app data
  were never mounted, opened or written. Fixtures and the vendored Vitest
  5.1.2 tree were copied inside the rootfs at
  `/home/elam/t10/stage/main/projects/<fixture>`; the vendor path is
  `<stage>/vendor/vitest/node_modules`. Two extra coder-created fixtures,
  `t10-cargo-unlocated` (macro-only test + README) and `t10-cargo-overlap`
  (workspace root + member), exercised C I-1/C I-2 and the overlapping-root
  fix; they are committed with the final fixture set. The CTRF error canary
  copy `t10-ctrf-errors-run` was fresh and its read-only config/stale report
  were preserved.
- **App data:** `/root/.local/share/dev.engine.desktop` inside the rootfs. A
  fresh first-run instance was used; a later relaunch showed onboarding with
  no project open (project/test statuses are app-session memory). The final
  DB had **24 test Actions**, **1 preview `run_sessions` row (stopped)** and
  one scripted agent session. One Action (`Tests: Vitest · all`) is `running`
  in the disposable DB from the invalid `xdotool windowclose` X11 crash
  attempt described below; it is not a normal user-exit result.
- **Wrappers/evidence:** final-run wrapper/trigger harness under
  `/home/elam/tmp/elucid-t10-final-run/harness/`; evidence under
  `/home/elam/tmp/elucid-t10-final-run/evidence/` (`logs/`, `db/`,
  `processes/`, `files/`, `package/`, `skips/`, `screenshots/`). The committed
  screenshots are under `docs/research/screenshots/2026-12-23-test-explorer-final-*`.
  Fixture harness/README/sources and manifests are in
  [notes](../superpowers/notes/2026-12-21-test-explorer/livecheck-fixtures/).
  The durable SHA-256 manifest of the 188-file evidence root is
  [2026-12-23-final-evidence-sha256.txt](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-evidence-sha256.txt).
- **Agent:** scripted local provider `live-t10` (kind
  `open_ai_compatible`, base URL `http://127.0.0.1:18094/v1`, model
  `scripted-model`), seeded into the disposable DB; prepared
  `agent_stub.py` with the Cargo `run_tests` arguments. No real model, remote
  consent or API key. The stub logs are `evidence/logs/agent-stub-cargo*.log`
  and `agent-stub-cargo-requests.jsonl`.

## Fixture and flow results

`Pass` means observed behaviour matched the expectation; `FAIL` is a blocking
finding; `not run` means the branch was not exercised. No skip is called a
pass.

| Fixture / flow | Planned expectation | Observed | Evidence |
| --- | --- | --- | --- |
| Installed first run | clean onboarding, no session | **Pass:** final design onboarding, `NO SESSION`, no data. | [`final-01`](screenshots/2026-12-23-test-explorer-final-01-first-run.png) |
| F1 project open, no session | Tests work without Start; no Action | **Pass:** 6 items in 3 files, all not run; `run_sessions` 0; Actions 0. | [`final-02`](screenshots/2026-12-23-test-explorer-final-02-project-open-no-session.png), [`final-03`](screenshots/2026-12-23-test-explorer-final-03-tests-discovered.png) |
| F1 Run All | 7 results (5 passed, 1 failed, 1 skipped) | **Pass:** Action `Tests: Vitest · all` failed, summary 1 failed/5 passed/1 skipped/7 tests; discovery still 6 (static skip result-only). | [`final-04`](screenshots/2026-12-23-test-explorer-final-04-f1-run-all.png) |
| F1 failure detail + source navigation | failure text and correct file/line | **Pass:** failure detail and source link; opening it activated `src/calc.test.ts` at line 15 (gutter markers visible). | [`final-05`](screenshots/2026-12-23-test-explorer-final-05-f1-failure-detail.png), [`final-06`](screenshots/2026-12-23-test-explorer-final-06-f1-source-nav.png) |
| F1 Rerun Failed | only failed id; new run | **FAIL (new finding):** Action created as `Tests: Vitest · rerun failed (1 test)` but summary is 1 failed/3 skipped/4 tests. | [`final-07`](screenshots/2026-12-23-test-explorer-final-07-f1-rerun-failed.png), `db/final-test-action-summaries.txt` |
| F1 Run Selected | one selected leaf; summary 1 selected | **FAIL (new finding):** Action `Tests: Vitest · 1 test` completed, but summary is 1 passed/3 skipped/4 tests; siblings shown skipped in tree. | [`final-30`](screenshots/2026-12-23-test-explorer-final-30-run-selected-siblings.png), `db/final-f1-action-attributes.txt` |
| F1 Watch | initial run, watching state, one debounced rerun, explicit stop, no rerun after stop | **Pass:** Watching + "Last trigger: project change (1 file)"; one rerun; stopped; later edit made no new Action. | [`final-08`](screenshots/2026-12-23-test-explorer-final-08-f1-watch.png), [`final-09`](screenshots/2026-12-23-test-explorer-final-09-f1-watch-rerun.png), `db/final-f1-watch-actions.txt`, `db/final-f1-watch-after-stop-count.txt` |
| F1 coverage availability | Coverage disabled with exact reason if no package | **Pass (reason):** menu shows `coverage provider package (@vitest/coverage-v8 or @vitest/coverage-istanbul) is not installed`; explicit skip. | evidence screenshot / `skips/vitest-coverage-absent.txt` |
| F2 Cargo tree | 7 tests across lib/bin/integration | **Pass:** `t10-fixture:lib` 5, `t10-fixture:bin` 1, `integration:test` 1. | [`final-10`](screenshots/2026-12-23-test-explorer-final-10-f2-cargo-tree.png) |
| F2 Cargo Run All | 7 results (5/1/1) with `--no-fail-fast` | **Pass:** 1 failed/5 passed/1 skipped/7 tests; bin and integration ran after the failing lib target. Agent approval card showed `cargo test --color never --package t10-fixture --no-fail-fast`. | [`final-11`](screenshots/2026-12-23-test-explorer-final-11-f2-cargo-run-all.png), `db/final-test-action-summaries.txt` |
| F2 Cargo compile error | visible compile error, no pass | **Pass:** exit 101, `error[E0308]: mismatched types`, `could not compile t10-cargo-compile-error (lib)`; no test result. | [`final-12`](screenshots/2026-12-23-test-explorer-final-12-f2-compile-error.png) |
| C I-1 locations unavailable | visible note for non-empty root with no located tests; no invented marker | **Pass:** macro-only Cargo lib shows "Source locations unavailable — No source locations were reported for Cargo / t10-unlocated…"; tree still lists the test; no marker. | [`final-13`](screenshots/2026-12-23-test-explorer-final-13-c1-locations-unavailable.png) |
| C I-2 Cargo file fallback | fallback-only label; run fallback; no whole-command broadening | **Pass:** palette `Run tests in the active file (Cargo owning-target fallback)` / detail "Cargo owning-target fallback for this file"; running it produced `Tests: Cargo · src/lib.rs` completed, 1 passed/1 test. | [`final-14`](screenshots/2026-12-23-test-explorer-final-14-c2-palette-fallback.png), [`final-15`](screenshots/2026-12-23-test-explorer-final-15-c2-fallback-run.png) |
| C I-2 unmapped file error | provider no-owner error visible with Tests inactive; no broadening | **Pass:** README.md (no owning target) showed the editor `role=alert` "no discovered tests in file README.md (no test location was determinable and no owning target with discovered tests matched)" while Explorer was active; no whole-command/root fallback. | [`final-16`](screenshots/2026-12-23-test-explorer-final-16-c2-unmapped-error.png) |
| Overlapping Cargo roots | located member file runs only member, no spurious no-owner error | **Pass:** opening `crates/api/src/lib.rs` showed the normal palette label (not fallback); run produced `Tests: Cargo · crates/api/src/lib.rs` completed, 1 passed/1 test; root package stayed not run. | [`final-17`](screenshots/2026-12-23-test-explorer-final-17-overlap-tree.png), [`final-18`](screenshots/2026-12-23-test-explorer-final-18-overlap-run.png) |
| F3 CTRF root-only tree | 3 command roots visible/runnable | **Pass:** CTRF coverage/smoke/unit roots visible; no "No tests detected"; unit root ran. | [`final-19`](screenshots/2026-12-23-test-explorer-final-19-ctrf-tree.png) |
| F3 CTRF unit | unit command gives 3 tests (1/1/1), failed run | **Pass:** Action failed, 1 failed/1 passed/1 skipped/3 tests; tree shows report items. | [`final-20`](screenshots/2026-12-23-test-explorer-final-20-ctrf-unit-run.png) |
| F3 CTRF coverage | coverage summary; functions 6666 bps | **Pass:** Coverage profile action completed, 3 tests (2 passed/1 skipped); summary Lines 80.0%, Statements 75.0%, Branches 25.0%, Functions 66.7% (basis points 8000/7500/2500/6666). | [`final-21`](screenshots/2026-12-23-test-explorer-final-21-ctrf-coverage-summary.png), `db/final-ctrf-actions.txt` |
| F3 CTRF smoke root | smoke command 3 tests (2/1) | **not separately run:** root visible/enabled; unit and coverage roots exercised the provider. | `final-19` |
| F3 CTRF error canaries | invalid/stale/empty/missing/missing-tool/non-zero all non-pass | **Pass:** all six Actions failed/errored with truthful errors: invalid JSON; stale report not modified; empty report (0 tests); missing report; missing tool ENOENT; non-zero exit with fresh all-pass report (summary 2 passed but state errored, no unqualified pass). Config and stale report unchanged; only expected reports written. | [`final-22`](screenshots/2026-12-23-test-explorer-final-22-ctrf-errors-run.png), `db/final-ctrf-errors-evidence.txt`, `files/tests-json-ctrf-errors-{before,after}.sha256` |
| Stop/cancel slow Vitest | running then truthful Stopped; process group gone | **Pass:** running snapshot showed Vitest node + worker + watchdog (PGID leader); after Stop the Action failed, summary 0 tests, UI "Stopped"/"Run error: test run cancelled"; no test child in after snapshot. | [`final-23`](screenshots/2026-12-23-test-explorer-final-23-cancel-running.png), [`final-24`](screenshots/2026-12-23-test-explorer-final-24-cancel-stopped.png), `processes/final-cancel-running*.txt` |
| Preview-active coexistence | preview healthy; test Action not a session action; run_sessions unchanged | **Pass:** top bar `Session live`, preview `ready dev (npm) … http:3217`, preview HTTP returned the fixture page; test Action had a distinct synthetic session id; `run_sessions` stayed 1 (preview only); preview stopped afterward (state stopped, port closed). | [`final-25`](screenshots/2026-12-23-test-explorer-final-25-preview-active.png), [`final-26`](screenshots/2026-12-23-test-explorer-final-26-preview-plus-tests.png), `db/final-preview-*` |
| Agent Cargo approval | structured details + exact argv; Approve runs | **Pass:** approval card showed provider/root/profile/scope, preview/run ids, expiry, full `cargo test --color never --package t10-fixture --no-fail-fast`, cwd and no env keys; Approve created a second Cargo Action (failed test state truthfully reported). | [`final-27`](screenshots/2026-12-23-test-explorer-final-27-agent-cargo-approval.png), [`final-28`](screenshots/2026-12-23-test-explorer-final-28-agent-cargo-approved.png) |
| Agent denial | no process/run/Action | **Pass:** second approval denied; card "Denied test run… no process, test run or Action was created."; Cargo Action count stayed 2; `run_sessions` did not increase. | [`final-29`](screenshots/2026-12-23-test-explorer-final-29-agent-cargo-denied.png), `db/final-agent-cargo-actions-after-deny.txt` |
| Active project switch | guard and cancellation | **Partial:** switch while slow test active cancelled the run (Action failed ~3.6 s; no test child in post-switch snapshot). The native `window.confirm` dialog was not captured: the synthetic Enter that submitted the project path was also absorbed by the confirmation. This is a harness limitation, not a claimed pass for the dialog. | `db/final-active-switch-run-sessions.txt`, `processes/final-active-switch-after.txt`, `skips/pointer-limits.txt` |
| Graceful app exit | terminate active test group on app exit | **not verified:** `xdotool windowclose` destroys the X window (app died with GDK BadDrawable; post-crash snapshot still showed the Vitest group and Action Running, then the tool namespace ended). Alt+F4 was not delivered by the Openbox/Xvfb harness (`_NET_ACTIVE_WINDOW` unsupported); app stopped with the harness. Failed attempt retained; do not claim a pass. | `processes/final-app-exit-note.txt`, `processes/final-app-exit-crash-windowclose.txt`, `logs/app-final.log` |
| Restart | statuses are app-session memory; fresh discovery | **Pass (coarse):** relaunch showed onboarding with no project open; no test history/status was rehydrated. | [`final-31`](screenshots/2026-12-23-test-explorer-final-31-relaunch.png) |
| File/process invariants | config/source unchanged; expected tool writes; no child after stop/switch | **Pass:** F1 source diff only the deliberate watch comment in `calc.test.ts`; F2 source unchanged (Cargo `target/` grew 0→136 files); CTRF config byte-identical, only expected report files appeared; `T10_SHELL_PROBE` never created; no test child in stop/switch after snapshots. | `files/*-{before,after}.sha256`, `files/*-target-files-*`, `processes/*` |

The complete screen sequence is in the evidence `screenshots/` directory; 32
selected images are committed under `docs/research/screenshots/` with the
`2026-12-23-test-explorer-final-` prefix. The final-50 relaunch and final-49
running-before-exit images are included for the restart/exit notes.

## Final review status and blocking finding

- **Scoped final reviews:** A accepted `d5169ba`; B accepted `d5169ba`; C
  accepted `d5169ba` (design pass accepted; three-theme/contrast axe carry
  remains). Final D is pending; final 2B sign-off is not claimed.
- **Blocking live finding:** selected/Rerun Failed Vitest scopes include the
  filtered-out siblings of the same file as skipped results. Run Selected:
  Action label `Tests: Vitest · 1 test`, summary `passed:1, skipped:3,
  total:4`; Rerun Failed: label `Tests: Vitest · rerun failed (1 test)`, summary
  `failed:1, skipped:3, total:4`. The Task 10 plan expected the selected/rerun
  scope to reflect 1 selected test. This is a new finding against `d5169ba`;
  final review D must adjudicate it and a fix requires a new package.
- **C I-2 propagation:** the additive `file_scope_fallback`/
  `fileScopeFallback` provider capability and wire field (Cargo true;
  Vitest/CTRF false, serde-defaulted and legacy-tolerant in the agent panel)
  is covered by Rust/UI tests; the final live check verified the Cargo
  fallback behavior/labels and overlapping-root suppression. No separate
  `list_tests` discovery-approval live card was captured.
- **Option (b) accepted limitation:** no per-file file→target ownership
  pre-flight in 2B; provider no-owning-target errors are visible; a future
  per-file provider resolution/preview API is required. This is recorded in
  the addendum and release record.

## Explicit skips and limits

- **nextest** absent (Cargo without nextest tested; nextest branch explicit
  skip); **cargo-llvm-cov** absent (Cargo coverage skip); **Vitest coverage
  packages** absent (UI shows exact unsupported reason; explicit skip). CTRF
  declared coverage was exercised.
- **Graceful app exit**: not live-verified (X11 harness limits above).
- **AT-SPI/screen reader:** bus processes exist in the rootfs, but no
  screen-reader automation was used; formal accessibility rests on the UI/axe
  suites.
- **Real-model agent:** not evaluated; scripted local provider only.
- **RPM/AppImage/Arch live launch:** not performed; hashes/resources only.
- **CTRF smoke root** not separately run (visible/enabled; unit and coverage
  ran). **`list_tests` discovery approval** not separately live-driven.
- **Process snapshots** were captured inside the app-session PID namespace;
  graceful exit could not be driven. The invalid `windowclose` crash snapshot
  is retained and not counted as a pass.

## Package, evidence and acceptance

Clean-install/SBOM/hash details are in the
[final release record](../release/2026-12-21-test-explorer.md). Only the
`.deb` was clean-installed and live-driven. The final package is unsigned, not
published, not pushed and not in the AUR. 2A and candidate packages remain
retained; final/2A/candidate were copied off-target with verified
`SHA256SUMS`. This record does **not** claim final 2B acceptance or program
completion; final review D must decide the blocking finding and then the final
sign-off.
