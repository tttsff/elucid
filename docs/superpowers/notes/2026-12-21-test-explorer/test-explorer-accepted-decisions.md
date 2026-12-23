# Phase 2B (Test Explorer) — accepted decisions and addendum (Revision 5, final 2B sign-off)

**Status:** **Revision 5 — final 2B sign-off and phase 2B closure.** Tasks 1–10 are accepted. Final
scoped reviews A and C accepted the code/design head `d5169ba`; final review B accepted the
selected-scope fix head `4e54f35`; **final review D accepted the final package (`9b67661`), code
(`4e54f35`) and docs (`3909413`) with residual non-blocking evidence-record corrections folded into
this sign-off docs commit. Final 2B sign-off is recorded; phase 2B is closed.** The final local,
unsigned package remains `target/post-0.1-bundle/2026-12-23-9b67661/`, built from release-tree commit
`9b67661` (code/design `4e54f35` plus refreshed SBOM), clean-installed and live-checked. The previous
blocking selected/rerun-scope finding on `b7dc3e5` is fixed by `4e54f35` and live-verified (Run
Selected **1 passed/1 test**; Rerun Failed **1 failed/1 test**); no new blocking live finding was
observed. The previous Task 10 release tree `b7dc3e5`/docs `15acbeb`, candidate
`8a9e98f`/`e0233a8` and stale intermediate SBOM commit `52f4ac8` are history and must not be
presented as the final release tree. The package is unsigned and not published; phases 3–9 and phase
10 remain pending. This addendum records decisions accepted by the controller; later controller
rulings may amend it. The approved spec/plan remain binding; this addendum records their accepted
interpretation/amendment. Task reports and reviews are acceptance evidence, not a normative tier;
conflicts are escalated and recorded here. It is not acceptance evidence for an unimplemented task.
Date: 2026-12-22; Revision 2 2026-12-23; Revision 3 2026-12-23; Revision 4 (final Task 10 package)
2026-12-23; Revision 5 (final 2B sign-off) 2026-12-23.

**Repository:** `/home/elam/Developer/engine/.worktrees/engine-0.1`, branch `build/engine-0.1`.
**Phase-2B base:** `a7c0e3e` (phase-2A final docs; product code `e8991aa`). Do **not** use
`main...<FINAL_HEAD>`: the merge base with `main` is `d86c45f`, which would pull in phase 2A.
**Final release-tree commit:** `9b676612b7497da8b23c5393e29de7589eab0bf8` (`9b67661`), on top of final
code/design head `4e54f35a1136826874292a088726c0854a70214a` (`4e54f35`); package
`target/post-0.1-bundle/2026-12-23-9b67661/`. The docs-only final sign-off commit follows docs
`3909413`; this commit is the phase 3 closure baseline. The previous release tree `b7dc3e5` (and docs
`15acbeb`) is history. The final package is unchanged by the sign-off evidence corrections.
**State while written (Revision 5):** Tasks 1–10 are accepted; final A/C accepted `d5169ba`; final B
accepted `4e54f35`; final D accepted the final package `9b67661`/code `4e54f35`/docs `3909413`;
final 2B sign-off is recorded and phase 2B is closed. The package remains final, unsigned and not
published; phases 3–9 and phase 10 remain pending.

**Authority:** approved spec/plan remain binding; later controller rulings may amend this addendum.
Implementation tasks 5–10 remain subject to acceptance reports and scoped reviews. Anything marked
"required contract" below is a controller decision, not a claim that the code exists.

## Source key

| Key | Source |
|---|---|
| **S** | `docs/superpowers/specs/2026-12-21-test-explorer-design.md` |
| **P** | `docs/superpowers/plans/2026-12-21-test-explorer.md` |
| **L** | `.superpowers/sdd/2026-12-21-test-explorer/progress.md` (SDD ledger, ignored by git) |
| **2AR** | `docs/release/2026-12-21-terminal-workspace.md` |
| **T1R–T4R** | `.superpowers/sdd/2026-12-21-test-explorer/task-{1,2,3,4}-report.md` |
| **T5R/T5RC/T5TR/T5F1** | `.superpowers/.../task-5-report.md`; `task-5-review-context.md`; `task-5-tests-review.md`; `task-5-fix-round-1-findings.md` (code-review findings/controller rulings; code review is `review-2b-t5-code`) |
| **T4D/T5D/T6D/T9D** | `.superpowers/.../task-{4,5,6,9}-dispatch-notes.md` |
| **T3TR** | `.superpowers/.../task-3-fix-r2-tests-review.md` |
| **T4F1/T4F2** | `.superpowers/.../task-4-fix-round-{1,2}-findings.md`; **T4RC** = `task-4-review-context.md`; fix reviews |
| **PRE** | `/home/elam/tmp/elucid-drafts/2026-12-22-phase2b-final-review-preflight.md` |
| **T4I/T5I/T6I/T9I** | `~/tmp/elucid-drafts/2026-12-22-task4-interface-design.md`; `...task5-interface-design.md`; `...task6-8-ui-interface-design.md`; `...task9-agent-interface-design.md` |
| **UX78** | `~/tmp/elucid-drafts/2026-12-22-task7-8-editor-ux-guidance.md` |
| **AUI9** | `~/tmp/elucid-drafts/2026-12-22-task9-approval-ui-research.md` |
| **T10P** | `~/tmp/elucid-drafts/2026-12-22-phase2b-task10-live-check-plan.md` |
| **T10F** | `/home/elam/tmp/elucid-drafts/2026-12-22-phase2b-livecheck-fixtures-report.md` |
| **SEAM / CTRFN / BRIEF** | `~/tmp/elucid-drafts/2026-12-22-phase2b-tasks4-9-seam-map.md`; `...ctrf-0.3-schema-notes.md`; `...user-decisions-brief.md` |

Line references `L:nn`, `S:nn`, `P:nn` are to those files at the state above. External note paths are
under `/home/elam/tmp/elucid-drafts/`; §6 says which must become repository records.

## 1. Status, commits and final-review scope

| Task | Status | Accepted commits / evidence |
|---|---|---|
| 1 — testing crate models, runner, provider contract | Accepted | `54713d9` (initial), `5bd354a` (tail-capture fix); 23 crate tests; scope A Approved, scope B fixed (`L:82–88`, T1R) |
| 2 — Vitest provider | Accepted | `2d9b519` (initial), `89be939` (fix round 1); 53 crate tests (`L:89–95`, T2R) |
| 3 — Cargo provider | Accepted | `431c0b4`, `9eccc82` (fix round 1), `965e209` (fix round 2); 124 crate tests (`L:96–131`, T3R) |
| 4 — Generic CTRF provider/registry | Accepted | `794b82c`, `b9cf137` (fix round 1), `fb7f281` (fix round 2); 182 crate tests (23 lib + 64 Cargo + 55 CTRF + 10 process + 30 Vitest); scoped re-review ACCEPT at `fb7f281` (`L:132–138`, T4R) |
| 5 — Engine Test Service, Actions, Tauri | Accepted | `b4b191a` (initial), `373a3e5` (service fixes), `bb062cd` (tests/seams); reviews and fixes closed at the Task 5 acceptance. Report T5R/T5RC/T5TR/T5F1. Final full-workspace counts at `4e54f35` are 926 passed / 0 failed / 0 ignored; the log has 100 lines containing `test result:` = 98 actual Cargo summary lines (73 test binaries + 17 doc-test suites + 8 shell-integration child re-execution summaries) + 2 embedded test-output matches. The previous `d5169ba` count was 920/0/0 across 98 summary lines; earlier candidate counts were 915/100 (rootfs) and 917/102 (host cross-check) and are corrected here. |
| 6 — UI client and workspace state | Accepted | `37dba24` (client/state), `448966b` (hydration/ownership fixes); report T6R. |
| 7–8 — Explorer/Results/editor integration | Accepted | `50fb087` (Explorer/Results), `06e50dd` (review fixes), `77db62f` (gutter/commands), `4ee47d6`/`1fbf0fb` (Task 8 fixes), `a321262` (coverage gaps); reports T7R/T8R. |
| 9 — Approval-gated agent access | Accepted | `d23fab8` (tools/approval UI), `deb223e` (review fixes); report T9R. |
| 10 — Verification, docs, package | Accepted — final 2B sign-off | Final gates at `4e54f35` (926 passed/0 failed/0 ignored; 100 raw `test result:` matches = 98 actual summary lines [73 test binaries + 17 doc-test suites + 8 shell-integration child re-execution summaries] + 2 embedded output matches; UI 59/650; lint 4 warnings; build), SBOM Rust 701/UI 312/JVM 19/OTel 64/aggregate 1,100, final release-tree `9b67661`, final package `target/post-0.1-bundle/2026-12-23-9b67661/`, clean-install and installed-package live checks are recorded in the final release/live records. The previous `b7dc3e5` findings are resolved: Vitest 6 discovery/7 results, Run Selected **1 passed/1 test**, Rerun Failed **1 failed/1 test**, Cargo 7/5/1/1 with `--no-fail-fast`, CTRF root/coverage (6666 bps functions)/six error canaries and C I-1/C I-2/overlap/unmapped paths, plus watch/cancel/preview/agent/active-switch; no new blocking live finding. Clean install: engine `install ok installed`; openSSH client remains `install ok half-configured` (apt exit 100; `dpkg -C` reports it); installed binary `abbec380…ff493b`. `b7dc3e5`/`15acbeb`, `52f4ac8`, `8a9e98f`/`e0233a8` are history. Final review D accepted the package; final 2B sign-off is recorded. The immutable package README predates D acceptance, and its pending-D/gate parenthetical text is superseded by the sign-off record; package bytes are unchanged. |

**Final review scope.** Review the complete range `a7c0e3e..<FINAL_HEAD>`, with the review diff saved as
`review-a7c0e3e..<FINAL_HEAD>.diff` using the preflight packet (PRE §5). Eligibility requires: Tasks 5–10
accepted with reports; no open Critical/Important findings; clean worktree; final source commit
`<FINAL_HEAD>`; the final package built from that commit; Task 10 release/live evidence and package
materials complete; all PRE "B" items resolved or explicitly ruled. The final reviews are complete:
A and C accepted `d5169ba`, B accepted `4e54f35`, and D accepted the final package (`9b67661`), code
(`4e54f35`) and docs (`3909413`). Final 2B sign-off is recorded and phase 2B is closed. The Task 10
final package remains `9b67661`; `b7dc3e5`/`15acbeb`, candidate `8a9e98f` and `52f4ac8` are history
and not eligible. PRE's current-head text predates Tasks 6–10 and remains historical; the addendum
and final Task 10 records carry the current state. The previous blocking selected/rerun-scope finding
is fixed by `4e54f35` and live-verified; no new blocking live finding.

**Review split (four read-only reviewers, controller consolidates):**

| Area | Scope |
|---|---|
| **A — Providers and process safety** | `crates/testing/{src,tests}` and fixtures; Task 1–4 residuals, exact argv, report confinement, parser truthfulness, output bounds, process groups, no shell/auto-install |
| **B — Engine, Store, evidence and agent** | `crates/engine`, `crates/store`, store insertion, Actions/evidence, discovery/runs/watches/previews, no-session/no-`run_sessions`, latest-start/completeness, agent tools/approval, Tauri command wiring |
| **C — Tauri/UI/editor** | `ui/src` + desktop command wiring; client/reducer mirror, provider/root/report errors, Test Explorer/Results, safe rendering, gutter/reveal, commands/guard, accessibility, structured approval UI |
| **D — Docs, package, SBOM and evidence** | Task 10 records, README/status, SBOM/notices, package hashes/clean install, live logs/screenshots, skip claims, plan/ruling traceability, 2A non-regression |

## 2. Controller rulings and accepted deviations

### 2.1 Cross-cutting scope and constraints

| ID | Ruling / accepted position | Source |
|---|---|---|
| C-1 | **No breaking Task 1 contract changes.** The normalized models, `TestProvider`/`TestOutputParser`/`TestPlan`/`TestPlanContext`, registry semantics and provider files stay compatible. Task 4 adds additive free registry/availability/artifact APIs in `provider.rs` and additive exports; Task 5 may add additive process-runner APIs and the additive path-aware watch API. | `L:85, 89, 118`; T4D 1; T5D 1–2; T5I §10.9 |
| C-2 | `TestRunRequest` carries **`provider_id`** plus `root_id`, `profile_id` and `scope`, validated against the selected root. The plan's interface summary omitted it (historical plan wording; the accepted implementation carries it, and the plan Task 5 block is marked historical). | `L:50` |
| C-3 | All Eq-derived model numbers are **integers** (ms/counts/basis points); coverage is integer basis points `0..=10000`, no floats. No model-level range check is required. | `L:56`; PRE P-01 |
| C-4 | Task 1 adds only the workspace member; `engine-testing` is added to `crates/engine/Cargo.toml` in Task 5. **`Cargo.lock` is committed with Task 1**, although the plan's add line names only `Cargo.toml` and `crates/testing`. | `L:58, 80` |
| C-5 | **No new third-party dependencies.** Task 4 uses std temp dirs/inline JSON (no `tempfile`); Task 2's promotion of `serde_json` from dev- to normal dependency in `crates/testing/Cargo.toml` is a plan omission, not a new third-party dependency. Task 5 adds the planned `engine-testing` dependency and `rusqlite = { version = "0.44", features = ["bundled"] }` as an **engine dev-dependency** solely for the direct `run_sessions` assertion; `rusqlite` is already a licensed workspace dependency, adds no new external crate and does not enter the package. Provider tools (Vitest, Cargo, nextest, CTRF) remain user/project tools and are never installed or bundled. Task 10 must still audit the SBOM/dependency graph and notices. | `L:89`; T4D 5; T5R:108–109; T5RC; P global constraints |
| C-6 | No Debug/DAP implementation, no fake Debug, no embedded Vitest UI, no per-line coverage, no auto-install/network resolution, no snapshot update flags, no test generation/retry/sharding. The Debug profile exists only as an unsupported capability with a reason. | S non-goals; P global constraints |
| C-7 | Tests require an open project but **no active preview/run session**; they never create a `run_sessions` row, preview node, session Story action, or inject `ENGINE_SESSION_ID`/OTLP/session env. Stopping tests must not touch preview processes. | S:275–314; P Task 5; T5I §1 |
| C-8 | The 2A terminal default-title preference (`Terminal N` vs shell/cwd basename) is **not in 2B**. It is carried to phase 5; the 2A release record's phase-2B promise must be corrected. Do not implement terminal titling in 2B. | `L:64`; 2AR:119–121; PRE G-6 |
| C-9 | Phase 4 owns the editor-state, open-document, sidebar-view and gutter/decoration APIs later consumed by phase 5. 2B uses the existing editor shell and adds only the test-specific decoration/command bridge; it does not introduce those future APIs. | BRIEF:28; `L:128` |
| C-10 | No queue or hard concurrent-run cap in phase 2B; concurrent runs and distinct report paths are allowed. Explicit overlapping-resource/report-path conflicts fail visibly; no silent serialization. An orphan Running Action from a crash is accepted honest-incomplete evidence, never Completed. | T5I §10.8; PRE E-15/G-11/G-12 |
| C-11 | Package version remains `0.1.0`, local and unsigned; no signing, publishing, pushing, AUR submission or release creation. No Docker; use Kiri only if a container is genuinely required (not for the 2B live-check plan). | T10P §0; S dependencies |
| C-12 | No NOCA, remote/daemon, Jest/Playwright/pytest, debugger, test-history database, or later-phase feature is included. Phase 2B is its own increment; do not claim the program is complete. | S non-goals; P; BRIEF |
| C-13 | **No agent/other-window live run subscriptions in 2B.** UI observes only its own channels; recent runs and `test_results` snapshot-hydrate other starts. This is a phase-6 limitation; the UI guard sees only live-observed runs/watches. | T6I §2.3/§5.3.3; PRE U-15; T6D 4 |

### 2.2 Providers (Tasks 1–4)

| ID | Ruling / accepted position | Source |
|---|---|---|
| P1-1 | **Vitest execution scope** is the exact source file plus a fully anchored, regex-escaped literal full test name passed as argv `-t`; suite scope uses a start-anchored literal prefix (`^suite > `) so descendants run. **Line is never a CLI filter**; locations remain navigation/gutter metadata. Identical duplicate full names in one file collapse to one id and cannot be distinguished by the CLI. | `L:52`; T2R:261–281 |
| P1-2 | When installed Vitest cannot return list locations, the bounded source scan supplies names with **locations `None`**; discovery never runs test bodies. The visible "locations unavailable" state is carried to Tasks 7/10; the controller's UI contract is §3 below. | `L:54, 89`; T2R:268–272; PRE P-07/G-4 |
| P1-3 | Vitest TAP failure `name:`/`stack:` retention, JSON `fullName` rebuild for stable ids, unique per-command report paths, local-binary resolution, `.engine`/`node_modules`/`target`/`.git` exclusions and the source-scan limits are accepted. | T2R; `L:91–94` |
| P3-1 | **Cargo has one `TestRoot` per workspace package**, not one workspace root. Discovery and runs scope each package with exact `--package <pkg>` argv; per-root workspace-wide listing would duplicate tests. | `L:96`; T3R |
| P3-2 | Cargo uses current machine formats: nextest list `--message-format json`; nextest run `--message-format libtest-json-plus --message-format-version 0.1` with `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`; exact filter `-E test(=FULL_NAME)`; target-kind selectors `--lib`/`--test <name>`/`--bin <name>`/`--example <name>`/`--bench <name>`; `--color never` on all argv. Cargo must work without nextest; when detected, the current nextest formats are used. | `L:100, 122, 130`; T3R:274–386 |
| P3-3 | **Target identity comes from the manifest plus Cargo's conventional target layout**, not the header basename or `cargo metadata`; lib/test/bin/example/proc-macro targets map consistently. Out-of-tree workspace members are skipped so locations stay project-relative. Bench targets are absent from the catalog; custom harnesses (`harness=false`) fail discovery visibly; the manifest parser is a documented subset; `**` globs are single-segment; non-UTF-8 root ids are lossy. | T3R:431–449; PRE P-08/P-09 |
| P3-4 | Accepted Cargo limitations: nextest may emit no per-test ignored event (started-only ignored tests); live libtest duplicate-name attribution depends on stdout/stderr order; mixed test failure plus runner abort can explain exit 101; run-result locations remain `None` and the service joins by item id; nextest compile stderr scraping is deferred to Task 5/10; `list-nextest.json` is capture 11, not the exact discovery argv; the gated real-nextest test requires `ELUCID_NEXTEST_BIN` and 0.9.154 was verified explicitly. | `L:130`; T3R:405–449 |
| P3-5 | **Multi-command Cargo coverage is a visible provider error**, not a partial summary. A coverage plan with more than one command fails with an explanation that one run exposes one coverage report; single-command coverage is supported. Coverage+nextest hybrid remains unsupported (coverage uses `cargo llvm-cov test` + libtest parsing). | T3R:335–339, 441–446 |
| P3-6 | **Task 5 owns selection completeness/zero-result policy.** Provider parsers keep frozen semantics: an exit-0 libtest run with zero test lines or a nextest suite-only/ignored-only exit 0 returns an empty result set; the service must compare the planned selection with observed results and must not present an explicit non-empty scope as all-green. | `L:118, 130`; T3R:431–434; T5D 4 |
| P4-1 | Task 4 adds free APIs rather than changing the frozen model: `built_in_registry(project_root)`, `refresh_roots -> RootsReport`, `discover_catalog -> TestCatalogReport`, `ProviderStatus`, `TestCatalogError`, `TestCatalogReport`, `snapshot_test_artifacts`, `collect_test_artifacts -> TestArtifacts`, plus public CTRF parser/constants. `TestCatalog` gains nothing. The registry returned by `built_in_registry` has an empty root table and never calls `roots()`; the service uses `refresh_roots` then `discover_catalog`. | T4I §1/§2; T4D 1–3; T4R:101–154 |
| P4-2 | `ProviderStatus.discovery_requires_tooling` is **descriptor-based**: built-in Vitest/Cargo true, CTRF false; `register` defaults custom providers to true and `register_with_discovery_tooling` can opt out. Do not infer it from the provider id; Task 5's aggregate is the OR of the status entries. | T4R:106–112, 326–332; T4F1 #7; T4RC |
| P4-3 | CTRF report/coverage paths must be **under `.engine/test-reports/`**; `.engine` and `.engine/test-reports` must be **real canonical directories** (not symlinks/redirects), with the report directory canonicalizing exactly to `canonical(project_root)/.engine/test-reports`. Report files may be symlinks only when their canonical targets stay inside it. Missing directories are allowed before a report; config/discovery/collection errors are visible; the Engine never creates, writes, modifies or deletes config/reports/coverage. | T4I §3; T4D 4; T4F1 #3; T4R:279–294 |
| P4-4 | Strict **CTRF 0.3.x** only: `reportFormat` and `specVersion` required, 0.3.x accepted, 0.4.0/0.2.0/malformed rejected. Known 0.3 shapes are strictly validated (stdout/stderr arrays of strings, assertion fields, required/optional attempt fields incl. `message`/`trace`/`extra`); unknown fields rejected; `extra` accepted/inert. Summary counts are advisory; tests are truth. `results.errors` are `result_error`; empty `tests` with no errors is `result_error`, while valid results are preserved when global errors exist. | CTRFN; T4I §3; T4F1 #1–2, #6; T4F2; T4RC; T4R |
| P4-5 | One `TestRoot` per configured CTRF command. CTRF accepts only `All` or `Items == [root.id]`; `File`/other `Items`/`Failed`/empty selections are visible provider errors. The root item is runnable; report file/suite/test items are **non-runnable** (still displayed/located). Never broaden a narrow scope to the whole command. | T4D 4; T4I §3/§5; T4R:62–65 |
| P4-6 | CTRF **discovery** never executes the command, reads an existing valid report without a freshness gate, ignores `run_errors` (the service surfaces report errors in the post-exit collector), lists a root-only tree when the report is missing/empty, and errors visibly for an invalid report while the root remains listed. `CtrfReport.items` excludes the root; collector items equal discovery items minus that root. | T4R:53–57, 219–234, 431–439; T4I §3 |
| P4-7 | CTRF locations are attached only to **existing regular files** inside the project (following in-project symlinks); missing/dangling instances drop the location while keeping the test. File/suite report items have `location: None`; tests keep a file with optional line; column is `None`; unresolved/missing files group under synthetic `@unlocated`. IDs are percent-encoded and never array-index based. Complete attempt metadata is accepted but inert (one result per test object). | T4F1 #5; T4R:219–234, 431–439; T4I §3 |
| P4-8 | Task 4's scoped re-review accepted at `fb7f281` with no blocking residuals; only non-blocking positive-coverage notes remain. Do not invent further Task 4 findings. | PRE P-12; `L:138` |

### 2.3 Process runner and Test Service (Task 5)

| ID | Ruling / accepted position | Source |
|---|---|---|
| S-1 | Six Task 1 carries are real and belong to Task 5: stream truncation signal, UTF-8 boundary buffering, one **8 MiB tail per run** across commands/streams, kill-error reporting, reader-I/O error flag and stream-cap test. `process.rs` is authorized in Task 5's file list. | `L:84–88`; SEAM:118–127; T5D 1; PRE R-01 |
| S-2 | Additive process API (preserves existing signatures/tests): `ProcessReport`, `ProcessOutcome`, `StreamReadError`, `ProcessStream`, `ProcessHandle::wait_outcome`, `ProcessRunner::stream_unbounded`, `run_capture_outcome`. The service uses `stream_unbounded`; bounded `stream()` keeps its cap and reports truncation, including exact-limit. Kill/termination failure must be reported, not swallowed; a termination failure that leaves the process alive makes the run `Errored`, not `Cancelled`. | T5I §5; T5D 1; PRE R-01–R-05 |
| S-3 | Engine service contract is **async** and project-scoped, with explicit-project `EngineError::TestService`. Required methods include `discover_tests(refresh) -> TestCatalogReport`, `test_catalog_snapshot`, `preview_test_run`, `release_test_preview`, `start_test_run`, `start_previewed_test_run`, `cancel_test_run`, `start_test_discovery`/`join_test_discovery`/`wait_test_discovery`/`cancel_test_discovery`, `test_catalog_page`, `recent_test_runs`, `get_test_results`, `start_test_watch`, `stop_test_watch`, `shutdown_test_service`. | T5I §2–§3; T5D 2 |
| S-4 | Terminal run states are `queued/running/cancelling/passed/failed/noTests/incomplete/cancelled/errored`; exactly one terminal event per accepted run. Only `passed` is a pass. `NoTests` is a successful empty execution but never a pass; `Incomplete` means an explicit non-empty selection was not fully reported; `cancelled` retains reported results and does not fabricate passes; `result_error`/empty CTRF report makes the run `Errored` and overrides `NoTests`; `coverage_error` never changes test status. | T5I §2–§3; T4I §2; T4R:130–154; PRE E-03/E-04 |
| S-5 | The service owns **selection completeness**: compare planned selection with observed results; missing explicit items become `NotRun` and make the run `Incomplete`; a broad non-empty scope with zero observed results is `Errored`; a genuinely empty scope is `NoTests`. Parsers keep their frozen zero-result behavior. Never fabricate ignored/passed rows. | T5D 4; T5I §3; PRE E-05; P3-6 |
| S-6 | Artifact protocol: plan → pre-spawn snapshot → record run start → spawn; after **all** commands exit, and only if not cancelled/spawn-failed, collect; report results/items merge (report wins duplicates), report-only items merge into the live catalog; keep `result_error` distinct from `coverage_error`; CTRF empty/global report errors are `Errored` over `NoTests`. **Preview creation** does not snapshot; the approved previewed run snapshots immediately before spawn like a normal run. | T5I §3; T4I §2; PRE E-03 |
| S-7 | Discovery returns `TestCatalogReport` and caches it in `TestCatalogSnapshot`; provider/root availability and errors survive; a failed discovery keeps the last report. The snapshot also exposes pre-catalog discovery roots/providers, `discovering`/`last_error` and the conservative aggregate `discovery_may_execute_tooling` (OR of provider flags). Discovery is single-flight, supports waiter-scoped start/join/wait/cancel, creates no Action, and must not run tooling merely to build pre-catalog metadata. **An agent-joined discovery cancellation removes only that waiter while the UI-owned job continues; only the last waiter cancels/reaps the job and reports termination failure.** A later provider refresh may drop dynamic-only/report-only leaves; retained run records and the UI label cache keep their labels, and such items never receive invented labels or runnable actions. Snapshot metadata is derived with `refresh_roots`, not `discover_catalog`. | T5I §3; T5I §10.7/§10.11; T5D 3; PRE E-10/E-11/E-13; `L:144` |
| S-8 | Watch is a **service-owned path-aware watcher**: debounce/coalescing, at most one active run and one pending rerun per watch, no self-overlap, independent watches may overlap, initial run at start, stop clears pending work. Exclude `.engine/test-reports/` as a unit and exact report/coverage/temp outputs, but explicitly include `.engine/tests.json`: a config change refreshes roots, invalidates the catalog and **stops active watches**; it does not auto-discover or auto-run newly configured commands. UI offers Refresh/restart. The plan's **any-included-project-change fallback is accepted** when index dependency metadata is unavailable; index-scoped dependency filtering is deferred, not required in Task 5. | T5D 5; T5I §6; T5R concern 2; T5RC; PRE E-07; T5I §10.12 |
| S-9 | Explicit runs reserve canonical report/coverage paths; an overlapping explicit run fails pre-accept (`ReportPathBusy`), while a watch rerun stays pending. Distinct paths may run concurrently. Built-in reports live in app-data run directories and may be deleted after parsing; CTRF reports under `.engine/test-reports/` are user-owned and are never created/modified/deleted by the Engine. | T5I §3/§6; T4R:219–234; PRE E-09 |
| S-10 | Action/evidence: `Store::insert_action_for_project(&Action, &Path)`; Action inserted Running at acceptance and ended at terminal, synthetic `SessionId`, explicit project root, Command Action, one Process step with command/exit/summary/coverage and bounded normalized results, then existing redaction/bounds. Step insert precedes Action end. Failed persistence emits `evidence_error`, never reports Completed. `NoTests` maps to a Completed Action but is **not** a test pass; UI/agent use run state. No `run_sessions` rows. | T5D 6; T5I §4; PRE E-14/G-8 |
| S-11 | Previews: exact plan before approval, single-use, 15-minute TTL, pool cap 8, 64 KiB disclosure limit, release on denial/cancel/timeout; a plan too large to disclose is refused; previews create no Action/process; denial/cancel leaves no run. Discovery handles/pages/preview release are Engine-only; `test_results` is an additive Tauri command. | T5I §2/§3/§7; T5D 8; T9I §3 |
| S-12 | Retention/bounds: one 8 MiB UTF-8-safe tail per run; failure/per-test output 512 KiB; expected/actual 128 KiB; 20 finished records plus active; catalog pages capped at 200; result count has no model cap; recent runs omit the 8 MiB output. Project switch/shutdown cancels runs/watches, reaps groups, writes truthful terminals, clears state; a failed termination aborts the switch rather than claiming cleanup. | T5I §2/§6; PRE E-06–E-08/E-15 |
| S-13 | Task 5 file-list additions authorized by ruling: `crates/testing/src/process.rs` and its tests, additive `crates/code/src/watch.rs` API/tests, `crates/engine/src/error.rs`, engine fixtures, `crates/store/src/lib.rs`, desktop commands/lib, and the additive `test_results` command. Task 5 may consume Task 4's collector/availability APIs; no frozen provider trait changes. | T5D 1; T5I §10.9; `L:125` |

### 2.4 UI and editor (Tasks 6–8)

| ID | Ruling / accepted position | Source |
|---|---|---|
| UI-1 | `TestClient.discover` returns **`TestCatalogReport`** (catalog + providers + errors), not bare `TestCatalog`; the client adds `results(runId?)` for the additive `test_results` command. Mirror Task 5 exactly: `TestRunInfo` includes `actionId`, `startSequence`, `resultError`, `coverageError`, flags; `TestRunRecord` includes `results`, `output`, `resultItems`, `unresolvedItemIds`, `incompleteReason`, `evidenceError`. Do not hydrate from Actions. | T5I §7; T6I §1; T6D 1; PRE U-02 |
| UI-2 | The reducer owns latest-started item status by service `startSequence`; an older completion stays in its own run and never overwrites a newer owner. Claim scope optimistically, apply results only for the owning run, mark unreported claimed items `notRun` on `Finished` (including cancellation), never pass them; hydrate every finished run via `test_results`; retain at most 20 finished runs plus active. | T6I §2.2; T6D 2; PRE U-05/E-06 |
| UI-3 | UI-only state/types/constants are as T6I §2: `TEST_RECENT_RUN_LIMIT=20`, `TEST_OUTPUT_DISPLAY_LIMIT=512 KiB` per stream with display marker, owner/run/watch view types, provider/root error states, labels cache and pure `testWorkspaceReducer`. No per-item activity event is required; per-item queued is derived locally. | T6I §2; T6D 3 |
| UI-4 | Empty-project, unavailable/invalid provider, per-root `TestCatalogError`, whole-request discovery error, report error and coverage error are **distinct** states; never flatten provider/root/report errors into "no tests" or an empty success. CTRF file/suite/test and rerun-failed are non-runnable; honor `TestItem.runnable`; no whole-command fallback. | T4I §5; T6I §2–§3; PRE U-04 |
| UI-5 | No active preview session is required or checked anywhere in Tasks 6–8. The Tests view, discovery, run commands and project-switch guard work with `session === null`; no session/capability gate. | T6I §3; T6D 4; PRE U-03 |
| UI-6 | **Tests sidebar** uses 240–280 px width or a resize handle; header must not scroll horizontally; labels truncate before metadata; controls are at least 24 px targets. The Explorer / Tests switch is a labelled tablist with inactive views mounted; persist only the view id. First visible Tests open discovers once; Refresh forces. | UX78 §1.1, §3 |
| UI-7 | **Fix BottomPanel before adding Test Results**: implement APG roving-tabindex tablist keyboard handling (Left/Right/Home/End, focus/activate, focus return on close) and tests. Terminal and Test Results stay mounted; switching tabs must not remount xterm or lose fit/scroll. Test Results auto-opens only for user-caused starts (including a watch's initial run); background watch reruns and hydrated recent runs do not steal selection/tab/focus. | UX78 §1.1/§1.4/§2; T6I §3; PRE U-08 |
| UI-8 | **Run Selected lives in the selection strip / Shift+F10 context menu / palette**, not a permanent header button and not as nested interactive controls inside `treeitem`. Provider rows are non-selectable containers. Tests tree uses ARIA tree/treeitem with levels/expanded/selected/posinset/setsize, roving tabindex, separate focus vs selection; neutral selection styling, accessible status text, contrast tokens and 24 px targets. Do not use `--ink-faint` for informative text. | UX78 §1.1–§1.2, §3; §6 gaps 2/4 |
| UI-9 | **Test Results** must expose paths for Rerun Failed, Stop and Show/Focus Test Results (additive callbacks/actions if the component contract allows; otherwise keep the palette/command path prominent and documented). It shows truthful `noTests`/`incomplete`/`cancelled`/`errored`, failures with expected/actual text (no invented diff), separate report/coverage errors, evidence/incomplete/termination/truncation warnings, coverage only for coverage runs. Only `passed` is green. | UX78 §1.4, §6 gap 8; T6I §3; PRE U-06/U-16 |
| UI-10 | Source links are validated project-relative paths only; no report path becomes a source link. File-without-line opens without reveal; unknown location no-ops; no guessed line/column. Failure/output text is React text, never HTML; ANSI output is handled by a tested strip/safe-tokenise helper; markers are line-addressed until refresh, with a stale cue and no silent marker movement. | UX78 §1.4/§2, §6 gaps 6/7/9; T6I §3; PRE U-07/U-11 |
| UI-11 | **Gutter**: one aggregate visual control per line (priority Failed/Error > Running > Queued > Skipped > Passed > NotRun) with per-item accessible names; same-line tests remain individually addressable in the menu; markers only at known test/suite locations. Non-runnable CTRF items show status/inline failure but no run action. Use a CodeMirror Compartment/StateField so updates do not recreate the editor; gutter target must meet 24×24 or have an explicit documented keyboard/menu exception. | UX78 §2/§3, §6 gaps 6/11/12; T4I §5; PRE U-10 |
| UI-12 | **Editor context menu and actions at cursor** must be implemented, not palette-only: "Test actions at cursor" plus Run/Watch/Coverage for the exact current test/suite, with Run test at cursor as the default Run path. No-target commands give a transient notice and never run/fallback; open Tests only when needed/visible, keep editor focus. Never run on file open, selection or filter. Run File/Run at Cursor may remain enabled with a project/editor and explain no target; Rerun Failed is disabled unless the newest finished run has individually runnable failed/errored ids; Stop is disabled when no observed run/watch is active. | UX78 §2, §6 gaps 5; S:409–412; P Task 8; T6I §4 |
| UI-13 | Test Results auto-open and the activity guard use Task 6's `onRunStarted(cause)` and `onActivityChange`; the guard confirms only for active runs/watches and is never session-gated. Keyboard paths, focus return, live-region discipline, screen-reader parity and axe coverage in dark/light/contrast themes are required. | T6I §3/§5; UX78 §3; PRE U-09/U-13 |
| UI-14 | File/test-at-cursor actions honor locations and the **controller option-(b) fallback ruling (§3.6/§3.7)**: the Cargo owning-target File-scope fallback is submitted only when no located runnable file target matches (globally/provider), overlapping roots do not add fallback when located targets exist, the palette/menu states the fallback truthfully, and a no-owning-target provider error is visibly surfaced even when Tests is inactive. No location means no marker, no reveal and no guessed action. The 2B UI has no per-file file→target ownership pre-flight; this is an accepted limitation and a future per-file resolution/preview API is required. No whole-command/root, cursor, Watch or Coverage broadening. | This addendum §3; T3R:317–321; T2R:268–272; final A/C option-(b) ruling |
| UI-15 | **`onOpenTest` and `onRevealHandled` are added** to the decoration bridge, and decoration items carry `runnable`. The plan's separate `EditorOpenRequest.revealToken` is **not** added; EditorPane mints a fresh local reveal token per navigation while the existing open `token` remains. | T6I §4; §5.3 gaps 7–8; P Task 8 |
| UI-16 | Marker staleness cue is required. **Controller ruling: explicit Refresh controls in 2B; there is no saved-file auto-rediscovery.** T6I's no-auto-rediscovery rule controls; UX78's debounced saved-file rediscovery is a future suggestion, not a 2B requirement. Unsaved dirty files show the stale cue and do not rediscover. Task 10 docs must state this. | T6I §3.2; UX78 §2; PRE U-16; `L:144`; this addendum |
| UI-17 | **Task 9 approval UI** is mandatory, not raw JSON: add the minimal structured `runTests`/`discoverTests` renderer and tool labels/icons; details include every provider/root/profile/scope, exact commands, cwd, env keys, expiry and discovery availability/notice. Include `discoveryRequiresTooling` per provider and `providerId` per root. Keep the raw JSON fallback only for unknown kinds. | AUI9 §3–§4; T5I §8; T9D 4; BRIEF:35–36, 61 |

### 2.5 Agent (Task 9)

| ID | Ruling / accepted position | Source |
|---|---|---|
| AG-1 | Add `list_tests`, `run_tests`, `get_test_results`; `AGENT_TOOLS` becomes 12. Exact top-level arguments: `run_tests` uses `provider_id`, `root_id`, `profile_id`, `scope` (a serialized `TestScope` with camelCase fields); `list_tests` accepts `{}`; `get_test_results` accepts optional `run_id`. The model never supplies argv/cwd/env/report paths. | T9I §2; T9D 1 |
| AG-2 | `run_tests` always uses per-call approval after an **exact preview**: show every command (`program`/`args`/`cwd`/`envKeys`), provider/root/profile/scope, label, preview/run ids and expiry; never truncate commands; an undisclosable preview is refused. Start only `start_previewed_test_run`; no un-previewed start, no silent re-plan, no start on denial/cancel/timeout; release unused previews. | T9I §3; T9D 2; T5I §8 |
| AG-3 | `list_tests` reads an existing catalog without approval; joins in-flight discovery; tooling discovery is **Build-mode only** (Ask/Plan may read/join, not start project tooling); CTRF report-reading discovery is not tooling. There is **no cursor pagination** in 2B: page 0 plus explicit `itemsOmitted`/truncation marker; do not invent a cursor argument. | T9D 3; T9I §2–§3; T5I §8; T9I §7 |
| AG-4 | Outcome truth: only `passed` is success; `NoTests`/`Incomplete`/`Errored`/`Cancelled`/denial are non-passes. `result_error` overrides `NoTests`; `coverage_error` stays separate; CTRF narrow scopes fail before approval and are never widened. A successful `get_test_results` read may still report a failed stored run. A `passed` run with skips does not mean every test ran. | T9I §3; PRE A-04; S agent access |
| AG-5 | Failure/skipped/not-run names and locations come from retained `TestItem`s/result items, never id parsing. `TestRunRecord` retains `result_items`/`unresolved_item_ids`; unresolved ids are explicit. Projection bounds: 20,000-character content, 4,000-character metadata, ≤5 failures, 300-char labels, 2,000-char messages/output, 400-char expected/actual, ≤10 skipped/not-run, 2,000-char run excerpt, fail-first with explicit omissions. | T9I §4; T5I §3; PRE A-05 |
| AG-6 | Do not hold the project guard across approval/discovery/run waits; observe agent cancellation; bounded 10-minute run wait and 30-second terminal observation; cancel the service on timeout; termination failure is `Errored`, never `Cancelled`. `run_tests` uses only the service — no `run_command`, shell, preview-session API, session creation or watch start. | T9I §3/§4; PRE A-06/A-07 |
| AG-7 | Update all mode prompts and tool guidance: prefer `run_tests` for tests; keep `run_command` for other commands and its existing approval behavior; explain mode restrictions, provider availability, non-passes and untrusted test text. `list_tests`/`get_test_results` are read-only and visible in Ask/Plan; `run_tests` is hidden there. | T9D 6; T9I §5; AUI9 |
| AG-8 | Structured approval payloads: `runTests` and `discoverTests` kinds; `discoverTests` includes `projectRoot`, `discoveryMayExecuteTooling`, providers with `discoveryRequiresTooling`, roots with `providerId`, and the "not a test run" notice. Exact discovery argv is not available and must not be invented. `runTests` uses the preview's commands, not reconstructed request data. 64 KiB details cap. | T5I §8; AUI9 §3; T9I §3 |

### 2.6 Task 10, docs, package and future-phase gates

| ID | Ruling / accepted position | Source |
|---|---|---|
| T10-1 | Run all seven gates and record exact counts/warnings; never reuse 2A counts. Build a **new** package from the final source HEAD, not the 2A `2026-12-22-e8991aa` package; any post-package fix requires affected gates/live checks and a re-package. Review/package circularity sequence: freeze candidate → review → fix → rerun affected evidence → rebuild final package → scoped re-review → sign-off. | T10P §8; PRE D-02/D-03/G-2; P Task 10 |
| T10-2 | Live-check fixtures: F1 Vitest run **7 tests (5 passed/1 failed/1 skipped)**, but discovery lists **6** because Vitest 5.1.2 omits the statically skipped test (§2.7); F2 Cargo base **7 tests (5 passed/1 failed/1 ignored)** with the added bin target; F3 mixed CTRF **1/1/1** plus coverage summary; all negative/error canaries. Use the final provider argv, not stale `--test`/libtest-json examples (T10P was written at `9eccc82`); reconcile T10P's 6/4/1/1 and discovery expectations with T10F. | T10P §2, §9.3, header; T10F; PRE D-10 |
| T10-3 | Evidence paths are a contract: gate/SBOM/package logs under `$EVID/logs`, package hashes under `target/post-0.1-bundle/<DATE>-<SHORT>/SHA256SUMS`, committed screenshots under `docs/research/screenshots/<DATE>-test-explorer-NN-<slug>.png`; live/release records at `docs/research/` and `docs/release/`. | T10P §9.2; PRE D-12 |
| T10-4 | Refresh/validate the SBOM: new workspace component `engine-testing`; 2A baseline Rust 700/UI 312/JVM 19/OTel 64/aggregate 1,099; expected Rust 701/aggregate 1,100 only if no other dependency change. Record actual counts; refresh notices only if dependencies change; provider tools remain user tools. | T10P §8.2; PRE D-05/D-06 |
| T10-5 | Correct the 2A release record's terminal-title phase-2B promise to phase 5; do not change terminal defaults in 2B. Docs must document provider limits, CTRF config/report-dir/scope, watch/coverage semantics, no Debug/DAP, no auto-install, no-session, in-memory results vs Actions, project-switch cleanup, agent approval, structured approval renderer and the single-window limitation. | PRE D-07/D-08/D-11; 2AR:119–121 |
| T10-6 | Package stays 0.1.0, local, unsigned; no push/sign/publish/AUR. Live checks use isolated project/data copies, never live project data; missing tools are explicit skips, never passes. | T10P §0, §9.1; PRE D-09 |
| F-1 | Future-phase gates remain outside 2B: phase 4 owns editor state/open-document/sidebar/gutter APIs and needs sequential `didChange`, bounded `completionItem/resolve` and phase-4 write-lock/activation APIs before its own approval. The phase-7 plan assumes a daemon-hosted plugin host/keychain; P6-1 option B (session-only daemon) does not provide that without a B+ service extension or redesign, and the option B design must address the coupling before phase 6/7 approval. | BRIEF:28, 44, 48, 129; this addendum |
| F-2 | Phase 4 has no functional phase-3 dependency (sequencing only). P6-1 A (full-Engine daemon) would be a program amendment; it is not approved by this addendum. | BRIEF:8, 129 |

### 2.7 Live-check fixture findings — recorded 2026-12-22

T10F (fixture-prep report, dated 2026-12-22) records preparation complete, the live check not yet run and
its fixture self-check passing **21/21 groups**. It amends T10P as follows.

- **Vitest 5.1.2 static-skip discovery gap.** `vitest list --json --includeTaskLocation` returns **6**
  entries and omits statically skipped `calculator > is skipped for later`; the run reports **7**
  (**5 passed, 1 failed, 1 skipped**). The current provider uses successful list entries and does not
  supplement them from source scanning (that fallback runs only when `list` fails), so without a final
  provider/service/UI merge the result-only skip has no discovery item or discovery-time gutter marker.
- **Controller ruling:** record as a known 2B limitation/carry; do not reopen Task 2 now. Task 10 expects
  **6 discovery / 7 run** and must verify how the service/UI presents the **result-only skipped item**
  (tree/catalog merge, results row, counts, label/location source, warnings); no invented location or
  marker. Final review B accepted this known 2B limitation (LC-1); it did not block 2B. This is a
  provider/plan expectation gap, not a fixture defect; Task 2 remains accepted.
- **Cargo base count:** lib+bin+integration gives **7 tests (5/1/1)**, not T10P's 6 (4/1/1); the bin
  target exercises Task 3 target-kind (and nextest lib/bin prefix) handling.
- **Vitest vendor layout:** use `<stage>/vendor/vitest/node_modules` with symlinks
  `../../vendor/vitest/node_modules`; T10P's `vendor/vitest-node_modules` breaks ESM resolution.
- **Coverage:** functions `2/3` = **6666 bps** (lines 8000, statements 7500, branches 2500); the parser
  ignores JSON `pct`/`skipped`. Record the UI's formatted value; `pct: 66.67` is not authoritative.
- **Agent stub:** uses Task 9 schema
  `{"provider_id":"vitest","root_id":"vitest","profile_id":"run","scope":{"type":"all"}}`; T10P's old
  `provider`/`root`/`profile`/`scope.kind` sketch is stale. Recheck the final schema before execution.
- **Other:** fixtures/scripts/stub are under `/home/elam/tmp/elucid-livechecks/`; app, live data, Xvfb,
  preview, agent server and package were not started; CTRF error canaries need fresh project copies;
  `.engine/tests.json` is read-only; nextest/cargo-llvm-cov/Vitest coverage remain skips unless staged.
  Full detail: `/home/elam/tmp/elucid-drafts/2026-12-22-phase2b-livecheck-fixtures-report.md`.

## 3. Unknown/absent source location — explicit UI contract

**Controller ruling (recorded here; closes PRE P-07/G-4):** No new model/report notice field is required.
The frozen `TestItem`/`TestLocation` model, `TestCatalogReport` and `TestResult` remain unchanged.

1. **Visibility.** Tests with no determinable source location remain visible in the catalog and Test
   Explorer tree with their provider/root/file/suite/test labels, status, counts and duration. They are
   not dropped, not folded into another test, and not treated as "no tests".
2. **No guessed location.** An item with no location is never given a marker, line or column guessed from
   its label, target name, file name, neighbouring line or conventional layout. A location is present only
   when the provider's catalog/result supplies a validated project-relative file (and, for a marker, an
   explicit line). Cargo's source scanner may return a location only when it deterministically matches a
   discovered test function; otherwise `None`.
3. **Tree/locations-unavailable state.** If a non-empty provider/root has no located test or suite items,
   Task 7 shows a visible, conservative note that source locations are unavailable for that root (and
   therefore gutter/cursor navigation is limited). This state is **derived from the catalog**: it does not
   distinguish old-Vitest source-scan fallback from ordinary unlocated Cargo tests, and it must not claim
   that no tests exist. If only some items lack locations, no global notice is required; each item simply
   has no location. No new model field is added.
4. **Markers.** Gutter/inline markers appear only for items whose provider-supplied location is a
   validated project-relative file with an explicit line. Unlocated items, synthetic `@unlocated` items
   and provider/root/file items never receive a marker. Located non-runnable CTRF items may show
   status/inline failure but no run action.
5. **Reveal/source links.** Reveal/open only with a validated location path and, for reveal, a line.
   Missing line opens the file without reveal; null/missing location neither opens nor reveals. No result
   or report path is converted into a source link.
6. **File and test-at-cursor actions — controller option-(b) ruling (final, supersedes the older
   UI-12/§3.7 reading for capable providers).** "Run tests in file" targets known runnable items at that
   project-relative file. Only when **no located runnable file target matches** (globally or for that
   provider/root) may a file target a capable provider's documented owning-target fallback: Cargo's
   bounded module scan may map a file with no determinable test locations to one or more owning targets
   that contain discovered tests (never inferred from a filename convention alone). Overlapping Cargo
   workspace root/member roots must not add fallback roots when located targets exist. The editor menu
   and command palette must label the fallback truthfully (for example "Run tests in the active file
   (Cargo owning-target fallback)") and must not say "No runnable test in this file" when a fallback may
   run. If no owning target exists (including non-Rust/unmapped files), the provider error must be
   visibly surfaced even when the Tests view is inactive; the action must not silently retry, broaden to
   a whole command/root, or fabricate tests. Providers without a documented fallback keep the old
   no-located-target/no-action behavior. "Run test at cursor" requires exact file+line candidates
   (test-kind before suite-kind) and never uses the owning-target fallback; cursor, Watch, Coverage and
   whole-command scopes are never broadened. **Accepted 2B limitation:** the UI cannot determine
   file→target ownership for an arbitrary Cargo file without provider planning; no per-file
   resolution/preview API is added in 2B, and a future per-file provider resolution/preview API is
   required for pre-flight ownership checks.
7. **Action gating.** Non-runnable items never produce narrow run/watch/coverage scopes. Unlocated or
   unknown items never produce a run from the gutter or cursor. If no exact target exists, the UI shows a
   no-target notice (or the Tests-visible explanation) and starts nothing; a capable provider's
   no-owning-target error follows the visible-error rule in §3.6 above.

**Task 7/8 must test:** unlocated Cargo tests and Vitest source-scan-fallback items appear in the tree;
no marker/line/column for them; the derived "locations unavailable" note appears for a non-empty root with
no located tests and does not appear as "No tests"; located tests still get markers; reveal no-ops for
unknown location and opens-without-reveal for file-without-line; File action uses the Cargo owning-target
fallback only when documented, and test-at-cursor never does; no-target/unlocated/non-runnable cases
produce notices and no root fallback; hidden tests do not lose selection/status; same-line aggregates
preserve per-item names.

## 4. Deferred minors, carries and accepted limitations

Disposition: **B** = must be fixed/verified with evidence before final review; **D** = may remain only if
accurately documented; final reviewer still checks impact. PRE §1 has the detailed per-ID table; the
following is the controlling summary for this addendum.

### 4.1 Providers, parsers and process (Tasks 1–4 → 5/T7/T10)

| ID | Carry | Owner | Blocks? |
|---|---|---|---|
| P-01/P-02 | Task 1 model/test minors: `run_id` string, basis-point range unenforced, `DuplicateRoot`/`ProfileUnsupported`/partial `roots()` coverage; Task 4 tests now exercise duplicate/mismatch/registry errors — confirm closure. | T1/T4 | D |
| P-03 | Parsers cannot emit `Cancelled`; cancellation is service-owned and must be represented truthfully. | T5 | **B** |
| P-04/P-05/P-06 | Vitest limits: duplicate names, source-scan heuristics (`it.each`/`.skip`/`.only`/interpolated names), read_dir abort, uncapped lines, lossy path, ancestor binary search; deferred test gaps. Locations are omitted, never guessed. | T2/T10 | D |
| P-07 | Visible "locations unavailable" gap | T7/T10 | **B until §3 tests** |
| LC-1 | Vitest 5.1.2 `list` omits statically skipped tests (discovery 6, run 7; scan fallback only when `list` fails). Accepted known 2B limitation/carry; do not reopen Task 2. Task 10 must record 6/7 and verify how the service/UI presents the result-only skipped item. Final review B accepted this known 2B limitation (LC-1); final review D accepted the final package and 2B sign-off. | T10/final | B accepted LC-1; D accepted final package; T10 evidence B |
| P-08/P-09/P-10 | Cargo accepted limits (nextest collisions/arrival order, mixed failure+abort, result locations `None`, gated nextest capture, `PermissionsExt` Unix-only; compile stderr deferred; custom harnesses/bench; coverage+nextest; manifest subset; out-of-tree; lossy ids; `**` single segment) and 9 deferred test gaps (T3TR). | T3/T5/T10 | D |
| P-11/P-12 | CTRF residuals: attempt metadata inert, report file/suite items lack locations, root excluded by design, discovery ignores `run_errors` (Task 5 must surface post-exit), Task 4 positive-coverage notes only. | T4/T5 | D (+ E-03) |
| R-01/R-02 | Six process carries and exact-limit truncation flag; required process API and tests. | T5 | **B** |
| R-03/R-04/R-05 | Deadline-subtraction panic nit; preserve existing signatures/env; failed terminate/kill reporting and `Errored` over `Cancelled`; prompt waiter. | T5 | **B** for R-04/R-05; R-03 D |

### 4.2 Service, UI and agent obligations (Tasks 5–9 → final)

- **Service acceptance (PRE E-01–E-14, all B):** full T5I contract, no-session/no-`run_sessions`, artifact
  protocol, truthful states, selection completeness, latest-start, watch rules, cleanup, path
  reservations, discovery single-flight, evidence failures, previews and Task 9 APIs. **E-15** (no hard
  run cap/orphan reconciliation) is D with explicit disclosure.
- **UI acceptance (PRE U-01–U-13, all B):** exact wire mirror, provider/root/report errors, no-session,
  latest-start/hydration, safe rendering, editor workspace, commands/guard, gutter/reveal, structured
  approval, accessibility. **PRE U-14/U-15** (UX defaults, single-window limitation) remain D/adjudicate;
  **PRE U-16 is ruled: explicit Refresh controls, with no saved-file auto-rediscovery in 2B** (§2.4).
- **Agent acceptance (PRE A-01–A-08, all B):** 12 tools, structured approval, Build-only tooling
  discovery, exact preview/no bypass, truthful outcomes, retained labels, cancellation/timeout, service
  only. `get_test_results` read status is independent of stored run failure.
- **Newly accepted Task 7–8 design carries (all B for Task acceptance):** sidebar width/resize,
  BottomPanel keyboard fix, selection-strip Run Selected, ARIA/neutral selection/focus/contrast/24 px
  targets, Results Rerun Failed/Stop/Show Test Results paths, stale cue, same-line aggregate, no invented
  diff, ANSI-safe text, editor context menu/actions at cursor, no-target notice. See UX78 §5 acceptance
  criteria; these are now part of Task 7/8 scope.
- **Newly accepted Task 9 approval renderer (B):** UI files and tests per AUI9; `runTests`/`discoverTests`
  variants in `AgentApprovalDetails`; tool labels/icons; `discoveryRequiresTooling`/root `providerId`;
  Rust and UI payload tests; plan file-list amendment. Raw JSON remains only for unknown kinds.
- **Type collision (B):** `ui/src/types.ts` already exports an unrelated indexing `ProviderStatus`;
  Task 6/9 must use distinct names (e.g. `TestProviderStatus`/`AgentTestProviderDetails`) or otherwise
  disambiguate without breaking existing provider UI code. (AUI9 §2; T6I §1.)
- **Task 10/package (PRE D-01–D-12, all B):** release/live records, final package from final HEAD,
  actual gate counts, SBOM/notices, screenshots, skip entries, 2A title correction, and the durable
  rulings record (this addendum). 2A counts/package are baseline only.

## 5. Amended files, interfaces, commands and events

### 5.1 Commands and events (Task 5 → 6/9)

**Tauri commands** (all registered in `generate_handler!`; starts take `Channel<TestServiceEvent>`;
`onmessage` set before invoke; private `*_core` helpers testable without a Channel mock):

| Command | JS arguments | Result |
|---|---|---|
| `test_discover` | `{ refresh: boolean }` | `TestCatalogReport` |
| `test_start_run` | `{ request: TestRunRequest, channel }` | `TestRunInfo` |
| `test_cancel_run` | `{ runId: string }` | `TestCancelResult` |
| `test_start_watch` | `{ request, channel }` | `TestWatchInfo` |
| `test_stop_watch` | `{ watchId: string }` | `TestWatchStopResult` |
| `test_recent_runs` | none | `TestRunInfo[]` |
| `test_results` | `{ runId: string \| null }` | `TestRunRecord \| null` |

`TestServiceEvent` is the wire envelope: `sequence`, `projectRoot`, `runId?`, `watchId?`,
`startSequence?`, plus a flattened `type` tag. Variants: `started`, `progress` (phase, message,
completedCommands/totalCommands), `result` (result + optional item), `output` (commandIndex, stream,
chunk, offsetBytes, truncated), `finished` (run, incompleteReason, evidenceError, terminationErrors),
`watch` (state, previous, trigger, changedFiles, error). Lifecycle/result/terminal events are never
dropped; output may coalesce under backpressure, with the run record authoritative. Watch events carry
nested runs; each rerun has its own run id/start sequence/Action.

### 5.2 File and interface deltas by task (plan/spec → controlling contract)

**Task 4 (accepted).** Files stay as planned: `ctrf.rs`, `ctrf_provider.rs`, additive `provider.rs` and
`lib.rs` exports; no fixtures directory and no new dependency. The plan's "registry registers and reports
availability" is realized as the free APIs/types in §2.2; `TestCatalog` is not extended. The plan's
`.engine/tests.json` is the read-only config, not a report path; report/coverage paths inside the project
are narrowed to the real `.engine/test-reports/` directory; report freshness and root/all scope are
stricter than the plan's summary. CTRF is strict 0.3.x, not "0.4-compatible"; discovery ignores run
errors; report/suite items have no locations.

**Task 5 (accepted; the original plan interface summary is historical).** Planned files plus `crates/testing/src/process.rs` and its
tests, additive `crates/code/src/watch.rs` API/tests, `crates/engine/src/error.rs`, engine fixtures, and
`test_results`. The planned six Engine methods are only a subset: the async service adds preview,
discovery-handle, catalog-page, result-by-id and shutdown methods (§2.3), `TestCatalogReport` return,
terminal states `NoTests`/`Incomplete`, and richer `TestServiceEvent` (including `progress`). The spec's
conceptual `TestRun`/`TestRunEvent` are realized as `TestRunInfo`/`TestRunRecord` and the wire
`TestServiceEvent`; no separate `TestRunEvent` model type is introduced. The plan's
any-included-project-change fallback remains accepted; the service adds a path-aware watcher for
debounce, self-trigger/report-dir filtering and `.engine/tests.json` inclusion, while index-scoped
dependency filtering is deferred. Built-in report directories are app-data; project CTRF report/coverage
files are never Engine-owned. The plan's no-queue/no-hard-cap silence is made explicit; orphan Actions
are accepted incomplete evidence.

**Task 6.** Planned `ui/src/testing/{types,testClient,testWorkspace}.ts` and `types.ts`/`api.ts` changes
remain. `discover` returns `TestCatalogReport`; the client adds `results`; the test types mirror
`resultError`, `resultItems`, `unresolvedItemIds`, `actionId`, `startSequence`, provider statuses/errors
and `runnable`. The reducer must use the service's start sequence and the T5I RunInfo/Record shapes, not
the earlier abbreviated snippet. No session gating; no live subscriptions to agent/other-window runs;
`recentRuns`/`test_results` snapshot hydration only. The type-name collision in §4.2 must be resolved.

**Task 7.** Planned components remain, but Task 7 also modifies `BottomPanel` for APG keyboard navigation
(and tests), uses the persistent sidebar view key, provides selection-strip/context-menu Run Selected,
requires Rerun Failed/Stop/Show Test Results paths, and renders provider/root/report/coverage errors,
non-runnable CTRF states and the derived locations-unavailable note. It must not rebuild BottomPanel or
unmount Terminal/Tests. Test state stays at EditorPane level. Test Results auto-opens only for user
starts; no diff is fabricated; ANSI is safely handled; sidebar width/contrast/target-size requirements
from UX78 apply.

**Task 8.** `CodeEditorProps` gains `testDecorations`, `onRunTest`, `onCursorLineChange`, `reveal`,
`onOpenTest` and `onRevealHandled`; decoration items include `runnable`. `EditorOpenRequest` gains
optional `line`/`column` but **not** `revealToken`; EditorPane mints local reveal tokens. Add the App
commands `test.show`, `test.runAll`, `test.runFile`, `test.rerunFailed`, `test.stop`,
`test.runAtCursor`, their keymap/command-label/dialog registrations, the editor context menu/actions at
cursor, the activity summary/guard and tests. Gutter markers follow the known-location, same-line
aggregate, non-runnable and stale-cue rules; no marker at unknown locations. File/cursor commands honor
§3 and never broaden.

**Task 9.** Planned `agent.rs`/agent tests plus the UI approval files: `ui/src/types.ts`,
`ui/src/components/AgentPanel.tsx`, `AgentPanel.test.tsx`, `ui/src/styles.css`, plus Rust approval payload
tests. The plan's "list_tests may request approval before discovering" is narrowed to **Build-only
tooling** discovery; CTRF report reading and existing-catalog reads need no approval; Ask/Plan may read
or join. The plan's "awaits bounded completion" is 10 minutes plus 30 seconds terminal observation; the
preview/release path is mandatory; results use retained items/labels and the 20k/4k bounds; no cursor
pagination. Add `runTests`/`discoverTests` to `AgentApprovalDetails` and the renderer; include the new
detail fields. No `run_command` bypass, no session creation, no preview-session API.

**Task 10.** Final docs/evidence recorded at `4e54f35`/release tree `9b67661`: final HEAD identity,
final package (not 2A/candidate/history), final gate counts (926 passed/0 failed/0 ignored; 100 raw
`test result:` matches = 98 actual summary lines + 2 embedded output matches; UI 59/650), F1/F2/F3
outcomes, SBOM counts (701/312/19/64/1100), notices, screenshots, skip entries, clean-install and
installed-package live checks, 2A title-record correction. The selected/rerun-scope finding from
`b7dc3e5` is fixed by `4e54f35` and live-verified (Run Selected 1 passed/1 test; Rerun Failed
1 failed/1 test); no new blocking live finding. The old runbook baseline (`9eccc82`) and its
Cargo/nextest examples are stale.
T10F additionally supersedes the F1 discovery count/gutter expectation and F2 Cargo base count, fixes
the Vitest vendor path, pins coverage basis points and the Task 9 stub schema (§2.7). Placeholders:
`<FINAL_HEAD>`, `<FINAL_REVIEW_DIFF>`, `<FINAL_PACKAGE>`, `<FINAL_GATE_COUNTS>`,
`<FINAL_LIVE_EVIDENCE>`, `<FINAL_SBOM_COUNTS>`.

## 6. Durable notes and spec/plan corrections

### 6.1 Notes that should be committed (or appended) to the repository

Recommended home: `docs/superpowers/notes/2026-12-21-test-explorer/` (or append to the spec/plan where
indicated). This Revision 5 decision record is the final 2B sign-off decision index; it records the D acceptance and final closure. The Task 10 fixture README, harness, fixture sources, vendor lockfiles,
SHA256 manifest and the fixture-preparation report are committed in that directory; T10P itself was not
committed and its executed outcomes are recorded in the live-check research record.

| Note | Disposition |
|---|---|
| T4I, T5I, T6I, T9I interface designs | **Commit** as controlling contracts or as appendices linked from the spec/plan; without them a reviewer must reconstruct the wire/API contract. |
| AUI9 approval-UI research; UX78 Task 7–8 UX guidance | **Commit** with the Task 9/7/8 plan amendments; they contain accepted requirements not in the original plan. |
| T10P live-check plan; T10F fixture-preparation report | **Commit** together as the Task 10 runbook/handoff after reconciling T10P's stale baseline/provider examples and T10F's amended F1/F2 counts, vendor path, coverage and stub schema (§2.7); evidence paths remain contract. |
| T10F fixture harness (`/home/elam/tmp/elucid-livechecks/`) | **Commit** the fixture README, harness scripts, fixture sources, generated Cargo.lock files, the vendor `package-lock.json` and a SHA256 manifest; **exclude `node_modules`** (including the ~44 MB Vitest vendor tree). If not committed, record a checksummed archive/path and exact tool versions in the final-review evidence for reproducibility. |
| SEAM, CTRFN, PRE | **Commit** (SEAM/CTRFN as reference; PRE as the final-review checklist, superseded in part by this addendum). Update PRE's stale current-head text (`fb7f281`/Task 5 uncommitted) or mark those lines historical. |
| T4D/T5D/T6D/T9D dispatch notes | **Copy out of ignored `.superpowers/` into the repo** (or fold their rulings into this addendum). They carry controller decisions not in the plan. |
| Accepted T1R–T4R and the final T5R–T10R (once written); T4F1/T4F2; T3TR/T3 fix-round review context | **Make durable** with the final review packet (a consolidated accepted-reports bundle is sufficient; do not rely on ignored files). |
| T5R, T5RC, T5TR, T5F1 and later Task 5 reviews/fix reports | Task 5 is accepted; include these in the final accepted-report packet (they remain in the ignored Task reports until the final packet). |
| Task 3 full audit/fix design, Task 3 tests review, nextest captures | Keep as supporting implementation evidence; commit the audit/fix design (or a hash-indexed bundle) only if the final reviewer needs the full rationale. Raw nextest captures are large; record hashes/paths rather than discarding their provenance. |
| BRIEF (user decisions) | Do **not** commit the full phase 3–9 brief as a 2B doc. Record P2B-1/P2B-2 and the future-phase coupling (F-1/F-2) in the appropriate program/phase records; this addendum already records the 2B rulings. |
| Phase-2B Task 10 docs skeleton / program completion matrix | Optional planning aids; superseded by the final Task 10 records and the current program matrix. |

Also make durable: the 2A release-record correction (terminal title to phase 5) and the final review's
accepted-report/evidence paths. Do not bury accepted decisions only under `/home/elam/tmp`.

### 6.2 Contradictions/duplications to fix in the spec/plan

1. **Unknown locations vs model:** S:197–198 requires a visible "locations unavailable" state but the
   frozen model has no notice field. Resolved by §3: a UI-derived conservative note, no new field. Update
   S and the Task 2/7/8 summaries to point at §3.
2. **Provider availability missing from `TestCatalog`:** S/P describe only roots/items; Task 4 adds
   `TestCatalogReport`/`ProviderStatus`/`TestCatalogError`. Add the wrapper and `discovery_requires_tooling`
   to the spec provider/UI/agent sections and Task 4/5/6 summaries.
3. **`provider_id` omitted:** P Task 1's `TestRunRequest` summary lacks it; actual code and the preflight
   ruling include it. Update the model summary and Tauri/agent schema.
4. **Task 3 summary drift:** `--workspace -- --list` vs one-root-per-package `--package`; stale nextest
   formats; target-kind flags; manifest target identity; multi-command coverage error. Update the
   plan/spec Cargo text and the stale Task 10 examples.
5. **CTRF scope/dir/version:** spec says report inside project root and 0.3 conversion; controlling rule is
   `.engine/test-reports/` real directory, strict 0.3.x, root/all-only runnable, report-only non-runnable.
   Update S CTRF and P Task 4/6/7/8/9/10.
6. **Task 5 API/file/event drift:** async/expanded methods, previews/discovery handles/pages,
   `test_results`, `TestServiceEvent` variants, process/watch/error files, service-owned watcher and
   `.engine/tests.json` behavior. The spec's conceptual `TestRun`/`TestRunEvent` are realized as
   `TestRunInfo`/`TestRunRecord` and `TestServiceEvent`; update the spec to name those wire types. Update
   P Task 5 and S architecture/process bullets.
7. **`NoTests` Action vs pass:** T5I maps `NoTests` to a Completed Action; agents/UI must treat it as a
   non-pass and use run state, not Action status. State this in S/P/Task 9/10 docs.
8. **Task 6 types:** the earlier TestRunInfo/Record sketch lacks `resultError`, `resultItems`,
   `unresolvedItemIds` and the provider wrapper; T6I's `ProviderStatus` name collides with the existing
   indexing type. Update the plan/tests and use distinct names.
9. **Auto-open and UI actions:** S/P say a run start opens Test Results; accepted rule is user starts
   (including initial watch) only. Update S/P and add the Results Rerun Failed/Stop/Show Test Results
   paths. Task 7 must not steal focus or selection.
10. **Run Selected/editor context:** plan's Run Selected header/Run-at-cursor palette-only summaries
    conflict with UX78's selection-strip/context-menu requirements. Update the Task 6–8 summaries and
    file lists.
11. **Task 8 reveal fields:** plan's `EditorOpenRequest.revealToken` duplicate is removed; add
    `onOpenTest`/`onRevealHandled`/`runnable`. Update the decoration and command summary.
12. **Task 9 file list/approval details:** plan omits `ui/src/types.ts`, `AgentPanel.tsx`,
    `AgentPanel.test.tsx`, styles and payload tests; the generic raw-JSON fallback is not sufficient.
    Add the renderer, the per-provider tooling flag/root provider id, the Build-only/no-cursor/retained-
    label/preview rules, and the 10-minute/30-second waits.
13. **Discovery on save:** the ruling is explicit Refresh only in 2B — no saved-file auto-rediscovery
    (T6I controls; UX78's debounce is a future suggestion). Update UX78/T10P expectations and record the
    stale cue; do not leave Task 7/8 to choose silently.
14. **Task 10 stale baseline:** T10P was written at `9eccc82`; reconcile Cargo/nextest argv, final gate
    counts, final-HEAD package identity, SBOM counts and 2A vs 2B package evidence. Correct 2AR:119–121.
15. **2A baseline counts:** the 2A release record says 53 UI files/426 tests; some handoffs say 51/426.
    Use the final Task 10 command output for 2B and the 2A release record only as historical baseline.
16. **Preflight G gaps:** G-1/G-2/G-6/G-7/G-16 are final gates; G-3 is addressed by this addendum and
    §6.1; G-4 by §3; G-5 by the mandatory approval renderer (AUI9); G-8–G-12/G-15 are accepted
    limitations/clarifications that must be documented and verified. G-13/G-14 require using the actual
    final counts and available evidence, not invented review files.
17. **Live-check fixture findings (T10F, 2026-12-22):** Vitest `list` omits the static skip (6 discovery/
    7 run) although T10P expects it in tree/gutter; Cargo base is 7/5/1/1, not 6/4/1/1. Fix vendor path,
    6666 bps, Task 9 stub schema and result-only-skip presentation; final review B accepted the 6/7 gap (LC-1); Task 2 not reopened.

## 7. Acceptance criteria the final review must verify

1. Tasks 5–10 accepted with reports; final HEAD/package/release record name the same commit; clean tree.
2. No-session/no-`run_sessions`: tests require no preview session, create no session/node/Story action,
   inject no session env, and do not disturb a live preview. Stopping tests does not touch previews.
3. Truthful outcomes: compile/spawn/report/reader/termination failures, cancellation, denial, empty/
   missing/stale invalid CTRF, zero-result and completeness cases are never passes or empty successes;
   `result_error` overrides `NoTests`; `coverage_error` is separate; exactly one terminal event.
4. Latest-started ownership and selection completeness are consistent between service, UI reducer and
   agent: older completions never overwrite newer item state; explicit selections yield `NotRun`/
   `Incomplete`; broad non-empty zero yields `Errored`; empty scope yields `NoTests`.
5. Watch/config semantics: service-owned path-aware watcher, debounce/coalescing, one active + one
   pending, no self-overlap, `.engine/test-reports/` excluded, `.engine/tests.json` changes invalidate
   the catalog and stop watches without auto-executing new commands. Any-included-project-change is the
   accepted fallback when index dependency metadata is absent; dependency-scoped filtering is deferred.
6. Process groups and path/argv safety: Stop/project switch/shutdown/EditorPane teardown leave no child;
   failed termination is reported and never claimed as success; exact argv, no shell, confined paths,
   no report/config/project writes, no auto-install or update flags.
7. Provider truth: Vitest list/JSON/TAP and scope; Cargo libtest/nextest real formats, manifest target
   identity, target-kind flags, nextest ignored/completeness limitations; CTRF strict 0.3.x (0.4
   rejected), real report directory, root/all scopes, non-runnable items, freshness and report errors.
8. Unknown locations: the §3 contract is implemented and tested — visible unlocated tests, no guessed
   markers/lines, derived locations-unavailable note, correct File owning-target fallback, no cursor
   fallback, no reveal without location, no-tests vs unlocatable distinction.
9. UI/ARIA/UX: sidebar width/resizing, BottomPanel keyboard fix, tree semantics/neutral selection/focus/
   contrast/24 px targets, selection-strip Run Selected, Results Rerun/Stop/Show paths, safe text/ANSI,
   no invented diff, explicit Refresh with no saved-file auto-rediscovery, stale cue, same-line aggregate,
   editor context menu/actions and no-target behavior.
10. Structured approval UI: `runTests`/`discoverTests` render every provider/root/profile/scope/command/
    cwd/env-key/expiry/discovery-availability field; no raw-JSON-only path for known test kinds;
    `discoveryRequiresTooling` and root `providerId` are present; tool labels/icons and payload tests.
11. Agent: 12 tools, Build-only tooling discovery, no cursor pagination, exact preview → approval →
    previewed start, release on denial, truthful outcomes, retained labels, bounds, no `run_command`
    bypass, no session, bounded waits/cancellation. An agent-joined discovery cancel removes only its
    waiter; only the last waiter reaps/reports.
12. Docs/package: final gates/counts, F1/F2/F3 live results, T10F fixture self-check/harness/checksums,
    SBOM/notices, clean install and package identity, skip/limitation disclosure, 2A title-record
    correction, unsigned/not-published, and the durable notes/decision record (§6). No later-phase
    feature or whole-program claim.
13. Live-check fixtures (§2.7): record Vitest **6 discovery / 7 run** and truthful presentation of the
    result-only skipped test; final review B accepted the 6/7 discovery gap (LC-1). Cargo **7/5/1/1**; vendor
    layout, 6666-bps coverage and Task 9-schema stub as recorded; T10P/T10F reconciled.

## 8. Revision 3 history (b7dc3e5 package; superseded)

**This section is historical.** It recorded the Task 10 finalization at code/design `d5169ba` and
release tree `b7dc3e5`, including the blocking selected/rerun-scope finding that the final live check
observed on that package. That finding was fixed by `4e54f35`; the current final package is
`9b67661`. See §9 (Revision 4 record) and §10 (Revision 5 final sign-off).

- **Final code/design head:** `d5169ba2d8977f6f4674f35006768e9892e1c0e3` (`d5169ba`), including the
  accepted design pass `57e46f5`/`5aaa20a`, final-review fixes `6f6015d`, lives-check fixes `3c7fc19`,
  and the A/C Cargo-file-fallback fix `d5169ba`.
- **Final release-tree commit:** `b7dc3e5ba890c03ceb7497299f26bf3c6ada4076` (`b7dc3e5`; SBOM-only commit
  on `d5169ba`; `SOURCE_DATE_EPOCH=1798031553`; clean worktree). Package built from this commit:
  `target/post-0.1-bundle/2026-12-23-b7dc3e5/`; deb SHA-256
  `419e3339ac7a6a2f9669695a27abf3a9dd59439eed8782ae81e37a9786e5f920`, SHA256SUMS
  `b3d6866531dfedbd32b12e012d05a1e0280cdfceab36de28a6c366a07afc1da2`; all entries verify.
- **Final gates at `d5169ba` (Ubuntu 24.04.5 rootfs; clean):** fmt exit 0; cargo test workspace
  **920 passed, 0 failed, 0 ignored** across 98 result lines (73 test binaries + 17 doc-test suites + 8 shell-integration child re-execution summaries);
  clippy exit 0; tsc exit 0; UI **59 files/650 tests**; lint 0 errors/4 warnings; UI build exit 0;
  cargo deny and both npm audits pass. The earlier candidate gate values (915/100 rootfs and 917/102
  host cross-check) are history, not final.
- **Final SBOM (generated from `d5169ba`):** Rust 701, UI 312, JVM extension 19, OTel agent 64,
  aggregate 1,100 recursively; all five validated with CycloneDX CLI 0.33.1 (output spec 1.6; UI 1.5),
  cargo-cyclonedx 0.5.10 and `npm sbom`. Hashes in the final release record.
- **Clean install (exact):** `dpkg -r engine` (2A) exit 0; `apt-get` install exit 100 because the
  disposable rootfs's unrelated `openssh-client` postinst fails under single-UID bwrap and leaves
  `openssh-client` `install ok half-configured`; `dpkg -C` reports that package. `engine 0.1.0` is
  `install ok installed`; `ldd` no missing; installed binary equals deb payload
  `489989d1…6bad2100`; installed notices/aggregate SBOM/OTel licence report/JVM JARs match the release
  tree. Do not claim `dpkg -C` clean. Only the `.deb` was clean-installed/live-driven.
- **Final review status at Revision 3:** final scoped A, B and C accepted `d5169ba`; final D and
  final 2B sign-off were pending at that time (D later accepted the 9b67661 package; final 2B
  sign-off is recorded in §10). C's two finalization gates are addressed: the option-(b) ruling/accepted limitation is
  recorded in §3.6 and UI-14, and `52f4ac8`/`8a9e98f`/`e0233a8` are recorded as history, not the final
  release tree/package. The design audit is committed at
  `docs/superpowers/notes/2026-12-21-test-explorer/2026-12-23-elucid-design-audit.md`.
- **Final live check:** fixed Vitest 6 discovery/7 results (5/1/1; static skip result-only), Cargo
  F2 7/5/1/1 with `--no-fail-fast` (visible in the agent approval argv), CTRF root-only/coverage 6666
  bps/error canaries, C I-1 visible locations-unavailable note, C I-2 file fallback with truthful
  palette label, unmapped-file visible error and overlapping-root suppression; watch/cancel/preview/
  agent approval+denial/active-switch cancellation/process and file hashes/design screenshots are
  recorded in the final live-check record.
- **Blocking final live finding:** Vitest Run Selected and Rerun Failed label Actions as 1 test but
  include the filtered-out sibling tests as skipped results (`1 passed/3 skipped/4 tests` and
  `1 failed/3 skipped/4 tests`). The Task 10 plan expected the selected/rerun scope to reflect 1
  selected test. No product code was changed in Task 10 after observing this; final review D later
  accepted the fix at `4e54f35` and the final package. Graceful app-exit cleanup was not
  live-verified (X11 harness limits); the native active-switch guard dialog was auto-accepted by the
  synthetic Enter, while the active switch itself cancelled the run. These limitations are recorded,
  not converted into passes.
- **Final records:** `docs/release/2026-12-21-test-explorer.md`,
  `docs/research/2026-12-21-test-explorer-live-check.md`, final 32 screenshots under
  `docs/research/screenshots/2026-12-23-test-explorer-final-*`, committed fixture harness/checksums and
  design audit. At the time of Revision 3 phase 2B was not signed off; final 2B sign-off is recorded
  in §10. Phases 3–9 and phase 10 remain pending.


## 9. Revision 4 record — 9b67661 package (D accepted; final sign-off in §10)

- **Final code/design head:** `4e54f35a1136826874292a088726c0854a70214a` (`4e54f35`). It contains the
  accepted design pass `57e46f5`/`5aaa20a`, live fixes `3c7fc19`, final-review fixes `6f6015d`, A/C
  Cargo-file-fallback `d5169ba`, and the selected-scope result fix `4e54f35`.
- **Final release-tree commit:** `9b676612b7497da8b23c5393e29de7589eab0bf8` (`9b67661`; SBOM-only commit
  on `4e54f35`; `SOURCE_DATE_EPOCH=1798034443`; clean worktree). Package built from this commit:
  `target/post-0.1-bundle/2026-12-23-9b67661/`; deb SHA-256
  `32c711dbfaa42da1cddfea37871033ec85eea094a724ee82d143f2d4b9948348`; SHA256SUMS
  `944f9c3b67efd0fdd8118ff74f9c5f8eec27f9230e68bc5381f1f25435d68d1e`; all entries verify; package
  README `948a87ac5dfed6d891784d53765b7a608ec190b6ec507fb9241f4c3844d032dd`.
  `.SRCINFO` verified equal to the build rootfs (`fbdc68079740abb0cd6824c3ae3bfad78afd2adaa93be16ba7a092dc1bbc421c`).
- **Final gates at `4e54f35` (Ubuntu 24.04.5 rootfs; clean):** fmt exit 0; cargo test workspace
  **926 passed, 0 failed, 0 ignored**; the log has 100 lines containing `test result:` (98 actual
  Cargo summary lines: 73 test binaries + 17 doc-test suites + 8 shell-integration child re-execution
  summaries; two embedded test-output matches);
  clippy exit 0; tsc exit 0; UI **59 files/650 tests**; lint 0 errors/4 warnings; UI build exit 0;
  cargo deny and both npm audits pass. The previous `d5169ba` count was 920/0/0 across 98 summary
  lines; candidate counts 915/100 (rootfs) and 917/102 (host) are history.
- **Final SBOM (generated from `4e54f35`):** Rust 701, UI 312, JVM extension 19, OTel agent 64,
  aggregate 1,100 recursively; all five validated with CycloneDX CLI 0.33.1 (output spec 1.6; UI 1.5),
  cargo-cyclonedx 0.5.10 and `npm sbom`. Hashes: Rust `3f145c2a…4df169`, UI `f5a819ef…9751b8`,
  JVM `0b526ca7…8876a5`, OTel `4990b0cc…a04b7c`, aggregate `d1c3af80…ff116f9`; notices
  `545275ba…7b68f2`.
- **Clean install (exact):** `dpkg -r engine` (2A) exit 0; `apt-get` install exit 100 because the
  disposable rootfs's unrelated `openssh-client` postinst fails under single-UID bwrap and leaves
  `openssh-client` `install ok half-configured`; `dpkg -C` reports that package. `engine 0.1.0` is
  `install ok installed`; `ldd` no missing; installed binary equals deb payload
  `abbec380b3aba436d1a41bd208eb99b2c280647082f4e6b76406c26c82ff493b`; installed notices/aggregate
  SBOM/OTel licence report/JVM JARs match the release tree. Do not claim `dpkg -C` clean. Only the
  `.deb` was clean-installed/live-driven.
- **Final review status:** final scoped A and C accepted `d5169ba`; final B accepted `4e54f35`; final
  D accepted the final package `9b67661`/code `4e54f35`/docs `3909413`; final 2B sign-off is recorded
  in §10. C's option-(b) file-fallback ruling/accepted limitation is
  recorded in §3.6/UI-14; `b7dc3e5`/`15acbeb`, `52f4ac8` and `8a9e98f`/`e0233a8` are history. The
  design audit is committed at
  `docs/superpowers/notes/2026-12-21-test-explorer/2026-12-23-elucid-design-audit.md`.
- **Selected/rerun fix (resolved blocking finding):** The `b7dc3e5` live check found that explicit
  Run Selected/Rerun Failed scopes labeled 1 test but included filtered-out siblings as skipped.
  `4e54f35` filters explicit-scope result ingestion (selected leaves and descendants of selected
  suites only; broad scopes unfiltered; run-level error sentinels retained; missing selected items
  still synthesize NotRun; dropped results emit no events). Live on `9b67661`: Run Selected = **1
  passed/1 test**; Rerun Failed = **1 failed/1 test**; Run All = 7 results (5/1/1); discovery = 6. No
  new blocking live finding.
- **Final live check:** no-session first run/project open; F1 6 discovery/7 results, failure detail
  and source nav to `src/calc.test.ts:15:3`, Run Selected 1/1, Rerun Failed 1/1, watch initial/rerun/
  stop; Cargo F2 7/5/1/1 with `--no-fail-fast`, compile error E0308; C I-1 visible locations-unavailable
  note; C I-2 fallback label/run, unmapped README error with Tests inactive, overlapping root/member
  suppression; CTRF root-only commands, unit 3 (1/1/1), coverage 3 (2/1) with functions 66.7% (6666
  bps), six error canaries all non-pass; stop/cancel and active-switch cancellation with no child;
  preview-active isolation (preview ready + HTTP, distinct synthetic test session id, run_sessions
  one preview row, stopped afterward); agent Cargo approval + denial; file/process invariants; final
  design screenshots. Skips/limits: graceful app-exit cleanup not live-verified (X11 harness);
  active-switch guard dialog auto-accepted by synthetic Enter; CTRF smoke root not separately run;
  `list_tests` approval card not separately captured; nextest/cargo-llvm-cov/Vitest coverage absent;
  AT-SPI not used; real model not evaluated; RPM/AppImage/Arch not live-launched.
- **Final records:** `docs/release/2026-12-21-test-explorer.md`,
  `docs/research/2026-12-21-test-explorer-live-check.md`, 35 final screenshots under
  `docs/research/screenshots/2026-12-23-test-explorer-final-9b67661-*`, 165-file evidence manifest
  `docs/superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-9b67661-evidence-sha256.txt`,
  committed fixture harness/checksums and design audit. Final 2B sign-off is recorded in §10;
  phases 3–9 and phase 10 remain pending.

## 10. Revision 5 — final review D acceptance and final 2B sign-off

- **Final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs
  (`3909413`) with residual non-blocking evidence-record corrections.** This sign-off docs commit
  folds those corrections in. **Final 2B sign-off is recorded; phase 2B is closed.** This commit is
  the phase 3 closure baseline.
- **Final scoped reviews:** A and C accepted `d5169ba`; B accepted `4e54f35`; D accepted
  `9b67661`/`4e54f35`/`3909413`. The selected/rerun-scope blocking finding from the `b7dc3e5` live
  check is fixed by `4e54f35` and live-verified (Run Selected **1 passed/1 test**; Rerun Failed
  **1 failed/1 test**); no new blocking live finding.
- **Package unchanged:** the final package remains
  `target/post-0.1-bundle/2026-12-23-9b67661/` with the same artifact hashes and `SHA256SUMS`
  (`944f9c3b67efd0fdd8118ff74f9c5f8eec27f9230e68bc5381f1f25435d68d1e`). It is unsigned, not
  published, not pushed and not in the AUR. Phases 3–9 and phase 10 remain pending; this is final 2B
  closure, not whole-program completion. The package README was frozen before D acceptance; its
  "Not final 2B sign-off"/pending-D text and its parenthetical gate accounting (73 test binaries + 17
  doc-test suites) are superseded by this record, and the package bytes are not edited. Corrected
  accounting: 100 raw `test result:` lines = 98 summary lines (73 test binaries + 17 doc-test suites
  + 8 shell-integration child re-execution summaries) + 2 embedded test-output matches; 926 passed,
  0 failed, 0 ignored.
- **Evidence-record corrections (docs/evidence only; no product/design/package change):**
  1. Dependency-audit logs (`dependency-diff.txt`, `cargo-lock-added-names.txt`, `cargo-deny.log`,
     `npm-audit-all.log`, `npm-audit-prod.log`) copied from the `d5169ba` final-run evidence root into
     the `9b67661` root. Dependency inputs are unchanged across `d5169ba`/`4e54f35`/`9b67661`
     (`Cargo.lock`, `Cargo.toml`, `ui/package.json`, `ui/package-lock.json` identical; the only
     d5169ba..4e54f35 source diff is `crates/engine/src/testing.rs`, and 9b67661 changes only SBOM
     JSON). The source note is `evidence/logs/dependency-audit-SOURCE.txt`; copied logs were not rerun
     in the final root.
  2. `evidence/db/final-run-selected-attributes.txt` now contains the genuine Run Selected leaf
     action (`Tests: Vitest · 1 test`, Action `01MAJ87VQH1RPWZY3A2ZQPG25K`, completed, summary
     1 passed/0 skipped/1 total); the previously mislabeled Run All capture is retained as
     `final-run-selected-attributes-wrong-run-all.txt`. `final-rerun-failed-attributes.txt` holds the
     genuine rerun action (`01MAJ88F554X3QN7Z2PQ1PVK9N`, failed, 1 failed/0 skipped/1 total).
  3. Gate accounting corrected as above; the 926 total is unchanged.
  4. `evidence/logs/sbom-provenance.txt` records cargo-cyclonedx **0.5.10**; the original blank field
     was corrected from `metadata.tools` of `engine-0.1-rust.cdx.json` with a provenance note. No
     SBOM bytes changed.
  5. Historical wording: the plan's Task 5 interface block is marked historical, the addendum Task 5
     contract is marked accepted/historical, C-2 notes the original plan omission, and the SBOM
     README's `3f8407e` paragraph is marked historical. `b7dc3e5`/`15acbeb`, `52f4ac8` and
     `8a9e98f`/`e0233a8` remain history and are not eligible as the final package.
- **Remaining accepted limitations:** graceful app-exit cleanup not live-verified (X11 harness;
  `xdotool windowclose` destroys the window and Alt+F4 is not delivered); native active-switch guard
  dialog auto-accepted by synthetic Enter while the switch cancellation was verified; CTRF smoke root
  visible/enabled but not separately run; separate `list_tests` discovery-approval card not
  captured; nextest/cargo-llvm-cov/Vitest coverage packages absent (explicit skips); AT-SPI bus
  present but no screen-reader automation; real-model agent not evaluated; RPM/AppImage/Arch not
  live-launched. These are accepted limits, not passes; phases 3–9/10 remain pending.
- **Final sign-off records:** `docs/release/2026-12-21-test-explorer.md`,
  `docs/research/2026-12-21-test-explorer-live-check.md`, the refreshed evidence manifest
  (`docs/superpowers/notes/2026-12-21-test-explorer/2026-12-23-final-9b67661-evidence-sha256.txt` is
  refreshed by the sign-off commit), 35 final screenshots, and the committed fixture harness.
