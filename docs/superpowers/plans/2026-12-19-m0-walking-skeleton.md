# M0 Walking Skeleton Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove Engine's evidence pipeline end to end with a real browser click, a real HTTP backend and a real SQL query, a source-linked Story with provenance, and a minimal Tauri shell — with no stack adapters.

**Architecture:** A Rust workspace contains a Tauri 2 shell and a headless engine facade. The engine opens a project into a Universal Code Model (UCM) seed, starts a manual single-node process, injects a browser recorder through a loopback preview proxy, ingests OTLP/HTTP JSON from the process, assembles Actions from propagated W3C trace context, and stores Steps for a Tauri UI. The owned `fixtures/web-sql` project is a single Node 24 service serving a Vite-built React app and a SQLite-backed API. This plan implements only M0 from the spec.

**Tech Stack:** Rust 2024, Tauri 2.13, Tokio, Axum, reqwest (rustls), rusqlite (bundled SQLite), tree-sitter/TypeScript/JavaScript grammars, SQLite WAL, TypeScript, React 19, Vite, Tailwind CSS v4, shadcn/ui on Base UI, Vitest, Playwright, Node 24 (`node:sqlite`).

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md)

## Global Constraints

- Rust 2024 edition; pin the current stable toolchain in `rust-toolchain.toml` at implementation start. No `unsafe` in project crates.
- Tauri 2.13 (current stable at the design revision); TypeScript UI; shadcn/ui with Base UI primitives (not Radix).
- Loopback only (127.0.0.1). OTLP ingest requires `Authorization: Bearer <session token>`; recorder events require `X-Engine-Token`. A read API is never exposed to project code.
- No telemetry, no remote services, no accounts. Tests and fixture use only local loopback servers.
- Engine never edits project source files. The fixture's build output may live in its own ignored `dist/`.
- M0 has no runtime/framework adapters and no framework names in core crates. Core must build and test with zero adapters.
- M0 scope limits: one active session; one manual process node; OTLP/HTTP JSON subset only; GET preview proxy only; no WebSocket/HMR; no embedded preview; no LSP/search/AI/adapters; UCM seed only (no navigation queries yet).
- IDs: Actions/Sessions are ULIDs; traces are 32 lowercase hex chars; spans are 16 lowercase hex chars. Times are Unix milliseconds. Engine↔UI JSON is camelCase; enum values are snake_case.
- Process stop sends SIGTERM to the process group, waits up to 5 s, then SIGKILL. The engine writes a session record and removes it on clean stop; stale records are verified against process start time/command before cleanup.
- Tests must be deterministic and offline. Commit after each task.

## Review Focus

These are the input classes most likely to break M0 while no task's happy-path test would catch them. Each has an owning test below.

1. Malformed/partial OTLP or browser JSON, and out-of-order or duplicate browser/OTLP events — never crash the engine or corrupt/duplicate stored Actions; pending Steps attach when the Action appears. (Tasks 6, 7.)
2. Abrupt engine death leaves owned project processes and stale session records — next engine start removes only verified owned processes, never unrelated ones. (Task 4.)
3. Source-map safety — only script URLs on the session's preview origin are fetched; source paths from maps cannot escape the project; ambiguous/missing maps produce `unknown`, not a guess. (Task 6.)
4. Preview-proxy HTML injection edge cases — uppercase/missing `<head>`, CSP/frame headers, non-HTML bodies, reserved `/_engine/*` paths, upstream failure, wrong/missing tokens. (Task 5.)
5. Source-read safety — `read_source` rejects absolute, `..`, and symlink escapes outside the project; non-UTF-8 bytes are shown lossily rather than crashing. (Task 8.)

## File Structure

```
Cargo.toml                                  # workspace members, lints, shared deps
rust-toolchain.toml                         # pinned stable toolchain
.gitignore
crates/
  domain/src/{lib.rs,ids.rs,evidence.rs}    # IDs + Action/Step/Story model (no I/O)
  store/src/{lib.rs,migrations/0001_initial.sql}
                                            # SQLite schema, actions/steps queries
  ucm/src/{lib.rs,graph.rs}                 # neutral graph types, origin/confidence
  languages/src/{lib.rs,detect.rs,grammar.rs}
                                            # language-provider contract; tree-sitter seed
  code/src/{lib.rs,inventory.rs,seed.rs}   # project file inventory + UCM seed
  launch/src/{lib.rs,supervisor.rs,session_record.rs}
                                            # process groups, logs, stale-session cleanup
  gateway/src/{lib.rs,proxy.rs,ingest.rs}
                                            # loopback ingest+preview servers, injection
  evidence/src/{lib.rs,normalize.rs,browser_event.rs,sourcemaps.rs,assembler.rs,story.rs}
                                            # OTLP/browser normalization, mapping, assembly
  engine/src/{lib.rs,engine.rs,pipeline.rs,error.rs}
                                            # public facade + evidence pipeline task
apps/
  desktop/src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,
                     src/{main.rs,commands.rs,lib.rs}}
                                            # Tauri shell and IPC commands
ui/                                          # Vite/React/TypeScript UI (Base UI/shadcn)
agents/browser/recorder.js                  # generic browser recorder (stub in Task 5, real in Task 10)
fixtures/web-sql/{package.json,package-lock.json,vite.config.ts,server.mjs,
                  web/{index.html,src/{main.tsx,App.tsx,styles.css}},
                  e2e/{click.mjs,standalone.mjs},README.md}
.github/workflows/ci.yml
README.md
```

Crate names: `engine-domain`, `engine-store`, `engine-ucm`, `engine-languages`, `engine-code`, `engine-launch`, `engine-gateway`, `engine-evidence`, `engine`, `engine-desktop`.

## Task 1: Workspace, toolchain, and domain model

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `.gitignore`
- Create: `crates/domain/Cargo.toml`, `crates/domain/src/lib.rs`, `crates/domain/src/ids.rs`, `crates/domain/src/evidence.rs`

**Interfaces (exact M0 contract):**

```rust
// ids.rs
pub struct ActionId(pub String);   // ULID; generate()/parse()
pub struct SessionId(pub String);  // ULID; generate()/parse()
pub struct TraceId(pub String);    // 32 lowercase hex chars; parse()
pub struct SpanId(pub String);     // 16 lowercase hex chars; parse()
pub struct IdError;

// evidence.rs — all structs serialize camelCase, enums snake_case
pub enum ActionKind { Ui, InboundRequest, Command, Background, Other }
pub enum ActionStatus { Running, Completed, Failed }
pub enum StepKind { UiEvent, HttpClient, HttpServer, Method, DbQuery, Process, Other }
pub enum Stage { Ui, Network, Backend, Data, External, Process, Unknown }
pub enum StepStatus { Unset, Ok, Error }
pub enum SourceResolution { Direct, Mapped, Inferred, Unknown }

pub struct SourceRef {
    pub path: String, pub start_line: u32, pub start_column: u32,
    pub end_line: Option<u32>, pub end_column: Option<u32>,
    pub symbol: Option<String>, pub language: Option<String>,
    pub resolution: SourceResolution, pub resolved_by: Option<String>,
    pub file_hash: Option<String>,
}
pub struct Frame {
    pub function: Option<String>, pub file: String,
    pub line: u32, pub column: u32, pub is_application: bool,
}
pub struct Action {
    pub id: ActionId, pub session_id: SessionId, pub kind: ActionKind,
    pub label: String, pub trigger: Option<String>,
    pub root_trace_ids: Vec<TraceId>,
    pub started_at_ms: i64, pub ended_at_ms: Option<i64>,
    pub duration_ms: Option<u64>, pub status: ActionStatus,
    pub source_refs: Vec<SourceRef>,
}
pub struct Step {
    pub id: SpanId, pub trace_id: TraceId, pub action_id: Option<ActionId>,
    pub parent_id: Option<SpanId>, pub kind: StepKind, pub stage: Stage,
    pub name: String, pub service: Option<String>, pub status: StepStatus,
    pub error: Option<String>, pub started_at_ms: i64, pub duration_ms: u64,
    pub attributes: serde_json::Value,
    pub source: Option<SourceRef>, pub source_resolution: SourceResolution,
    pub call_site: Option<SourceRef>, pub frames: Vec<Frame>,
}
pub struct Story { pub action: Action, pub steps: Vec<StoryStep> }
pub struct StoryStep { pub step: Step, pub title: String, pub depth: u32 }
```

- `ActionId::generate()` / `SessionId::generate()` use `ulid`; `parse` validates a ULID. `TraceId::parse`/`SpanId::parse` validate length and hex, normalize to lowercase. All IDs implement `Display`, `Clone`, `Debug`, `PartialEq`, `Eq`, `Hash`, `Serialize`, `Deserialize` (transparent strings) and `FromStr`.
- `SourceResolution` is also used on `SourceRef.resolution`. `Step.source_resolution` is the best available location resolution for the step.

**Steps:**

- [ ] Create the workspace, toolchain file, `.gitignore` (target, node_modules, dist, app-data), and the `engine-domain` crate with the public types above. Set workspace lints (`unsafe_code = "forbid"`).
- [ ] Write failing unit tests in `ids.rs`:
  ```rust
  #[test]
  fn ids_validate_and_normalize() {
      assert!(TraceId::parse("0123456789abcdef0123456789abcdef").is_ok());
      assert!(TraceId::parse("zz").is_err());
      assert_eq!(SpanId::parse("0123456789ABCDEF").unwrap().0, "0123456789abcdef");
      assert!(ActionId::generate().parse::<ActionId>().is_ok());
      assert!(SessionId::parse("not-a-ulid").is_err());
  }
  ```
- [ ] Add a focused serde test (`action_and_step_use_camel_case_and_snake_case`) asserting `sessionId`, `rootTraceIds`, `sourceResolution`, `"ui"`, `"http_client"`, `"mapped"` appear in JSON and a round-trip preserves the value. Run `cargo test -p engine-domain` and observe the failure before implementing.
- [ ] Implement the IDs and evidence types, derives, serde attributes, and display/parse impls. Run `cargo test -p engine-domain`; expect pass.
- [ ] Run `cargo fmt --all` and commit: `feat: add engine domain ids and evidence model`.

## Task 2: SQLite store

**Files:**
- Create: `crates/store/Cargo.toml`, `crates/store/src/lib.rs`, `crates/store/src/migrations/0001_initial.sql`
- Test: unit tests in `crates/store/src/lib.rs`

**Interfaces:**

```rust
pub struct Store { /* Mutex<rusqlite::Connection> */ }
impl Store {
    pub fn open(data_dir: &Path) -> Result<Self, StoreError>;
    pub fn insert_action(&self, action: &Action) -> Result<(), StoreError>;
    pub fn end_action(&self, action_id: &ActionId, ended_at_ms: i64, status: ActionStatus) -> Result<(), StoreError>;
    pub fn find_action_by_trace(&self, trace_id: &TraceId) -> Result<Option<ActionId>, StoreError>;
    pub fn insert_step(&self, step: &Step) -> Result<(), StoreError>;
    pub fn attach_steps_by_trace(&self, trace_id: &TraceId, action_id: &ActionId) -> Result<usize, StoreError>;
    pub fn update_step_end(&self, trace_id: &TraceId, span_id: &SpanId, ended_at_ms: i64, status: StepStatus) -> Result<(), StoreError>;
    pub fn list_actions(&self) -> Result<Vec<Action>, StoreError>;
    pub fn get_action(&self, action_id: &ActionId) -> Result<Option<Action>, StoreError>;
    pub fn steps_for_action(&self, action_id: &ActionId) -> Result<Vec<Step>, StoreError>;
}
```

Schema: `actions` (all Action fields; `trigger` column named `trigger_text`; JSON columns for `root_trace_ids`/`source_refs`), `action_traces(action_id, trace_id UNIQUE, PK(action_id, trace_id))`, `steps` (all Step fields; JSON columns for attributes/source/call_site/frames; PK(trace_id, span_id); index on action_id+started_at_ms). Store JSON uses serde. `Store::open` creates the directory, opens `engine.db`, sets WAL and foreign keys, applies migrations idempotently. All writes are serialized by the mutex. `insert_step` is idempotent: on duplicate key it fills a missing `action_id` and does not create a second row. `attach_steps_by_trace` only fills Steps whose `action_id IS NULL`.

**Steps:**

- [ ] Write failing tests (helpers create sample `Action`/`Step` with fixed IDs). Minimum tests:
  - `insert_action_persists_and_lists_newest_first`
  - `find_action_by_trace_uses_action_traces`
  - `steps_can_precede_action_and_attach_later`
  - `insert_step_is_idempotent_and_preserves_pending_attachment`
  - `end_action_and_update_step_end_set_duration_and_status`
  - `store_survives_reopen` (open the same temp dir twice, read back)
- [ ] Run `cargo test -p engine-store`; observe failure.
- [ ] Implement the migration and methods. For pending attachment, `insert_action` inserts its trace links in one transaction; `insert_step` inserts with optional action; `attach_steps_by_trace` updates only null action IDs and returns the affected row count.
- [ ] Re-run tests; then `cargo fmt --all`; commit: `feat: add sqlite store for actions and steps`.

## Task 3: Universal Code Model seed (language provider, grammar, project inventory)

**Files:**
- Create: `crates/ucm/Cargo.toml`, `crates/ucm/src/lib.rs`, `crates/ucm/src/graph.rs`
- Create: `crates/languages/Cargo.toml`, `crates/languages/src/lib.rs`, `crates/languages/src/detect.rs`, `crates/languages/src/grammar.rs`
- Create: `crates/code/Cargo.toml`, `crates/code/src/lib.rs`, `crates/code/src/inventory.rs`, `crates/code/src/seed.rs`

**Interfaces:**

```rust
// ucm
pub struct UcmNodeId(pub String);
pub enum UcmNodeKind { File, Module, Type, Function, Method, Field, DocSection, ConfigEntity, Other }
pub enum UcmEdgeKind { Contains, Defines, Imports, References, Calls, Other }
pub enum UcmOrigin { Grammar, Lsp, Text, Enrichment }
pub enum UcmConfidence { Resolved, Syntactic, Heuristic }
pub struct UcmNode {
    pub id: UcmNodeId, pub kind: UcmNodeKind, pub name: String,
    pub qualified_name: Option<String>, pub file: String,
    pub start_line: u32, pub start_column: u32, pub end_line: u32, pub end_column: u32,
    pub language: String, pub origin: UcmOrigin, pub confidence: UcmConfidence,
}
pub struct UcmEdge { pub from: UcmNodeId, pub to: UcmNodeId, pub kind: UcmEdgeKind,
                     pub origin: UcmOrigin, pub confidence: UcmConfidence }
pub struct UcmGraph { pub nodes: Vec<UcmNode>, pub edges: Vec<UcmEdge> }

// languages
pub struct SourceFile<'a> { pub relative_path: &'a str, pub language: &'a str, pub text: &'a str }
pub struct ProviderOutput { pub nodes: Vec<UcmNode>, pub edges: Vec<UcmEdge> }
pub trait LanguageProvider: Send + Sync {
    fn provider_id(&self) -> &'static str;
    fn supports(&self, file: &SourceFile<'_>) -> bool;
    fn extract(&self, file: &SourceFile<'_>) -> Result<ProviderOutput, ProviderError>;
}
pub fn detect_language(relative_path: &str) -> Option<&'static str>; // "tsx" | "typescript" | "javascript"
pub struct GrammarProvider;
impl GrammarProvider { pub fn new() -> Result<Self, ProviderError>; }

// code
pub struct ProjectFileInfo {
    pub relative_path: String, pub language: Option<String>,
    pub file_hash: String, pub size: u64, pub is_binary: bool,
}
pub struct ProjectFiles {
    pub root: PathBuf, pub files: Vec<ProjectFileInfo>, pub ucm: UcmGraph,
}
impl ProjectFiles {
    pub fn find_exact(&self, relative_path: &str) -> Option<&ProjectFileInfo>;
    pub fn match_source_path(&self, source_path: &str) -> Option<&ProjectFileInfo>;
}
pub fn load_project(root: &Path) -> Result<ProjectFiles, CodeError>;
```

- M0 grammar provider: tree-sitter typescript/tsx/javascript; extract top-level/class-linked function, method and class/type declarations with 1-based start points and syntactic confidence. Return no edges in M0; the core adds a File node and `Contains` edges for provider declaration nodes. SQL and other known text files are inventoried (text provider path), not structurally parsed.
- `ProjectFiles::find_exact` matches a normalized repository-relative path. `match_source_path` strips URL fragments/queries, percent-decodes, removes leading `/` and leading `../` segments, rejects any remaining `..`, then matches ProjectFileInfo paths that equal or end with `"/" + candidate`; only a unique match is returned. Inputs with no unique match return `None`.
- `load_project` uses the `ignore` crate to walk the root (respect VCS ignore; skip `.git`, `node_modules`, and engine data), UTF-8-lossy reads text, hashes it (SHA-256), builds file nodes (`File`, origin Text, confidence Syntactic), runs the grammar provider on supported files, and adds `Contains` edges from the file node to declaration nodes. Binary detection uses NUL bytes. A file read/parse failure is reported in a `CodeError` only when the whole scan cannot proceed; individual unsupported/binary files are skipped/catalogued in the file list.

**Steps:**

- [ ] Write failing tests in `languages`:
  - `detect_language_handles_ts_tsx_js_mjs`
  - `grammar_provider_extracts_functions_classes_and_methods` (TSX + JS snippets; assert node kinds/names and line numbers; assert origin Grammar/confidence Syntactic)
  - `grammar_provider_ignores_unsupported_language`
- [ ] Run them (failure), implement detection + grammar provider + queries; run again.
- [ ] Write failing `code` tests in a temp project with `web/src/App.tsx`, `server.mjs`, `schema.sql` and a binary file:
  - `load_project_returns_inventory_and_ucm_seed` (files include TSX/JS/SQL; UCM has File + Function nodes and `Contains` edges; binary is not parsed; UCM node IDs are deterministic across two loads)
  - `match_source_path_requires_a_unique_project_suffix` (unique `src/App.tsx` works; `../../etc/passwd`/ambiguous suffix returns `None`)
  - `file_hashes_are_sha256_and_repeatable`
- [ ] Run; implement inventory + seed orchestration; run. `cargo fmt --all`; commit: `feat: seed a universal code model from language providers`.
- [ ] Do not add UCM queries, LSP, storage of the graph, or search here — M1 owns them.

## Task 4: Process supervisor, session records, and orphan cleanup

**Files:**
- Create: `crates/launch/Cargo.toml`, `crates/launch/src/lib.rs`, `crates/launch/src/supervisor.rs`, `crates/launch/src/session_record.rs`

**Interfaces:**

```rust
pub struct ProcessSpec {
    pub program: String, pub args: Vec<String>, pub cwd: PathBuf,
    pub env: std::collections::BTreeMap<String, String>,
}
pub struct RunningProcess { /* pid, process group, reader threads, session record path */ }
impl RunningProcess {
    pub fn pid(&self) -> u32;
    pub fn logs(&self) -> Vec<String>;
    pub fn stop(&mut self, grace: std::time::Duration) -> Result<(), LaunchError>;
    pub fn is_running(&mut self) -> Result<bool, LaunchError>;
}
pub struct CleanupReport { pub removed: Vec<SessionId>, pub skipped: Vec<SessionId> }
pub fn start_process(spec: &ProcessSpec, session_id: &SessionId, data_dir: &Path) -> Result<RunningProcess, LaunchError>;
pub fn cleanup_stale_sessions(data_dir: &Path) -> CleanupReport;
```

- Start on Unix with a new process group. Spawn threads to drain stdout/stderr into a bounded in-memory log ring (last 200 lines) so a verbose child cannot block on a full pipe. `stop` sends SIGTERM to the process group, polls for exit up to `grace`, then sends SIGKILL, reaps the child, joins reader threads (bounded wait), and removes the session record. `stop` is idempotent.
- Session record path: `<data_dir>/sessions/<session_id>.json`, written immediately after spawn. Fields: session id, pid/pgid, process start time, program, cwd. On Unix pgid == pid. It is removed only after confirmed process termination.
- `cleanup_stale_sessions` reads records, resolves the PID via `sysinfo`, verifies its start time and program/cwd match the record, and only then sends SIGTERM→SIGKILL to the process group. Mismatch (e.g. PID reused) is skipped and reported; the record is removed either way. Cleanup must be safe when the process is already gone.
- This is Unix-only; a `compile_error!` or explicit unsupported error for non-Unix is acceptable for M0.

**Steps:**

- [ ] Write failing tests using `sh -c "..."` children and a temp data dir:
  - `start_writes_record_and_stop_removes_it` (record exists after start; `is_running`; after stop, record gone and `is_running` false)
  - `stop_is_idempotent`
  - `output_flood_does_not_block_stop` (write >1 MiB; stop within the grace period)
  - `stale_record_cleanup_kills_only_verified_owned_process`: spawn a `sleep 60` process in its own group, write a matching record, drop the handle without stopping, call cleanup; assert the process is gone and the record removed.
  - `stale_record_cleanup_skips_pid_mismatch`: write a record with a deliberately wrong start time/program; assert the unrelated process remains alive; clean it up at test end.
- [ ] Run; observe failure. Implement supervisor/session records using `nix` for process-group signals and `sysinfo` for process identity. Run; commit: `feat: supervise processes with reclaimable session records`.
- [ ] Do not add health checks, multi-node plans, Docker, or UI log streaming here.

## Task 5: Loopback gateway, preview proxy and OTLP JSON endpoint

**Files:**
- Create: `crates/gateway/Cargo.toml`, `crates/gateway/src/lib.rs`, `crates/gateway/src/proxy.rs`, `crates/gateway/src/ingest.rs`
- Create: `agents/browser/recorder.js` (stub in this task; replaced in Task 10). The gateway embeds it with `include_str!("../../../agents/browser/recorder.js")`.

**Interfaces:**

```rust
pub enum GatewayMessage {
    OtlpJson(serde_json::Value),
    BrowserEvent(serde_json::Value),
}
pub struct GatewayConfig {
    pub ingest_token: String,
    pub recorder_token: String,
    pub preview_target: String, // http://127.0.0.1:<port>, validated loopback
}
pub struct GatewayHandle {
    pub ingest_url: String,   // http://127.0.0.1:<port> (no trailing slash)
    pub preview_url: String,  // http://127.0.0.1:<port>/ (trailing slash)
}
impl GatewayHandle {
    pub async fn shutdown(self) -> Result<(), GatewayError>;
}
pub async fn start_gateway(config: GatewayConfig, tx: tokio::sync::mpsc::Sender<GatewayMessage>)
    -> Result<GatewayHandle, GatewayError>;
```

- Two loopback listeners on ephemeral ports: **ingest** (`POST /v1/traces` with `Authorization: Bearer <ingest_token>`; 200 JSON `{}` after valid JSON; 401 wrong/missing token; 400 malformed JSON) and **preview** (GET only for M0; all requests other than `/_engine/*` are proxied to `preview_target` preserving path/query and safe request headers, notably `traceparent`).
- Preview reserved routes: `GET /_engine/recorder.js` serves the embedded JS; `POST /_engine/events` requires `X-Engine-Token: <recorder_token>`, parses JSON, sends `GatewayMessage::BrowserEvent`, returns 204; wrong token 401; malformed JSON 400. A request to any other `/_engine/*` path returns 404 and is never proxied. Preview routes for `/api/*` are normal proxied app requests.
- HTML responses get, before the first case-insensitive `</head>` (or prepended when absent), exactly:
  `<script>window.__ENGINE_RECORDER__={"token":"<recorder_token>","events":"/_engine/events"};</script><script src="/_engine/recorder.js"></script>`
  Remove `X-Frame-Options`, `Content-Security-Policy`, `Content-Encoding` and `Content-Length` when re-encoding HTML and recalc length; strip hop-by-hop headers. Non-HTML GET responses are passed through.
- Upstream connect/timeout/cancel errors return 502 with a short text body; add a 5 s upstream timeout. Target must be `http://127.0.0.1:<port>` or `http://localhost:<port>`; reject otherwise.
- The stub recorder is a tiny valid JS file; its interface is only the `window.__ENGINE_RECORDER__` global. The real recorder replaces the same path in Task 10.

**Steps:**

- [ ] Write failing tests with a small axum/upstream test server:
  - `preview_injects_recorder_and_strips_frame_headers` (assert script tags, config token, no CSP/X-Frame-Options, body length valid; `traceparent` forwarded to upstream)
  - `preview_injects_for_uppercase_head_and_no_head`
  - `preview_serves_non_html_unchanged`
  - `preview_returns_502_when_upstream_is_unreachable` (use a closed port)
  - `preview_reserves_engine_paths` (app path under `/_engine/unknown` is 404, not proxied)
  - `browser_events_require_token_and_forward_json`
  - `otlp_requires_bearer_token_and_rejects_malformed_json`
  - `gateway_rejects_non_loopback_target`
- [ ] Run; observe failure. Implement with Axum/reqwest/tokio. Run; commit: `feat: add authenticated loopback gateway and preview proxy`.

## Task 6: Evidence normalization and source-map resolution

**Files:**
- Create: `crates/evidence/Cargo.toml`, `crates/evidence/src/lib.rs`, `normalize.rs`, `browser_event.rs`, `sourcemaps.rs`

**Interfaces:**

```rust
pub enum EvidenceError { /* serde, missing field, bad id, ... */ }

pub fn normalize_otlp_trace(value: &serde_json::Value, projects: &ProjectFiles)
    -> Result<Vec<Step>, EvidenceError>;

pub fn parse_browser_event(value: &serde_json::Value) -> Result<BrowserEvent, EvidenceError>;

#[derive(Clone, Debug)]
pub struct RawFrame { pub function: Option<String>, pub url: String, pub line: u32, pub column: u32 }
pub enum BrowserEvent {
    ActionStarted { trace_id: TraceId, root_span_id: SpanId, label: String,
                    trigger: Option<String>, timestamp_ms: i64, raw_frames: Vec<RawFrame> },
    Step { trace_id: TraceId, span_id: SpanId, parent_span_id: Option<SpanId>,
           kind: StepKind, name: String, started_at_ms: i64, duration_ms: u64,
           status: StepStatus, error: Option<String>, attributes: serde_json::Value,
           raw_frames: Vec<RawFrame> },
    ActionEnded { trace_id: TraceId, root_span_id: SpanId, timestamp_ms: i64, status: ActionStatus },
}
pub struct ResolvedStack { pub frames: Vec<Frame>, pub best_source: Option<SourceRef>, pub source_resolution: SourceResolution }
pub enum ResolvedBrowserEvent { /* same variants with ResolvedStack instead of raw_frames */ }
pub async fn resolve_browser_event(event: BrowserEvent, resolver: &SourceMapResolver) -> ResolvedBrowserEvent;

#[async_trait::async_trait]
pub trait ScriptFetcher: Send + Sync {
    async fn fetch(&self, url: &url::Url) -> Result<String, String>;
}
pub struct SourceMapResolver { /* preview_origin, projects, fetcher, cache */ }
impl SourceMapResolver {
    pub fn new(preview_origin: url::Url, projects: Arc<ProjectFiles>, fetcher: Arc<dyn ScriptFetcher>) -> Self;
    pub async fn resolve(&self, frames: &[RawFrame]) -> ResolvedStack;
}
```

- Browser protocol JSON is snake_case with `type` tags `action_started`, `step`, `action_ended`; IDs are validated; unknown types, bad IDs and missing required fields are `EvidenceError`s. The recorder (Task 10) must send exactly these shapes. `kind` is `http.client` in M0.
- OTLP JSON subset: resourceSpans → scopeSpans → spans. Require valid `traceId`/`spanId`; optional `parentSpanId`. Read `name`, `kind`, `startTimeUnixNano`, `endTimeUnixNano`, `attributes` (scalar string/int/bool/double values) and `status.code` (0 unset/1 ok/2 error). Convert nanos to milliseconds; `duration_ms = end_ms - start_ms` clamped ≥0; parent present only if non-empty. Service from resource attribute `service.name`. Span classification: attributes containing `db.system`/`db.statement` → DbQuery/Data; otherwise kind 2 → HttpServer/Backend; kind 3 → HttpClient/Network; otherwise Other/Unknown. Source from `code.filepath` + `code.lineno` when the file matches the project inventory (`ProjectFiles::match_source_path` or `find_exact`); `SourceResolution::Direct`, `resolved_by = "otlp"`, file hash from inventory. Missing/invalid source leaves `source=None`, resolution Unknown. Fill `action_id=None`; the assembler owns association.
- Source-map resolver: for each raw frame, parse URL; only consider frames whose origin equals `preview_origin` and whose path ends `.js` or `.mjs`. Never fetch other origins/other paths. Fetch script text through the injectable fetcher; locate inline data URLs or external `//# sourceMappingURL=` (resolve relative and verify the resulting map URL is on the preview origin); parse Source Map v3; map generated 1-based line/col to original (convert for the library); resolve the mapped source against `ProjectFiles::match_source_path`; if unique and inside project, produce a `Frame` with `is_application=true` and a `SourceRef` (`resolution: Mapped`, `resolved_by: "sourcemap"`, file hash). Ambiguous/unmatched/missing maps produce no application source and never a made-up path. Non-application frames may be kept with their raw file URL and `is_application=false`. `ResolvedStack.source_resolution` is Mapped when a best application source exists, else Unknown. Cache script/map content per URL for the resolver's lifetime. All fetch/parse failures degrade to Unknown, not errors that abort the pipeline.
- Do **not** add OTLP protobuf/gRPC, WebSocket browser transport or source-map fetching outside the preview origin.

**Steps:**

- [ ] Write failing tests:
  - `normalize_otlp_maps_server_db_spans_and_source` with a JSON fixture containing service name, server span, DB child and code attributes; assert kinds/stages/parent/durations/source/resolution/hash.
  - `normalize_otlp_rejects_bad_ids_and_missing_spans` (malformed shapes return Err; no panic).
  - `parse_browser_event_accepts_documented_shapes` and `rejects_unknown_type_or_bad_trace`.
  - `sourcemap_maps_app_frame_and_skips_other_origins` (fake fetcher records URLs; only preview-origin `.js` is requested).
  - `sourcemap_rejects_path_traversal_sources_and_ambiguous_suffixes`; `missing_or_broken_sourcemap_is_unknown`.
  - Inline and external map variants; verify 1-based output lines.
- [ ] Run; observe failures. Implement with the `sourcemap` crate (or equivalent current stable) and `url`/reqwest support; `FakeFetcher` in tests. Run; commit: `feat: normalize evidence and map browser source`.
- [ ] Implement `ReqwestFetcher` in `sourcemaps.rs` in this task (tests still use a fake); keep `ScriptFetcher` injectable. Task 8 constructs it.

## Task 7: Action assembly and deterministic story builder

**Files:**
- Create: `crates/evidence/src/assembler.rs`, `crates/evidence/src/story.rs`

**Interfaces:**

```rust
pub struct ActionAssembler { /* store, session_id */ }
impl ActionAssembler {
    pub fn new(store: Arc<Store>, session_id: SessionId) -> Self;
    pub fn handle_browser_event(&self, event: ResolvedBrowserEvent) -> Result<(), EvidenceError>;
    pub fn handle_otlp_steps(&self, steps: Vec<Step>) -> Result<(), EvidenceError>;
}
pub fn build_story(action: &Action, steps: &[Step]) -> Story;
```

- `ActionStarted`: if an Action already exists for the trace, do nothing (idempotent). Otherwise generate an Action id, store the Action (kind Ui, label/trigger, root trace, started, status Running, best source refs), link the trace, insert a root `UiEvent`/`Ui` Step with the `root_span_id` and its resolved stack, and attach any Steps already stored for that trace. The UI step's `source` is None; `call_site` is the best resolved source; `source_resolution` is the resolved stack's result.
- `Step`: resolve action ID via `find_action_by_trace`; insert the Step with that ID or None. The stage is Network for HttpClient, Ui for UiEvent; source/call_site/frames from the resolved stack.
- `ActionEnded`: end the Action if present (set status/end/duration) and update the root Step's end/duration/status with `update_step_end`; ignore unknown traces.
- `handle_otlp_steps`: for each Step find the Action by trace; set `action_id` when found; upsert into the store (pending Steps remain with null action if not found). Do not create Actions for unmatched OTLP traces in M0.
- `build_story`: take Steps for an Action; compute the tree from `parent_id` (a parent not in the set makes the Step a root), sort roots and siblings by `started_at_ms` then `id`, DFS to assign depth, and set `title = step.name.clone()`. `Story` keeps the Action and ordered `StoryStep`s. Missing parents must not abort.
- Tests must cover out-of-order and duplicate events, Action merging, late spans, and a UI step being attached when an OTLP step arrived first.

**Steps:**

- [ ] Write failing tests with a temp store and synthetic `ResolvedBrowserEvent`s (no network):
  - `action_start_and_end_produce_one_action_and_ui_step`
  - `step_before_action_is_attached_when_action_starts`
  - `duplicate_action_start_creates_one_action`
  - `later_otlp_span_attaches_to_existing_action`
  - `unknown_action_end_is_ignored`
  - `story_orders_tree_depth_and_handles_missing_parents`
- [ ] Implement the assembler/story builder; run tests; commit: `feat: assemble actions and build deterministic stories`.

## Task 8: Engine facade, pipeline wiring, and source reading

**Files:**
- Create: `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `engine.rs`, `pipeline.rs`, `error.rs`

**Interfaces:**

```rust
pub struct Engine { /* Arc inner: store, data dir, active project, active session */ }
impl Engine {
    pub fn new(data_dir: &Path) -> Result<Self, EngineError>; // opens store; cleans stale records
    pub async fn open_project(&self, root: &Path) -> Result<ProjectSummary, EngineError>;
    pub async fn start_manual(&self, request: ManualStart) -> Result<SessionInfo, EngineError>;
    pub async fn stop_session(&self) -> Result<(), EngineError>;
    pub fn actions(&self) -> Result<Vec<Action>, EngineError>;
    pub fn story(&self, action_id: &ActionId) -> Result<Option<Story>, EngineError>;
    pub async fn read_source(&self, relative_path: &str) -> Result<SourceContent, EngineError>;
}
pub struct ManualStart { pub program: String, pub args: Vec<String>, pub port: u16 }
pub struct SessionInfo { pub session_id: SessionId, pub preview_url: String, pub ingest_url: String }
pub struct ProjectSummary { pub root: String, pub files: usize, pub ucm_nodes: usize, pub ucm_edges: usize }
pub struct SourceContent { pub path: String, pub content: String }
```

- `Engine::new`: create data dir; `Store::open`; call `cleanup_stale_sessions` (log failures; do not block startup). `Engine` must be `Send + Sync + 'static` for Tauri state.
- `open_project`: reject if an active session exists; call `code::load_project`; store root/files/UCM; return summary. Project UCM seed is in memory in M0. One active project.
- `start_manual`: require an active project and port > 0; reject if a session is active. Generate session id and ingest/recorder tokens. Build preview target `http://127.0.0.1:<port>`, spawn gateway with an mpsc(256) channel; construct `SourceMapResolver` from the gateway's preview origin, the project files and `ReqwestFetcher`. Spawn the pipeline task that receives `GatewayMessage`: browser events are parsed, resolved through the resolver, then passed to `ActionAssembler`; OTLP JSON is normalized with the project files and passed to `handle_otlp_steps`. Log and continue on malformed input. Start the process with env `PORT`, `ENGINE_SESSION_ID`, `ENGINE_OTLP_ENDPOINT` (`<ingest_url>/v1/traces`) and `ENGINE_OTLP_TOKEN`. Return `SessionInfo`. On process-start failure, shut down gateway/pipeline and restore no-session state.
- `stop_session`: take the session; stop the process (grace 5 s), shut down the gateway, await the pipeline task with a timeout, clear state. Stop is idempotent. The evidence pipeline should finish processing already-delivered messages.
- Source reading: resolve the relative path under the project root; reject absolute paths, `..`, and canonicalized paths outside the root (including symlinks); read bytes and return `String::from_utf8_lossy` text. This implements Review Focus 5.
- `actions`/`story` read the store; `story` uses `build_story`; unknown Action → `Ok(None)`. `ActionId` parsing from the UI uses `ActionId::parse`.

**Steps:**

- [ ] Write failing tests:
  - `open_project_returns_summary_and_rejects_bad_roots` (temp project with a TSX file; summary counts; non-directory root rejected).
  - `read_source_rejects_traversal_absolute_and_symlink_escape` (create `secret.txt` outside root; symlink inside root to it; assert errors for `../secret.txt`, absolute path, symlink; then remove).
  - `read_source_replaces_invalid_utf8` (write bytes `[0xff, b'a']`; assert content contains replacement char and no panic).
  - `start_manual_requires_project_and_valid_port` (no project → error; port 0 → error).
  - `engine_new_cleans_stale_records` (a stale fixture record with a dead/matching PID from Task 4 is removed).
- [ ] Run; observe failure. Implement the engine and pipeline; run; commit: `feat: wire engine session pipeline and safe source reading`.
- [ ] Do not implement Tauri commands yet.

## Task 9: Owned fixture app and standalone browser test

**Files:**
- Create: `fixtures/web-sql/package.json`, `package-lock.json` (generated), `vite.config.ts`, `server.mjs`, `README.md`
- Create: `fixtures/web-sql/web/index.html`, `web/src/main.tsx`, `web/src/App.tsx`, `web/src/styles.css`
- Create: `fixtures/web-sql/e2e/click.mjs`, `e2e/standalone.mjs`

Fixture requirements:

- Node 24; one `npm` package. Dependencies: React, ReactDOM, Vite, `@vitejs/plugin-react`, TypeScript types and Playwright. `package.json` scripts: `build` (`vite build`), `start` (`node server.mjs`), `test:e2e` (`node e2e/standalone.mjs`).
- Vite: React plugin, root `web`, build output `dist`, **`build.sourcemap: true`**. `web/src/App.tsx` renders a `Load order` button and a `data-testid="order-total"` element; clicking calls `fetch('/api/orders/1')` and displays the returned total. Use function components so the UCM grammar seed has declarations.
- `server.mjs` (Node http):
  - Serves `dist` statically with correct content types, including source maps.
  - `GET /api/orders/1`: parses W3C `traceparent` from request headers, runs a real SQLite query (`node:sqlite`, in-memory table `orders` seeded with one row via inline SQL), returns JSON `{id,item,total}`.
  - Emits OTLP/HTTP JSON to `ENGINE_OTLP_ENDPOINT` with `Authorization: Bearer $ENGINE_OTLP_TOKEN` when both env vars exist. Creates a server span (kind 2, parent from traceparent, same trace id), a DB child span (attributes `db.system`, `db.statement`, `code.filepath`/`code.lineno` pointing at the SQL call), and `service.name = "fixture-web-sql"`. Spans include start/end Unix nanos and source attributes. If env vars are absent, skip export (standalone run). Never let export failure break the API response.
  - Serve source maps and assets over the preview proxy's GET path unchanged.
- `e2e/click.mjs`: takes one URL argument, launches Chromium with Playwright, navigates, clicks the button by role/name, waits for `order-total`, waits ≥1.2 s so the action idle timer can complete, prints `ok`, exits 0; nonzero on failure. `e2e/standalone.mjs` starts `server.mjs` on a free port, waits for `/`, then runs `click.mjs` against the direct URL and kills the server. Both scripts install no browsers (CI runs `playwright install chromium` beforehand).
- `.gitignore` the fixture's `node_modules` and `dist`.

**Steps:**

- [ ] Create the fixture and scripts. Write the standalone test first (it should fail before the server/page exists) and run `npm ci`/build/test; then implement the server/page until `npm run test:e2e` passes. Verify `dist/assets/*.map` exists.
- [ ] Commit fixture code, package-lock and README: `test: add the web-sql reference fixture`.
- [ ] Do not include any engine-specific adapter code or source-level instrumentation; the fixture only carries the minimal hand-written traceparent/OTLP logic.

## Task 10: Browser recorder and end-to-end fixture test

**Files:**
- Create/replace: `agents/browser/recorder.js`
- Create: `crates/engine/tests/fixture_e2e.rs`

Recorder requirements (plain JS, no build step):

- Read `window.__ENGINE_RECORDER__` (token, events URL). Use `crypto.getRandomValues` to generate 32-hex trace IDs and 16-hex span IDs. Use a saved original `fetch` for all event posts; never recurse or add trace headers to those posts.
- Capture click at document level in capture phase. Start an Action with an active-action guard: label `Click "<trimmed target text or aria-label>"`, trigger `tag#id`/text, trace ID, root span ID, current ms, and frames from `new Error().stack`. The frames parser must output only `{function, url, line, column}` (1-based) and tolerate missing/odd frames. Events must be sent with `X-Engine-Token`.
- Wrap `fetch`:
  - If an action is active, create a client span ID; capture the call stack **before** calling the original fetch; inject `traceparent: 00-<trace>-<client-span>-01` only when the request URL's origin equals `location.origin`; preserve the caller's headers; forward all arguments and return the original promise result unchanged.
  - Record one Step event per fetch with kind `http.client`, name `GET /api/orders/1`, start/duration ms, status ok/error, attributes including method, URL and response status; on exception set error. Do not expose trace headers in attributes.
  - Track in-flight fetches. End the Action after 700 ms with no in-flight fetches and no new activity; serialize ActionEnded once. If a click starts while an action is active, end the previous action first.
- Send events to the configured events URL. If event posting fails, swallow errors; the app must work unaffected. Do not instrument requests to `/_engine/*` or the app's own navigation (M0 scope).
- No framework-specific code, no eval of app internals, no source edits.

E2E test (`#[tokio::test(flavor = "multi_thread")]`; use a temp data dir; RAII/cleanup even on assertion failure):

- [ ] **Write this test first** and run it; it must fail because no recorder exists yet.
- [ ] Test flow:
  1. Assert `fixtures/web-sql/dist/index.html` and Playwright are present (helpful failure message pointing to the fixture README). Locate the fixture via `CARGO_MANIFEST_DIR`.
  2. `Engine::new(&data_dir)`; `open_project(fixture_root)`; assert summary `files > 0`, `ucm_nodes > 0`, and a UCM Function node for `App.tsx` exists (use code API or re-load project).
  3. Bind an ephemeral port, drop the listener, start `ManualStart { program: "node", args: vec!["server.mjs"], port }`; assert a preview URL. While the session is active, assert that a second `start_manual` and an `open_project` call fail with an active-session error.
  4. Poll `GET <preview_url>` until 200 (timeout ~10 s). Run `node e2e/click.mjs <preview_url>` from the fixture directory with inherited env; assert exit 0 and capture output.
  5. Poll `actions()`/`story()` for up to 15 s until one completed Action exists with a `Click ...` label. Assert exactly one action for the click. Assert kinds `UiEvent`, `HttpClient`, `HttpServer`, `DbQuery` are all present; check the chain via `parent_id`: UI root → fetch → server → DB. Assert all Steps have a valid source or explicit Unknown; assert the fetch Step has a mapped `call_site` whose path ends `web/src/App.tsx` (source_resolution Mapped); assert server/DB Steps have Direct source paths ending `server.mjs`; assert `source_resolution` values are present. Print the story steps on failure.
  6. Stop the session; assert no session record remains under `<data_dir>/sessions` and the engine reports no active session (e.g., starting is allowed again or a test-visible session state is empty).
- [ ] Implement the recorder; rerun the test until green. Since the gateway serves `recorder.js`, restart/rebuild picks up the new file.
- [ ] Commit: `feat: record browser actions and prove the fixture flow end-to-end`.
- [ ] If the source map mapping for `App.tsx` fails locally, inspect the emitted map paths and adjust the fixture's `sourcemap`/`base` config or the suffix matcher, not the test expectation. Do not loosen the path-safety tests.

## Task 11: UI frame (React/TypeScript, shadcn on Base UI)

**Files:**
- Create: `ui/package.json`, `ui/package-lock.json`, `ui/vite.config.ts`, `ui/tsconfig*.json`, `ui/index.html`, `ui/src/main.tsx`, `ui/src/App.tsx`, `ui/src/types.ts`, `ui/src/api.ts`, `ui/src/styles.css`
- Create presentational components: `ui/src/components/{StartForm.tsx,StoryPane.tsx,CodePane.tsx,PreviewPane.tsx}`
- Tests: `ui/src/components/{StoryPane.test.tsx,CodePane.test.tsx}`; config `ui/vitest.config.ts`, `ui/src/test/setup.ts`

- Initialize Vite + React + TypeScript; Tailwind v4; shadcn/ui with Base UI as default (`npx shadcn@latest init` and add Button/Input; do not switch to Radix). Use local-only assets; no remote fonts/icons in M0.
- `types.ts` mirrors Task 1's serialized shape: `Action`, `Step`, `SourceRef`, `Frame`, `Story`, `StoryStep` with camelCase fields and snake_case enums. `api.ts` wraps `invoke` calls: `open_project {path}`, `start_manual {request:{program,args,port}}`, `stop_session`, `list_actions`, `get_story {actionId}`, `read_source {path}`, `open_external {url}`.
- App state/behavior:
  - Inputs: project path; program (default `node`); args (default `server.mjs`; split whitespace in M0); port (default 8787). Buttons: Open project, Start, Stop. `start_manual` is disabled until a project is open and a session is not active; errors render inline. `open_project` summary shows file/UCM counts.
  - Poll `list_actions` every 500 ms while the app is mounted (use a mounted flag; no overlapping calls). Show actions newest-first; automatically select the newest action if none/removed. On selection, fetch `get_story` and render steps. Stop polling story fetches on unmount.
  - **Preview pane:** show the session's preview URL as selectable text and an "Open in browser" button calling `open_external`; M0 does not embed an iframe (M2). Show a clear hint if no session is running.
  - **Story pane:** action list with status, story steps with indentation by `depth`, step kind/stage, name/title, duration, and a provenance line like `observed · <source resolution>`; show `path:line` from `source` or `call_site` when present; click selects the step for the code pane. Show a clear empty state when no actions exist.
  - **Code pane:** on step selection, call `read_source(path)`; render line numbers, code, and highlight the selected line from `source ?? call_site` (1-based). Show Unknown/unavailable state if no location. Escape any HTML; render as text.
- Tests (write first, then implement): render `StoryPane` with a fake `Story` (four Steps, one Unknown source, one Mapped source); assert titles, indentation/labels, `observed · mapped`/`observed · unknown` text, and that clicking a step invokes the callback. Render `CodePane` and assert line numbers/highlight and no crash with invalid UTF-8 replacement text. Mock `invoke` only if a component imports `api.ts`; keep components presentational.
- Run `npm --prefix ui test -- --run` and `npm --prefix ui run build`; commit: `feat: add the minimal keyboard-ready story and code UI frame`.

## Task 12: Tauri shell and IPC commands

**Files:**
- Create: `apps/desktop/src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,src/main.rs,src/lib.rs,src/commands.rs}`

- Tauri 2.13 crate `engine-desktop`, depending on `engine`; assets `frontendDist: "../../../ui/dist"`; window title `Engine`; data dir via `app.path().app_data_dir()`; create/manage an `Engine`. Initialize in `setup` and surface initialization errors clearly.
- Commands (return errors as strings for M0):
  `open_project(path)`, `start_manual(request)`, `stop_session()`, `list_actions()`, `get_story(action_id)`, `read_source(path)`, `open_external(url)`.
  UI invocation names use Tauri's camelCase argument mapping (JS `actionId`); request/response bodies use the serde names from Task 1/8. `get_story` parses `ActionId`; `open_external` accepts only an `http://127.0.0.1:<port>` URL (the session preview) and opens it with the `open` crate; no arbitrary URL/command execution.
- On app exit/window close, call `stop_session` (blocking on the async method via Tauri's runtime is acceptable); the Task 4 session record remains the crash fallback.
- Verify: `npm --prefix ui run build`, then `cargo check -p engine-desktop`; run the app manually (a display is required) and exercise: open `fixtures/web-sql` (after its build), start with `node`/`server.mjs`/a free port, open preview in the browser, click Load order, observe the Action/Story and code pane, stop. Commit: `feat: add Tauri desktop shell and engine IPC commands`.
- No automatic updates, tray, embedded preview, packaging installers or final visual design are part of M0.

## Task 13: CI and developer documentation

**Files:**
- Create: `.github/workflows/ci.yml`, root `README.md`

- CI matrix: `ubuntu-latest` and `macos-latest`. Steps:
  - checkout; setup Node 24 (`actions/setup-node`) and Rust current stable (with cache); Linux: install Tauri prerequisites (`libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf`, Playwright deps) plus whatever `cargo`/Playwright require.
  - `npm ci --prefix ui`; `npm ci --prefix fixtures/web-sql`; `npm --prefix fixtures/web-sql run build`; `(cd fixtures/web-sql && npx playwright install chromium)` (add `--with-deps` on Linux only if needed; install system deps in the Linux step).
  - `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace`; `cargo check -p engine-desktop`.
  - `npm --prefix ui test -- --run`; `npm --prefix ui run build`; `npm --prefix fixtures/web-sql run test:e2e`.
  - No network during tests; build downloads are setup only.
- `README.md`: what M0 is, workspace layout, prerequisites (Rust stable, Node 24, Playwright Chromium, Tauri Linux deps), fixture build/test commands, `cargo test`, UI tests, how to run the Tauri app; link to the design spec and research review; explicitly state M0 is an internal walking skeleton and not the final product UI. Add a short troubleshooting section for missing source maps/Playwright browsers.
- Run the full suite locally where possible; note any platform you cannot verify (e.g. macOS) in the commit/README. Commit: `ci: add Linux/macOS CI and M0 developer docs`.

## Self-check before starting implementation

- Every Task's steps end with a failing test or an explicit verification command, then implementation and a passing run, then a commit.
- The five Review Focus classes each have an owning test in Task 4, 5, 6, 7, or 8.
- The plan stays within M0: no adapters, no search/LSP/AI, no embedded preview beyond the external-browser link, no OTLP protobuf/gRPC, no full UI design.
- The spec's UCM seed, Tauri frame, loopback security, evidence provenance and fixture/e2e acceptance are all covered.
