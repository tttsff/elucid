# Test Explorer live check — final Task 10 package, 2026-12-23 (9b67661 / 4e54f35)

Live-window verification of phase 2B on the final Task 10 package built from
release-tree commit `9b67661` (final code/design `4e54f35`), following the
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md).
Final scoped reviews A and C accepted `d5169ba`; B accepted `4e54f35`; final
review D accepted the final package (`9b67661`), code (`4e54f35`) and docs
(`3909413`) with residual non-blocking evidence-record corrections folded into
the final 2B sign-off docs commit. Final 2B sign-off is recorded. The previous
blocking finding on `b7dc3e5` (selected/rerun scope included filtered-out
siblings) is fixed by `4e54f35` and live-verified here. `b7dc3e5`/`15acbeb` are
history.

## Environment and isolation

- **Package:** `target/post-0.1-bundle/2026-12-23-9b67661/Engine_0.1.0_amd64.deb`,
  SHA-256 `32c711dbfaa42da1cddfea37871033ec85eea094a724ee82d143f2d4b9948348`,
  clean-installed in the disposable Ubuntu 24.04.5 rootfs
  (`/home/elam/tmp/elucid-t10-final-4e54f35/rootfs-ubuntu2404`). Installed
  `/usr/bin/engine-desktop` SHA-256
  `abbec380b3aba436d1a41bd208eb99b2c280647082f4e6b76406c26c82ff493b`,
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
  `<stage>/vendor/vitest/node_modules`. The final fixture set includes the two
  coder-created `t10-cargo-unlocated` (macro-only test + README) and
  `t10-cargo-overlap` (workspace root + member) fixtures. The CTRF error canary
  copy `t10-ctrf-errors-run` was fresh; its read-only config and stale report
  were preserved.
- **App data:** `/root/.local/share/dev.engine.desktop` inside the rootfs. The
  final live check used a fresh app-data directory; the aborted 15:05 launch DB
  is retained separately as `partial-attempt-1505/`. The final DB had **22
  Actions**, **1 preview `run_sessions` row (stopped)**, and one scripted agent
  session. Only the preview row is a run session; test Actions use synthetic
  session ids. The app was stopped with the harness after the live checks (no
  graceful app-exit pass was claimed).
- **Wrappers/evidence:** final-run wrapper/trigger harness under
  `/home/elam/tmp/elucid-t10-final-4e54f35/harness/`; evidence under
  `/home/elam/tmp/elucid-t10-final-4e54f35/evidence/` (`logs/`, `db/`,
  `processes/`, `files/`, `package/`, `skips/`, `screenshots/`). The committed
  final screenshots are under
  `docs/research/screenshots/2026-12-23-test-explorer-final-9b67661-*` (35
  images, new names; the previous 32 images remain history). Fixture
  harness/README/sources and manifests are in
  [notes](../superpowers/notes/2026-12-21-test-explorer/livecheck-fixtures/).
  The durable SHA-256 manifest of the 165-file evidence root is
  [2026-12-23-final-9b67661-evidence-sha256.txt](../superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-9b67661-evidence-sha256.txt).
- **Agent:** scripted local provider `live-t10` (kind
  `open_ai_compatible`, base URL `http://127.0.0.1:18094/v1`, model
  `scripted-model`), seeded into the disposable DB; `agent_stub.py` with the
  Cargo `run_tests` arguments. No real model, remote consent or API key. Logs
  are `evidence/logs/agent-stub-cargo.log` and
  `agent-stub-cargo-requests.jsonl`.

## Fixture and flow results

`Pass` means observed behaviour matched the expectation; `not run` means the
branch was not exercised. No skip is called a pass.

| Fixture / flow | Planned expectation | Observed | Evidence |
| --- | --- | --- | --- |
| Installed first run | clean onboarding, no session | **Pass:** final design onboarding, `NO SESSION`, no data. | [`final-01`](screenshots/2026-12-23-test-explorer-final-9b67661-01-first-run.png) |
| F1 project open, no session | Tests work without Start; no Action | **Pass:** 6 items in 3 files, all not run; `run_sessions` 0; Actions 0. | [`final-02`](screenshots/2026-12-23-test-explorer-final-9b67661-02-project-open-no-session.png), [`final-03`](screenshots/2026-12-23-test-explorer-final-9b67661-03-tests-discovered.png) |
| F1 Run All | 6 discovery / 7 results (5 passed, 1 failed, 1 skipped) | **Pass:** Action `Tests: Vitest · all` failed, summary 1 failed/5 passed/1 skipped/7 tests; discovery still 6 (static skip result-only). | [`final-04`](screenshots/2026-12-23-test-explorer-final-9b67661-04-f1-run-all.png) |
| F1 failure detail + source navigation | failure text and correct file/line | **Pass:** failure detail and source link; opening it activated `src/calc.test.ts` at line 15 (gutter markers visible). | [`final-05`](screenshots/2026-12-23-test-explorer-final-9b67661-05-f1-failure-detail.png), [`final-06`](screenshots/2026-12-23-test-explorer-final-9b67661-06-f1-source-nav.png) |
| F1 Run Selected | one selected leaf; summary 1 selected | **Pass:** Action `Tests: Vitest · 1 test`, completed, summary 1 passed/0 skipped/1 total; siblings are not marked skipped. | [`final-07`](screenshots/2026-12-23-test-explorer-final-9b67661-07-f1-run-selected.png), `db/final-run-selected-attributes.txt` (genuine Run Selected action), `db/final-run-selected-attributes-wrong-run-all.txt` (retained mislabeled capture) |
| F1 Rerun Failed | only failed id; summary 1 selected | **Pass:** Action `Tests: Vitest · rerun failed (1 test)`, failed, summary 1 failed/0 skipped/1 total. | [`final-08`](screenshots/2026-12-23-test-explorer-final-9b67661-08-f1-rerun-failed.png), `db/final-rerun-failed-attributes.txt`, `db/final-test-action-summaries.txt` |
| F1 profiles / coverage availability | Coverage disabled with exact reason if no package | **Pass (reason):** menu shows `coverage provider package (@vitest/coverage-v8 or @vitest/coverage-istanbul) is not installed`; explicit skip. | [`final-09`](screenshots/2026-12-23-test-explorer-final-9b67661-09-f1-profiles.png), `skips/vitest-coverage-absent.txt` |
| F1 Watch | initial run, watching state, one debounced rerun, explicit stop, no rerun after stop | **Pass:** Watching + "Last trigger: project change (1 file)"; one rerun; stopped; later edit made no new Action. | [`final-10`](screenshots/2026-12-23-test-explorer-final-9b67661-10-f1-watch.png), [`final-11`](screenshots/2026-12-23-test-explorer-final-9b67661-11-f1-watch-rerun.png), [`final-12`](screenshots/2026-12-23-test-explorer-final-9b67661-12-f1-watch-stopped.png) |
| F2 Cargo tree | 7 tests across lib/bin/integration | **Pass:** `t10-fixture:lib` 5, `t10-fixture:bin` 1, `integration:test` 1. | [`final-16`](screenshots/2026-12-23-test-explorer-final-9b67661-16-f2-cargo-tree.png) |
| F2 Cargo Run All | 7 results (5/1/1) with `--no-fail-fast` | **Pass:** 1 failed/5 passed/1 skipped/7 tests; bin and integration ran after the failing lib target. Agent approval card showed `cargo test --color never --package t10-fixture --no-fail-fast`. | [`final-17`](screenshots/2026-12-23-test-explorer-final-9b67661-17-f2-cargo-run-all.png), `db/final-test-action-summaries.txt` |
| F2 Cargo compile error | visible compile error, no pass | **Pass:** exit 101, `error[E0308]: mismatched types`, `could not compile`; no test result. | [`final-18`](screenshots/2026-12-23-test-explorer-final-9b67661-18-f2-compile-error.png) |
| C I-1 locations unavailable | visible note for non-empty root with no located tests; no invented marker | **Pass:** macro-only Cargo lib shows "Source locations unavailable — No source locations were reported for Cargo / t10-unlocated…"; tree still lists the test; no marker. | [`final-19`](screenshots/2026-12-23-test-explorer-final-9b67661-19-c1-locations-unavailable.png) |
| C I-2 Cargo file fallback | fallback-only label; run fallback; no whole-command broadening | **Pass:** palette `Run tests in the active file (Cargo owning-target fallback)` / detail "Cargo owning-target fallback for this file"; running it produced `Tests: Cargo · src/lib.rs` completed, 1 passed/1 test. | [`final-20`](screenshots/2026-12-23-test-explorer-final-9b67661-20-c2-palette-fallback.png), [`final-21`](screenshots/2026-12-23-test-explorer-final-9b67661-21-c2-fallback-run.png) |
| C I-2 unmapped file error | provider no-owner error visible with Tests inactive; no broadening | **Pass:** README.md (no owning target) showed the editor `role=alert` "no discovered tests in file README.md (no test location was determinable and no owning target with discovered tests matched)" while Explorer was active; no whole-command/root fallback. | [`final-22`](screenshots/2026-12-23-test-explorer-final-9b67661-22-c2-unmapped-error.png) |
| Overlapping Cargo roots | located member file runs only member, no spurious no-owner error | **Pass:** opening `crates/api/src/lib.rs` showed the normal palette label (not fallback); run produced `Tests: Cargo · crates/api/src/lib.rs` completed, 1 passed/1 test; root package stayed not run. | [`final-23`](screenshots/2026-12-23-test-explorer-final-9b67661-23-overlap-tree.png), [`final-24`](screenshots/2026-12-23-test-explorer-final-9b67661-24-overlap-palette.png), [`final-25`](screenshots/2026-12-23-test-explorer-final-9b67661-25-overlap-run.png) |
| F3 CTRF root-only tree | 3 command roots visible/runnable | **Pass:** CTRF coverage/smoke/unit roots visible; no "No tests detected"; unit root ran. | [`final-26`](screenshots/2026-12-23-test-explorer-final-9b67661-26-ctrf-tree.png) |
| F3 CTRF unit root | unit command gives 3 tests (1/1/1), failed run | **Pass:** Action failed, 1 failed/1 passed/1 skipped/3 tests; rootId `ctrf:unit`, commandCount 1. | [`final-27`](screenshots/2026-12-23-test-explorer-final-9b67661-27-ctrf-unit-run.png) |
| F3 CTRF coverage profile | coverage summary; functions 6666 bps | **Pass:** Coverage-profile Action `Tests: CTRF · all · coverage` completed, 3 tests (2 passed/1 skipped); summary Lines 80.0%, Statements 75.0%, Branches 25.0%, Functions 66.7% (basis points 8000/7500/2500/6666). | [`final-28`](screenshots/2026-12-23-test-explorer-final-9b67661-28-ctrf-coverage-summary.png), `db/final-test-action-summaries.txt` |
| F3 CTRF smoke root | smoke command 3 tests (2/1) | **not separately run:** root visible/enabled; unit and coverage roots exercised the provider. | `final-26` |
| F3 CTRF error canaries | invalid/stale/empty/missing/missing-tool/non-zero all non-pass | **Pass:** all six Actions failed/errored with truthful errors; config and stale report unchanged; only expected reports written. | [`final-29`](screenshots/2026-12-23-test-explorer-final-9b67661-29-ctrf-errors-run.png), `db/final-ctrf-errors.txt`, `files/t10-ctrf-errors-{before,after}.sha256` |
| Stop/cancel slow Vitest | running then truthful Stopped; process group gone | **Pass:** running snapshot showed Vitest node + worker + watchdog; after Stop the Action failed, summary 0 tests, UI "Stopped"/"Run error: test run cancelled"; no test child in after snapshot. | [`final-13`](screenshots/2026-12-23-test-explorer-final-9b67661-13-cancel-running.png), [`final-14`](screenshots/2026-12-23-test-explorer-final-9b67661-14-cancel-stopped.png), `processes/final-cancel-*` |
| Active project switch | guard/cancellation and cleanup | **Partial:** active slow run was cancelled (Action failed at 4.5 s; no test child in post-switch snapshot). The native guard dialog was not captured: the synthetic Enter that submitted the project path was also absorbed by the confirmation. | [`final-15`](screenshots/2026-12-23-test-explorer-final-9b67661-15-active-switch.png), `processes/final-active-switch-*`, `skips/pointer-limits.txt` |
| Preview-active coexistence | preview healthy; test Action not a session action; run_sessions unchanged | **Pass:** top bar `Session live`, preview `ready ... http:3217`, preview HTTP returned the fixture page; test Action had a distinct synthetic session id; `run_sessions` stayed 1 (preview only); preview stopped afterward (state stopped, port closed). | [`final-30`](screenshots/2026-12-23-test-explorer-final-9b67661-30-preview-active.png), [`final-31`](screenshots/2026-12-23-test-explorer-final-9b67661-31-preview-plus-tests.png), `db/final-run-sessions.txt`, `logs/preview-http.txt` |
| Agent Cargo approval | structured details + exact argv; Approve runs | **Pass:** approval card showed provider/root/profile/scope, preview/run ids, expiry, full `cargo test --color never --package t10-fixture --no-fail-fast`, cwd and no env keys; Approve created a second Cargo Action (failed test state truthfully reported). | [`final-32`](screenshots/2026-12-23-test-explorer-final-9b67661-32-agent-panel.png), [`final-33`](screenshots/2026-12-23-test-explorer-final-9b67661-33-agent-approval.png), [`final-34`](screenshots/2026-12-23-test-explorer-final-9b67661-34-agent-approved.png) |
| Agent denial | no process/run/Action | **Pass:** second approval denied; card "Denied test run… no process, test run or Action was created."; Cargo Action count stayed 2; `run_sessions` did not increase. | [`final-35`](screenshots/2026-12-23-test-explorer-final-9b67661-35-agent-denied.png), `db/final-agent-actions-after-deny.txt` |
| Graceful app exit | terminate active test group on app exit | **not verified:** X11 harness cannot drive a graceful Tauri exit (`xdotool windowclose` destroys the window; previous attempt produced a GDK BadDrawable crash; Alt+F4 not delivered). App stopped with the harness; failed-attempt evidence remains under the prior root; do not claim a pass. | `skips/pointer-limits.txt` |
| File/process invariants | config/source unchanged; expected tool writes; no child after stop/switch | **Pass:** F1 source diff only the deliberate watch comment in `calc.test.ts`; F2 source unchanged (pre-existing target remained 136 files); CTRF config unchanged and only expected reports appeared; CTRF error config/stale report unchanged; final snapshot has no test child. | `files/final-invariants-summary.txt`, `processes/final-after-all.txt` |

The complete screen sequence is in the evidence `screenshots/` directory; 35
selected images are committed under `docs/research/screenshots/` with the
`2026-12-23-test-explorer-final-9b67661-` prefix (the previous `final-` images
remain history).

## Final review status and resolved finding

- **Scoped final reviews:** A accepted `d5169ba`; C accepted `d5169ba`; B
  accepted `4e54f35`; D accepted the final package (`9b67661`), code
  (`4e54f35`) and docs (`3909413`). Final 2B sign-off is recorded; phase 2B is
  closed. The residual D evidence-record corrections are folded into the sign-off
  docs commit and do not change package or product bytes.
- **Resolved finding:** The `b7dc3e5` package failed live when Vitest Run
  Selected and Rerun Failed ingested filtered-out sibling tests as skipped.
  `4e54f35` fixes explicit-scope result ingestion; this live check confirms
  Run Selected 1 passed/1 test and Rerun Failed 1 failed/1 test, while Run All
  remains 7 results (5/1/1) and discovery 6. No new blocking live finding was
  observed. The genuine selected attributes are in
  `db/final-run-selected-attributes.txt`; the earlier Run All capture is retained
  only as `db/final-run-selected-attributes-wrong-run-all.txt`.
- **C I-2 propagation:** the additive `file_scope_fallback`/
  `fileScopeFallback` provider capability and wire field (Cargo true;
  Vitest/CTRF false, serde-defaulted and legacy-tolerant in the agent panel)
  is covered by Rust/UI tests; the final live check verified the Cargo fallback
  behavior/labels and overlapping-root suppression. No separate `list_tests`
  discovery-approval live card was captured.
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
- **Active-switch guard dialog**: not captured (synthetic-Enter auto-accept).
- **CTRF smoke root**: not separately run (unit and coverage roots ran).
- **`list_tests` discovery approval**: not separately live-driven.
- **AT-SPI/screen reader:** bus processes exist in the rootfs, but no
  screen-reader automation was used; formal accessibility rests on the UI/axe
  suites.
- **Real-model agent:** not evaluated; scripted local provider only.
- **RPM/AppImage/Arch live launch:** not performed; hashes/resources only.

## Package, evidence and acceptance

Clean-install/SBOM/hash details are in the
[final release record](../release/2026-12-21-test-explorer.md). Only the
`.deb` was clean-installed and live-driven. The final package is unsigned, not
published, not pushed and not in the AUR. 2A, the previous Task 10 package
`b7dc3e5`, and the candidate remain retained; final/2A/previous/candidate were
copied off-target with verified `SHA256SUMS`. Final review D accepted the
package and recorded final 2B sign-off; this record is the live-check evidence
for that sign-off. Phases 3–9 and phase 10 remain pending; whole-program
completion is not claimed.
