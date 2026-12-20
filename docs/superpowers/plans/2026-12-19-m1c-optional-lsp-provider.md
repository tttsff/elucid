# M1C Optional LSP Provider Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking. The user has selected native inline execution: implement every task in this session, commit after each task, and do not pause for task-by-task check-ins.

**Goal:** Add a user-enabled, workspace-scoped, read-only LSP provider that enriches the UCM with resolved symbols, definitions, references, call hierarchy, type definitions and hover documentation, with persistent settings, safe fallback and visible provider status.

**Architecture:** `engine-languages` gains a blocking LSP module (server catalog, command validation, language-server status, stdio JSON-RPC client, per-project manager) behind `lsp-types`. `engine-code` reads eligible sources through its existing secure file path and calls the manager from the blocking scan worker; the returned facts carry `lsp`/`resolved` provenance and merge into the UCM, replacing lower-confidence grammar facts while retaining the grammar facts in `ucm.conflicts`. The Engine owns per-project manager lifecycle and global language-server settings; Tauri and the Index dialog expose enable/command overrides and current status. A controlled Rust test server exercises the contract without a real language server.

**Tech Stack:** Rust 2024, `lsp-types` 0.97, `serde_json`, stdio JSON-RPC, SQLite migrations, Tauri 2, React 19/TypeScript/Vitest. Rust 1.100.1, Node 24.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md), especially §4.3, §9.1-§9.4, §9.8, §12.2-§12.3 and milestone M1. The M1A/M1B implementations are in [the M1A plan](2026-12-19-m1a-code-understanding-foundation.md) and [the M1B plan](2026-12-19-m1b-index-lifecycle-and-structure.md).

> **Execution status (2026-12-19):** Tasks 1-9 are complete, including the M1C acceptance/provider-contract tests and documentation. The final whole-branch review is complete, all Important findings are fixed and M1C is closed. M1D and M2-M5 remain separate plans.

## Global Constraints

- Rust 2024; no `unsafe` in project crates. Use the pinned Rust 1.100.1 toolchain and existing fmt/clippy gates.
- The engine must work exactly as before with LSP disabled, missing, crashing, timing out or removed. Grammar/text facts, file accounting, navigation and session evidence must remain available.
- LSP servers are user-installed tools. Never download, install, bundle or auto-start a server. Start only servers whose setting is explicitly enabled. A command found inside the project root, including through `PATH`, must never be executed. A user-configured explicit command may point outside the repository; unknown server ids and malformed command lines are rejected or reported as unavailable.
- The client uses only the read-only request subset listed in Task 4. It may send document synchronization notifications and lifecycle messages, but never requests that edit files, rename, format, execute commands or apply workspace edits. Server-to-client attempts to change the workspace are refused. No shell is involved; commands are argv arrays.
- Start servers lazily only when an enabled server has matching content files. Scope each process to the project with canonical cwd/root URI. Bound initialization, requests, shutdown, message size and query counts. Hard start/crash/protocol failures are not restarted automatically; a request timeout is retried on the next collection; an explicit Rebuild or settings change creates a fresh manager.
- LSP facts record `origin = lsp` and `confidence = resolved`, and carry provider id/version and file hash. Matched grammar facts remain in `ucm.conflicts`; unsupported or failed requests never become resolved facts. No language-server result may escape the project root or add a file not in the active inventory.
- Language-server settings are global SQLite rows added by migration 4. Existing migrations, the pre-migration online backup, and project indexes continue to work; no adapter, LSP or stack-specific branches are introduced into UCM, search or core code.
- Tests are deterministic, offline and need no display, running project, network or real language server. The controlled test server is test-only (`publish = false`), is built as a workspace member, and its binary is never part of the Tauri product.
- `engine-languages` adds `lsp-types = "0.97"` and reuses the workspace `url` crate. Do not add an async runtime, shell, downloader or language-specific parser to that crate. The test-server crate may use `serde_json` and Rust std.
- Keep the M1D search/chunk/embedding scope out of this plan. The UI stays keyboard-first and accessible; every new control has an accessible name and test.
- Update README, spec, language README and execution notes as tasks land; commit after each task and record the SDD ledger entry.

## Review Focus

These are the failure modes most likely to hurt a person using this software, and each is pinned by a test in the task that owns the code:

1. **Repository-supplied executable.** A project contains `bin/typescript-language-server`, that directory is on `PATH`, or the configured command points inside the project. Enabling/scanning must not execute the project binary; a later system binary with the same name may be used only if policy allows.
2. **Hostile or broken LSP server.** A server returns a `file://` URI outside the project, sends a huge/malformed frame, omits capabilities, crashes, or asks the client to apply an edit. The client must reject/ignore the dangerous input, skip unsupported methods, refuse edits, and leave grammar/text facts and indexing usable.
3. **UTF-16 versus byte positions.** LSP positions are zero-based line/UTF-16 character offsets; UCM columns are one-based byte columns. A symbol or reference after non-ASCII text must map in both directions without an off-by-one or invalid byte index.
4. **Crash, hang or timeout.** A server never answers or exits mid-scan. Indexing must finish within bounded time, report a visible reason, keep grammar/text facts, and not leave a running child or retry indefinitely.
5. **Lifecycle race.** Settings change, include toggle, rebuild, project switch or index delete happens while an LSP scan is in flight. The older job must not commit its LSP facts, and the old server must stop; the new job uses the newest settings and manager.

---

## File Structure

- `crates/languages/src/lsp/mod.rs` — exports the LSP subsystem.
- `crates/languages/src/lsp/settings.rs` — persisted `LspServerSetting`.
- `crates/languages/src/lsp/catalog.rs` — known server descriptors and lookups.
- `crates/languages/src/lsp/command.rs` — shell-free command-line parser and executable/path policy.
- `crates/languages/src/lsp/status.rs` — `LanguageServerState`/`LanguageServerStatus` DTOs and detection.
- `crates/languages/src/lsp/protocol.rs` — Content-Length JSON-RPC framing and message types.
- `crates/languages/src/lsp/client.rs` — process transport, handshake, read-only requests, timeout/shutdown.
- `crates/languages/src/lsp/manager.rs` — per-project enabled servers, sessions, status snapshot, query orchestration.
- `crates/languages/src/lsp/facts.rs` — LSP responses to UCM nodes/edges, identity matching, provenance.
- `crates/languages/tests/lsp_manager.rs` — manager tests using the controlled server.
- `crates/languages/tests/provider_contract.rs` — shared provenance/merge/fallback contract checks.
- `crates/lsp-test-server/` — test-only Rust LSP peer binary and its smoke test.
- `crates/code/src/lsp.rs` — safe source reads plus UCM provider merge for LSP contributions.
- `crates/code/src/scan.rs`, `crates/code/src/lib.rs` — expose `scan_project_cached_with_lsp`; keep existing scan entry points unchanged.
- `crates/code/tests/lsp_enrichment.rs` — grammar+LSP fixture and source-safety integration tests.
- `crates/store/src/migrations/0004_language_servers.sql` — global LSP settings table.
- `crates/store/src/lib.rs` — settings load/upsert methods and migration wiring.
- `crates/engine/src/engine.rs`, `error.rs`, `lib.rs` — manager lifecycle, `language_servers`/`set_language_server`, worker integration.
- `crates/engine/tests/lsp_lifecycle.rs` — engine acceptance and lifecycle tests.
- `apps/desktop/src-tauri/src/commands.rs`, `lib.rs` — two Tauri commands and command-handler registration.
- `ui/src/components/LanguageServersPanel.tsx` and its test — status/configuration panel rendered inside the Index dialog.
- `ui/src/components/IndexDialog.tsx`, `ui/src/types.ts`, `ui/src/api.ts`, `ui/src/styles.css` — panel integration, DTO mirrors and calls.
- `fixtures/lsp-provider/` — the controlled TypeScript fixture (`web/src/orders.ts`, `web/src/shipping.ts`, README).

---

## Test fixture and controlled LSP server

The fixture is source-only and is copied to a temp project by tests that need isolation. Its exact contents are:

`fixtures/lsp-provider/web/src/orders.ts`:

```ts
export interface Order {
  id: string
}

export function sendOrder(id: string): Order {
  return { id: id.trim() }
}
```

`fixtures/lsp-provider/web/src/shipping.ts`:

```ts
import { Order, sendOrder } from './orders'

export function shipOrder(id: string): Order {
  return sendOrder(id)
}
```

`fixtures/lsp-provider/README.md` explains that this fixture is read by the grammar provider and the controlled LSP peer; it is not a real language-server test.

The test-only workspace member `engine-lsp-test-server` provides a small JSON-RPC peer over stdio. Its binary name is `engine-lsp-test-server`. It has no product code and is not referenced by the Tauri app or UCM crates.

Supported arguments and modes:

- `--mode full` (default): advertise `documentSymbolProvider`, `workspaceSymbolProvider`, `definitionProvider`, `referencesProvider`, `typeDefinitionProvider`, `hoverProvider` and `callHierarchyProvider`, plus a server-info name/version.
- `--mode crash`: answer `initialize`, then exit before answering any later request.
- `--mode hang`: answer `initialize`, then never answer document-symbol requests (so a short test request timeout can be exercised).
- `--mode no-references`: do not advertise `referencesProvider`; answer a references request with a JSON-RPC method-not-found error.
- `--mode outside-definition`: make definition responses point at a file URI outside the passed project root.
- `--mode request-edit`: after initialization, send a `workspace/applyEdit` request to the client and record the client's response.
- `--log-methods <path>`: append every request/notification method received by the server, one per line.
- `--root-log <path>`: after `initialize`, write the received root URI, workspace folders and current directory.
- `--request-edit-log <path>`: for `request-edit`, write whether the client refused the edit request.

In full mode the peer scans open documents line-by-line for top-level `export interface NAME`, `export function NAME` and `export class NAME` declarations. It reports those as hierarchical document symbols and workspace symbols. It supports definitions, references, type definitions, hover and call hierarchy for this fixture using those declarations and identifier occurrence lines; it is a deterministic test peer, not a TypeScript parser. The tests assert the fixture-specific results (for example, `sendOrder` lives in `web/src/orders.ts`, is called from `shipOrder` in `web/src/shipping.ts`, and both return `Order`). The server must not print protocol noise to stdout; diagnostics go to stderr.

Cross-crate test helpers locate the peer from the test binary's directory:

```rust
fn test_server() -> PathBuf {
    let mut path = std::env::current_exe().unwrap();
    path.pop(); // deps
    path.pop(); // debug/release
    path.push(format!(
        "engine-lsp-test-server{}",
        std::env::consts::EXE_SUFFIX
    ));
    assert!(path.is_file(), "run cargo test --workspace or build the test server first");
    path
}
```

The test-server crate owns an integration test that runs its built binary with `--help`, ensuring the normal binary is built as part of `cargo test --workspace`. Test commands in Tasks 3-9 that spawn the peer must run `cargo build -p engine-lsp-test-server` first; the final workspace gate does the same before `cargo test --workspace`.

---

### Task 1: Persist optional language-server settings

**Files:**
- Create: `crates/languages/src/lsp/mod.rs`
- Create: `crates/languages/src/lsp/settings.rs`
- Modify: `crates/languages/src/lib.rs`
- Create: `crates/store/src/migrations/0004_language_servers.sql`
- Modify: `crates/store/src/lib.rs` (migration list, methods and tests)

**Interfaces:**
- Produces `LspServerSetting { server_id: String, enabled: bool, command: Option<String> }` with `Debug + Clone + PartialEq + Eq + Serialize + Deserialize` (`camelCase`).
- Produces `Store::lsp_server_settings() -> Result<Vec<LspServerSetting>, StoreError>` (sorted by `server_id`).
- Produces `Store::set_lsp_server_setting(&LspServerSetting) -> Result<(), StoreError>` (upsert).

- [x] **Step 1: Write the failing store tests.**

Add to the store test module a test that opens an empty store, observes no settings, upserts TypeScript enabled with `"typescript-language-server --stdio"` and Python disabled with no command, reopens the store, asserts sorted round-trip results, updates TypeScript to disabled with no command, and asserts the update persists. Add assertions to the existing migration/backup tests for schema version 4 and the `language_servers` table.

- [x] **Step 2: Run `cargo test -p engine-store`.**

Expected: the new tests fail because the setting type methods and migration 4 do not exist.

- [x] **Step 3: Implement the settings type, migration and store methods.**

Create the migration:

```sql
CREATE TABLE IF NOT EXISTS language_servers (
    server_id TEXT PRIMARY KEY NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    command TEXT,
    updated_at_ms INTEGER NOT NULL
);
```

Use `INSERT ... ON CONFLICT(server_id) DO UPDATE`, store `enabled` as 0/1, and return `command` as `Option<String>`. Keep the existing pending-migration backup behavior; update the migration tests to the new version.

- [x] **Step 4: Run `cargo test -p engine-store`.**

Expected: all store tests pass, including the updated v1 migration and backup tests.

- [x] **Step 5: Commit.**

```bash
git add crates/languages/src/lsp/settings.rs crates/languages/src/lsp/mod.rs crates/languages/src/lib.rs crates/store/src/lib.rs crates/store/src/migrations/0004_language_servers.sql
git commit -m "feat: persist optional language server settings"
```

---

### Task 2: Server catalog, command validation and provider status

**Files:**
- Create: `crates/languages/src/lsp/catalog.rs`
- Create: `crates/languages/src/lsp/command.rs`
- Create: `crates/languages/src/lsp/status.rs`
- Modify: `crates/languages/src/lsp/mod.rs`
- Tests: module tests in these files

**Interfaces:**
- Produces `LspServerDescriptor { id: &'static str, name: &'static str, languages: &'static [&'static str], default_command: &'static str }`, `catalog() -> &'static [LspServerDescriptor]` and `descriptor(id: &str) -> Option<&'static LspServerDescriptor>`.
- Catalog entries, in this order: `typescript` (`TypeScript language server`; `typescript`, `tsx`, `javascript`; `typescript-language-server --stdio`), `python` (`Python language server`; `python`; `pyright-langserver --stdio`), `java` (`Java language server`; `java`; `jdtls`), `rust` (`Rust language server`; `rust`; `rust-analyzer`), `go` (`Go language server`; `go`; `gopls`).
- Produces `parse_command_line(raw: &str) -> Result<Vec<String>, LspCommandError>`: whitespace separation, single/double quotes, backslash escaping, no shell expansion, no operators, reject empty or unterminated input.
- Produces `resolve_program(program: &str, project_root: Option<&Path>, path_env: Option<&OsStr>) -> Result<PathBuf, LspCommandError>`. A bare name resolves against the supplied `PATH` (defaulting to the process `PATH`); an absolute path is canonicalized; relative paths are rejected. Reject candidates inside the canonical project root; skip such candidates during a multi-entry `PATH` search and continue to a safe candidate.
- Produces `LanguageServerState { Disabled, Missing, Idle, Starting, Ready, Failed }` (`snake_case`) and `LanguageServerStatus { id, name, languages, enabled, default_command, configured_command, effective_command, executable: Option<String>, state, reason: Option<String>, capabilities: Option<ProviderCapabilities> }` (`camelCase`), with a serialization contract test.
- Produces `detect_language_servers(root: Option<&Path>, settings: &[LspServerSetting], path_env: Option<&OsStr>) -> Vec<LanguageServerStatus>`: no processes are spawned. Disabled entries report `Disabled`; enabled entries with no resolvable command report `Missing` with a reason; enabled detected entries report `Idle`.

- [x] **Step 1: Write failing unit tests** for catalog ids/ordering/languages/default commands, quoted command parsing and invalid quotes, PATH lookup using a temp bin directory, rejecting relative and project-local executables, skipping a project-local PATH candidate in favor of a safe one, and detection states. Use Unix executable modes for the temp files. Include a `LanguageServerStatus` serde field/enum contract test.

- [x] **Step 2: Run the focused language tests.**

Expected: tests fail because the catalog/parser/status module is missing.

- [x] **Step 3: Implement the catalog, parser, resolver and status DTO/detection.**

Do not call `Command` or spawn anything. Use `std::env::split_paths`, file metadata and, on Unix, permission bits. Return stable, actionable error text for missing/non-executable/repository commands.

- [x] **Step 4: Run `cargo test -p engine-languages`.**

Expected: focused tests and existing provider tests pass.

- [x] **Step 5: Commit.**

```bash
git add crates/languages/src/lsp/mod.rs crates/languages/src/lsp/catalog.rs crates/languages/src/lsp/command.rs crates/languages/src/lsp/status.rs
git commit -m "feat: discover and validate optional language servers"
```

---

### Task 3: Controlled test server and JSON-RPC process client

**Files:**
- Create: `crates/lsp-test-server/Cargo.toml`, `crates/lsp-test-server/src/main.rs`, `crates/lsp-test-server/tests/binary.rs`
- Modify: workspace `Cargo.toml` (add the test-server member)
- Modify: `crates/languages/Cargo.toml` (add `lsp-types = "0.97"` and `url = "2"`)
- Create: `crates/languages/src/lsp/protocol.rs`
- Create: `crates/languages/src/lsp/client.rs`
- Modify: `crates/languages/src/lsp/mod.rs`
- Create: `fixtures/lsp-provider/` fixture files
- Tests: module tests in `protocol.rs`/`client.rs`

**Interfaces:**
- `LspTimeouts { initialize: Duration, request: Duration, shutdown: Duration }` with defaults of 10 s, 5 s and 2 s.
- `LspLimits { max_message_bytes: usize, max_symbols: usize, max_queries: usize }` with defaults of 16 MiB, 2,000 symbols and 2,000 queries per server.
- `LspError` for spawn/IO/protocol/JSON-RPC/timeout/closed/unsupported-method failures.
- Internal `LspClient`:
  - `start(command: &[String], root: &Path, timeouts: LspTimeouts, max_message_bytes: usize) -> Result<Self, LspError>`
  - `initialize(&mut self) -> Result<lsp_types::InitializeResult, LspError>`
  - `request<R: lsp_types::request::Request>(&mut self, params: R::Params) -> Result<R::Result, LspError>`
  - `notify<N: lsp_types::notification::Notification>(&mut self, params: N::Params) -> Result<(), LspError>`
  - `shutdown(&mut self) -> Result<(), LspError>`
  - `Drop` performs a bounded kill if shutdown was not completed.
- The client rejects a request whose `R::METHOD` is not in the read-only allowlist, and refuses mutating server-to-client requests. The allowlist is exactly the Task 4 request list plus `initialize`/`shutdown`; notifications are `initialized`, `exit`, `textDocument/didOpen`, `textDocument/didChange`, `textDocument/didClose`.

- [x] **Step 1: Write failing protocol tests** for a valid Content-Length round-trip, case-insensitive/extra headers, malformed headers, an oversized announced message and a frame larger than the configured cap. Write failing client tests that start the test peer, initialize it, read server info/capabilities, verify the logged root URI/workspace folders/cwd, verify shutdown/exit, and exercise `crash` and `hang` modes with short timeouts. Also verify that a `Rename` request is rejected locally and never appears in the server method log, that malformed/oversized frames surface as protocol errors, and that the `request-edit` peer sees the client refuse its workspace edit.

- [x] **Step 2: Run the focused tests.**

Expected: tests fail because the test server and client do not exist.

- [x] **Step 3: Implement the test server and framing.**

Implement Content-Length framing with a bounded body size, a stdin reader and stdout writer, JSON-RPC envelopes and the modes/logging described above. In the test-server crate's integration test, run the built binary with `--help` to force building the normal binary. Keep stdout protocol-only.

- [x] **Step 4: Implement `LspClient` with child process, reader/stderr threads and routing.**

Use `std::process::Command` with piped stdio and `cwd(root)`. Route responses by id, handle notifications, answer server requests (refuse `workspace/applyEdit` and other mutating requests), apply per-request timeouts, and kill/wait the child on timeout or failure. No shell. Initialize with only read-only client capabilities: workspace folders, hierarchical document symbols, hover markdown/plaintext, no apply-edit capability, no dynamic registration.

- [x] **Step 5: Run `cargo build -p engine-lsp-test-server` and `cargo test -p engine-languages --lib`.**

Expected: protocol/client tests pass; existing language tests remain green.

- [x] **Step 6: Commit.**

```bash
git add Cargo.toml crates/lsp-test-server crates/languages/Cargo.toml crates/languages/src/lsp crates/languages/src/lib.rs fixtures/lsp-provider
git commit -m "feat: add controlled LSP peer and stdio JSON-RPC client"
```

---

### Task 4: Read-only operations, positions, URIs and capability filtering

**Files:**
- Modify: `crates/languages/src/lsp/client.rs`
- Create: `crates/languages/src/lsp/position.rs`, `crates/languages/src/lsp/uri.rs`
- Modify: `crates/languages/src/lsp/mod.rs`
- Modify: `crates/lsp-test-server/src/main.rs` (full-mode query behavior)
- Tests: module tests in `client.rs`, `position.rs` and `uri.rs`

**Interfaces:**
- Client methods returning the typed `lsp_types` results: `document_symbols`, `workspace_symbols`, `definition`, `references`, `type_definition`, `hover`, `prepare_call_hierarchy`, `incoming_calls`, `outgoing_calls`. They send only the allowed methods and set `includeDeclaration = false` for references.
- `LspCapabilities { document_symbols, workspace_symbols, references, call_hierarchy, type_definition, hover }` parsed from `ServerCapabilities` (treat `Option<OneOf<bool, Options>>` and object capabilities as support when present and not false).
- `ucm_position_to_lsp(text, line, column)`, `lsp_position_to_ucm(text, position)` and range equivalents; one-based UCM lines/byte columns, zero-based LSP lines/UTF-16 character positions. Invalid/out-of-range positions return an error.
- `file_uri(root, relative_path)` and `relative_from_uri(root, uri)` for canonical project files; any URI outside the root or with a non-file scheme maps to `None`.

- [x] **Step 1: Write failing tests** for the fixture queries (`Orders`/`sendOrder`/`shipOrder`, definitions, references, type definitions, hover and both call-hierarchy directions), for the test peer's `no-references` capability (parser reports false and the client/manager does not issue the method), and for Unicode position conversion. Test URIs with spaces/percent encoding, an outside-root URI, a non-file URI, and a malformed URI. A file under the root maps to a relative path; the manager, not the URI helper, filters to the active inventory. Test malformed capability shapes and that server-request edit attempts are refused.

- [x] **Step 2: Run the focused tests.**

Expected: typed methods/helpers are missing or the peer returns incomplete results.

- [x] **Step 3: Implement position/URI conversion, capability helpers and typed client methods.**

Compute UTF-16 offsets with `char::len_utf16`; validate byte and character boundaries. Parse `url::Url` file URIs and reject paths outside the canonical root. Do not normalize away symlinks; use canonical project paths. Normalize `DocumentSymbolResponse`/`WorkspaceSymbolResponse` flat or nested forms and `GotoDefinitionResponse` Location/LocationLink forms deterministically.

- [x] **Step 4: Extend the test peer's full-mode query behavior** to match the fixture described above; run the focused tests and `cargo test -p engine-languages`, then the test-server smoke test.

- [x] **Step 5: Commit.**

```bash
git add crates/languages/src/lsp crates/lsp-test-server/src/main.rs crates/languages/tests crates/languages/src/lib.rs
git commit -m "feat: query read-only LSP facts with safe position mapping"
```

---

### Task 5: LSP manager sessions, symbol facts and provider status

**Files:**
- Create: `crates/languages/src/lsp/manager.rs`
- Create: `crates/languages/src/lsp/facts.rs`
- Modify: `crates/languages/src/lsp/mod.rs`
- Create: `crates/languages/tests/lsp_manager.rs`
- Tests: manager tests in that integration file and unit tests for fact conversion

**Interfaces:**
- Produces:
  - `LspSourceFile<'a> { relative_path: &'a str, language: &'a str, text: &'a str, file_hash: &'a str }`
  - `LspContribution { provider: ProviderInfo, output: ProviderOutput }`
  - `LspManager::new(root: &Path, settings: Vec<LspServerSetting>, timeouts: LspTimeouts, limits: LspLimits) -> Self`
  - `LspManager::statuses(&self) -> Vec<LanguageServerStatus>`
  - `LspManager::wanted_languages(&self) -> BTreeSet<String>`
  - `LspManager::collect(&self, ucm: &UcmGraph, files: &[LspSourceFile<'_>], cancelled: &dyn Fn() -> bool) -> Vec<LspContribution>`
  - `LspManager::close(&self)` and `Drop`.
- Provider id is `lsp:{server_id}`; version is `serverInfo.version` or `"unknown"`; origin is `UcmOrigin::Lsp`; capabilities map to the provider capability fields. Every fact emitted by the manager already carries `provider.id`, `provider.version` and `file.hash`; engine-code does not stamp LSP facts again. Document/workspace symbols upgrade or create nodes. A symbol matching an existing grammar node reuses that node id and starts its attributes from the grammar node's non-provenance attributes; the UCM merge preserves the old fact in `ucm.conflicts`. Unmatched LSP nodes use a deterministic `lsp:{server_id}:...` id.
- Enabled servers with matching files start lazily; disabled/missing servers never start. Status snapshots transition through the states. A hard-failed server produces no contribution and is not retried until a fresh manager (explicit rebuild/settings change); a request-timeout failure can be retried on the next collection. `close` stops all children and prevents later restarts.

- [x] **Step 1: Write failing manager tests** with a manually built grammar UCM matching the fixture, using the controlled server. Assert:
  - a fresh manager reports disabled/missing/idle states as configured;
  - full enabled scan reports `Ready`, capabilities, provider metadata and LSP symbol nodes;
  - matched nodes reuse the grammar ids and have origin `lsp`, confidence `resolved` and a grammar fact in `ucm.conflicts`;
  - an unmatched LSP symbol gets an LSP-only id;
  - no matching files leaves the server unstarted with `Idle`;
  - crash mode produces `Failed`, a reason and no contributions; a second collect does not retry;
  - hang mode with short manager timeouts produces `Failed` and a timeout reason without blocking forever;
  - `close` stops the process and later collect does not restart it;
  - disabled/missing settings produce no LSP nodes.

- [x] **Step 2: Run `cargo test -p engine-languages --test lsp_manager`.**

Expected: tests fail because manager/facts do not exist.

- [x] **Step 3: Implement session selection, lazy startup, document synchronization, status snapshots and node conversion.**

Use the catalog, command resolver and client from earlier tasks. Only consider enabled server descriptors with files in `wanted_languages`. Deduplicate documents and stable ordering. Cancel between requests. Build provider metadata from initialize/serverInfo and capabilities. Do not send a request for a capability the server did not advertise.

- [x] **Step 4: Run the focused manager tests and `cargo test -p engine-languages`.**

Expected: manager tests, existing provider/client tests and test-server smoke tests pass.

- [x] **Step 5: Commit.**

```bash
git add crates/languages/src/lsp crates/languages/tests/lsp_manager.rs
git commit -m "feat: manage LSP sessions and resolved symbol facts"
```

---

### Task 6: Resolved relationships and engine-code enrichment

**Files:**
- Modify: `crates/languages/src/lsp/manager.rs`, `crates/languages/src/lsp/facts.rs`
- Create: `crates/code/src/lsp.rs`
- Modify: `crates/code/src/scan.rs`, `crates/code/src/lib.rs`
- Tests: `crates/code/tests/lsp_enrichment.rs`; extend `crates/languages/tests/lsp_manager.rs`; a request-cap test in `crates/languages/src/lsp/manager.rs`

**Interfaces:**
- Manager contributions now include resolved edges and documentation, with provider/file provenance already attached:
  - definitions at grammar reference sites and call-hierarchy/outgoing/incoming calls produce resolved `calls`/reference edges;
  - `typeDefinition` produces resolved type-reference data;
  - `hover` updates the matching node's documentation;
  - only locations that map to an active project file and UCM symbol are retained; outside URIs are ignored;
  - dedupe request positions and bound symbols/queries/message size; cancellation is checked between requests.
- `engine_code::scan_project_cached_with_lsp(root, policy, observer, cache, lsp: Option<&LspManager>) -> Result<ProjectFiles, CodeError>` scans as before, then, when a manager is provided, reads eligible content files through the secure file path, verifies their stored hash and decoded text, and calls the manager. It merges contributions, appends provider metadata and normalizes the UCM. The existing scan functions remain and are equivalent to passing `None`.

- [x] **Step 1: Write failing tests** with the controlled peer and fixture:
  - calls from `shipOrder` to `sendOrder` and the `Order` type relationship appear as LSP/resolved edges with the correct source sites;
  - hover text is on the resolved `sendOrder` node;
  - the `no-references` capability suppresses references requests;
  - an outside-project definition URI and a missing capability add no facts;
  - test-server method logs contain only allowlisted methods and never edit/rename/format/execute methods;
  - the manager enforces query caps (a generated fixture with more symbols than a test-configured limit);
  - `engine_code` with the fixture and manager produces an LSP provider in the report, grammar facts retained in conflicts, no file-state changes, and no LSP facts when the manager is absent.

- [x] **Step 2: Run the focused tests.**

Expected: edges, hover, enrichment and provider metadata are missing.

- [x] **Step 3: Implement relationship generation and fact merge.**

Implement definition/reference/type-definition/call-hierarchy/hover queries, source-site and target-node lookup, deterministic node ids, request caps and cancellation. Set the same source-site attributes used by grammar edges. The manager supplies LSP provider id/version and file-hash attributes before returning contributions. Refuse and ignore non-project locations. Engine-code must use the existing descriptor-relative secure reads, compare the source hash to the snapshot, skip changed/unreadable/binary/excluded files, and never alter file inventory states from LSP failures.

- [x] **Step 4: Run engine-code and language tests.**

Expected: `cargo test -p engine-code` and `cargo test -p engine-languages` pass, including existing polyglot and provider tests.

- [x] **Step 5: Commit.**

```bash
git add crates/languages/src/lsp crates/languages/tests/lsp_manager.rs crates/code/src/lsp.rs crates/code/src/scan.rs crates/code/src/lib.rs crates/code/tests/lsp_enrichment.rs
git commit -m "feat: merge resolved LSP facts into the UCM"
```

---

### Task 7: Engine lifecycle and language-server settings API

**Files:**
- Modify: `crates/engine/src/engine.rs`
- Modify: `crates/engine/src/error.rs`
- Modify: `crates/engine/src/lib.rs`
- Tests: `crates/engine/src/lib.rs` unit tests; new `crates/engine/tests/lsp_lifecycle.rs`

**Interfaces:**
- Active projects hold a per-project `Arc<LspManager>`. The worker, watcher job and scan path use the manager associated with that job. Opening a project, rebuild, include-excluded, settings change and delete replace the manager; the old manager is closed off the engine path. Watcher refreshes reuse the current manager. Engine construction uses `LspTimeouts::default()` and `LspLimits::default()`.
- Produces:
  - `LanguageServerUpdate { id: String, enabled: bool, command: Option<String> }`
  - `Engine::language_servers(&self) -> Result<Vec<LanguageServerStatus>, EngineError>`
  - `Engine::set_language_server(&self, update: LanguageServerUpdate) -> Result<Vec<LanguageServerStatus>, EngineError>`
- `EngineError` gains a language-server error for unknown server ids/operations. `language_servers` requires an open project. `set_language_server` requires an open project, acquires the commit lock before store/state, persists the setting, replaces the manager, starts a fresh index and returns the new statuses. A command pointing inside the project is never started; it is reported as missing/failed.
- Settings persist across engine restarts. The engine still indexes and serves grammar/text results when settings are disabled or commands are missing.

- [x] **Step 1: Write failing engine tests** that open the fixture, observe disabled catalog statuses, enable TypeScript with the controlled server command, wait for the refresh, and assert the report/provider/status and LSP provenance. Add tests for disable/rebuild removing LSP facts, missing command fallback, crash fallback with a reason, settings persistence after reopening the engine, and a command pointing at a project-local executable not running. Add an include-toggle test at the same commit gate, a delete-index test that stops the server and removes LSP facts, a project-switch test that observes the old test-server shutdown, and a commit-gate test that starts a settings update while an old scan is paused before save; the old job must not commit after the newer decision.

- [x] **Step 2: Run the focused engine tests.**

Expected: the new API and manager lifecycle are missing.

- [x] **Step 3: Implement manager ownership, settings loading/replacement, worker wiring and the two Engine methods.**

Use the existing commit lock and index epochs/tokens. Close replaced managers without waiting in the command path; make the manager’s close idempotent and non-restarting. Make sure a stale job still holding an old manager cannot commit or restart it. Keep settings global in the store. Ensure `language_servers` returns current status snapshots and works before the first index finishes.

- [x] **Step 4: Run engine tests, including the existing index lifecycle and fixture evidence tests.**

Expected: `cargo test -p engine` passes, including existing session/lifecycle tests and the new manager tests.

- [x] **Step 5: Commit.**

```bash
git add crates/engine/src crates/engine/tests/lsp_lifecycle.rs
git commit -m "feat: manage optional LSP providers through the engine lifecycle"
```

---

### Task 8: Tauri commands and Language servers panel

**Files:**
- Modify: `apps/desktop/src-tauri/src/commands.rs`, `apps/desktop/src-tauri/src/lib.rs`
- Modify: `ui/src/types.ts`, `ui/src/api.ts`
- Create: `ui/src/components/LanguageServersPanel.tsx`, `ui/src/components/LanguageServersPanel.test.tsx`
- Modify: `ui/src/components/IndexDialog.tsx`, `ui/src/components/IndexDialog.test.tsx`, `ui/src/App.test.tsx` if mocks are shared, `ui/src/styles.css`

**Interfaces:**
- Tauri commands `language_servers` and `set_language_server` wrap the Engine methods and map errors to strings. Register both handlers.
- TS mirrors `LanguageServerState`, `LanguageServerStatus`, `LanguageServerUpdate`; API functions `getLanguageServers()` and `setLanguageServer(update)`.
- `LanguageServersPanel` is rendered inside the Index dialog, outside the report-only block. It fetches statuses on mount/open and when the index revision changes, renders one row per catalog server with state/reason/executable, an enable checkbox, a command input (initialized to the configured command, empty when using the default; the placeholder is the default command) and an Apply button. Apply sends the current checkbox value plus the command as `null` when empty, calls the API, replaces the returned statuses and shows action errors in an alert. It exposes accessible names for the section, checkboxes, command inputs, Apply buttons and Retry. It must not lose an explicit API error or leave stale status after the index finishes.
- The current `IndexDialog` tests mock the new API functions and assert the Language servers section is present; the new panel tests cover detection/disabled/missing/ready display, enable/apply, custom command and clearing it, errors, revision refresh and keyboard/accessible names.

- [x] **Step 1: Write failing Tauri/UI tests** for the new command wrappers and panel behavior, plus assertions that the settings section appears in the Index dialog. Update existing dialog tests’ API mocks so they still pass.

- [x] **Step 2: Run the focused tests.**

Expected: new commands/components are missing.

- [x] **Step 3: Implement command registration, TS types/API and the panel.**

Use the existing dialog/button patterns and avoid effect-triggered state resets that violate the project’s lint rules; key loaded data by request revision as the existing report loader does. Do not add a settings sheet in this task; the Index dialog is the functional M1C surface. The M5 UI pass can refine it.

- [x] **Step 4: Run the UI and Tauri tests, lint and build from the gated commands.**

- [x] **Step 5: Commit.**

```bash
git add apps/desktop/src-tauri/src/commands.rs apps/desktop/src-tauri/src/lib.rs ui/src/types.ts ui/src/api.ts ui/src/components/LanguageServersPanel.tsx ui/src/components/LanguageServersPanel.test.tsx ui/src/components/IndexDialog.tsx ui/src/components/IndexDialog.test.tsx ui/src/App.test.tsx ui/src/styles.css
git commit -m "feat: configure language servers from the index UI"
```

---

### Task 9: Acceptance coverage, documentation and review gate

**Files:**
- Create/modify: `crates/engine/tests/lsp_lifecycle.rs` acceptance cases not already covered
- Create/modify: `crates/languages/tests/provider_contract.rs`
- Modify: `README.md`, `crates/languages/README.md`, `docs/superpowers/specs/2026-12-19-universal-engine-design.md`, `docs/research/2026-12-19-technology-review.md` (implementation note), this plan
- Tests: full workspace gates, engine acceptance, UI suite

**Interfaces:**
- Acceptance cases use the controlled peer and fixture: LSP facts appear with `lsp`/`resolved` provenance, grammar facts remain in conflicts, disabling/removing the server removes LSP facts, missing/crashing servers leave grammar/text navigation and indexing usable, a project switch stops the old server, and the server method log has no mutating methods. The timed-out fallback is covered by manager tests with short timeouts; the engine uses the same code path with its bounded defaults.
- A small provider-contract test applies the same provenance/merge/fallback assertions to grammar/text outputs and LSP contributions: provider metadata has the expected origin/capabilities, facts have the right origin/confidence and provider id, merge preserves disagreements, and missing providers degrade without hiding existing facts.

- [x] **Step 1: Add the remaining acceptance and contract tests that are not already in Task 7/8.** Run them and verify they fail for the missing behavior (or pass if the behavior was already implemented by earlier tasks).

- [x] **Step 2: Run all Rust gates with the test-server crate built.**

```bash
cargo build -p engine-lsp-test-server
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- [x] **Step 3: Run all UI gates.**

From `ui/`: `npm test -- --run`, `npm run lint`, `npm run build`.

- [x] **Step 4: Update documentation and execution notes.**

README must describe M1C as implemented/reviewed, the known server catalog, explicit enable/command settings, no downloads/auto-start, read-only/workspace-scoped lifecycle, fallback and test-only peer. `crates/languages/README.md` must document the LSP module. The design spec execution/status section must move the completed milestone text and list the new boundaries. Record the test-server command in the validation instructions. Keep M1D–M5 explicitly open.

- [x] **Step 5: Commit.**

```bash
git add README.md crates/languages/README.md docs/superpowers/specs/2026-12-19-universal-engine-design.md docs/research/2026-12-19-technology-review.md docs/superpowers/plans/2026-12-19-m1c-optional-lsp-provider.md crates/engine/tests/lsp_lifecycle.rs crates/languages/tests/provider_contract.rs
git commit -m "test: verify LSP lifecycle and document M1C"
```

## Final Review Gate

After all tasks, run a fresh-context whole-branch review of the M1C range against this plan and the spec, then fix every Important finding before starting M1D. Do not start M1D/chunk/embedding/search scope in M1C. Follow the established no-second-review-after-fixes rule.

**Review result (complete):** A fresh-context reviewer (`m1c-review`, no implementation context, no file changes) reviewed `ff03c20..3e67d9c` against this plan and the design spec. Verdict: CHANGES REQUESTED with four Important findings; all were fixed in `019ad8c` before starting M1D.

- **I1 — unbounded LSP writes.** Request and notification writes now run through a dedicated writer behind a bounded queue; request/notification deadlines include enqueue, write and acknowledgement. A server that stops reading stdin fails within the timeout instead of blocking indexing. Fixed and covered by a no-read peer mode and a manager test with a large file and short timeouts.
- **I2 — unbounded incoming reads/queues and unchecked deadlines.** Header lines have a bounded reader, stderr capture is chunk-bounded, response events use a bounded channel with pending-id filtering, unsolicited/stale responses are dropped, and the request loop rechecks its deadline after every event. Fixed and covered by an endless-header unit test, overlong-header mode, idle-flood mode, request-flood mode and client tests.
- **I3 — descendants and unbounded joins.** LSP peers now start in their own process group; shutdown/failure/drop kill the group, use bounded child/group waits and only join finished threads (unfinished threads are detached after a grace). Fixed and covered by helper/helper-child peer modes, a manager close test that observes the helper exit, and the engine cleanup assertions.
- **I4 — interpreter lookup through the child PATH.** The child PATH drops empty, relative and project-local entries (including symlink-resolved entries), and command resolution rejects lexical project-local symlinks as well as resolved ones. Fixed and covered by command tests and a launcher-shebang client test proving a project interpreter is not executed.

The non-blocking findings M1–M6 were also addressed: lexical symlink rejection, definition-capability propagation, focus retention after Apply, documentation alignment, engine cleanup wait/exit assertions, and a missing-command recheck test.

Post-fix verification (2026-12-19): `cargo build -p engine-lsp-test-server`; `cargo fmt --all -- --check`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test --workspace` exit 0 (engine-languages 89 unit + 20 manager + 1 provider_contract, engine 40 unit + 7 lsp_lifecycle, engine-code 42 unit + enrichment, desktop 8); UI 47 tests, 0 lint warnings and a successful build; `cargo check -p engine-desktop` and `cargo test -p engine-desktop`. No second review was run after the fixes, per the agreed rule.

Accepted non-blocking limitations: no real language server is installed in this environment, so compatibility is exercised through the controlled peer rather than a real server; there is no explicit project-close/engine-close API (Engine drop and process exit are the close paths); a user-installed server that deliberately daemonizes into another process group can outlive group cleanup; the Engine default-timeout path shares the managed-session code exercised with short-timeout manager tests rather than a separate engine test. M1C adds no search/chunk/embedding scope.
