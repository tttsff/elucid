# M1B Index Lifecycle and Structure Navigation Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking. The user has selected native inline execution: implement every task in this session, commit after each task, and do not pause for task-by-task check-ins.

**Goal:** Persist the M1A UCM index, build it in the background with progress and cancellation and debounced incremental watcher refresh, and expose the Index report, provider status, and Code/Structure navigation in the Tauri UI.

**Architecture:** `engine-store` gains project records, settings and a transactionally replaced per-file/per-node/per-edge index snapshot. `engine-code` gains an observable/cancellable scan loop, an in-memory provider-extraction cache, and a debounced `notify` watcher. The Engine owns one active project and a guarded background index job; stale jobs cannot overwrite a newer index. Tauri IPC exposes status, report, controls and UCM navigation queries; the React UI polls status, opens an Index report, and adds Structure navigation to the Code pane. Search chunks/FTS5/embeddings and LSP remain M1D/M1C.

**Tech Stack:** Rust 2024, `engine-store`/rusqlite WAL, `notify` 9, `engine-code`/tree-sitter providers, Tauri 2, React 19/Vite/TypeScript/Tailwind/Base UI, Vitest. Rust 1.100.1, Node 24.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md), especially §5.2, §6.7, §9.3, §9.4, §11 and milestone M1. The M1A foundation is [the M1A plan](2026-12-19-m1a-code-understanding-foundation.md).

> **Execution status (2026-12-19):** Tasks 1-11 are complete and verified. The fresh-context whole-branch review is complete; all Important findings were fixed. M1C/M1D remain separate plans.

## Global Constraints

- Rust 2024; no `unsafe` in project crates. Tests are deterministic, offline and do not require a running project, display, network, model or language server.
- Engine data (including a data directory inside the project) is never source. Source files are never modified. Symlinks are not followed.
- Every regular file remains accounted exactly once; UCM facts keep provider/file-hash provenance, confidence and deterministic ordering. Name-resolved edges stay labeled heuristic; ambiguous/missing targets stay unresolved.
- The UI never performs parsing, hashing, database writes or embedding. Opening a project and every background job is cancellable and reports progress. The last good index remains available while a refresh runs or fails; a stale job never replaces a newer commitment.
- Index-derived data is rebuildable and separate from source. "Rebuild index" and "Delete index" are explicit and transactional. A delete must not be undone by an already-running job.
- Engine↔UI JSON is camelCase; enum values are snake_case. UCM node IDs and result ordering must remain deterministic across rebuilds and restarts.
- `engine-ucm`, `engine-languages` and `engine-code` contain no runtime/framework adapter code. LSP is M1C; chunks, FTS5, embeddings, hybrid/search UI and the search overlay are M1D. M1B does not implement the search overlay or syntax highlighting; it reuses the read-only code viewer.
- `notify` is the only new runtime dependency; it is used only by the `engine-code` watcher. No language servers or models are downloaded.
- Commit after each task. Run the affected tests, `cargo fmt --all -- --check` and clippy before commits; UI tasks also run `npm test -- --run`, `npm run lint` and `npm run build` from `ui/`.

## Review Focus

These are the failure modes the happy paths will not expose; each has an owning task.

1. Persistence integrity: project settings survive `ensure_project`; index replacement is atomic; a restart loads the last good snapshot; delete clears derived rows without deleting project settings; corrupt/missing rows do not silently produce a partial index.
2. Background concurrency: an old project, old settings or cancelled job must not update memory, status, or persisted index after a newer decision; Delete must wait for an in-flight commit and then stay deleted. The UI never waits for a scan.
3. Scan correctness under control: progress covers every file and stage; cancellation stops at safe points without returning partial facts; cache hits only when path/hash/language/provider versions match; changed, deleted and newly added files cannot reuse stale facts.
4. Watcher behavior: debounce coalesces bursts, read/access events do not trigger scans, Engine data and `.git` cannot cause self-trigger loops, ignored directories remain toggleable, and a project switch cannot let an old watcher drive the new project.
5. Navigation semantics: structure/file/symbol commands use the active UCM without fabricating missing nodes; results preserve provider/confidence labels and deterministic order; no project, no index, unknown file and unknown node produce explicit errors or empty states rather than stale cross-project data.

## File Structure

```
crates/
  languages/src/provider.rs       # owned, serializable ProviderInfo/ProviderCapabilities
  store/src/migrations/0002_project_index.sql
  store/src/lib.rs                # migration runner, project records/settings, index save/load/delete
  code/src/inventory.rs           # CodeError::Cancelled
  code/src/scan.rs                # ScanObserver/Progress/Cache, controllable + cached scanner
  code/src/watch.rs               # notify-backed debounced ProjectWatcher
  code/src/lib.rs                 # exports
  engine/src/index.rs             # IndexStatus/Report/ProviderStatus and guarded job runtime
  engine/src/engine.rs            # active project, background open, index controls/lifecycle
  engine/src/structure.rs         # StructureOverview and navigation wrappers
  engine/src/lib.rs               # public re-exports
  engine/src/error.rs             # navigation/index errors
  ucm/src/query.rs                # composed SymbolContext query
  ucm/src/lib.rs                  # query exports
apps/desktop/src-tauri/src/commands.rs # IPC commands
apps/desktop/src-tauri/src/lib.rs      # command registration and shutdown
ui/src/types.ts                   # API/JCS/UCM/index types
ui/src/api.ts                     # Tauri invocations
ui/src/App.tsx                    # status polling, index dialog, code/structure tabs
ui/src/components/IndexDialog.tsx # index status/report/provider UI
ui/src/components/StructurePane.tsx # project/file/symbol navigation
ui/src/components/CodePane.tsx    # Code/Structure tabs
ui/src/test/setup.ts              # test cleanup (unchanged unless needed)
ui/src/components/*.test.tsx      # component tests
README.md                         # M1B status and boundaries
```

## Task 1: Persistable provider metadata and project-index storage

**Files:**
- Modify: `crates/languages/src/provider.rs`, `grammar.rs`, `text.rs`, tests that construct `ProviderInfo`
- Create: `crates/store/src/migrations/0002_project_index.sql`
- Modify: `crates/store/src/lib.rs`, `crates/store/Cargo.toml`
- Modify: any callers/tests of `ProviderInfo` across the workspace

**Interfaces:**
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCapabilities {
    pub structure: bool, pub symbols: bool, pub references: bool,
    pub calls: bool, pub types: bool, pub docs: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub id: String,
    pub version: String,
    pub origin: engine_ucm::UcmOrigin,
    pub languages: Vec<String>,
    pub capabilities: ProviderCapabilities,
}
```
- Keep `ProviderInfo`'s meaning and provider IDs (`tree-sitter`, `text`). Owned strings are required for persistence and API serialization. Update provider constructors/tests; do not change pack behavior.

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRecord {
    pub root: String,
    pub name: String,
    pub include_excluded: bool,
    pub user_excluded: Vec<String>,
    pub indexed_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProjectIndex {
    pub project: ProjectRecord,
    pub index: engine_code::ProjectFiles,
}

impl Store {
    pub fn ensure_project(&self, root: &Path, name: &str) -> Result<ProjectRecord, StoreError>;
    pub fn project(&self, root: &Path) -> Result<Option<ProjectRecord>, StoreError>;
    pub fn set_include_excluded(&self, root: &Path, include_excluded: bool) -> Result<(), StoreError>;
    pub fn set_user_excluded(&self, root: &Path, user_excluded: &[String]) -> Result<(), StoreError>;
    pub fn save_project_index(&self, index: &engine_code::ProjectFiles, indexed_at_ms: i64) -> Result<(), StoreError>;
    pub fn load_project_index(&self, root: &Path) -> Result<Option<StoredProjectIndex>, StoreError>;
    pub fn delete_project_index(&self, root: &Path) -> Result<(), StoreError>;
}
```
- Add `StoreError::ProjectNotFound(String)`. `ensure_project` inserts defaults or updates only the display name/`updated_at_ms`; it must preserve settings and `indexed_at_ms`. `save_project_index` requires an existing project, updates `projects.indexed_at_ms`, and replaces all derived rows in one SQLite transaction. `delete_project_index` clears only derived rows and nulls `indexed_at_ms`; settings and the project row remain. `load_project_index` returns `None` when the project has no committed index.
- Migration 2 tables (foreign keys cascade from `projects.root`):
  - `projects(root TEXT PRIMARY KEY, name TEXT NOT NULL, include_excluded INTEGER NOT NULL DEFAULT 0, user_excluded TEXT NOT NULL DEFAULT '[]', created_at_ms INTEGER NOT NULL, updated_at_ms INTEGER NOT NULL, indexed_at_ms INTEGER)`
  - `project_index_files(project_root, path, payload, PRIMARY KEY(project_root,path))`
  - `project_index_nodes(project_root, id, payload, PRIMARY KEY(project_root,id))`
  - `project_index_edges(project_root, from_id, to_id, kind, payload, PRIMARY KEY(project_root,from_id,to_id,kind))`
  - `project_index_providers(project_root, id, payload, PRIMARY KEY(project_root,id))`
  - `project_index_errors(project_root, ordinal, payload, PRIMARY KEY(project_root,ordinal))`
  - Store each file/node/edge/provider/error as its JSON payload plus the key columns. Load in deterministic order (file path, insertion/rowid order for nodes/edges/providers, ordinal for errors) and reconstruct `ProjectFiles`.
- Refactor `Store::open` to apply numbered migrations idempotently from a `[(version, sql)]` table, preserving the existing v1 migration and applying v2 to existing v1 databases. Add `engine-code`, `engine-ucm` and `engine-languages` dependencies to the store crate (they are neutral index types; no adapter code enters the store).
- Do not add raw provider extraction cache persistence here.

**Steps:**
- [x] Write failing tests: v1→v2 migration; ensure-project preserves settings; round trip of a scanned UCM (nodes, edges, attributes/conflicts, providers, scan errors, file reasons/states, hashes/encodings); atomic replacement; settings update; index deletion preserving project/settings; reopen Store and load.
- [x] Update provider metadata to owned/serializable types and all constructors/tests.
- [x] Add migration and Store APIs; make save/delete transactional.
- [x] Run focused tests, full workspace compile/tests, fmt and clippy; commit: `feat: persist project index snapshots and settings`.

## Task 2: Observable, cancellable scanning

**Files:**
- Modify: `crates/code/src/scan.rs`, `crates/code/src/inventory.rs`, `crates/code/src/lib.rs`
- Update tests and callers

**Interfaces:**
```rust
pub enum ScanStage { Discovering, Extracting, Resolving }

pub struct ScanProgress {
    pub stage: ScanStage,
    pub completed: usize,
    pub total: usize,
}

pub trait ScanObserver: Send + Sync {
    fn progress(&self, progress: ScanProgress);
    fn cancelled(&self) -> bool { false }
}

impl CodeError {
    // new variant
    Cancelled,
}

pub fn scan_project_with_observer(
    root: &Path,
    policy: &ScanPolicy,
    observer: &dyn ScanObserver,
) -> Result<ProjectFiles, CodeError>;
```
- Keep `scan_project` behavior/results unchanged; it delegates through a private no-op observer. Report `Discovering` before file enumeration, `Extracting` with `total = number of enumerated files` and monotonic `completed` after each file, then `Resolving` before/after reference resolution. Check `cancelled()` before each file and before resolution; return `Err(CodeError::Cancelled)` without returning partial facts. `ScanStage`/`ScanProgress` serialize snake_case/camelCase like other API data.
- A future Task 3 adds a cache parameter; `scan_project_with_observer` will remain the convenient no-cache entry point.

**Steps:**
- [x] Write failing tests with a recording observer: stages and totals are monotonic, every file advances progress, final total matches accounted files; an observer that cancels before/at extraction yields `Cancelled` and no successful result; no project is treated as cancellation.
- [x] Implement the observer API and wire all exits through it.
- [x] Run tests, fmt, clippy; commit: `feat: report progress and cancel project scans`.

## Task 3: Incremental provider-extraction cache

**Files:**
- Modify: `crates/code/src/scan.rs`, `crates/code/src/lib.rs`
- Tests in the code crate with a counting provider via the private registry path

**Interfaces:**
```rust
#[derive(Default)]
pub struct ScanCache { /* private */ }

pub fn scan_project_cached(
    root: &Path,
    policy: &ScanPolicy,
    observer: &dyn ScanObserver,
    cache: &mut ScanCache,
) -> Result<ProjectFiles, CodeError>;
```
- Cache raw provider extraction results (`outputs`, failures, plus the facts needed to derive file state), keyed by project-relative path and validated by file content hash, detected provider language, and provider registry identity (provider id/version set). Unchanged content files skip `extract_all`; the directory is still enumerated and hashes validated so changes, deletions and additions are detected. The UCM is re-assembled and references re-resolved from all files after any change, preserving deterministic cross-file semantics. Removed/changed/non-content entries lose their cached extraction. Provider failures are cached only with a matching key.
- Keep all raw facts in memory only; this cache is not persisted. The final index snapshot survives restarts through Task 1, but the first job in a new process parses all files again. Task 4/6 use this cache for watcher-triggered rescans; explicit rebuild/settings/open start with a fresh cache.
- Reuse Task 2's observer/progress/cancel behavior on cache hits.

**Steps:**
- [x] Write failing tests with a counting grammar provider: first scan extracts once per file; identical rescan with the same cache does not call `extract`; changed content extracts again; deleted entries do not return stale facts; a provider version change invalidates; results with/without cache are identical (facts/order/hashes).
- [x] Refactor extraction into a cacheable unit without changing extracted facts; implement matching and invalidation; add tests for cancellation on a cache hit and preserved progress totals.
- [x] Run tests, fmt, clippy; commit: `feat: cache unchanged provider extractions during rescans`.

## Task 4: Background index job, status, report and persistence

**Files:**
- Create: `crates/engine/src/index.rs`
- Modify: `crates/engine/src/engine.rs`, `crates/engine/src/lib.rs`, `crates/engine/Cargo.toml` (add `engine-ucm`, `engine-languages`), existing engine and fixture tests
- Modify: `apps/desktop/src-tauri/src/commands.rs` tests only if the open-command expectations change

**Interfaces:**
```rust
pub enum IndexRunState { Idle, Running, Ready, Cancelled, Error }
pub enum IndexStage { Discovering, Extracting, Resolving, Persisting }

pub struct IndexStatus {
    pub root: Option<String>,
    pub state: IndexRunState,
    pub stage: Option<IndexStage>,
    pub completed: usize,
    pub total: usize,
    pub files: usize,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
    pub indexed_at_ms: Option<i64>,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    pub error: Option<String>,
    pub watcher_error: Option<String>,
    pub include_excluded: bool,
}

pub struct ProviderStatus {
    pub id: String,
    pub version: String,
    pub origin: engine_ucm::UcmOrigin,
    pub languages: Vec<String>,
    pub capabilities: engine_languages::ProviderCapabilities,
    pub nodes: usize,
    pub edges: usize,
}

pub struct IndexReport {
    pub root: String,
    pub indexed_at_ms: Option<i64>,
    pub include_excluded: bool,
    pub files: Vec<engine_code::ProjectFileInfo>,
    pub errors: Vec<engine_code::ScanError>,
    pub providers: Vec<ProviderStatus>,
    pub ucm_nodes: usize,
    pub ucm_edges: usize,
}

impl Engine {
    pub async fn open_project(&self, root: &Path) -> Result<ProjectSummary, EngineError>;
    pub fn index_status(&self) -> IndexStatus;
    pub async fn index_report(&self) -> Result<IndexReport, EngineError>;
    pub async fn cancel_index(&self) -> Result<(), EngineError>;
}
```
- All DTOs use camelCase fields and snake_case enum values. `IndexStatus` includes `watcher_error` now so Task 6 can populate it without an API change.
- The Engine's active project stores its root, the currently committed `Arc<ProjectFiles>`, include-excluded/user-exclusion settings and the commit's `indexed_at_ms`. A project with no committed index is still "open": it has an empty snapshot with the canonical root, so Start/read-source lifecycle remains usable and queries return empty rather than touching a different project.
- `open_project` validates/canonicalizes the root and checks for an active session as before. It then reads/creates the project record and loads any committed index **off the async thread**; only then does it switch the active project. Switching invalidates the previous job/watcher, replaces the snapshot/settings, and starts a background refresh. `open_project` returns a summary using the loaded snapshot counts (zero on a first open) and must not wait for scanning. An invalid root or a load/store error leaves the previous active project untouched.
- Each scan runs in `spawn_blocking` with the Task 2 observer and Task 3 cache. Progress updates status only for the current job token. A job captures a monotonically increasing job token and an active-project epoch; a stale token can neither update status, swap the committed snapshot, nor commit to the store. A commit lock serializes store saves and deletes. The job checks the token while holding that lock before saving; after a successful commit it swaps the active snapshot only if still current. Delete/index control later uses the same lock.
- On a successful job: status stage becomes `Persisting`, the index is saved transactionally with a finish timestamp, the active snapshot is replaced, and status becomes `Ready` with counts and `indexed_at_ms`. On scan/store error: keep the last good snapshot and status `Error` with a plain-language error; counts remain those of the last good snapshot. On cancel: invalidate the current token, clear queued work, set `Cancelled` immediately, and let stale work finish ignored; the last good snapshot stays. `cancel_index` is idempotent when no project/job exists.
- A watcher event later will queue a rerun only after a successful job; explicit starts will replace the current job. This task implements the single active job/token machinery needed by Tasks 5 and 6; do not yet add notify/rebuild/delete/settings APIs.
- `index_report` reads the active committed snapshot (empty report if none ready), computes provider fact counts from `provider.id` attributes, and returns file/scan error details. `index_status` returns the status snapshot; with no project it is `Idle` with no root. The report must never read another project's rows.
- Background failures are visible through status, not returned from `open_project` once a job has started. Store-load/validation errors remain open errors.

**Steps:**
- [x] Write failing tests for: first open returns background-count summary and reaches `Ready` with UCM/report; a second Engine instance loads the persisted snapshot before refresh and reaches `Ready`; scan/store errors preserve the last good report; a token-invalidated/stale job cannot replace a newer snapshot; cancel keeps the last good snapshot and reports `Cancelled`. Use a wait helper that polls status with a timeout; for deterministic cancellation coverage use a generated multi-file project and/or an internal controlled job seam, never sleeps as the sole pass condition.
- [x] Implement the index status/report types and guarded job runtime; update Engine state and `open_project`; update existing tests and fixture e2e to wait for the index when they depend on UCM facts.
- [x] Run engine/store/code tests, fmt, clippy; commit: `feat: index projects in the background with status and persistence`.

## Task 5: Rebuild, delete and include-excluded controls

**Files:**
- Modify: `crates/engine/src/index.rs`, `crates/engine/src/engine.rs`, `crates/engine/src/lib.rs`
- Tests in engine crate and store as needed

**Interfaces:**
```rust
impl Engine {
    pub async fn rebuild_index(&self) -> Result<(), EngineError>;
    pub async fn delete_index(&self) -> Result<(), EngineError>;
    pub async fn set_include_excluded(&self, include_excluded: bool) -> Result<(), EngineError>;
}
```
- `rebuild_index` requires an open project; it invalidates the current job, clears queued work, uses a fresh extraction cache, and starts a new background job. It preserves the active snapshot while running and eventually replaces it. It will (Task 6) ensure the watcher exists.
- `delete_index` invalidates/cancels the current job, clears queued work, serializes with the commit lock, deletes only derived rows, and replaces the active snapshot with an empty root snapshot. Status becomes `Idle`, counts zero, `indexed_at_ms` none; project/settings remain. A job already running before delete must not recreate rows after delete. If the project is not open, return `ProjectNotOpen`. It must be safe while a job is in flight. Task 6 will stop the watcher here and `rebuild_index` will restart it.
- `set_include_excluded` updates the persisted setting and active settings, then starts a fresh-cache background job with the new policy. It must not silently lose an existing user exclusion setting. On store failure, leave the active setting/job unchanged and return the error. The policy always retains the Engine-data excluded root.
- All controls report errors through `EngineError`; scan failures continue to be status `Error` (with prior snapshot preserved).

**Steps:**
- [x] Write failing tests: rebuild after editing a file updates the report; deleting clears report/store and persists across a new Engine while preserving settings; rebuild after delete repopulates; include-excluded changes the state of a vendor/ignored file, persists across restart, and starts a new job; a reindex after making the root unavailable reports `Error` while the previous report remains; a running job cannot commit after delete.
- [x] Implement the controls with the same token/commit-lock rules; ensure report/status use the active settings.
- [x] Run tests, fmt, clippy; commit: `feat: add index rebuild, deletion and exclusion controls`.

## Task 6: Debounced watcher refresh

**Files:**
- Create: `crates/code/src/watch.rs`
- Modify: `crates/code/src/lib.rs`, `crates/code/Cargo.toml` (`notify = "9"`)
- Modify: `crates/engine/src/index.rs`, `crates/engine/src/engine.rs` (watcher lifecycle/status)
- Tests in code and engine crates

**Interfaces:**
```rust
#[derive(Debug, Error)]
pub enum WatchError { /* watcher setup/watch failures */ }

pub struct ProjectWatcher { /* private */ }

impl ProjectWatcher {
    pub fn new(
        root: &Path,
        excluded_roots: &[PathBuf],
        debounce: Duration,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, WatchError>;
}
```
- Use `notify::recommended_watcher` with recursive watch on the project root and a debounce thread. Coalesce bursts until the quiet interval; invoke `on_change` once. Filter `EventKind::Access` and any path inside excluded roots or a `.git` component before counting an event. Drop stops the watcher and its debounce thread. The callback must not hold a strong Engine reference (the Engine stores the watcher, so a cycle would leak).
- The Engine starts a watcher on open and on rebuild when none is active. It records setup failure in `IndexStatus.watcher_error` while still allowing indexing/manual rebuild. The watcher captures the active project epoch and a `Weak` Engine reference; an event from a replaced watcher/epoch is ignored. An event while a job is running sets a pending `Watch` trigger; after a successful job the Engine starts a fresh-cache-reusing job for it. Cancel clears queued work; delete drops the watcher and leaves indexing idle until rebuild/reopen. An event during/after an error cancels pending retry behavior and starts a new job. The watcher must not see Engine's own data-directory writes as project changes (no feedback loop).
- Keep the debounce interval short (about 250 ms) and plan for tests with bounded wait loops. Do not add a new event bus; the UI continues to poll status.
- Task 6 updates `open_project` to start the watcher and `delete_index` to stop it; `rebuild_index`/`set_include_excluded` ensure it exists.

**Steps:**
- [x] Write failing tests: a burst of writes invokes one callback; reads/access events do not; excluded roots and `.git` are ignored; dropping the handle stops callbacks. Engine test: after Ready, editing a project file triggers a background refresh and the report reflects the new file; a data directory inside the project does not cause a self-trigger loop; delete stops automatic refresh; a project switch ignores an old watcher event.
- [x] Implement the watcher and wire lifecycle/pending triggers through the token/epoch rules.
- [x] Run tests (with bounded timeouts), fmt, clippy; commit: `feat: watch projects and refresh the index incrementally`.

## Task 7: Structure and symbol navigation APIs

**Files:**
- Modify: `crates/ucm/src/query.rs`, `crates/ucm/src/lib.rs`
- Create: `crates/engine/src/structure.rs`
- Modify: `crates/engine/src/engine.rs`, `crates/engine/src/error.rs`, `crates/engine/src/lib.rs`
- Add/verify `engine-ucm` dependency; tests in UCM and engine crates

**Interfaces:**
```rust
// engine-ucm
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SymbolContext {
    pub node: UcmNode,
    pub definitions: Vec<UcmNode>,
    pub references: Vec<RelatedNode>,
    pub callers: Vec<RelatedNode>,
    pub callees: Vec<RelatedNode>,
    pub imports: Vec<RelatedNode>,
    pub types: Vec<RelatedNode>,
    pub dependencies: Vec<RelatedNode>,
    pub dependents: Vec<RelatedNode>,
    pub impact: Vec<UcmNode>,
}

pub fn symbol_context(graph: &UcmGraph, target: &UcmNodeId) -> Option<SymbolContext>;
```
- Compose existing `find_definition`, `references`, `neighborhood`, `dependencies`, `dependents` and `impact`. Preserve their ordering and provider/confidence data; definitions include the target plus any same-name definitions ordered by the existing query rules. Missing target returns `None`, never an invented node.

```rust
// engine
pub struct StructureFile {
    pub path: String,
    pub language: Option<String>,
    pub state: engine_code::FileState,
    pub symbols: usize,
}

pub struct StructureOverview {
    pub root: String,
    pub architecture: Vec<engine_ucm::ArchitectureGroup>,
    pub files: Vec<StructureFile>,
    pub total_symbols: usize,
}

impl Engine {
    pub async fn structure_overview(&self) -> Result<StructureOverview, EngineError>;
    pub async fn file_outline(&self, path: &str) -> Result<Vec<engine_ucm::UcmNode>, EngineError>;
    pub async fn symbol_context(&self, node_id: &str) -> Result<engine_ucm::SymbolContext, EngineError>;
}
```
- `structure_overview`: use the active committed UCM. `architecture = engine_ucm::architecture`; file rows are accounted files with a semantic UCM file node (parsed/indexed-text and parse-error files with retained text facts), sorted by path. Each row's `symbols = outline` count; `total_symbols` is the sum. The active index may be empty while indexing; return an empty overview then.
- `file_outline`: require an open project; resolve only an accounted project path (same lookup rules as source reads, no path traversal), return `outline`; unknown file or unreadable/catalogued-only path -> `ProjectFileNotFound`. No rescan.
- `symbol_context`: require open project and use `symbol_context` query on the active UCM; unknown ID -> `UcmNodeNotFound`. No cross-project lookup.
- Add `EngineError::ProjectFileNotFound(String)` and `EngineError::UcmNodeNotFound(String)`. Re-export the UCM query/result types needed by Tauri commands.

**Steps:**
- [x] Write failing UCM test for `symbol_context` with callers/callees/references/imports/types, definitions, dependencies/dependents, impact and missing-target behavior. Add engine tests for overview architecture/files/outline, symbol context navigation, no-project/no-node/no-file errors, and empty active index behavior.
- [x] Implement the UCM query, engine wrappers and error variants.
- [x] Run tests, fmt, clippy; commit: `feat: expose UCM structure and symbol navigation`.

## Task 8: Tauri commands and TypeScript client

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands.rs`, `lib.rs`, `Cargo.toml` (add `time` to dev-dependency if needed)
- Modify: `ui/src/types.ts`, `ui/src/api.ts`
- Extend command tests

**Interfaces:**
- Register and expose:
  - `index_status() -> IndexStatus`
  - `index_report() -> IndexReport`
  - `rebuild_index() -> ()`
  - `cancel_index() -> ()`
  - `delete_index() -> ()`
  - `set_include_excluded(include_excluded: bool) -> ()`
  - `structure_overview() -> StructureOverview`
  - `file_outline(path: String) -> Vec<UcmNode>`
  - `symbol_context(node_id: String) -> SymbolContext`
- Use Rust argument names that Tauri maps to camelCase JS keys (`includeExcluded`, `nodeId`) like the existing `actionId` command. Thin core functions (`*_core`) remain unit-testable. No new process or server; all calls use the existing Tauri Engine state.
- TypeScript types mirror Engine JSON exactly for `IndexStatus`, `IndexReport`, `ProviderStatus`, `ProviderCapabilities`, `ProjectFileInfo`, `FileState`, `FileReason`, `FileReasonCode`, `ScanError`, `UcmNode`, `UcmNodeKind`, `UcmEdgeKind`, `UcmOrigin`, `UcmConfidence`, `RelatedNode`, `ArchitectureGroup`, `StructureOverview`, `StructureFile`, `SymbolContext`.
- API functions: `getIndexStatus`, `getIndexReport`, `rebuildIndex`, `cancelIndex`, `deleteIndex`, `setIncludeExcluded`, `getStructureOverview`, `getFileOutline`, `getSymbolContext`. Keep existing functions unchanged.
- Update command round-trip tests to wait for index and assert index status/report and structure calls. Add `tokio` time feature only if the test wait needs it.

**Steps:**
- [x] Write failing command-core tests for the new IPC operations (with a temp fixture and bounded status wait) and type/API compile failures.
- [x] Implement/register commands and TypeScript client; add return types and camelCase mapping.
- [x] Run desktop tests, UI build/tsc, fmt, clippy; commit: `feat: expose index and structure navigation over Tauri IPC`.

## Task 9: Index report and provider status UI

**Files:**
- Create: `ui/src/components/IndexDialog.tsx`
- Add: `ui/src/components/IndexDialog.test.tsx`
- Modify: `ui/src/App.tsx`, `ui/src/styles.css`
- Modify/add API usage tests as appropriate

**Interfaces:**
- `IndexDialog` is a Base UI dialog with a trigger button in the top bar:
  ```tsx
  type IndexDialogProps = {
    status: IndexStatus | null
    queryError?: string | null
    projectOpen: boolean
  }
  ```
  - Trigger label: "Index" when no project/idle, "Indexing" plus progress when running, "Index ready", "Index cancelled", "Index error" (accessible name/description; no color-only status).
  - It fetches `getIndexReport()` when opened and when `status.indexedAtMs`/state changes; shows loading/error/empty states. On actions it calls `rebuildIndex`, `cancelIndex`, `deleteIndex`, `setIncludeExcluded` and surfaces API errors. Parent polling supplies the new status; after actions the report refetches when status changes.
  - Report contents: counts by file state and reason code; provider cards showing provider id/version/origin/languages/capability flags and node/edge fact counts; scan diagnostics; every file row with path, language, state, reason detail, size/hash when present; a scrollable table.
  - Controls: Rebuild index, Cancel (only while running), Delete index with an explicit two-step confirmation, and an "Include ignored files" checkbox reflecting `status.includeExcluded`. While no project is open disable the trigger. Keep keyboard focus/Escape/close behavior of the dialog; use a visible close control.
- `App`:
  - Poll `getIndexStatus()` every existing `POLL_MS` while a project is open; store the latest status and a non-blocking poll error. Update `ProjectSummary` counts from the status so the existing project summary reflects the committed index.
  - Render `IndexDialog` in the top bar with `projectOpen`, status and poll error. On a new project reset previous status/report. Keep the M0 session/action/story behavior.
  - The current M0 badge becomes `0.1` (the app version), not a milestone label.
- Use existing CSS tokens/fonts; add dialog/backdrop/report/provider/table styles responsive to the pane and accessible focus. No search overlay, syntax highlighting or model controls in this task.

**Steps:**
- [x] Write failing Vitest/Testing Library tests: trigger labels for idle/running/ready/error/cancelled; opening loads report and shows counts, providers/languages/capabilities, diagnostics and files; rebuild/cancel/delete-confirm/include calls the correct API; close/escape restores trigger focus; empty/missing report error states.
- [x] Implement `IndexDialog`, App polling/integration and styles.
- [x] Run `npm test -- --run`, `npm run lint`, `npm run build`; commit: `feat: add the index report and provider status UI`.

## Task 10: Structure and Code navigation UI

**Files:**
- Create: `ui/src/components/StructurePane.tsx`, `ui/src/components/StructurePane.test.tsx`
- Modify: `ui/src/components/CodePane.tsx`, `ui/src/components/CodePane.test.tsx`
- Modify: `ui/src/App.tsx`, `ui/src/styles.css`

**Interfaces:**
- `StructurePane` is self-contained (calls the structure APIs) and receives:
  ```tsx
  type StructurePaneProps = {
    projectRoot: string | null
    indexRevision: number | null
    onOpenCode: (path: string, line: number | null) => void
  }
  ```
  - Loads overview when mounted/revision changes; keeps or resets selection when the file list changes. Selecting a file loads its outline. Selecting a symbol loads `symbol_context`. Show architecture groups, file list with language/state/symbol count, outline and a selected-symbol panel with provider/confidence labels and groups for definitions, references, callers, callees, imports/type references, dependencies, dependents and impact. Related entries can be selected to navigate further; an "Open source" action calls `onOpenCode`.
  - Handle loading, empty (no index/no symbols), API error and unknown node states. Do not fabricate labels for missing edges; use explicit "syntax"/"heuristic"/"resolved" and provider text.
  - No rescan; data comes from the active snapshot.
- `CodePane` becomes the Code/Structure container:
  ```tsx
  type CodeTab = 'code' | 'structure'
  type CodePaneProps = {
    source: SourceContent | null
    location: SourceRef | null
    loading?: boolean
    error?: string | null
    activeTab: CodeTab
    onTabChange: (tab: CodeTab) => void
    structure: React.ReactNode
  }
  ```
  - Accessible tablist with Code/Structure tabs (button roles, selected state, keyboard navigation). Code content retains line numbers/highlighting and loading/error/empty states. Structure renders the passed pane. The empty copy describes both Story source selections and Structure selections rather than only steps.
- `App`:
  - Add `codeTab`, a structure-selected code location, and integration: a step selection switches to Code and clears structure selection; opening source from Structure switches to Code and loads the file/line through the existing `read_source` path.
  - Pass `projectRoot`, the committed index revision (`status.indexedAtMs`) and `onOpenCode` to `StructurePane`, and render it as the Code pane's structure content.
  - Preserve existing Story selection/loading and Tauri behavior. When index refresh completes, the structure pane refreshes via revision.
- Do not add the M1D search overlay; no syntax highlighting requirement here.

**Steps:**
- [x] Write failing tests for Code/Structure tabs and keyboard switching, line/source states, structure overview/file/outline/context rendering, selection/navigation, provider/confidence labels, empty/error states and opening source.
- [x] Implement `StructurePane`, CodePane tabs and App integration/styles.
- [x] Run `npm test -- --run`, `npm run lint`, `npm run build`; commit: `feat: add structure navigation and Code/Structure tabs`.

## Task 11: Acceptance, documentation and final verification

**Files:**
- Create an engine M1B lifecycle acceptance test (e.g. `crates/engine/tests/index_lifecycle.rs`)
- Modify: `README.md`, this plan's execution status (and any affected note in the M1A plan/README)
- No new feature scope

**Acceptance:**
- A copied polyglot fixture opens without blocking, reaches a ready persisted index, yields an Index report with all accounted states, provider coverage and UCM structure; file/symbol navigation returns provider/confidence-labeled facts.
- A changed file triggers a debounced background refresh; changed, deleted and newly added files are reflected without reusing stale facts. Delete clears the index and stops automatic refresh until rebuild/reopen. Reopening a new Engine reads the committed snapshot before refreshing and reaches ready again.
- Existing M1A polyglot/library behavior and M0 session/evidence tests still pass. No adapters or LSP servers are required. No search/chunk/embedding functionality is implied.
- Replace the relevant M0/M1A README status/boundaries with M1B-complete wording; record current remaining M1C/M1D work, the in-memory extraction cache boundary, watcher behavior after delete, and the code-viewer/syntax-highlighting boundary. Keep the spec and prior plans consistent (do not rewrite history; add execution status).

**Steps:**
- [x] Write the failing lifecycle acceptance test; implement any missing integration only from this plan; make it pass with bounded waits.
- [x] Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`; from `ui/` run `npm test -- --run`, `npm run lint`, `npm run build`.
- [x] Update README/plan execution notes; commit: `test: verify index lifecycle and document M1B`.

## Execution Notes (2026-12-19)

- Tasks 1-11 are checked. The lifecycle acceptance test is `crates/engine/tests/index_lifecycle.rs`; the M1A polyglot test and M0 session/evidence tests remain green.
- Verified with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and from `ui/` with `npm test -- --run`, `npm run lint` and `npm run build` (39 UI tests).
- The README and design spec now record M0-M1B implementation status, M1C/M1D follow-up scope, the in-memory extraction-cache boundary, watcher shutdown after delete, one-active-snapshot persistence and the plain read-only code-viewer boundary.
- The fresh-context whole-branch review completed; findings and fixes are recorded in Final Review Refinements below.

## Final Review Gate

After all tasks, run a fresh-context whole-branch review of the M1B range against this plan and the spec, then fix every Important finding before starting M1C. Do not start M1C/D scope in M1B. Follow the established no-second-review-after-fixes rule.

**Review result (2026-12-19):** Completed by two fresh-context reviewers (backend/store/concurrency and UI/IPC/contract) over `d2deb14..045ffa7`. There were no Critical findings. All five Important findings were fixed before M1C:

- Engine lifecycle decisions now take the commit lock before state, so open, rebuild, include-excluded, delete and cancel cannot be overtaken by an older save. Tests cover include-excluded and project-switch decisions while an old job is paused before save, plus delete waiting for an in-flight commit.
- Committed index snapshots carry file/node/edge/provider/error counts, load in one read transaction, and validate counts plus node/file references. Migration 3 adds the metadata table and backfills existing v2 snapshots. Pending migrations take an online SQLite backup first. Tests cover missing rows, backfill, action preservation and the pre-migration backup.
- Sessions use `engine_evidence::ProjectFilesHandle`, updated on every successful commit and read by both the OTLP pipeline and source-map resolver. A test starts a session before the first commit and resolves OTLP sources after the index becomes ready.
- StructurePane reloads context when the active symbol is selected again, and focus is restored after programmatic Code/Structure switches and related-node navigation.
- Related-entry accessible names include node provider/confidence and edge kind/provenance; missing edges still add no edge label. The include checkbox remains optimistic until status catches up and reverts on failure. Unresolved Story steps retain their distinct unknown-location message.

The review's other test gaps and suggestions were addressed: JSON field-name contracts for index, structure and UCM DTOs; live-resolver and second-project reset tests; watcher pending-refresh and post-error recovery tests; watcher missing-root reporting at the library level; and the migration backup. The implementation adds `crates/evidence/src/project_handle.rs`, `crates/store/src/migrations/0003_project_index_meta.sql`, and the Rusqlite `backup` feature; no new external crates were added.

Remaining non-blocking notes: Engine-level injection of a watcher setup failure was not separately tested; watcher creation failure is tested at the library level and the status-mapping path was reviewed. Evidence that arrives before the first successful commit is not retroactively relinked; later evidence uses the latest committed snapshot. No second whole-branch review was run after these fixes, per the agreed rule.
