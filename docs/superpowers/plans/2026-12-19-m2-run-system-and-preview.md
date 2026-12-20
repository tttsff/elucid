# M2 Run System and Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Start real projects from evidence-backed, confirmed run plans; supervise their processes honestly; make the web preview usable inside Engine; and record generic browser Actions, including from arbitrary web fixtures.

**Architecture:** `crates/launch` gains a serializable `RunPlan` DAG, generic launcher detection with per-field evidence, a multi-node supervisor (ports, readiness, logs, crashes, restarts, Compose ownership) and multi-process session records. SQLite migration 0006 stores plans; migration 0007 stores session summaries. The Engine owns one active `RunSession`, requires explicit first-run confirmation before executing a detected/edited plan, injects session env and keeps the gateway/preview/evidence pipeline alive. `crates/gateway` becomes a general loopback preview proxy (all HTTP methods, WebSocket/HMR forwarding, Host/Origin/CORS policy, injection status); the browser recorder gains input grouping, navigation, WebSocket, console/error and unload-flush events. The UI adds plan confirmation/editing, embedded preview with external fallback, per-node logs/crash/restart and capability readout.

**Tech Stack:** Rust 2024 (pinned 1.100.1), Tokio, Axum 0.8, reqwest (rustls), tokio-tungstenite, rusqlite/SQLite WAL, nix process groups, Tauri 2.13, TypeScript/React 19, Base UI/shadcn, Vitest, Playwright, Node 24.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md), especially §4.3 (onboarding/search/lifecycle/capability/privacy), §7 (run plan, lifecycle, preview, capability), §6.4 (generic launcher), §11.3–§11.4 (gateway/run security), §12.1–§12.2 (budgets/failure behavior) and milestone M2.

## Global Constraints

- M2 is run system and preview only. No JVM/React runtime adapter, no Spring mapping, no OTLP protobuf/gRPC, no values/redaction UI, no AI layer, no command palette/keymap/theme/design-gallery work and no packaging (M3–M5). The existing manual command path and M0 evidence pipeline must keep working throughout.
- All processes run through the supervisor in their own process group; stop is SIGTERM, bounded grace, then SIGKILL; only Engine-owned or session-owned Compose services are ever stopped. Never stop pre-existing services or unrelated processes. One active session per Engine. No operation waits indefinitely.
- Loopback only. Gateway/preview bind 127.0.0.1; Host/Origin are validated; CORS is deny-by-default; tokens are session-scoped. The preview iframe cannot reach Tauri IPC or engine data; project processes receive only their session env.
- First-run/meaningful-change confirmation shows exact commands, cwd, env additions and prep commands before execution. Editing a plan invalidates its confirmation. The engine never installs runtimes/toolchains/packages, never silently resolves ambiguous detection, never executes repository-supplied replacements for system tools, and never edits project source.
- Plans live in application data, one saved plan per canonical project, keyed by project root. Detection never overwrites saved edits; a changed detection fingerprint is reported as a diff. Manual edits win.
- Engine↔UI JSON is camelCase; enum values are snake_case. Run-plan fingerprints are SHA-256 over executable plan fields; detect/confirm compare the same fingerprint. Plan snapshots are immutable for a session.
- Compose is supported only when the Docker-compatible **Kiri** CLI is available (user direction during the final review: use Kiri instead of Docker); tests use a controlled fake `kiri` executable and must not require a Kiri daemon. Detection and run-plan inspection are read-only.
- Tests are deterministic, offline and bounded. Real Tauri UI automation is best-effort; headless Engine + real browser tests are required. Commit per task. One final fresh-context whole-branch review at the end; every Important finding is fixed; no second review afterwards.

## Review Focus

1. **Stale or surprising execution.** A saved plan whose files changed, whose command is missing, or whose detected command differs from the saved edit must show the diff and require renewed confirmation; it must never silently run the new detection or a deleted node. (Task 3.)
2. **Partial starts and crashed nodes.** A port conflict, readiness timeout, prep failure or crash must stop dependents, surface the log tail and leave no orphan; a manual restart replaces exactly one node without duplicating the others. (Task 2/3.)
3. **Preview/iframe security and compatibility.** The previewed page must never reach Tauri IPC or engine data; Host/Origin/CORS policy must resist DNS rebinding; WebSocket/HMR, cookies, POST bodies and external fallback must behave as documented, with injection failure visible. (Task 4.)
4. **Recorder edge events.** Input grouping, SPA navigation, WebSocket, console errors, duplicate/out-of-order events, missing trace context and page unload must not crash/break the app, duplicate Actions or lose the final event; traceparent must never be injected cross-origin. (Task 5.)
5. **Crash/kill and ownership.** Killing the Engine mid-session or a project process or an external Compose service must be recovered honestly: only verified session-owned processes are cleaned, external services are never stopped, and a second Engine cannot take over a live data directory. (Task 3.)

---

## File Structure

```
crates/launch/src/
  plan.rs              # RunPlan/RunNode/ports/readiness/prep/evidence + DAG validation + fingerprint
  detect.rs            # generic launcher detection: package scripts, README, Compose, Makefile, Dockerfile
  supervisor.rs        # process groups, per-node records, exit identity and cleanup
  run.rs               # multi-node supervisor, port allocation, readiness, logs, crashes/restarts
  session_record.rs    # multi-process crash-safe records and verified cleanup
  lib.rs               # exports
crates/launch/tests/   # plan/detect/supervisor/ownership integration tests
crates/store/src/
  migrations/0006_run_plans.sql
  migrations/0007_run_sessions.sql
  run.rs               # plan + session summary persistence
crates/engine/src/
  run.rs               # Engine run-plan/session/capability facade
  engine.rs            # session runtime integration, data-dir lock
  lib.rs               # exports
crates/gateway/src/
  lib.rs, proxy.rs, ingest.rs  # all-method proxy, WebSocket, Host/Origin/CORS, injection status
crates/domain/src/evidence.rs  # new StepKind variants for websocket/console/navigation/error if needed
crates/evidence/src/
  browser_event.rs, assembler.rs # new browser event kinds and action/story mapping
agents/browser/recorder.js      # full generic recorder
apps/desktop/src-tauri/src/commands.rs # run-plan/session/capability/terminal IPC
ui/src/
  types.ts, api.ts, App.tsx
  components/RunPlanScreen.tsx, SessionPanel.tsx, PreviewPane.tsx, CapabilityBadge.tsx, TerminalPane.tsx
fixtures/web-sql/                # detectable reference fixture; generic-recorder fixture additions
fixtures/web-generic/            # arbitrary web fixture: input, navigation, WebSocket, console error
```

## Task 1: Run-plan model, generic detection and persistence

**Files:**
- Create: `crates/launch/src/plan.rs`, `crates/launch/src/detect.rs`, `crates/launch/tests/{plan,detect}.rs`
- Create: `crates/store/src/migrations/0006_run_plans.sql`, `crates/store/src/run.rs`, `crates/store/tests/run_plan.rs`
- Modify: `crates/launch/Cargo.toml` (`serde`, `sha2`, `serde_json`, `serde_yaml`), `crates/launch/src/lib.rs`, `crates/store/src/lib.rs`, `crates/store/Cargo.toml` (if needed)

**Interfaces:**
- `RunPlan { schema_version: u32, title: String, source: PlanSource, preview: Option<PreviewSpec>, prep: Vec<PrepStep>, nodes: Vec<RunNode>, detected_fingerprint: Option<String>, confirmed_fingerprint: Option<String>, created_at_ms: i64, updated_at_ms: i64 }`; camelCase serde; `PlanSource { Manual, GenericLauncher, Compose }`, `NodeKind { App, Service, Database, Compose, Other }`, `Ownership { EngineOwned, PreExisting }`.
- `RunNode { id, label, kind, command: RunCommand, cwd, env: BTreeMap<String,String>, ports: Vec<PortSpec>, readiness: Vec<ReadinessCheck>, depends_on: Vec<String>, ownership, evidence: Vec<PlanEvidence> }`; `RunCommand { program, args }`; `PortSpec { name, preferred, env }`; `ReadinessCheck` as tagged enum `Tcp { port, timeout_ms } | Http { port, path, want_status, timeout_ms } | Log { pattern, timeout_ms } | Process { timeout_ms }`; `PlanEvidence { path, line: Option<u32>, summary }`; `PrepStep { label, command, cwd, env }`; `PreviewSpec { node_id, port, path }`.
- `validate_plan(&RunPlan) -> Result<(), PlanError>`: unique node ids, all dependencies existing, no cycles, non-empty commands, valid preview node/port, at least one node or one prep step; `plan_fingerprint(&RunPlan) -> String` (SHA-256 of canonical JSON of executable fields only).
- `DetectionInput { files: BTreeMap<String,String>, has_node_modules: bool, has_dist: bool, kiri_available: bool }`; `DetectionOutcome { fingerprint: String, candidates: Vec<RunPlan>, warnings: Vec<String> }`; `detect_run_plans(&DetectionInput) -> DetectionOutcome`.
- Store: `save_run_plan(project_root: &Path, plan_json: &str) -> Result<(), StoreError>`, `load_run_plan(project_root: &Path) -> Result<Option<String>, StoreError>`, `delete_run_plan(project_root: &Path) -> Result<(), StoreError>`. Migration 0006 creates `run_plans(project_root TEXT PRIMARY KEY, plan_json TEXT NOT NULL, updated_at_ms INTEGER NOT NULL)` and backs up v5 first through the existing migration mechanism.

**Tests (write first):**
- `plan_validation_rejects_cycles_unknown_dependencies_and_bad_preview`, `plan_fingerprint_changes_for_commands_ports_env_prep_but_not_title_or_timestamps`, `plan_round_trips_as_camel_case`.
- `detect_package_script_finds_web_sql_start_with_readme_port_evidence`: input from `fixtures/web-sql` (`package.json`, `package-lock.json`, `README.md`, `has_node_modules`/`has_dist` flags) yields an npm `run start` app node, preferred `PORT=8787`, HTTP readiness `/`, preview node, evidence naming `package.json` and `README.md`; no npm prep when node_modules is present, prep `npm ci`/`npm run build` when absent/flags allow.
- `detect_compose_makefile_and_readme_candidates_report_ambiguity_and_absence`: Compose candidate only with `kiri_available`; Makefile target candidate with target evidence; no candidate produces a warning and no fabricated command. README `docker compose up` is translated to Kiri; Docker is never proposed.
- `migration_six_backs_up_v5_and_round_trips_run_plans`: v5 fixture upgrade, save/load/delete, v5→v6 backup, idempotent save.
- `saved_edits_are_preserved_by_detection_fingerprint` (pure model/API helper): a saved plan differs from detection; the fingerprint comparison reports change without mutating the saved plan.

**Steps:** write tests → run focused tests red → implement model/validation/fingerprint → detection sources → migration/store → run tests green → `cargo fmt`/clippy on changed crates → commit `feat: model, detect and persist run plans`.

**Task 1 result (2026-12-19):** Implemented `RunPlan`/`RunNode`/ports/readiness/prep/evidence/source/ownership/timestamps, DAG validation (cycles, unknown dependencies, preview/readiness port checks, non-empty commands), executable-only SHA-256 confirmation fingerprint, generic detection for package scripts (all run-script candidates, evidence-based README/Dockerfile/framework ports, install/build prep), Compose/make/README candidates with Kiri/ambiguity warnings, migration 0006 with `run_plans` and round-trip/backup store APIs. Updated prior migration tests to simulate true pre-version databases (including version 6 cleanup and v6 backup paths). Launch plan/detect tests (7), store tests (migration/backup included) and clippy on the changed crates pass. Commit `feat: model, detect and persist run plans`.

## Task 2: Multi-node supervisor, readiness, logs, crash/restart and Compose ownership

**Files:**
- Modify: `crates/launch/src/supervisor.rs`, `crates/launch/src/session_record.rs`, `crates/launch/src/lib.rs`; add `crates/launch/tests/supervisor.rs`, `crates/launch/tests/compose_ownership.rs`
- Modify: `crates/launch/Cargo.toml` (`reqwest` blocking or equivalent HTTP probe, `serde_json`)

**Interfaces:**
- `SupervisedSession::start(plan: &RunPlan, project_root: &Path, session_id: &SessionId, data_dir: &Path, extra_env: BTreeMap<String,String>) -> Result<SupervisedSession, LaunchError>`; `stop(&mut self, grace: Duration) -> Result<(), LaunchError>`, `restart_node(&mut self, node_id: &str) -> Result<(), LaunchError>`, `refresh(&mut self) -> NodeSnapshot`, `logs(&self, node_id: &str) -> Vec<String>`.
- `NodeSnapshot { id, state: NodeState, pid, pgid, ports: BTreeMap<String,u16>, readiness, exit_code, error, restartable }`; `NodeState { Pending, Starting, Ready, Failed, Crashed, Stopped }`; `SupervisedSession` exposes `preview_target() -> Option<(u16, String)>`.
- Supervisor: resolve relative cwd against project root; allocate each `PortSpec` (preferred port if bindable on 127.0.0.1, otherwise an ephemeral free port) and inject `PortSpec.env`; run prep steps in order with logs and stop on first failure; start nodes only after dependencies are ready; readiness Tcp/Http/Log/Process with per-check timeout; process-group start via existing launch primitives; stdout/stderr captured into a bounded ring; detect exit/crash via refresh or a bounded monitor; stop dependents before dependencies; a failed node stops its dependents and never leaves independent nodes orphaned accidentally.
- Compose: a `NodeKind::Compose` node runs `kiri compose ...` (fake Kiri CLI in tests). Before start, query existing Compose project services and the complete service inventory; mark pre-existing services `PreExisting` and never stop them; stop only session-created services (`kiri compose stop <owned services>`). `kiri_available=false` yields an explicit capability/warning, never an automatic install. Compose uses its configured published ports; Engine never reports an alternative it did not apply.
- Every started node writes a crash-safe process record (session id, node id, pid, pgid, process start time, program, cwd); records are removed on clean stop. `cleanup_stale_sessions` verifies ownership and removes only verified records/groups.

**Tests:**
- `starts_dependencies_in_order_waits_for_readiness_and_injects_allocated_ports` (fake local TCP/HTTP servers).
- `preferred_port_conflict_chooses_alternative_and_one_process_group_per_node`.
- `prep_failure_aborts_start_and_nothing_remains_running`.
- `readiness_timeout_and_node_crash_surface_log_tail_and_stop_dependents`.
- `restart_node_restarts_exactly_one_node_without_duplicating_others`.
- `logs_are_bounded_and_stop_order_is_reverse_dependency`.
- `compose_pre_existing_services_are_not_stopped_and_owned_services_are` (fake `kiri` executable records argv/state; no Kiri daemon), extended in Task 7 with an unported owned service, fixed-port behavior and stop-after-restart ownership.
- `crash_records_are_verified_before_cleanup` (wrong pid/start time is skipped).

**Steps:** failing supervisor tests → implement port allocator/prep/order/readiness/log ring/stop/restart/ownership → fake Kiri tests → green → fmt/clippy → commit `feat: supervise multi-node plans and Compose ownership`.

**Task 2 result (2026-12-19):** Implemented `SupervisedSession` with topological start/stop order, prep-before-node execution with a 10-minute bound and log tails, preferred/ephemeral port allocation and env injection, TCP/HTTP/log/process readiness, reverse-dependency stop, dependency-transitive crash handling, per-node crash snapshots/exit codes and single-node restart, bounded logs, per-node crash-safe records (`node_id`) and cleanup verification, and Compose ownership: pre-existing services queried via `compose ps --services --status running` are marked `PreExisting`, only session-owned services are stopped with `compose stop`, and Compose query/stop commands are bounded to 30 seconds. The supervisor emits `Vec<NodeSnapshot>` snapshots (adding label/kind), exposes `service_ownership`, `prep_logs`, `preview_target`, `start_order` and a public `start_node_process`; `RunningProcess` now exposes `exit_code`/`pgid`. Tests: 9 supervisor tests (including TCP readiness and bounded logs), 1 fake-Kiri Compose ownership test, 4 plan, 3 detect and 9 existing launch tests pass; clippy passes. The supervisor tests use Node 24 as an offline fake TCP/HTTP server (the shipped product has no Node runtime requirement; Node is already a documented UI/fixture test prerequisite). Commit `feat: supervise multi-node plans and Compose ownership`.

## Task 3: Engine run-plan lifecycle, confirmation, session persistence and recovery

**Files:**
- Create: `crates/engine/src/run.rs`, `crates/store/src/migrations/0007_run_sessions.sql`; modify `crates/engine/src/engine.rs`, `crates/engine/src/lib.rs`, `crates/store/src/run.rs`, `crates/store/src/lib.rs`, `apps/desktop/src-tauri/src/commands.rs`, `apps/desktop/src-tauri/src/lib.rs`, `ui/src/api.ts`, `ui/src/types.ts`
- Add: `crates/engine/tests/run_plan.rs`, `crates/engine/tests/session_recovery.rs`, `crates/store/tests/run_session.rs`, `ui/src/api.test.ts` API cases

**Interfaces:**
- Engine: `run_plan_view(&self) -> Result<RunPlanView, EngineError>` where `RunPlanView { saved: Option<RunPlan>, detected: Option<DetectionOutcome>, changed: bool, confirmation_required: bool }`; `save_run_plan(&self, plan: RunPlan) -> Result<RunPlanView, EngineError>`; `confirm_run_plan(&self) -> Result<RunPlanView, EngineError>`; `start_plan(&self) -> Result<SessionInfo, EngineError>`; `stop_session()` stays; `restart_node(&self, node_id) -> Result<(), EngineError>`; `session_status()`; `capabilities()` (Task 6 fills details).
- `start_plan` requires a saved plan whose `confirmed_fingerprint` equals `plan_fingerprint`; otherwise `EngineError::RunPlanUnconfirmed`. Confirmation is invalidated by any edit to executable fields. A changed detection fingerprint is reported; the saved plan is not overwritten. The manual path (`start_manual`) saves a manual plan and starts it as the explicit user command; it also persists per project. The M0 `ManualStart` and manual e2e path remain.
- `SessionInfo` gains `state`, `plan_fingerprint`, `nodes: Vec<SessionNodeInfo>` (`id,label,kind,state,ports,readiness,pid,error`), `capabilities` (summary), retaining `sessionId/previewUrl/ingestUrl`. `SessionNodeInfo` is camelCase.
- Migration 0007 creates `run_sessions(session_id TEXT PRIMARY KEY, project_root TEXT, plan_json TEXT, state TEXT, started_at_ms INTEGER, finished_at_ms INTEGER, error TEXT)`; session summaries persisted at start/stop/crash recovery. Session process records use the supervisor records; a killed Engine's next start verifies ownership and reports/cleans interrupted sessions, never unrelated processes. Data-dir single-instance lock (`engine.lock`, OS advisory lock) rejects a second live Engine (`EngineError::AlreadyRunning`) and is released on drop; tests use different data dirs or drop before reopening.
- Tauri commands: `get_run_plan`, `save_run_plan`, `confirm_run_plan`, `start_plan`, `session_status`, `restart_node`, retaining existing `start_manual`/`stop_session`. IPC cores in `commands.rs` for round-trip tests.

**Tests:**
- `first_run_confirmation_is_required_and_edits_invalidate_it` (detected plan, start refused, confirm, edit command → refused again, confirm → starts).
- `changed_detection_requires_renewed_confirmation_and_saved_edits_win` (file change; view changed with a concrete diff; confirmation_required; Start refused until reconfirmed; saved edits kept).
- `manual_start_saves_and_reuses_a_confirmed_manual_plan` (M0 manual path + preview/ingest still).
- `plan_session_starts_dependencies_injects_session_env_and_stops_dependents` (two-node fixture; preview target).
- `session_history_round_trips_and_records_failure` (migration 0007).
- `single_instance_lock_rejects_a_second_live_engine_and_releases_on_drop`.
- `interrupted_multi_node_session_cleanup_only_removes_verified_owned_processes`.
- `tauri_run_plan_commands_require_project_and_round_trip_camel_case`.

**Steps:** failing engine/store/command tests → implement confirmation/plan/session APIs, session persistence, lock, recovery wiring → update M0 manual path → green → fmt/clippy → commit `feat: run projects from confirmed plans with recoverable sessions`.

**Task 3 result (2026-12-19):** Implemented `Engine::run_plan_view`, `save_run_plan`, `confirm_run_plan`, `start_plan`, `session_status`, `restart_node`, `capabilities`, and a manual path that saves a confirmed manual plan. Detection is read-only: it reads accounted manifest/lock/README/Compose/Makefile/Dockerfile files, checks `node_modules`/`dist` presence and Kiri on PATH without executing project or container commands. Confirmation is executable-field-fingerprint based; edits clear it, unchanged edits preserve it, detection changes are reported as a concrete executable/evidence diff and require renewed confirmation without overwriting saved edits, and `start_plan` refuses the old confirmation until the user reconfirms. The final review (below) tightened the earlier `changed` boolean-only behavior. Sessions run through `SupervisedSession`; `SessionInfo` now carries state, plan fingerprint, node snapshots, and capabilities, and the gateway preview target is updated to the supervisor's resolved port after ingest env injection. Migration 0007 plus Store APIs persist run-session summaries at start/stop; startup marks leftover running rows interrupted. A data-directory `engine.lock` advisory lock is acquired before Store/cleanup, rejects a second live Engine with `AlreadyRunning`, and releases on drop. Startup recovery cleans verified process groups and reports interrupted sessions; the supervised M0 manual path and fixture e2e remain. Important ownership refinement: stale cleanup verifies pid/pgid and process start time plus the inherited `ENGINE_SESSION_ID` environment marker instead of argv[0], because a shell legitimately execs its last command (`sh -c 'echo ready; sleep 60'` becomes `sleep`); the final review removed the mutable cwd from the match and made cleanup retain a live unverified record. The old M0 program-mismatch test corrupts the session id, so it still proves unrelated ownership is skipped. Tauri commands (`get_run_plan`, `save_run_plan`, `confirm_run_plan`, `start_plan`, `session_status`, `restart_node`), IPC cores and camelCase TS types/API are wired. Tests: 6 engine run-plan tests, 1 recovery test, 1 store run-session history/failure test, 1 migration-7 backup test, 1 Tauri run-plan round-trip test, 1 UI API test; M0 manual tests and fixture e2e updated and passing; full workspace tests pass (53 test binaries), clippy passes, UI 61 tests/lint/build pass. `SessionInfo.capabilities` is intentionally a summary; Task 6 fills the full capability readout. The preview URL remains the gateway origin; Task 4 handles target paths, methods and embedding. Commit `feat: run projects from confirmed plans with recoverable sessions`.

## Task 4: Preview proxy productization, security and embedded preview

**Files:**
- Modify: `crates/gateway/src/{lib.rs,proxy.rs,ingest.rs}`, `crates/engine/src/{run.rs,engine.rs}`, `crates/gateway/Cargo.toml` (`tokio-tungstenite` if not present), `crates/launch/src/plan.rs` (preview path validation), `apps/desktop/src-tauri/tauri.conf.json` (CSP/iframe policy), `ui/src/components/PreviewPane.tsx`, `ui/src/components/PreviewPane.test.tsx`, `ui/src/App.tsx`, `ui/src/App.test.tsx`, `ui/src/styles.css`; add gateway tests
- Add gateway tests covering all-method/WebSocket/security behavior.

**Interfaces:**
- Proxy forwards all HTTP methods (GET/HEAD/POST/PUT/PATCH/DELETE/OPTIONS) with request/response bodies and safe headers; forwards WebSocket upgrades bidirectionally (HMR/WS frames) to the upstream; preserves path/query; keeps `/_engine/*` reserved; does not modify application code. The proxy's recorder injection status is reported (`injected | missing_head | non_html | failed`) through a session/gateway status accessible by Engine (no new read API to pages).
- Host/Origin/CORS: preview and ingest servers reject non-loopback `Host` values (including rebinding hosts), reject cross-site `Origin` where applicable, set no permissive CORS headers, and keep session tokens required. Recorder ingest stays write-only. Tests cover DNS-rebinding-style Host and cross-origin POST.
- UI App pane shows an embedded preview iframe at the session preview URL when a web preview exists; toolbar Reload/Open externally, preview/injection status, and external-browser fallback when embedding is unavailable. The iframe has no Tauri IPC access; no project content is given engine credentials. Tauri CSP allows only the loopback preview frame/connect surface needed by the UI.
- External fallback and existing M0 `open_external` validation remain.

**Tests:**
- `preview_forwards_post_bodies_and_all_methods_and_preserves_headers`.
- `preview_forwards_websocket_frames_bidirectionally` (local WS upstream).
- `preview_rejects_non_loopback_host_and_cross_site_origin_and_denies_cors`.
- `preview_reports_recorder_injection_status_for_head_missing_head_and_non_html`.
- `preview_external_fallback_still_opens_only_the_loopback_session_origin`.
- `PreviewPane` renders iframe/toolbar/reload/external and fallback; App opens preview after start; UI tests.

**Steps:** failing gateway tests → all-method/WS forwarding → Host/Origin/CORS policy → injection status → engine session exposure → iframe UI/CSP → green → fmt/clippy/UI tests → commit `feat: embed the loopback preview with secure HMR forwarding`.

**Task 4 result (2026-12-19):** Productized the loopback preview proxy. It forwards GET/HEAD/POST/PUT/PATCH/DELETE/OPTIONS with request bodies (64 MiB cap), preserved path/query, cookies and Set-Cookie, strips engine tokens, and rewrites only gateway-internal Origin/Referer/Location values so the app sees same-origin semantics. WebSocket upgrades are inspected for Host/Origin, connected to the upstream before accepting, and bridged bidirectionally with axum/`tokio-tungstenite` 0.29 (including protocol relay) for HMR. Preview and ingest enforce exact loopback listener authorities (127.0.0.1 and localhost with the listener port), accept an Origin only when it is the preview origin, reject DNS-rebinding Hosts and cross-site Origins with 403, never add CORS headers, strip upstream `access-control-*`, and keep ingest/recorder endpoints token-protected and write-only. Recorder injection reports `injected | missing_head | non_html | failed` through a shared gateway/session status accessible via `GatewayHandle::recorder_injection()` and `SessionInfo.recorderInjection`; non-HTML status only updates for document/navigation requests so HMR/assets cannot hide a successful HTML injection. The plan preview path is now validated and surfaced as `SessionInfo.previewPath`: the iframe loads origin+path while external fallback still opens only the validated loopback session origin. The App pane embeds the iframe with a restricted sandbox, Reload/Open externally toolbar, recorder status, capability-based fallback, and the App polls `session_status` while a session is active. Tauri's CSP is restricted to bundled assets, `ipc:`/`http://ipc.localhost`, and loopback frame/connect; remote IPC access is not enabled, Tauri init scripts are main-frame-only, and the config is covered by a test. Tests: 16 gateway tests (all methods/bodies/cookies, WebSocket, Host/Origin/CORS/DNS rebinding, injection statuses, unreachable upstream), M0 external fallback validation retained, Tauri config test, 5-plan path-validation test, 6 PreviewPane tests and 8 App tests; full workspace passes (53 test binaries), clippy clean, 68 UI tests/lint/build pass, and the M0 fixture e2e still records evidence through the hardened gateway. Accepted limits documented for the M2 review: upstream HTTP still uses the M0 five-second total timeout and buffers response bodies (WebSocket/HMR is long-lived and unaffected); no SSE/streaming download forwarding yet. Tauri window launch itself is unavailable in this environment (no WebKitGTK); UI/config are covered by tests. Commit `feat: embed the loopback preview with secure HMR forwarding`.

## Task 5: Generic browser recorder and browser evidence

**Files:**
- Modify: `agents/browser/recorder.js`, `crates/evidence/src/{browser_event.rs,assembler.rs,normalize.rs}`, `crates/domain/src/evidence.rs`, `ui/src/types.ts`
- Add: `fixtures/web-generic/` with a page exercising text input, click, SPA navigation, a local WebSocket echo, a console error and an unload path; `fixtures/web-generic/README.md`; `fixtures/web-generic/e2e/recorder.mjs`; evidence unit tests; gateway/engine browser e2e.
- Modify M0 `fixtures/web-sql/e2e` only if the recorder contract changes.

**Interfaces:**
- Recorder event contract remains `action_started`, `action_ended` and `step` for backward compatibility. Add steps/events for: input sessions (focus/input/change/submit, one grouped Action label), navigation (pushState/popstate/full load), fetch/XHR (existing, richer attributes), WebSocket open/message/close, console.error/window error/unhandled rejection, and a pagehide/visibility-hidden/unload flush. Every recorder wrapper is try/catch-isolated and must never change return values/promises.
- Trace injection remains only same-origin, uses W3C `traceparent`, never leaks to cross-origin; WebSocket trace propagation is not required (no cross-origin leak). Source-map resolution reuses existing safe resolver for stack frames from console/input/navigation/WS where present.
- Evidence normalization maps the new browser event kinds to existing/new `StepKind` variants (`ui_event`, `http_client`, `web_socket`, `console`/`error`, `navigation` as chosen), with honest stage/name/attributes and source resolution. Action/story logic preserves M0 behavior for click/fetch/XHR. Out-of-order/duplicate events remain idempotent; unload flush must not lose/duplicate the final `action_ended`.
- Existing M0 click→fetch→OTLP→SQL story tests remain green; new Playwright/headless tests drive the generic fixture through the preview proxy and assert Actions/steps/source/provenance, including input grouping, WS, console error, navigation and unload flush. A malformed page/recorder error must not break the app or engine.

**Tests:**
- Evidence unit tests: parse/assign input group, navigation, WS open/message/close, console error, unload flush, trace header same-origin only, duplicate/out-of-order events, source resolution for console/WS frames.
- Recorder Playwright tests: `input_session_groups`, `spa_navigation_records_one_action`, `websocket_events_are_steps`, `console_error_is_a_step`, `pagehide_flushes_action_ended`, `traceparent_never_leaks_cross_origin`.
- Engine e2e: start generic fixture via plan preview, perform actions, `list_actions`/`get_story` show expected UI/network/WS/console steps with source links; malformed browser event rejected without engine failure.

**Steps:** failing evidence tests + fixture/e2e → recorder wrappers + flush → parser/assembler/normalizer + StepKind/UI labels → fixture Playwright → green → fmt/clippy/UI tests → commit `feat: capture generic browser actions through the preview`.

**Task 5 result (2026-12-19):** Extended the generic browser recorder and evidence pipeline. The recorder now starts grouped input sessions (focus/input/change/submit, one Action label, no values captured), SPA navigation steps (pushState/replaceState/popstate/hashchange plus a same-origin full-load Action in the new document), WebSocket open/message/close steps with sizes and close metadata, console.error, window errors and unhandled rejections, XHR metadata and trace injection, fetch/XHR same-origin-only `traceparent` (step attributes use `engine.trace.injected`, never the header value), and pagehide/visibility-hidden/beforeunload flushing with keepalive requests. Wrappers are try/catch isolated and preserve return values/promises; the engine token never reaches upstream requests. Evidence now accepts and stages `web_socket`, `navigation`, `console` and `error` steps alongside `ui_event`/`http.client`, and the assembler remembers an early `action_ended` so an out-of-order pagehide flush still closes the Action exactly once; step-before-action attachment remains. UI StepKind labels were added. The new `fixtures/web-generic` app (input/form, SPA details, local WebSocket echo, XHR, console/window/unhandled errors, cross-origin fetch, full leave/unload, Vite source maps to `web/src/main.ts`) is driven by `fixtures/web-generic/e2e/recorder.mjs`, which asserts the raw recorder contract, and by the Rust Engine e2e through a detected `npm run start` plan, the preview proxy, evidence store and source resolver. The Engine e2e verifies the grouped input Action and steps, navigation, WebSocket steps, console error + source, window/rejection/XHR/cross-origin Actions, full-load Action, pagehide completion, and malformed browser event rejection without Engine failure. The M0 fixture e2e remains green; its fetch attributes still contain no trace headers. Tests: 23 evidence tests (new parse/group/out-of-order/source-map cases), generic fixture Playwright assertions, the new Engine browser e2e, UI 68 tests/tsc/lint/build; full workspace passes (54 test binaries), clippy clean. The generic fixture dependency install/build and Playwright prerequisites were added to CI and the root README. Accepted implementation note: unload flushing uses `fetch(..., {keepalive:true})` with the existing token-header endpoint rather than `sendBeacon`, because the endpoint requires a session token header; both pagehide and beforeunload paths call the idempotent end/flush. Commit `feat: capture generic browser actions through the preview`.

## Task 6: Capability readout, terminal/process mode and plan/session UI

**Files:**
- Modify: `crates/engine/src/{run.rs,lib.rs}`, `crates/domain` capability DTO if needed, `apps/desktop/src-tauri/src/commands.rs`, `ui/src/{types.ts,api.ts,App.tsx}`, `ui/src/components/{RunPlanScreen,SessionPanel,PreviewPane,CapabilityBadge,TerminalPane}.tsx`; add component/App tests.
- Modify: `ui/README.md`; `crates/engine` tests for capabilities.

**Interfaces:**
- Capability DTO (`Capabilities`): reading/search state (index ready/coverage + model state summary), language servers summary, launch (`detected`/`manual`/`unavailable` + reason), preview (`available`, `recorder` injection status, `externalFallback`), OTLP (`available` if session tokens/ingest is up), runtime adapters (none in M2 with reason), correlation state, AI provider (`not configured` in M2). Computed from real state, updates after failures; no capability is claimed when setup failed.
- Plan/confirmation UI: shows detected candidates with evidence, saved plan, changed diff, editable node/prep fields, ports/env, dependencies, first-run confirmation, Start/Stop, and errors. Confirmation is explicit; edit invalidates it. Manual command form saves/reuses the manual plan. Browser fallback is visible.
- Session/terminal UI: per-node state/ports/readiness/errors, bounded log viewer (tail/live polling), crash/restart/stop actions, and a terminal/process pane for plans without preview (and a terminal tab for CLI commands in a running session). A command invoked in Engine's terminal runs with session env and is recorded/visible as a command/process Action through the evidence pipeline; no shell injection into Tauri commands.
- Startup/data-directory errors (e.g. AlreadyRunning) surface in the UI; external browser fallback remains available.

**Tests:**
- Engine capability tests: missing preview/recorder injection vs working, OTLP unavailable vs session, launch manual/detected, no adapters/AI claimed, failure reasons.
- UI: plan screen shows evidence/confirmation/diff; edit disables Start until confirm; session panel shows logs/restart/stop; capability badge reflects provided values; terminal pane and external fallback; App integration with mocked APIs.
- Command core tests for capability/plan/terminal commands; no secret env rendering.
- Manual/one-click start UI flows remain keyboard-accessible (M2 baseline; full keymap is M4/M5).

**Steps:** failing capability/UI tests → DTO/capability computation → plan/session/capability IPC → UI components/App → terminal command runner + Action/step → green → fmt/clippy/UI tests → commit `feat: expose run plans, capabilities and process logs in the UI`.

**Task 6 result (2026-12-19):** Implemented the complete capability DTO and Engine computation (reading/index coverage, search and model state, language-server summary, launch detected/manual/unavailable, preview, recorder injection, external fallback, OTLP/session, runtime adapters with reason, correlation, AI not configured), the plan editor and explicit confirmation gate (evidence, changed-detection notice, node/prep commands, cwd, env, ports and dependencies; editing disables Start until save + confirm), manual-plan reuse, session node/ports/readiness/error/log viewer, restart/stop, the Preview/Terminal tab pane, the terminal command runner with session env and Command/Process Action evidence, no-shell structured IPC, and a startup/data-directory error surface using Tauri-managed startup status even when Engine initialization fails. Tests: Engine capability and terminal suites (preview/recorder pending→injected, no-preview, OTLP/session, launch detected/manual, adapters/AI absent, terminal env/Action/Story, stop killing an in-flight terminal command), desktop command cores (capability, plan, logs, terminal; no secret env), UI component/App tests (82 total), and an API test for the new commands. Gate: fmt/clippy, workspace tests, 82 UI tests, lint 0 and build passed. Commit `feat: expose run plans, capabilities and process logs in the UI`.

## Task 7: End-to-end acceptance, documentation, gates and final review

**Files:**
- Add/modify: e2e tests (`crates/engine/tests/run_e2e.rs` or equivalent, generic fixture Playwright test), `fixtures/web-sql` run-plan e2e, `README.md`, `docs/superpowers/specs/2026-12-19-universal-engine-design.md` (M2 status/boundaries), `docs/research/2026-12-19-technology-review.md` (M2 implementation note), this plan, `ui/README.md`, new `crates/launch/README.md` and `fixtures/web-generic/README.md`.
- Record M2 status as pending review until the final review; do not claim 0.1 complete.

**Acceptance to prove:**
- The web-sql fixture is detected with evidence, confirmed once, started via `start_plan` with allocated `PORT`, its preview is embedded/usable, a click (and the generic fixture's input/WS/console/navigation) produces Actions/steps with expected source/provenance; the manual command path still works.
- Port conflict, missing command, prep failure, readiness timeout and node crash each surface an honest error/log tail, stop dependents and leave no orphan; node restart replaces only that node.
- Stop/close/kill-and-recover leaves no Engine-owned processes; external/Compose pre-existing services are untouched; second Engine is rejected.
- Host/Origin/CORS and preview-origin isolation tests pass; iframe cannot reach Tauri IPC; external fallback works.
- Capability readout reflects detected/manual launch, preview/recorder injection, OTLP/session and absent runtime adapters truthfully.
- Existing M0/M1/M1D gates remain green.

**Final gates:** workspace fmt/clippy/tests, UI tests/lint/build, fixture standalone e2e, new M2 headless/browser e2e, Tauri check; docs links/status; one fresh-context final whole-branch review; fix every Important; no second review.

**Task 7 result (2026-12-19):** Added the M2 acceptance path and documentation. The web-sql fixture is detected with `package.json` evidence, saved, confirmed once, started through `start_plan` with the preferred port held so the supervisor allocates an alternative, and driven through its full click Story; the M0 manual test remains green. Session stop cleans verified records including an in-flight Engine terminal command. The generic fixture covers input grouping, WS/XHR/console/window errors/navigation/unload and, after the final review, same-origin→cross-origin fetch/XHR redirect trace checks. Docs: M2 boundaries in the spec, M2 note in the research review, [launch README](../../../crates/launch/README.md), root/UI/fixture READMEs and this plan. A single fresh-context final review then found seven Important and eighteen Minor findings; all Important findings were fixed (I1 first-open/index refresh, I2 diff+renewed confirmation, I3 failure tails and prep logs, I4 Kiri Compose inventory/fixed-port/restart ownership, I5 terminal stop/timeout/failure reason, I6 cwd-independent verified cleanup with live-record retention, I7 origin-bound trace propagation) and the Minor findings were either fixed or accepted in the review record below. The user directed that Compose use Kiri instead of Docker; detection, commands, tests and documentation were updated. No second review was run. M2 is complete; M3–M5 remain.

## Final Review Gate

After Task 7, run one fresh-context whole-branch review of the complete M2 range against this plan and the spec, fix every Important finding before starting M3, and do not run a second review after fixes. Record reviewer, Important findings/fixes, acceptance/test results, accepted non-blocking limitations and the no-second-review confirmation here.

**Review result (complete, 2026-12-19):**

- **Reviewer:** fresh-context subagent `m2-review` (did not participate in implementation). **Range:** `215157a..06fcf79`, branch `build/engine-0.1`; worktree clean; reviewer made no repository changes. It inspected the complete M2 diff, spec/plan, launch/gateway/Engine/desktop/UI code, fixtures, docs and tests; it ran workspace/desktop/UI suites and reproduced the Important findings with temporary harnesses (first-open detection, tails, chdir cleanup, cross-origin redirect trace).
- **Important 1 — first-open/index detection stale in UI.** Fixed by refreshing the run-plan view on index state/revision changes and adding an App test where detection is empty while indexing and the candidate appears after Ready.
- **Important 2 — changed detection had no diff and did not renew confirmation.** Fixed with a concrete executable/evidence diff (`RunPlanView.diff`), a renewed-confirmation gate in view/start and an explicit `RunPlanChanged` refusal; confirmation records the acknowledged detection fingerprint. Engine and UI tests now assert refusal and re-confirmation.
- **Important 3 — failure tails lost and prep logs unavailable.** Fixed by including bounded tails in `PrepFailed`/`Readiness` display, exposing bounded prep logs in `SessionInfo.prep_logs` and the session panel, identifying missing commands, and testing Engine/UI failure text.
- **Important 4 — Compose ownership incomplete and lost on restart.** Fixed with `compose config --services` inventory, ownership of services without published ports, stop-before-restart, full service ownership map and fixed published compose ports. Per user direction, Compose now uses **Kiri** rather than Docker; detection translates README Docker Compose commands to Kiri and never proposes Docker. Fake-Kiri tests cover unported services, fixed ports, restart and stop.
- **Important 5 — terminal could not be stopped and had no timeout.** Fixed with Stop enabled during a pending terminal command, a run-generation guard, a 600 s Engine bound, `TerminalResult.error`, UI failure display and tests; the Engine stop test terminates an in-flight command.
- **Important 6 — cleanup deleted a live record when cwd changed.** Fixed by removing mutable cwd from ownership matching and retaining/reporting live unverified records; new test verifies a chdir process is terminated, and the wrong-start-time test still skips without killing.
- **Important 7 — traceparent leaked through same-origin→cross-origin redirects.** Fixed with origin-bound trace propagation: the recorder sends context only in a same-origin preview-proxy URL prefix; the proxy strips it, strips browser traceparent, adds `traceparent` only upstream, and preserves the prefix only for same-origin redirects. The recorder fixture plus gateway tests prove direct cross-origin and redirect cases for fetch and XHR; the M0 Story remains green.
- **Minor findings fixed/verified:** detection warnings displayed; missing-command tests; `TerminalResult.error`; launch README validation/evidence/env/port-reservation/cleanup claims; root README status/cap wording; per-record temporary session files with a concurrency test; README Kiri and trace documentation; raw trace headers stripped; failure tails shown in UI.
- **Accepted non-blocking minors/limitations:** interrupted-session recovery report is not yet surfaced through IPC/UI; a manual Start replaces the saved plan without a prompt; quoted arguments with spaces were not supported by the simple splitter at M2 (fixed in 0.1 M5 by `82b5329`, which added quote-aware argument editing in the plan editor, manual start and terminal); external-fallback capability is intent/liveness-based and a non-HTML manual plan can show a preview target before any page loads; strict HTML-meta CSP can block the recorder while the HTTP header case is reported; no `frame-ancestors` replacement for preview pages; naive byte-search HTML injection; WebSocket upstream connect has no separate timeout; preview response bodies are not separately capped (only requests, 64 MiB); Compose port probing is not a reservation; `RunNode.ownership` is not independently honored beyond Compose service ownership; SessionInfo.state stays `running` while active; interrupted-session rows/log summaries are not persisted beyond the session; some fallback/default ports have file-level rather than line-level evidence. Current limitations are recorded in the READMEs; 0.1 completion was not claimed at the M2 milestone.
- **Final re-verification after fixes:** `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (all suites, including M0 web-sql, generic browser including redirects, capability/prep/terminal, Kiri Compose, gateway trace/redirect, M1 search/LSP/index suites), `cargo check -p engine-desktop`, UI 86 tests, zero lint warnings/errors and UI build all passed after the fixes. The reviewer's Important findings were fixed; no second review was run, per the user's policy. M2 is closed and M3 may start.
