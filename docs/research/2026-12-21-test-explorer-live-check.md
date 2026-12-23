# Test Explorer live check — Task 10 candidate, 2026-12-23

Live-window verification of phase 2B on the candidate package built from
release-tree commit `8a9e98f` (product code `deb223e`), following the
[Test Explorer design](../superpowers/specs/2026-12-21-test-explorer-design.md)
and the [candidate release record](../release/2026-12-21-test-explorer.md).
This is a **Task 10 candidate** check, not final 2B acceptance and not
whole-program completion. Three blocking findings are recorded below; the final
whole-branch review, its fix wave and a rerun on the final package are still
required.

## Environment and isolation

- **Package:** `target/post-0.1-bundle/2026-12-23-8a9e98f/Engine_0.1.0_amd64.deb`,
  SHA-256 `6bb4b394518be84589022e3cb97891637ae304af51053ab356a23eec508d2d92`,
  clean-installed in the disposable clean Ubuntu 24.04.5 rootfs
  (`/home/elam/tmp/elucid-t10/rootfs-ubuntu2404`). Installed binary
  `/usr/bin/engine-desktop` SHA-256
  `ec433644a1182e2c148171838185d5caf9382d17cf9e54290730f94c83c08f92`,
  byte-identical to the deb payload. Tools: Rust 1.100.1, Node 24.24.0, Tauri
  CLI 2.13.0, WebKitGTK `2.52.6-0ubuntu0.24.04.2`, Xvfb `:98` (1600×1000×24,
  TCP), Openbox, xdotool and ImageMagick `import`. WebKit flags:
  `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`,
  `WEBKIT_DISABLE_COMPOSITING_MODE=1`, `WEBKIT_DISABLE_DMABUF_RENDERER=1`,
  `LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe`.
- **Isolation:** every run used the disposable rootfs copy inside
  `bwrap --unshare-user --uid 0 --gid 0`; the live project
  `/home/elam/dsh-work/neelconsulting` and live app data
  `/home/elam/.local/share/dev.engine.desktop` were never mounted, opened or
  written. Fixtures and the vendored Vitest 5.1.2 tree were copied **inside**
  the rootfs by `stage-fixtures.sh` at
  `/home/elam/t10/stage/main/projects/<fixture>`; the vendor path is
  `<stage>/vendor/vitest/node_modules` and the three Vitest fixture
  `node_modules` links resolve there. App data was
  `/root/.local/share/dev.engine.desktop` inside the rootfs and was recreated
  between the F1 and F2/F3/app instances.
- **Wrappers/evidence:** Task 10 retargets of the 2A X11/app wrappers live under
  `/home/elam/tmp/elucid-t10/harness/` (`engine-t10-x11-exec.sh`,
  `engine-t10-xvfb-98.sh`, `engine-t10-live-run.sh`,
  `engine-t10-cargo-run.sh`, `engine-t10-xdo.sh`). The Cargo wrapper mounts
  only the read-only Rust toolchain plus the pinned Node 24 and a fresh
  `CARGO_HOME`; it exposes no live project/data. Evidence is under
  `/home/elam/tmp/elucid-t10/evidence/` (`logs/`, `db/`, `files/`, `package/`,
  `screenshots/`, `skips/`). The fixture harness is committed under
  [notes](../superpowers/notes/2026-12-21-test-explorer/livecheck-fixtures/);
  its `SHA256SUMS` manifest covers 55 source files (node_modules excluded) and
  its fixture-only self-check was re-run for this pass: **21/21 groups passed**
  (`evidence/logs/fixture-selfcheck.log`). The self-check is not the live
  check.
- **Agent:** scripted local provider `live-t10` (kind
  `open_ai_compatible`, base URL `http://127.0.0.1:18094/v1`, model
  `scripted-model`), seeded into the disposable DB; the prepared
  `agent_stub.py` ran with `agent-tool-args-vitest.json`. No real model,
  remote consent or API key was used. The stub alternates a `run_tests` call
  and a generic final message; its prose is not authoritative.

## Fixture and flow results

`Pass` means the observed live behaviour matched the expectation; `FAIL` is a
blocking finding; `not run` means the candidate pass stopped there or the
tool/path was absent. No skipped branch is recorded as a pass.

| Fixture / flow | Planned expectation | Observed | Evidence |
| --- | --- | --- | --- |
| F1 `t10-vitest` discovery | 6 listed items (static skip omitted by Vitest 5.1.2) | **Pass:** 6 items in 3 files (`src/calc.test.ts` 3, `src/session-env.test.ts` 1, `src/space name.test.ts` 2), all not run, no session. | [`02-tests-discovered`](screenshots/2026-12-23-test-explorer-02-tests-discovered.png) |
| F1 Run All | 7 results (5 passed, 1 failed, 1 skipped) | **FAIL:** 14 results — 10 passed, 1 failed, 1 errored, 2 skipped — plus run-level error "a test command exited with a non-zero status without a reported test failure". The Action is `Tests: Vitest · all` failed (285 ms). The fixture's manual run in the same rootfs produced correct JSON 7 (5/1/1); Vitest 5.1.2 TAP emits `not ok 1 - file.ts # time=… {` and the TAP parser treats those file/suite lines as tests, dropping nested suite prefixes. | [`03-run-all-results`](screenshots/2026-12-23-test-explorer-03-run-all-results.png), `evidence/logs/vitest-manual-repro.log`, DB `f1-runall-attrs.json` |
| F1 Run Selected (one test) | one selected test only | **Pass:** `does not inherit preview session environment`; 1 test, 1 passed; Action completed (223 ms); selection strip and per-test scope worked. | [`04-run-selected`](screenshots/2026-12-23-test-explorer-04-run-selected.png), `evidence/db/f1-actions.txt` |
| F1 slow stop/cancel | running state then truthful cancellation; no passed unfinished tests | **Pass:** `Tests: Vitest · all` Running (1 queued), then Stopped; Test Results "Stopped — Run error: test run cancelled", 0 tests; Action failed (2.2 s). Terminal and other UI stayed up. | [`05-stop-running`](screenshots/2026-12-23-test-explorer-05-stop-running.png), [`06-cancelled`](screenshots/2026-12-23-test-explorer-06-cancelled.png) |
| F1 static-skip result-only presentation | 6 discovery / 7 run, truthful skipped result | **Not judged:** the run summary counted 2 skipped, but the duplicate TAP results prevent a clean 6/7 judgment. No fabricated discovery item or gutter marker was inserted for the static skip. | `evidence/db/f1-runall-attrs.json` |
| F1 terminal baseline and coexistence | 2A terminal survives test results; Terminal/Test Results tabs coexist | **Pass:** palette `New terminal` opened the 2A terminal; `echo T10_TERM_KEEP` printed; switching to Test Results and back preserved the terminal and its output. | [`13-terminal-baseline`](screenshots/2026-12-23-test-explorer-13-terminal-baseline.png), [`14-terminal-persistence`](screenshots/2026-12-23-test-explorer-14-terminal-persistence.png) |
| F2 `t10-cargo` discovery | 7 tests across lib/bin/integration | **Pass:** `t10-fixture:lib` 5, `t10-fixture:bin` 1, `integration:test` 1; no nextest available. | [`07-cargo-tree`](screenshots/2026-12-23-test-explorer-07-cargo-tree.png) |
| F2 Run All | 7 results (5 passed, 1 failed, 1 ignored) | **FAIL / expectation conflict:** 5 results (3 passed, 1 failed, 1 skipped); Cargo stops after the first failing test binary. Task 3 explicitly did not add `--no-fail-fast`; the final review must rule whether Cargo's default is accepted and the fixture/plan expectation amended, or whether the plan expectation controls. | [`08-cargo-run-all`](screenshots/2026-12-23-test-explorer-08-cargo-run-all.png), `evidence/db/f2-cargo-attrs.json` |
| F2 compile-error discovery | visible provider/compile error, never a green/empty pass | **Pass:** `Cargo / t10-cargo-compile-error: cargo test --package t10-cargo-compile-error -- --list failed (exit 101): error[E0308]: mismatched types … could not compile … (lib) due to 1 previous error`; Tests view showed the error and no test pass. | [`09-cargo-compile-error`](screenshots/2026-12-23-test-explorer-09-cargo-compile-error.png) |
| F3 `t10-ctrf` discovery | 3 configured command roots, report-only items, no claimed passes | **FAIL:** provider status `CTRF Available — 3 roots`, but the Tests view showed "No tests detected" and hid the tree. The UI's tree rendering requires at least one test-kind node; root-only CTRF catalogs are hidden. Refresh did not help. No CTRF command could be started to validate report-only items. | [`10-ctrf-root-only-empty`](screenshots/2026-12-23-test-explorer-10-ctrf-root-only-empty.png), `evidence/logs/app-cargo.log` |
| F3 runs/coverage/error canaries | configured commands, coverage summary, invalid/stale/missing/empty/non-zero/missing-tool canaries | **not run:** unreachable while the CTRF root-only catalog is hidden. | — |
| Agent approval UI | structured `run_tests` details and Approve/Deny | **Pass:** the `Run tests` card showed provider `vitest`, root `vitest`, profile `run`, scope `All tests`, preview/run ids, expiry, the full Vitest argv with `--reporter=tap --reporter=json --outputFile.json=…`, working directory and "No extra environment keys", with Approve/Deny. Mode was Build. | [`11-agent-approval`](screenshots/2026-12-23-test-explorer-11-agent-approval.png) |
| Agent denial | no process, run or Action on denial | **Pass:** clicking Deny produced "Denied test run — The user denied this test run. It was not started; no process, test run or Action was created."; Actions stayed at 1, `run_sessions` = 0. | [`12-agent-denied`](screenshots/2026-12-23-test-explorer-12-agent-denied.png), `evidence/db/agent-denied-actions-{before,after}.txt` |
| Idle project switch | no test-specific confirmation; new project discovery | **Pass:** switching projects while idle (F1 → Cargo → CTRF → error → Vitest → slow) showed no test-specific confirmation and rediscovered the new project. | app log/screenshots |
| Run All / rerun failed / watch / coverage / preview-active / failure detail+source navigation / active switch / app exit / restart | — | **not run:** the candidate pass stopped after the blocking findings; none is claimed as a pass. | — |

The full test tree, including the nested `calculator > addition` suite and
per-file status counts, is shown in
[`15-tree-expanded`](screenshots/2026-12-23-test-explorer-15-tree-expanded.png).
The first run after clean install is the no-session project-open capture
[`01-project-open-no-session`](screenshots/2026-12-23-test-explorer-01-project-open-no-session.png).

## Truthful-error and no-session evidence

- **No session:** the top bar read `NO SESSION` throughout the F1 discovery and
  runs; Tests worked without Start. The DB showed `run_sessions` = 0 and test
  Actions with explicit `project_root` and synthetic `session_id`s.
- **Compile error:** F2 compile-error discovery failed visibly with exit 101
  and the `E0308` compiler excerpt; the Tests view did not show a green/empty
  success. No Action was created for discovery.
- **Cancellation:** Stop produced the Stopped run state, "Run error: test run
  cancelled", 0 tests and a failed Action, not a pass.
- **CTRF config invariant:** staged `t10-ctrf/.engine/tests.json` SHA-256
  `f3a4d279b478f5feb610c6a4021fe4a89cf7d180ebad8eca887badf44b48e29c` was
  byte-identical before/after; the file is read-only (0444).
- **Project writes:** only expected tool writes appeared: the shared Vitest
  tree's `.vite`/`.vite-temp`/`.vitest-cache` and Cargo `target/` under the
  disposable Cargo fixtures. `T10_SHELL_PROBE` was never created.
- **Agent:** `run_tests` is hidden in Ask/Plan is implemented/tested; the live
  check used Build. Denial created no process/run/Action. The scripted stub's
  final prose was not used as evidence. Real-model behaviour was not evaluated.

## Package and clean-install evidence

- Clean install in the disposable rootfs: `dpkg -r engine` (2A) exit 0, then
  `apt-get` exit 100 only from the unrelated `openssh-client` postinst
  `chgrp: Invalid argument` under single-UID `bwrap`; `dpkg-query` reports
  `engine 0.1.0 install ok installed`, `dpkg -C` exit 0, `ldd` no missing
  libraries. Installed payload and resource hashes match the release tree
  (`evidence/package/payload-binary.sha256`,
  `installed-resources.sha256`). Desktop entry `Name=Elucid`,
  `Exec=engine-desktop`.
- Package/SBOM/notices/hash table and the clean-install logs are in the
  [candidate release record](../release/2026-12-21-test-explorer.md). Only the
  `.deb` was clean-installed and live-driven; RPM/AppImage/Arch artifacts were
  hashed only. The candidate is unsigned, not published, not pushed and not in
  the AUR. The 2A package remains the rollback; both sets were copied off-target
  with verified `SHA256SUMS`.
- The native X11 harness has no AT-SPI screen-reader bus. Accessible names,
  keyboard operation and visible labels were checked in the rendered UI and
  rest on the UI/axe suites for formal accessibility. Pointer/keyboard events
  worked for the flows above; tree navigation and clicks were driven with
  xdotool.

## Explicit skips and limits

- **nextest:** absent; Cargo discovery/run used the no-nextest required path.
  The nextest branch is an explicit skip.
- **cargo-llvm-cov:** absent; Cargo coverage is an explicit skip.
- **Vitest coverage packages:** absent from both the UI modules and the fixture
  vendor tree; Vitest coverage is an explicit skip. The CTRF declared-coverage
  path was not reached because CTRF command roots were hidden.
- **AT-SPI/screen reader:** unavailable in the harness.
- **Real-model agent:** not evaluated; scripted local provider only.
- **RPM/AppImage/Arch live launch:** not performed; hashes/resources only.
- **Cross-namespace process snapshots:** not captured from the tool
  environment; no orphan process was observed as a product failure. The
  process-group cleanup paths rest on the unit/integration tests and the
  truthful Stopped UI state.
- **Not-run matrix items:** see the flow table above. They are deferred to the
  final review/fix-wave rerun and are not represented as passes.
- **Kiri/Docker:** not needed and not used; kiri was not required for 2B.

## Conclusion

The candidate package's gates, SBOM/notices, clean install and several live
paths are verified, but the installed package **fails** the F1 Run All, F2
Run All expectation and F3 CTRF discovery checks above. Task 10 candidate
evidence is therefore recorded as **incomplete for acceptance**: the final
whole-branch review must adjudicate the Cargo no-fail-fast expectation and the
Vitest static-skip limitation, and the fix wave must address the Vitest TAP
parser and CTRF root-only UI findings. The final package, final release record
and a rerun of the affected live matrix follow that wave. Program completion is
not claimed.
