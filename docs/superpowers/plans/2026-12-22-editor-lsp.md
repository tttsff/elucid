# Elucid phase 4 — editor and LSP code intelligence implementation plan

> **Approval / Task 0 addendum (2026-12-26):** P4-1..P4-14 recommended defaults,
> including sequential UTF-16 `didChange`, bounded versioned `completionItem/resolve`,
> tokenized phase-5 write locks and approved phase ordering, are accepted. The
> earlier draft-only status and the spec's historical 1–10 decision list are
> superseded by the P4-1..P4-14 decision brief. Phase 3 has no API dependency on
> phase 4; phase 4 must not import phase-3 APIs.

> **For agentic workers:** use `superpowers:subagent-driven-development` (recommended) or
> `superpowers:executing-plans`. Work task by task with `- [ ]` tracking; every task
> starts with a failing test. Do not start Task 1 until Task 0 passes.

**Status:** approved for execution 2026-12-26 at baseline `a00249e`; P4-1..P4-14 recommended defaults accepted. No product code is authorized here. The repository was inspected read-only at `b4b191a` on `build/engine-0.1`: 2B Task 5 is committed at that head, while 2B Tasks 6–10, its UI, whole-branch review and package remain; phase 3 is not delivered and its plan reserves schema 13. Interfaces are not final.

**Goal:** raise the existing CodeMirror 6 editor to a VS Code-class editing surface with
an Engine-hosted LSP client, a project Problems view, trust-gated user-installed servers,
and the editor-state APIs and extension points phase 5 consumes. Success is a working
language-intelligence surface against a real TypeScript project while disabled, missing,
denied, failed or crashed servers leave editing, saving, terminals, tests and indexing
usable.

**Architecture:** `engine-languages` gains a thread/channel editor-session actor with a
multiplexed stdio JSON-RPC client, bounded queues, UTF-16 validation and process
hardening; `engine` owns project sessions, trust, diagnostics, typed requests and one
event subscription; Tauri is a thin typed command/Channel boundary; one React workspace
service owns text documents, sidebar views, decoration lanes, commands, editor settings
and LSP state. The editor pool and the read-only M1C index pool stay separate. The
webview never supplies an executable, LSP method or JSON-RPC id; feature requests never
name a server, while settings/trust/restart identify only a validated catalog server id.

**Stack:** Rust 2024 (`engine-languages`, `engine`, `engine-store`, `engine-desktop`),
existing `lsp-types` 0.97/`serde_json`/`nix`/Tokio, proposed `process-wrap` 11.1.0
(Apache-2.0 OR MIT; features `std`, `process-group`, `propagate-thread-death`; Linux-only
PDEATHSIG; MSRV 1.88 vs repo 1.100.1), React 19/TypeScript, CodeMirror 6, new direct
`@codemirror/lint` 6.9.8 (MIT), Vitest/Testing Library, axe.

**Sources:** phase-4 spec `2026-12-22-phase4-editor-lsp-spec-draft.md` (final verification
draft), [program design](docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md),
[program research](docs/research/2026-12-21-elucid-workspace-program-research.md),
[2A](../specs/2026-12-21-terminal-workspace-design.md) and
[2B](../specs/2026-12-21-test-explorer-design.md) designs/plans, and phase-5 spec
`2026-12-22-phase5-tern-local-spec-draft.md`.

**Decision status:** the phase-4 spec §9 still labels ten decisions, while the user
decision brief records **P4-1..P4-14**. This plan uses all fourteen recommended defaults
only as **flagged, unapproved assumptions**. It assumes the approved order puts phase 4
after phase 3; that is scheduling, not a phase-3 API dependency. No phase-3 code is
imported.

## Scope and prerequisites

- **In scope:** diagnostics/Problems; completion with bounded versioned
  `completionItem/resolve`; hover; definition/type definition/references; rename;
  document/range formatting and format-on-save; edit-bearing code actions/quick fixes;
  document/workspace symbols; Outline/breadcrumbs/go-to-line/go-to-symbol; Quick Open
  modes; editor keybindings/settings; multi-cursor discoverability; server trust/settings;
  phase-5 editor APIs.
- **Not in scope:** VS Code/Monaco replacement, extension API or copied assets; bundled,
  vendored, downloaded, auto-installed, marketplace or custom servers; network install/
  lookup; DAP; test-runner changes; Git/diff/preview/replace/agent context; phase-5
  workspace restore/non-text tabs; daemon, multi-window, multi-root, remote LSP, untitled
  or non-`file:` documents; server-initiated edits, resource operations, command-only
  actions, completion-item commands, `workspace/executeCommand`, agent diagnostics;
  signature help, pull diagnostics, semantic tokens, inlays, lenses, links, snippets,
  InsertReplace, item defaults, code-action resolve. Completion items carrying a
  `command` are disabled or proven command-free, never executed or silently stripped. No
  new Engine transport/listener and no OS sandbox claim.
- **Rules:** only branch `build/engine-0.1` in this worktree; no new branch/worktree,
  push, merge, sign or publish; version/identity stay `0.1.0`; no repository config for
  Elucid's launch, environment or trust; no library replacement. A trusted server may
  itself access the network and run project tooling; “no remote” does not prevent that.
- **Gate 0:** 2B is closed and packaged, including Tasks 1–10, whole-branch review,
  release record and package evidence. Phase 4 starts only after that; Task 0 records the
  exact landed 2B interfaces.
- **Gate 1:** the approved order makes phase 3 closed/packaged before phase 4, but phase 4
  has **no phase-3 API dependency** and must not import phase-3 code. If the order
  changes, it is a schedule amendment, not a technical prerequisite.
- **Gate 2:** the phase-4 spec and this plan are approved and P4-1..P4-14/defaults and the
  plan-level amendments are accepted. Otherwise this remains a proposal.
- **Gate 3:** the live check needs a user-installed TypeScript server. At planning
  inspection `typescript-language-server` was not on `PATH`; it was not installed. The
  gate is blocked, not green, until one exists. **Phase 4 cannot close while this gate is
  blocked**; Elucid must never install it.
- **Gate 4 (before Task 2):** accept the licence/notices/SBOM/deny review for `process-wrap` 11.1.0 (Apache-2.0 OR MIT; `std`+`process-group`+`propagate-thread-death`, Linux-only, MSRV 1.88) and `@codemirror/lint` 6.9.8 (MIT); record the exact pins and Task 0 evidence.

## Flagged assumptions (P4-1..P4-14)

| ID | Default assumed; not accepted by this plan | Alternative |
| --- | --- | --- |
| P4-1 | Per-project/per-server trust before either pool; first matching-document prompt; focus “Not now”; decline suppresses repeats; first grant covers index. | Global-enable starts project tooling without approval. |
| P4-2 | Five fixed user-installed catalogue entries; no bundled/network-installed servers. | Scope, licence/SBOM and supply-chain work. |
| P4-3 | Separate editor and read-only M1C index processes. | Shared-session arbitration/refactor. |
| P4-4 | Request-time anchors; open/stage closed files as dirty tabs; cap 20; per-file saves; no resource ops. | Direct unopened writes or single-file-only renames. |
| P4-5 | Startup budgets, one auto-restart per key per five minutes, 10-minute idle stop; timeouts never kill. | No auto recovery/idle stop. |
| P4-6 | One canonical project root/workspace folder; reject outside URIs. | Multi-root semantics and security work. |
| P4-7 | Never use repository config for Elucid's program/argv/cwd/env; user app settings only. | Reviewed import as a security task. |
| P4-8 | Editor prefs/keymap user-global localStorage; LSP trust/override per project in app DB. | Per-project editor settings/storage. |
| P4-9 | Versioned bounded `completionItem/resolve`; items with a `command` disabled or proven command-free; keep other deferrals. | Auto-import gate fails; drop the edit-completion promise. |
| P4-10 | Explicit child-env allowlist plus deny list; no credential passthrough. | More toolchain compatibility, more secret exposure. |
| P4-11 | Incremental sequential `didChange` with UTF-16 validation; coalesce a multi-cursor transaction when cheaper. | Full-document sync per keystroke. |
| P4-12 | Modal → focused editor → editor command → global → browser; honour `defaultPrevented`; Mod-G yields while find is open; Mod-K bridge; canonical map; Ctrl-Space (not Cmd-Space). | Conflicting/double actions; keymap/tests change. |
| P4-13 | Follow the approved order after 2B and phase 3; no phase-3 API dependency. | A hard phase-3 technical gate / different scheduling. |
| P4-14 | Completion on; auto-save off; format-on-save off; VS Code-like chords subject to P4-12. | Surprise saves/formatting; defaults/tests change. |

## Plan/spec/ledger amendments required

1. Replace spec §9's ten-decision list and completion-matrix references with P4-1..P4-14 and the accepted defaults, including P4-9/11/12/13/14 and the final-verification rule that completion items carrying `command` are disabled or proven command-free; record PSC-8 as approved schedule order, not an API dependency.
2. Update **all** phase-5 references to the write lock (normative text, binding ruling, M0 and acceptance), not only M0, from “explicit setReadOnly/write-lock API” to tokenized `acquireDocumentWriteLock`/`releaseDocumentWriteLock` with no bare boolean setter.
3. After 2B closes, do not change its scope; record the actual landed names in the phase-4 ledger: BottomPanel tabs, sidebar persistence key, Tests activation and actual reveal field/prop names (`EditorOpenRequest` currently only path/language/token; 2B Task 8 plans line/column; do not assume a `CodeEditorReveal` type), test lane/decoration, `TestCommandRequest`, `test.*`.
4. The crash ledger stores executable path plus an argv **digest**, not raw argv; user overrides may contain credentials, and the app DB already stores the setting. Pass the `process-wrap` 11.1.0 (pinned features) and `@codemirror/lint` 6.9.8 licence/notices/SBOM/deny review before Task 2; record exact pins, Linux-only parent-death and MSRV 1.88.
5. Once approved, add this plan at `docs/superpowers/plans/2026-12-22-editor-lsp.md` and create `.superpowers/sdd/2026-12-22-editor-lsp/progress.md`; this tmp draft is not a product document until copied.

## Global constraints and review focus

- Editor/index pools share catalogue, command/path policy, child environment, **protocol core (message ownership and server-request rules, not just framing)**, URI/position helpers and trust, never sessions/snapshots/unsaved buffers. M1C keeps its read-only method allowlist but must refuse capability registrations. A second process when both use one server is accepted/measured; phase 6 revisits it.
- Exact argv arrays, no shell, absolute resolved executables outside the project, root cwd, sanitized `PATH`, explicit child env and own process groups. Trust prompts name server/executable/argv/cwd/project and disclose project-config/toolchain/plugin/cache/network access and absence of OS sandboxing.
- Child env is built from an allowlist, not inherit-and-scrub: allow `HOME`, `TMPDIR`/`TMP`/`TEMP`, sanitized `PATH`, `LANG`, `LC_ALL`, `LC_CTYPE`, `LC_MESSAGES`, XDG config/cache/data/state/runtime dirs, and toolchain names `JAVA_HOME`, `RUSTUP_HOME`, `CARGO_HOME`, `RUSTUP_TOOLCHAIN`, `GOPATH`, `GOMODCACHE`, `GOROOT`, `NODE_PATH`, `NPM_CONFIG_PREFIX`, `VIRTUAL_ENV`; everything else is absent. Deny every `ENGINE_*`, known provider/cloud keys, `SSH_AUTH_SOCK`/`SSH_AGENT_PID`, `KEENABLE_API_KEY` and proxy credentials; redact known secrets/credential-shaped tokens from bounded stderr/last errors; no logs persist.
- Bounds are injectable. Defaults: frame 16 MiB; initialize soft 30 s (120 s JDTLS/rust-analyzer), hard 10 min; request 10 s; shutdown 3 s; idle 10 min; restart window 5 min; 64 in-flight requests; 64 pending server requests/replies; 256 progress tokens; 256 queued notifications; 256 UI events/8 MiB; 500 diagnostics/document and 5,000/snapshot; 500 completion items, one outstanding resolve/session (sequential resolves allowed), 4 MiB; 20 workspace-edit files; 64 KiB retained stderr/log.
- **Review focus:** canary secrets and all `ENGINE_*` values absent with allowlisted
variables present and no repository-selected launch; disabled/missing/denied/starting/
timeout/overflow/crash never looks clean; whole-batch UTF-16 validation and whole-set
anchored edits, never direct writes or double saves; no zombie or stale diagnostics after
switch/revoke/index-delete/exit; one host/registry and paused phase-5 restore; and 2A/2B/
M1C/save/Quick Open/accessibility regressions green. Windows LSP is not claimed; Linux
uses process groups and `PR_SET_PDEATHSIG(SIGKILL)`, macOS groups plus the ledger, and no
OS sandbox is added or claimed.

## Architecture

```
UI workspace shell: EditorWorkspaceService (docs, locks, queue, views, lanes, commands)
  + LspWorkspaceController (subscription, sync, diagnostics, handles)
        │ Tauri invoke + Channel<LspEventEnvelope>
Engine LspService (generation, trust, handles, events, restart, index-pool gating)
        │ channel bridge
engine-languages EditorSession actors (JSON-RPC, caps, UTF-16, timers)
        │ exact argv / group / allowlisted env
user-installed server        +  separate M1C index manager
```

- **Engine host:** `engine-languages` stays synchronous/runtime-free (actor per session); Engine bridges with bounded channels/`spawn_blocking`; Tokio stays in Engine only.
- **Session lifetime:** one editor session per (canonical project, server id), lazily
  started only for enabled/detected/trusted server with a matching open document.
  Initialize soft budget marks slow start (no kill/restart loop); hard cap/cancel/exit
  fail with manual Restart. One auto-restart per (root, server, trust fingerprint) in a
  rolling five minutes while docs are open; five continuous ready minutes reset it.
  Startup failure never auto-restarts. After the last doc closes and no request is in
  flight, stop after ten minutes and clear diagnostics/outline. Close on project switch,
  disable, trust revoke, index delete, window close and app exit. Tauri's exit handler
  closes both pools beside terminals/agent/tests.
- **Process ownership:** Linux uses `process-wrap` with
  `PropagateThreadDeath::new(SIGKILL)` and a leader group; macOS falls back to the
  owner-only, atomic `<app_data>/lsp-owners.json` ledger (PID/PGID, start identity, boot
  id, server/project, executable, argv digest), removed after clean exit and verified
  before next-start kill; never kill a reused PID. Linux PDEATHSIG covers the leader, the
  ledger orphaned group members; Windows is out.
- **JSON-RPC ownership:** only a response (no `method`) matching a client-request id
  completes a request; server ids preserve exact JSON type/value and are independent per
  direction; fresh never-reused client ids; reject batches, ignore stale/unknown response
  ids, fail the session on malformed frames. No reader block on writer/fan-out; only
  `workspace/configuration`, `workspace/workspaceFolders` and
  `window/workDoneProgress/create` are allowed; refuse registrations, applyEdit/showDocument/
  showMessageRequest/unknown requests. No dynamic registration. Diagnostics coalesce/
  replace per (server, document); other queue overflow fails within the bound.
- **Capabilities:** advertise UTF-16 only; `didSave` (no willSave/willSaveWaitUntil/
  dynamic registration); push diagnostics with version/related/tag support; completion
  resolve for additionalTextEdits/documentation/detail (no snippets, InsertReplace, item
  defaults); markdown/plain hover; definition/typeDefinition linkSupport; references;
  rename prepareSupport; documentChanges with empty resourceOperations and abort failure
  handling; document/range formatting; literal code actions with disabledSupport and **no**
  resolveSupport; workspace folders/configuration true; applyEdit false;
  `window.workDoneProgress` true. No executeCommand. Peer asserts the exact object; a
  non-UTF-16 server encoding fails visibly.
- **Sync/positions:** workspace positions are 1-based line and 1-based UTF-16 code-unit
  column; wire LSP positions are 0-based. UI computes changes; Engine independently
  validates each sequentially, rejecting the whole batch (no change) on invalid/stale/
  split-surrogate input; UI resyncs at the current version. LF-normalized lines;
  Incremental gets the array, Full one full-text change, None is unsupported; `didOpen`
  starts at 1, accepted transactions increment once, close/reopen resets; optional
  `didSave` only then. Tests: valid-second-only-after-first, emoji/surrogate, CRLF, tabs,
  out-of-range, stale.
- **Trust/supply:** five fixed catalogue entries; no bundled/vendored/installed server;
  detect without starting, version from `serverInfo` after trusted start. Trust key =
  canonical root + server id + resolved executable + exact argv (no content hash); command
  change invalidates; “Not now” persists; first grant also permits the index pool; revoke
  stops both and clears diagnostics. Grant/revoke/settings refresh the index with only
  trusted servers (index facts added/removed). Background scanning never prompts; user
  overrides come only from app DB; repository launch config is not read.
- **Trusted output:** server data is bounded/untrusted; never HTML; strict markdown/inert links; project-only navigation; no raw UI item data; no applyEdit/executeCommand.

## Interfaces and file map

- **Rust editor types (`crates/languages/src/lsp/editor/`):** `EditorSessionStart
  {project_root,server_id,command:Vec<OsString>,cwd,env,limits,timeouts}`,
  `EditorSessionCommand {Open{path,language_id,version,text},Change{path,version,changes},
  Close{path},Save{path},Request{token,kind,params},Cancel{token},Shutdown{deadline}}`,
  `EditorSessionEvent {State,Ready{server_info,capabilities},Diagnostics,Response{token,
  result},RequestError{token,error},Closed{reason}}`, `TextChange{range:Option<LspRange>,
  text}`, `EditorLimits`, `EditorTimeouts`; `apply_text_changes`, UTF-16 offset helpers,
  `LspLanguageId::for_path` (`.jsx`→javascriptreact, `.tsx`→typescriptreact, etc.),
  capability builder/parser, normalizers, `ChildEnvironment`, `ProcessOwnerLedger`,
  `LaunchSpec`.
- **Engine/store:** migration `0014_lsp_project.sql` (expected next free number after phase 3's reserved 13; Task 0 records the actual schema head and renumbers; update `SCHEMA_VERSION`) with `lsp_project_servers` and
  `lsp_project_trust`; `LspEffectiveSettings`, `LspTrustKey`, `LspService` and the DTOs
  `ProjectGeneration`, `LspDocumentSync`, `LspRequestHandle`, `LspCompletionSession`,
  `LspServerView`, `LspCapabilities`, `LspDiagnostic`, `LspEventEnvelope` (camelCase
  wire). First subscription event is a snapshot with generation/sequence, then ordered
  deltas; a new subscription supersedes the previous one and cancels handles. A reserved
  terminal overflow event tells the UI rather than freezing silently. `LspServerView.state`
  precedence is disabled → missing → needsApproval → starting → ready → failed → idle;
  index-pool state is secondary. Server version appears only after ready.
- **Tauri commands:** `lsp_subscribe(channel)`, `lsp_document_sync`, `lsp_request`,
  `lsp_cancel`, `lsp_resolve_completion`, `lsp_restart_server`,
  `lsp_set_server_settings`, `lsp_set_trust`. Document/feature/cancel/resolve payloads never
  carry a server id; settings/trust/restart carry only a validated catalog server id, never
  an executable, method or JSON-RPC id. Replace UI calls to
  `language_servers`/`set_language_server` with the typed view; fold index readiness into
  `LspServerView.index` and avoid a second fetch/state. No shell plugin or new capability.
- **UI services:** `EditorWorkspaceService` exposes `openDocument`, `activate/close`,
  `getActiveDocument`, `getOpenTextDocuments`, `getDocument`, `subscribe`, `reveal`,
  cursor/selection/scroll get/set, `acquireDocumentWriteLock`/`releaseDocumentWriteLock`
  and save batching. Text record has opaque handle, path, path-aware language id, line
  ending, content, monotonic version, saved content/hash, dirty, load/save state, base
  readOnly, active locks/reasons, effective writable, primary 1-based line/UTF-16 column,
  selections and scroll. `savedContentHash` is 64 lowercase hex SHA-256 over the exact
  on-disk bytes as written (BOM/EOL), matching Engine `fileHash`; `savedContent` stays
  LF-normalized and dirty compares normalized content. Publish this format for phase-5 Git
  gutter comparison. `reveal` clamps and returns actual position with a monotonic
  token. One accepted transaction increments once; close resets; external reload enters
  through the guarded path. Open rejects duplicate base-mode conflicts and can open
  without activation. Locks are barriers after current operations, block edit/undo/save/
  format/completion/rename/code-action application, release only by own token, auto-release
  on close/project switch, and reject pending acquires after close. Base read-only remains
  read-only and still syncs for diagnostics.
- **Registries:** sidebar view `registerSidebarView({id,label,icon?,order,availability?,
  onActivate?,render(api,{active,activated})})` returns dispose; `setActiveSidebarView(id,
  {activation:'user'|'restore'})`; only user activation/explicit refresh runs discovery.
  Lanes `registerDecorationLane({id,side,order,label,create(context)})` contribute
  markers/line decorations through the host, compose by `(side,order,id)` and cannot
  replace base gutters or another lane. Commands
  `registerCommand({id,label,scope,availability,run,defaultChords?})` feed palette and
  keymap; availability carries a specific reason; stable ids and canonical chords.
  Editor settings/keymap use `engine.editor.settings.v1` and a separate editor keymap
  serialization; global leader bindings remain distinct. Exactly one sidebar-selection
  storage owner exists; expose a snapshot-read/restore handover so phase 5's snapshot can
  become sole owner, with a one-time migration and no dual writer. Activation state is
  session-only and never serialized; a restored selection is paused until explicit
  activation/refresh.
- **Mount point:** `EditorWorkspaceProvider` and `LspWorkspaceController` are mounted at
  the App workspace shell (the spec's workspace-shell/EditorPane seam), not inside
  `CodeEditor`, so the workspace, status bar, Quick Open, Problems and server dialogs
  share one instance. 2B's `useTestWorkspace` may stay at EditorPane; it must consume
  the shared registries. One text-editor host exists per active text tab.
- **Planned files:** `crates/languages/src/lsp/{rpc,child_env,client,manager}.rs` and `editor/{mod,session,protocol,capabilities,limits,sync,normalize,environment,process,ledger,supervisor}.rs`; `crates/languages/src/{detect.rs,lsp/catalog.rs}`; `crates/lsp-test-server/src/main.rs`; `crates/engine/src/lsp/{mod,service,types,subscription,edits}.rs`; `crates/engine/src/{engine,lib}.rs`; `crates/store/src/migrations/0014_lsp_project.sql` (expected; renumber at Task 0) and store methods; Tauri `commands.rs`/`lib.rs`; tests under `crates/languages/tests/editor_*.rs`, `lsp_shared.rs`, `lsp_language.rs`, `crates/engine/tests/editor_lsp.rs`, `lsp_trust.rs`, `crates/store/tests/lsp_project.rs`.
- **UI files:** `ui/src/workspace/{editorWorkspace,io,sidebarViews,decorationLanes,commands,documentOperations,WorkspaceProvider}.ts(x)`; `ui/src/lsp/{client,controller,diagnostics,protocol,safeMarkup,context}.ts(x)`; `ui/src/editor/{settings,keymap,completion,lanes/diagnostics,lanes/testLane}.ts(x)`; `CodeEditor`, `EditorPane`, `ProblemsPanel`, `OutlineView`, `Breadcrumbs`, `EditorSettingsDialog`, `LanguageServersDialog`, `TrustPrompt`, `LspPicker`, `LspStatus`, `LanguageServersPanel`, `IndexDialog`, `QuickOpen`, `KeymapDialog`, `CommandPalette`, `App`, `api`, `types`, `ui/package.json`, `ui/package-lock.json`, styles; migrate 2B decorations/commands/sidebar; tests/axe beside them.

## Phase-5 handoff (acceptance gate)

Phase 5 registers Git views, a Git lane and commands through these registries and uses the text registry/API for any text; it never edits `CodeEditor`, forks the registry, creates a second text host or adds a second sidebar switch. Its approved write awaits `acquireDocumentWriteLock` for every affected open tab, verifies clean state and locks, takes its own Engine write reservation and base-hash check, holds locks through the write and releases all on success/failure; a refusal, close or lost lock aborts without writing. It snapshots paths/positions, not handles, and selects restored views with `activation:'restore'` (paused; no Tests discovery/Git status). Phase 4 hands over exactly one sidebar-selection storage owner with a read/restore migration API and the `savedContentHash` SHA-256-on-disk format above; phase 5's snapshot becomes sole owner once, retires the old key and introduces no dual writer. **Requirement:** the phase-4 contract test is not satisfied by open/reveal/lock alone — it registers a fake Git view/lane/command and covers open/active/reveal, cursor/selection/scroll capture, read-only, version, dirty, all subscriptions, edit/save refusal, lock acquisition/release/loss, pending acquire after close/project switch, close/project-switch cleanup, one registry/host, diagnostics + 2B-test + fake-Git lane coexistence, activation persistence rules and the full phase-5 apply/release/abort flow without touching `CodeEditor`; missing pieces block phase-5 and must be fixed here, never forked.

## Task 0: Approval and 2B rebase gate (no product code)
**Files:** read 2B's landed code/release, the phase-4 spec and program/phase-5 records; on approval add this plan and the SDD ledger.
- [x] **Step 1:** confirm 2B is closed/packaged at its final landing commit (not merely the current b4b191a Task-5 commit) and the worktree clean; record that commit and the actual landed interface names/key — BottomPanel tabs, sidebar key, Tests activation, actual reveal fields/prop (`EditorOpenRequest` may gain line/column; do not assume `CodeEditorReveal`), test lane, test commands; never use assumptions as final. Confirm phase 3 is closed/packaged with no import, then record `SCHEMA_VERSION` and the actual next migration: phase 3 reserves 13, so phase 4 expects **0014** and renumbers if 2B/3 changed the head.
- [x] **Step 2:** confirm the phase-4 spec and this plan are approved, P4-1..P4-14/defaults and the plan-level amendments are accepted (including the completion-item `command` rule and all phase-5 lock references), and the Gate-4 licence/notices/SBOM/deny review for both new pins is recorded. If not, stop and amend; record PSC-8 as approved schedule order, not an API dependency.
- [x] **Step 3:** amend stale decision references, phase-5 lock wording and program status. Check `command -v typescript-language-server` without installing; if absent, record the live gate blocked, proceed only with non-live tests, and mark phase-4 closure impossible until it is unblocked.


## Task 0 evidence — 2026-12-26

- 2B is closed at `8e2c699` with final package `target/post-0.1-bundle/2026-12-23-9b67661/`.
- Phase 3 is packaged at `target/post-0.1-bundle/2026-12-26-4269e52/`; its full
  real-window matrix remains a documented residual, not a phase-4 API dependency.
- Landed interfaces: BottomPanel tab ids `terminal` and `test-results`; sidebar
  storage key `engine.workspace.editorSidebar.v1`; Tests activation via
  `sidebarView === 'tests'`; `EditorOpenRequest` fields `path`, `language`,
  `token`, optional `line`/`column`; `TestCommandRequest` ids `show`, `runAll`,
  `runFile`, `rerunFailed`, `stop`, `runAtCursor`; test decorations are built by
  `testDecorations.ts` and passed as `testDecorations` to `CodeEditor`.
- `SCHEMA_VERSION = 13`; phase 4 expects migration `0014` unless a later landed
  migration changes that fact. No phase-3 API import is authorized.
- Gate 4: `process-wrap = 11.1.0` (Apache-2.0 OR MIT, Rust 1.88, features
  `std`, `process-group`, `propagate-thread-death`) and `@codemirror/lint 6.9.8`
  (MIT) are recorded for licence/notices/SBOM/deny review before Task 2. The UI
  lock already contains `@codemirror/lint 6.9.8` transitively; `process-wrap` is
  not yet in `Cargo.lock`.
- `typescript-language-server` is absent from `PATH`; the live TypeScript gate is
  blocked and must not be marked green. Non-live protocol tests may proceed.

## Task 1: Multiplexed protocol core and exact capabilities
**Files:** `crates/languages/src/lsp/{rpc,client,manager}.rs`, `crates/languages/src/{detect.rs,lsp/catalog.rs}`, `crates/languages/src/lsp/editor/{session,protocol,capabilities,limits}.rs`, `crates/lsp-test-server/src/main.rs`; tests `crates/languages/tests/{editor_protocol,lsp_shared,lsp_language}.rs`.
**Interfaces:** `EditorSessionStart/Command/Event`; a shared protocol core in `lsp/rpc.rs` for id/message ownership and server-request classification used by both editor actors and the M1C read-only client (M1C keeps its method allowlist/snapshot, not a second rule set); `LspLanguageId::for_path` (`.jsx`→javascriptreact, `.tsx`→typescriptreact, `.js/.ts`→javascript/typescript), the TypeScript catalog set updated to `typescript`, `typescriptreact`, `javascript`, `javascriptreact`, and M1C target/server selection using the path-aware ID; `Ready` carries `serverInfo`/capabilities. Allowed server requests are handled by the actor; registrations are refused.
- [ ] **Red:** extend the peer for exact capabilities, resolve-only additional edits, diagnostic shapes, string/numeric/cross-direction ids, batches, stale/unknown responses, unsupported registrations, malformed/oversized payloads, late results, request/progress-token floods, 256 queued notifications and a peer that stops reading stdin while flooding; assert allowed requests/replies, concurrent requests, cancellation, reader progress and bounded failure. Add M1C tests that it uses the shared server-request rules and **refuses** `client/registerCapability`/unregistration (no success), keeps its read-only method allowlist and snapshot behavior. Add `.jsx`→javascriptreact, `.tsx`→typescriptreact and `.js/.ts` tests for both editor and M1C wire IDs, catalog selection, and that no generic `javascript`/`tsx` id reaches the server; keep grammar-facing detection unchanged where needed. Run `cargo build -p engine-lsp-test-server && cargo test -p engine-languages --test editor_protocol --test lsp_shared --test lsp_language`; expect FAIL.
- [ ] **Green:** implement the actor, bounded ports/queues, acyclic ids, command/event bridge and capabilities; implement the shared message/server-request core and refactor M1C onto it while preserving its read-only allowlist/snapshot; add path-aware LSP ids and catalog matching. Enqueue failure fails the session.
- [ ] **Verify:** the three new targets plus existing `cargo test -p engine-languages --test lsp_manager` pass. Commit the core/peer.

## Task 2: Process hardening, environment, lifecycle and crash ownership
**Files:** `crates/languages/src/lsp/{child_env,client,manager}.rs`, `editor/{environment,process,ledger,supervisor,sync}.rs`, `crates/languages/Cargo.toml`, `Cargo.lock`; tests `editor_environment.rs`, `editor_lifecycle.rs`, `editor_sync.rs`; modify M1C spawn use.
**Interfaces:** `ChildEnvironment::build` with the exact allowlist in Global constraints, deny/redaction; `ProcessOwnerLedger`; actor timers for initialize/request/shutdown/idle/restart; pin `process-wrap = { version = "11.1.0", default-features = false, features = ["std", "process-group", "propagate-thread-death"] }` (Linux-only `PropagateThreadDeath::new(SIGKILL)`, ledger macOS fallback, MSRV 1.88 vs repo 1.100.1); Gate-4 licence review precedes this task.
- [ ] **Red:** canary env/allowlist and echoed-env peer; malicious repo config must not alter launch; project-binary/PATH-symlink refusal; no shell; detection resolves without spawning; bounded sanitized stderr with stale-secret canaries and an assertion that no log persists; soft-start-then-ready, hard cap, one restart then manual, startup no-loop, idle stop; blocked reader/writer; **an ordinary request timeout leaves the server alive and drops its late result**; parent-kill/SIGKILL with grandchild and next-start ledger cleanup; **reused-PID/identity-mismatch never killed**, malformed/truncated ledger, owner-only atomic ledger writes, and Linux/macOS platform assertions; no zombies. Add Full-sync adaptation, `TextDocumentSyncKind.None` unsupported and non-UTF-16 visible failure, sequential multi-change, emoji/CRLF/tab/out-of-range/split-surrogate/stale sync tests and a valid-second-only-after-first batch. Expect FAIL.
- [ ] **Green:** implement the shared child-env seam for both pools, process wrappers/ledger, timers, shutdown/fan-out bounds and UTF-16 validation. Add a 2 MiB rapid-typing test recording message sizes/latency and proving no full-document incremental payload.
- [ ] **Verify:** `cargo test -p engine-languages --test editor_environment --test editor_lifecycle --test editor_sync` and existing M1C lifecycle tests pass. Commit process/security/lifecycle.

## Task 3: Store, trust/settings and Engine LSP service
**Files:** store migration/methods using the Task-0-confirmed next number (expected `0014_lsp_project.sql`; phase 3 reserves 13), `SCHEMA_VERSION`, new `crates/store/tests/lsp_project.rs`; new `crates/engine/src/lsp/*`; Engine `engine.rs`/`lib.rs`; tests `editor_lsp.rs`, `lsp_trust.rs`; M1C manager construction.
**Interfaces:** app-DB global enable/command + project override + grant/decline/revoke and command fingerprint; `LspEffectiveSettings`; `LspTrustKey`; `LspService` owns generation, sessions, mirrors, handles, completion sessions, diagnostics (500/document, 5,000/snapshot, project-valid URIs/ranges only, coalesced), subscriptions and trust prompts. Settings changes/trust grant/revoke refresh the index with trusted servers. Diagnostics clear on stop/crash/idle/revoke/close/file-change/switch. Both pools close on switch, disable, revoke, index delete and exit.
- [ ] **Red:** build the Red migration from the actual schema head recorded by Task 0 (expected 13→14, never duplicate 13); migration/reopen, command-change invalidation, prompt-before-start, decline suppression, background no-prompt, first-grant index enrichment, revoke/removal of index facts, lazy start, all-tab sync, generation/handle/cancel/completion-session semantics, restart key, project-switch/index-delete/exit cleanup, existing M1C facts retained. Add Engine-level **state precedence** `disabled→missing→needsApproval→starting→ready→failed→idle`, server version only after ready, index state secondary, aggregate capability consistency, diagnostics caps/truncation, outside-project/bad-range URI rejection, and coalescing under publish flood. Run `cargo test -p engine-store --test lsp_project` and focused engine targets; expect FAIL.
- [ ] **Green:** implement storage, service and mirrors; use indexed hashes plus current bytes for anchors without writing. Wire cleanup/capability/index summaries; no repo config in trust/launch and no phase-3 import.
- [ ] **Verify:** `cargo test -p engine-store --test lsp_project` and `cargo test -p engine --test editor_lsp --test lsp_trust --test lsp_lifecycle` pass with M1C retained. Commit.

## Task 4: Typed Tauri/API boundary
**Files:** Tauri `commands.rs`/`lib.rs`; `ui/src/{api,types}.ts` and tests; Engine exports.
**Interfaces:** the eight typed LSP commands above; subscription first event snapshot, supersession, closed-channel cleanup, generation/handle checks, bounded reserved overflow. Document/feature/cancel/resolve payloads never carry a server id; only settings/trust/restart carry a validated catalog server id; no payload carries an executable, method or JSON-RPC id, and resolve never carries raw completion-item data. No shell capability.
- [ ] **Red:** command-core tests for snapshot-before-delta, supersession, channel close, generation/handle rejection, resolve and exact camelCase DTOs — explicitly both server-id rules and absence of raw item data; `api.test.ts` for every invoke and one subscription. Bound-test the 256-event/8 MiB outbound queue and a webview that stops consuming (terminal overflow event, no unbounded growth). Run `cargo test -p engine-desktop commands` and `npm --prefix ui test -- --run src/api.test.ts`; expect FAIL.
- [ ] **Green:** implement commands/forwarder/wrappers; coalesce/bound outbound state;
  remove the old direct server fetches once the typed view covers index detail.
- [ ] **Verify:** command/API tests pass. Commit.

## Task 5: Workspace text registry and tokenized write locks
**Files:** `ui/src/workspace/{editorWorkspace,io,documentOperations,WorkspaceProvider}`;
refactor `EditorPane.tsx` and file/tab/save tests; workspace and operation tests; App mount.
**Interfaces:** the `EditorWorkspaceService` record/API in Interfaces; the mutation queue
serializes save/auto-save/format/format-on-save/LSP edits and uses the lock tokens. Open
without activation, reveal clamping, base read-only, one increment per transaction, close
reset and lifecycle subscriptions follow spec §6.1.
- [ ] **Red:** path policy, duplicate opens, open-without-activation, subscription delivery/coalescing for open/close/active/content/version/dirty/cursor/selection/scroll/locks, 1-based UTF-16/emoji reveal and clamping, cursor/selection/scroll across switches/reloads, version/dirty, read-only, lock list/reason/effective-writable events, accessible lock-reason/read-only exposure, barrier/double-save/failed-acquire, pending acquire after close/project switch, lock loss, and saved-content SHA-256-of-on-disk-bytes (BOM/EOL) matching Engine `fileHash` while dirty uses normalized content; one host/registry. Run focused Vitest; expect FAIL.
- [ ] **Green:** extract documents from EditorPane, preserve dirty guards, external
  checks, line endings, hashes and file operations, and replace CodeMirror's controlled
  string callback with registry transactions. Keep hidden EditorPane mounted; no LSP
  feature in this task.
- [ ] **Verify:** workspace, EditorPane, App regressions and typecheck pass. Commit.

## Task 6: Extension registries and 2B migration
**Files:** `workspace/{sidebarViews,decorationLanes,commands}.ts`,
`editor/lanes/testLane.ts`, `CodeEditor`/`EditorPane`/`App`/panel/keymap/palette tests
and migration of landed 2B test decorations/commands/sidebar switch.
**Interfaces:** sidebar activation/dispose/persistence, paused restore, one sidebar-selection storage owner and a read/restore handover API so phase 5's snapshot can become sole owner; activation is session-only and never persisted. Lane composition/click/keyboard and base-gutter protection; command registry availability, palette/keymap use and disposal. `CodeEditor` becomes a document host whose lanes/settings/commands come from the registries and emits transactions; it owns no second copy. Migrate the 2B key once, its lazy Tests activation, lane and `test.*` commands; expose/publish the Task-5 saved-content hash format.
- [ ] **Red:** view order/availability/dispose, user vs restore activation, **activation state not persisted**, 2B key migration, one storage owner with snapshot-takeover/no-dual-writer migration test, lane composition (diagnostics + migrated 2B test + fake Git lane) order/isolation/click/keyboard, commands/disposal, one command/persistence owner. Replace the narrow consumer test with the full phase-5-style contract: register a view/lane/command; open/activate/reveal and capture cursor/selection/scroll; read-only/version/dirty; subscribe to open/close/active/content/version/cursor/lock events; edit/save refusal; lock acquire/release/loss; pending acquire after close/project switch; close/project-switch cleanup; one registry/host; saved-content hash format; and the full phase-5 apply flow (lock all affected tabs, fake Engine write, release success/failure, abort on refused acquisition/close/lost lock) without changing `CodeEditor`. Expect FAIL.
- [ ] **Green:** implement registries/host, serialization handover, move 2B decoration logic into the lane, keep test state/reveal behavior and migrate the switch; keep global leader and editor maps distinct.
- [ ] **Verify:** contract, 2B view/lane/command, editor/App tests pass. Commit.

## Task 7: UI LSP controller and document sync
**Files:** `ui/src/lsp/{client,controller,protocol,context}`, workspace provider, API;
tests `controller.test.ts`.
**Interfaces:** replaceable `LspClient`; one subscription; per-doc one-in-flight coalescing
sync queue converting 1-based registry coordinates to 0-based UTF-16 LSP changes; full
resync after stale/reject; all open tabs including inactive/read-only at version 1;
didSave only if supported; Engine handles resolved via events with buffering, cancellation,
retirement, supersession and generation drops. The controller never duplicates text/version.
- [ ] **Red:** fake-client tests for snapshot-before-wait, not-ready explicit errors,
  all-tab open/change/close, sequential/coalesced changes, rejection/resync, generation,
  closed channel, early/late results, cancellation and 2 MiB typing with no full-doc
  payload. Expect FAIL.
- [ ] **Green:** implement controller/client adapter for every typed operation; keep
  LSP state separate. Automatic failures stay silent/stale; explicit calls surface errors.
- [ ] **Verify:** controller, EditorPane and API tests pass. Commit.

## Task 8: Diagnostics, Problems, markers and F8
**Files:** `lsp/diagnostics.ts`, diagnostics lane, `ProblemsPanel`, `LspStatus`, `BottomPanel` usage, EditorPane/CodeEditor/App/styles, **`ui/package.json`/`ui/package-lock.json`**; tests and axe.
**Interfaces:** one normalized store by (server, path) with version/range/severity/tag/source/code/message/related info/truncation. Add `problems` tab after `terminal` and `test-results`, group/filter/count by file, keyboard reveal/open, status count buttons; diagnostics lane underlines/gutter markers, no CodeMirror lint panel. Clear on lifecycle events; no auto-open. F8/Shift-F8 navigate the bounded Problems list. Add direct pin **`"@codemirror/lint": "6.9.8"`** (not transitive hoisting); Gate-4 licence review precedes this task.
- [ ] **Red:** severities/tags/related, versioned vs unversioned, stale drop, clear on change and lifecycle, **500/document and 5,000/snapshot caps with truncation, outside-project/invalid-range URI rejection, coalescing under publish flood**, Problems filter/group/reveal/keyboard, F8 order, counts, no auto-open and terminal/test retention; axe/keyboard. Expect FAIL.
- [ ] **Green:** implement store, lint mapping/`@codemirror/lint`, lane, Problems/status;
  server text stays text. One store feeds every surface.
- [ ] **Verify:** diagnostics/Problems/CodeEditor/BottomPanel/a11y suites pass. Commit.

## Task 9: Completion with bounded versioned resolve
**Files:** `editor/completion.ts`, controller additions, CodeEditor; tests; peer modes. Live TypeScript coverage is only Task 14 (no live claim here).
**Interfaces:** CodeMirror completion, Ctrl-Space always, automatic on trigger characters with debounce and supersede/cancel. Engine retains resolveProvider items; UI gets only resolve handles/version, never raw item data. Acceptance captures version and waits for resolve; only a matching version applies resolved additionalTextEdits/documentation/detail in one validated transaction. Stale/failed/invalid resolve disables the item without changing the buffer; **one outstanding** resolve/session (multiple sequential resolves allowed), caps/bytes/timeout/cache and invalidation on change/close/new session. Items with `command` are disabled or proven command-free; snippets, InsertReplace and itemDefaults are never inserted or silently misread — show/drop with a reason. In-buffer fallback remains; de-duplicate labels.
- [ ] **Red:** keyboard/trigger/debounce/cancel, resolve handshake, auto-import only after resolve, duplicate/late/stale/failed resolve, **multiple sequential resolves with one outstanding at a time**, version change, caps, no-resolve path, **command-bearing item disabled/proven command-free**, InsertReplace/itemDefaults refusal-with-reason, snippet refusal, **malicious resolved documentation/detail renders safely**, **no raw `data` crosses from UI**, read-only refusal, fallback, and axe/keyboard completion UI; peer resolve/non-resolve modes. Expect FAIL.
- [ ] **Green:** implement source/accept coordinator, safe documentation renderer and Engine calls through the document queue; never send executeCommand or silently drop a command.
- [ ] **Verify:** completion/CodeEditor/a11y tests pass. Commit.

## Task 10: Hover, navigation, symbols, Outline, breadcrumbs and Quick Open
**Files:** CodeEditor/diagnostics lane, `QuickOpen`, new `OutlineView`, `Breadcrumbs`,
`LspPicker`, EditorPane; tests; UCM fallback.
**Interfaces:** explicit Show Hover plus debounced/version-cancelled pointer hover using
the strict safe Markdown renderer (text/code/basic emphasis; raw HTML ignored; links
inert; bounded). Normalize Location/LocationLink/arrays for definition, type definition and references (with declarations when requested); refuse outside/protected/over-cap targets with explicit count/message; multiple targets use an accessible picker; one uses workspace reveal. Document symbols feed Outline (third sidebar view), breadcrumbs
and go-to-symbol; without a server, labeled “Saved index” UCM fallback is active-file only;
workspace symbols require LSP. Quick Open stays file-first with `:` line, `@` active-file
symbols, `#` workspace symbols and announcements; commands Mod-G/Mod-Shift-O/Mod-T.
- [ ] **Red:** malicious/oversized markdown, hover leave/change/version and keyboard command, location normalization/outside refusal, multi-target picker, **type-definition command and references-include-declarations**, outline/breadcrumb races, **unsaved content never reaches UCM**, **workspace symbols require LSP**, fallback labeling, all Quick Open modes/races, go-to-line with find open/closed, reveal reuse, and axe/keyboard hover, Quick Open and pickers. Expect FAIL.
- [ ] **Green:** implement normalizers/renderers/pickers and use the workspace reveal;
  keep automatic failures silent and do not open outside files.
- [ ] **Verify:** navigation/outline/QuickOpen/CodeEditor/App tests pass. Commit.

## Task 11: Rename, formatting, code actions and save serialization
**Files:** document operations, controller, `RenameDialog`/picker/EditorPane; tests; Engine edit staging and peer tests. Live TypeScript coverage is only Task 14 (no live claim here).
**Interfaces:** request-time version/hash anchors before the LSP call; whole-set validation against open versions and indexed unopened hashes; reject resource ops, command-only or edit+command actions, resolve-required actions, outside/protected targets and >20 files. Accept `changes` with anchors when the server omits `documentChanges`. Stage/load closed targets without writing, validate all, then open dirty tabs and apply atomically; failure changes nothing. Rename uses prepareRename when advertised, else calls rename directly if supported. An in-flight workspace edit blocks overlapping saves on every affected tab. Formatting
applies validated edits as dirty; format-on-save runs before save and falls back to saving
unformatted with a non-blocking notice if failed/unavailable. Queue serializes save/format/
auto-save/workspace edits (one write, no overlap). Multi-file saves are explicit per-file
reports, never atomic. Code actions are explicit literal edit-only; disabled reasons for
command-only/composite/resolve-required; never send resolve/executeCommand. Auto-save is
off by default, stops on conflict and obeys locks/read-only.
- [ ] **Red:** rename open+unopened/missing versions/anchors/whole-set failure/disk change/21-file cap; **prepareRename advertised and unsupported fallback; `changes` when documentChanges is omitted**; resource/composite actions with explicit disabled reasons; quick fix without resolve; format/range and format-on-save fallback; save during format exactly once; **in-flight workspace edit blocking overlapping saves on affected tabs**; auto-save conflict; lock/read-only refusals; per-file reports and no direct write; axe/keyboard rename and action pickers. Expect FAIL.
- [ ] **Green:** implement staging, coordinator, dialogs and Engine anchoring; no server
  edits, watchers or second save path.
- [ ] **Verify:** mutation/format/code-action/EditorPane/peer suites pass. Commit.

## Task 12: Commands, keymaps, editor settings and multi-cursor
**Files:** command registry, `editor/{settings,keymap}.ts`, keymap/settings/palette/
CodeEditor/EditorPane/App; tests; migrate existing global map.
**Interfaces:** one palette/keymap registry with canonical chords, scope, availability,
validation, conflict reporting and reset. Precedence: modal → focused CodeMirror scoped map
→ editor command map → global app map → browser; `defaultPrevented` respected and no
double action. Mod-G yields to find-next while find is open; editor Mod-K bridges to
project search, not delete-line; Mod-Shift-M opens Problems (only lint surface); Ctrl-Space
is completion. Defaults: Mod-G line, Mod-Shift-O file symbols, Mod-T workspace symbols, F12
definition, Shift-F12 references, F2 rename, Shift-Alt-F format, Mod-. code actions,
Mod-Shift-M Problems, F8/Shift-F8, save Mod-S. Add multi-cursor/line/comment commands
(Mod-Alt-Up/Down, Mod-D, Mod-Shift-L, Mod-/, Alt-Up/Down, Shift-Alt-Up/Down, Shift-Mod-K)
while retaining CodeMirror selection. Settings are wrap, tab size, insert spaces, font
size, auto-save, format-on-save, reset; preserve visuals, save/format off by default, live
via compartments without recreating the editor.
- [ ] **Red:** precedence with modal/find/open editor/global, Mod-G both states, Mod-K, `defaultPrevented`, conflicts/rebind/reset/persistence, Ctrl-Space, F8, multi-cursor **primary-selection rule and Alt-`/Alt-i alternatives**, palette entries; live settings/no recreation, locks/read-only, queue use and reset; axe/keyboard Editor settings and KeymapDialog. Expect FAIL.
- [ ] **Green:** migrate commands/keymaps, implement dialogs/settings/multi-cursor; no
  project editor-pref overrides and no save bypass.
- [ ] **Verify:** keymap/commands/settings/App/CodeEditor tests pass. Commit.

## Task 13: Trust prompt, Language servers dialog and one status view
**Files:** `LanguageServersPanel`, new `LanguageServersDialog`, `TrustPrompt`, `LspStatus`,
`IndexDialog`, App/palette/styles; tests and axe.
**Interfaces:** one `LspServerView` for dialog/status/capability/Index dialog. Dialog lists
global enable/command, project override, detected executable, effective command, state/
phase/reason, post-ready version, capabilities, grant/decline/revoke, sanitized last error
and secondary index detail; missing server hints with no download. Reuse the one server
form. Prompt copy names server/executable/argv/cwd/project and disclosure; initial focus
“Not now”; Escape/close = decline, never grant; decline persists/suppresses; explicit
dialog grant required. Grant/decline/revoke keyboard operable; revocation discoverable and
stops both pools. CapabilityBadge and aggregates use the same state; never say ready when
disabled/missing/needs approval; label index readiness separately.
- [ ] **Red:** prompt copy/focus/Enter/Escape, persistence, grant/revoke/re-prompt on
  command change, background no-prompt, all states/slow start, one form/no duplicate,
  install hint/no install action, index-detail separation, all entry points, keyboard and
  axe, capability consistency. Expect FAIL.
- [ ] **Green:** implement dialog/prompt/status and migrate IndexDialog; rendering never
  starts/installs anything.
- [ ] **Verify:** server UI/IndexDialog/CapabilityBadge/App/a11y tests pass. Commit.

## Task 14: Live TypeScript, regressions, package and documentation
**Files:** `fixtures/typescript-lsp/`; date-stamped live-check and release records under
`docs/research/` and `docs/release/`; README/program/status/SBOM/notices/plan/ledger.
- [ ] **Full gates:** `cargo fmt --all -- --check`; `cargo test --workspace` after
  `cargo build -p engine-lsp-test-server`; `cargo clippy --workspace --all-targets -- -D
  warnings`; `(cd ui && npm exec tsc -- -b)`; `npm --prefix ui test -- --run`; `npm
  --prefix ui run lint`; `npm --prefix ui run build`. Record exact counts/warnings; no
  skipped gate is a pass. Confirm no phase-3 import, no network/install path, no server
  bundle and no leftover processes.
- [ ] **Live TypeScript:** on an isolated copy of the project fixture **and an isolated Elucid data directory** under the program rule, with the resolved server path, version and argv recorded and no Elucid install, verify first-open trust/grant; type-error diagnostics; auto-import additionalTextEdits only through `completionItem/resolve`; hover; cross-file definition/references; rename across open/unopened files; document/range formatting and format-on-save failure fallback; a complete quick fix without action resolve; Outline/breadcrumbs/go-to-line/go-to-symbol; Problems navigation; multi-cursor; `.jsx`/`.tsx` ids and an emoji position; no-server and denied-trust paths; no leftover server after switch/exit. If the server is absent, mark the gate blocked and never green; **phase 4 cannot close while this live gate is blocked**.
- [ ] **Regressions and contract:** run 2A terminal, 2B tests/migrated lanes/commands/reveal,
  M1C index/fallback and save guards; new axe/keyboard themes; the phase-5-style consumer
  contract (locks, paused restore) and one registry/host inspection.
- [ ] **Package/docs:** build unsigned packages via the established Tauri flow
  (`tauri build --ci --bundles deb,rpm,appimage,pacman` after UI/JVM/SBOM preparation),
  verify hashes/launch and changed-artifact install evidence; refresh `cargo-deny`, npm
  audits, SBOM/notices. Record limits: no OS sandbox, no executable-content hash, no
  Windows LSP, macOS orphan window until next start, two processes when both pools use one
  server. Update README/program/release/live-check/plan/ledger; state phase 5 is not
  delivered; commit (do not sign/publish/push).

## Risks and mitigations

- **2B/phase-3 drift:** 2B Task 5 is committed at b4b191a but Tasks 6–10/UI/package and phase 3 are not delivered; phase 3 reserves schema 13. Task 0 re-reads landed names, records the actual schema head and blocks until both close/package; phase 4 must use the next free migration (expected 14), never a duplicate 13.
- **Missing live server/closure:** the gate depends on a user-installed tool and a user could have no server; it can be blocked but not green, and phase 4 cannot close while blocked. Server versions vary; record resolved path/version/argv and isolate Elucid data. Missing features are explicit failures, not installs.
- **Environment compatibility:** a narrow allowlist may remove a version-manager/venv
  variable; report it clearly. Expanding the list needs an explicit reviewed change.
- **Trust limitations:** path/argv trust is not a content hash or a sandbox; replacing a
  binary at the same path can retain approval. Prompt copy/docs must state it.
- **Lifecycle complexity:** groups, propagation, orphan cleanup, restart, idle and exit can
  leave zombies or stale diagnostics; peer tests and Unix scope limit it, macOS may leave
  an orphan until next start, Windows remains unsupported.
- **Backpressure:** a slow webview could grow memory or block the reader; bounded queues,
  coalescing, a reserved overflow event and fail-focused tests are gates.
- **Editor refactor:** extracting the registry and transaction path can break save hashes,
  dirty guards, line endings or 2B decorations; keep behavior tests first and migrate 2B
  explicitly.
- **Persistence and privacy:** the ledger/trust can outlive a session; use owner-only app
  data, argv digests, atomic writes, identity checks and cleanup. Never persist diagnostics,
  logs, handles or server output in project data.
- **Two heavy servers:** editor + index processes may use significant memory; measure in
  Task 14 and revisit in phase 6, without silently merging pools.
- **Dependencies/package:** `process-wrap` adds a Rust component; `@codemirror/lint` becomes
  direct. Licence/SBOM/notice and package checks are completion gates; no server is shipped.
