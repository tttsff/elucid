# Editor and code intelligence (LSP) — phase 4 design draft

> **Approval / Task 0 addendum (2026-12-26):** P4-1..P4-14 recommended defaults,
> including sequential UTF-16 `didChange`, bounded versioned `completionItem/resolve`,
> tokenized phase-5 write locks and approved phase ordering, are accepted. The
> earlier draft-only status and the spec's historical 1–10 decision list are
> superseded by the P4-1..P4-14 decision brief. Phase 3 has no API dependency on
> phase 4; phase 4 must not import phase-3 APIs.

Date: 2026-12-22. Status: **approved for execution 2026-12-26 at baseline `a00249e`; P4-1..P4-14 recommended defaults accepted**.
Repository: `/home/elam/Developer/engine/.worktrees/engine-0.1`, branch
`build/engine-0.1`, HEAD `9eccc82`; visible product Elucid, package/binary identity
Engine, version remains `0.1.0`. Only the existing worktree/branch is used (no new
branch/worktree), and there is no new Engine remote transport/listener; "no remote"
does not prevent a trusted local server or its project toolchain from using the
network. This is spec-preparation only: no product code, repository edits, tests or
builds.

**Phase sequencing.** Phase 2B is in progress as of this session; at the `9eccc82`
baseline its Test Explorer UI and `EditorOpenRequest` reveal fields are not yet in
the tree. The program design records phase 4 as depending on the phase-2 bottom
panel and having **no dependency on phase 3**
(`docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md:100`).
Phase 4 has no functional dependency on phase 3. Implementation follows the approved
phase order — after phase 2B is closed and packaged and after phase 3 — but must not
import phase-3 APIs or block on phase-3 features; that is process order, not a
technical prerequisite. Phase 4 starts implementation only after this spec is
approved and the phase-2B interfaces it consumes have landed.

## 1. Status, scope and non-goals

**Scope.** Raise the existing CodeMirror 6 editor to a VS Code-class surface with
LSP as the language-intelligence source: diagnostics, completion, hover,
definition/type definition, references, rename, document/workspace symbols,
formatting and code actions; a project Problems list and editor markers;
go-to-line/go-to-symbol, outline/breadcrumbs and Quick Open integration; VS Code-like
keybindings, shortcut editor and a complete editor settings area; multi-cursor
discoverability; project-scoped server trust/settings; and visible, safe failure
states. Phase 4 also owns the workspace editor-state APIs and extension points that
phase 5 consumes: open text documents, active document, cursor/line/column/scroll,
reveal, read-only state and per-document write locks, open-document requests, sidebar
view registration, a gutter/decoration lane registry and command/keybinding
registration (§6.1); phase 5 must consume them and must not modify `CodeEditor`
directly. Success means these work against a real TypeScript project while a disabled,
missing, denied, failed or crashed server leaves the existing editor, terminal,
tests, save guards and indexing usable.

**Relationship to 2A/2B.** Phase 2A delivered the generic `BottomPanel` and terminal
workspace; 2B adds the Tests view, test decorations, reveal fields and the
`Test Results` tab. Phase 4 adds only the `Problems` tab to the same panel. Terminal,
Test Results and Problems coexist with current tab identity, keyboard behavior,
maximize/resize and keep-mounted contents; test failures are not LSP diagnostics.
2B's spec leaves "a complete editor settings area" to phase 4
(`2026-12-21-test-explorer-design.md:467-470`). Phase 4 adopts 2B's landed tab IDs,
reveal props and command handling rather than reverting or duplicating them. The
2B interfaces are absent at this baseline; the implementation plan must record the
exact interfaces it rebased on.

**Non-goals.** No VS Code fork, Monaco replacement, extension API or copied
proprietary editor code/brand assets. No bundled/vendored/auto-installed servers,
marketplace, custom/unlisted server definitions or network lookup/install. No
DAP/debugging, test-runner changes, Git gutter/diff, Markdown/media preview,
project-wide replace, agent context work or phase 5/6 features. Phase 4 ships no
phase-5 features (no Git view/lane, previews/media/diff tabs, replace or workspace
restore); it ships only the editor-state extension points phase 5 consumes. No session daemon,
multi-window LSP, remote/network LSP, multi-root workspaces, untitled documents or
non-`file:` URIs. No LSP-driven file create/rename/delete,
`workspace/executeCommand`, server-initiated edits or dynamic watchers. No pull
diagnostics, semantic tokens, inline hints, code lenses, document links, signature
help or advance snippets without separate approval. No OS sandbox, diagnostic
persistence across restarts or agent access to LSP diagnostics. Definition and
reference targets outside the single project root (Go GOROOT, Python stdlib/venv,
Rust toolchain sources, JDK/global packages) are refused; there are no read-only
external roots in phase 4.

## 2. Current state and seams (evidence)

- `ui/src/components/CodeEditor.tsx:297-322` is CodeMirror 6 with `basicSetup`, lazy
  grammars and one `Mod-s` binding; no LSP requests, diagnostics, editor settings or
  editor command map. It exposes no cursor/selection/scroll/read-only API. CodeMirror's
  search, lint and multiple-selection keymaps exist but are not surfaced in the app.
  `ui/src/keymap.ts` / `KeymapDialog.tsx` are a global map with localStorage
  persistence and no editor section.
- `ui/src/components/EditorPane.tsx:75-100,326-345,531-570,1419-1439` owns tabs,
  buffers, dirty guards, external write checks, line endings, save hashes and the
  shared panel; it mounts CodeMirror only for the active tab and stays mounted while
  other Code tabs hide (`CodePane.tsx:438-447`). `EditorTab` has no cursor/selection/
  scroll field, and its CodeMirror view has no supported cursor API. `BottomPanel.tsx`
  is generic with keep-mounted tabs (`:14-28,185-208`); `EditorPane.tsx:68` currently
  passes only Terminal. At this HEAD the 2B UI/reveal fields and persisted Explorer/
  Tests switch are absent; the 2B plan persists that switch as a hard-coded two-view
  control rather than a registered view list. App `Diagnostics`/`DataDialog` are not
  code Problems.
- The LSP subsystem (`crates/languages/src/lsp/`) is an opt-in read-only index
  provider. Its client permits only symbols/definitions/references/type
  definitions/hover/call hierarchy (`client.rs:51-66`), explicitly rejects rename
  and server edits, handles one pending request, discards notifications
  (`client.rs:559-650,832-899`), advertises UTF-16 only with
  `applyEdit:false`/`configuration:false` (`client.rs:1052-1105`) and accepts
  capability-registration requests without honoring them (`client.rs:1000-1008`).
  Its response matching expects numeric IDs and can block its read loop while
  enqueuing a server-request reply. It cannot receive diagnostics, completion,
  rename, formatting or code actions as-is.
- The current LSP spawner overrides only `PATH` and inherits the rest of the user
  environment (`client.rs:244-250`); there is no documented child-environment
  allowlist. M1C's manager lazily starts only user-enabled servers for matching
  index files, reuses sessions and writes read-only UCM facts (`manager.rs:120-320`).
  Its catalog is five user-installed descriptors (`catalog.rs:13-44`). Spawning is
  shell-free with canonical cwd, sanitized PATH, project-binary refusal and bounded
  frames/timeouts/process groups (`crates/languages/src/lsp/{command,protocol,client}.rs`).
- Settings are global SQLite rows (`0004_language_servers.sql`,
  `crates/store/src/lib.rs:928-965`) with no project scope; the only UI is inside
  the Index dialog (`IndexDialog.tsx:531-534`). The panel states servers are
  user-installed and Elucid never downloads them or runs repository commands
  (`LanguageServersPanel.tsx:189-203`). `.jsx` is detected as language `javascript`
  (`crates/languages/src/detect.rs:11`) while the manager's language-id mapping is
  path-independent and lacks `javascriptreact` (`manager.rs:875-886`).
- Tauri uses typed `invoke` plus `Channel<T>` streams (`ui/src/api.ts:447-512`), not
  shells/event plugins. The exit handler stops terminals, the agent turn and the
  active session but not LSP servers (`apps/desktop/src-tauri/src/lib.rs:187-199`).
  The global window key handler does not check `event.defaultPrevented` and only
  skips unmodified keys in editable targets (`ui/src/App.tsx:1472-1542`); global
  `Mod+K` search overlaps CodeMirror's Emacs-style `Ctrl-k`/`Mod-k`
  delete-to-line-end binding on Linux/macOS.
- The test-only peer already supports crash/hang/no-references/outside-definition/
  request-edit/flood modes (`crates/lsp-test-server/src/main.rs:67-90`); M1C tests
  cover project-binary refusal, missing/crashing fallback, project-switch shutdown
  and settings persistence.

## 3. LSP architecture

### 3.1 Where the client lives, transport and concurrency runtime

| Option | Strengths | Costs / risks |
| --- | --- | --- |
| **Rust Engine** (extend `engine-languages`; Tauri is thin) | Reuses tested process/path/URI/position policy; no webview process-spawn power; one lifecycle per project/window; fits Engine service and phase-6 daemon direction. | Needs a multiplexed protocol core and typed normalizers in Rust; no direct reuse of VS Code's JS client. |
| TypeScript client in webview | Mature JS protocol libraries; close to CodeMirror. | Requires Tauri shell/process permissions and bypasses executable policy; lifecycle tied to window reload; future daemon migration and duplicate policy. |
| Node/JS sidecar | Could reuse `vscode-languageclient`. | Adds/bundles a runtime or Node requirement; packaging, update, licensing and supervision cost; same trust/path policy needed. |

**Recommendation:** protocol client in the **Rust Engine**. `crates/languages/src/lsp`
gains a multiplexed editor-session core; `crates/engine` owns project sessions,
trust, settings, diagnostics and event fan-out; Tauri exposes typed commands and one
event channel. The UI never speaks JSON-RPC, supplies a method name or spawns a
process. **Transport: stdio** Content-Length JSON-RPC, as LSP expects and M1C uses;
it avoids listeners/ports/authentication and reuses process-group cleanup. Socket
transport adds local management for no phase-4 benefit; socket-only servers are
unsupported.

**Concurrency model (decided, not a post-approval gate).** `engine-languages` stays
synchronous and runtime-free: each editor session is a std-thread actor (one actor
loop plus reader and writer threads) owning the child, pending requests,
capabilities, documents and timers via bounded channels. The Engine's existing
Tokio tasks bridge to it with typed commands and oneshot results
(`spawn_blocking`/channels as needed) and fan out events over the Engine's existing
async channels. No Tokio dependency is added to `engine-languages`; the M1C blocking
collect path remains unchanged.

### 3.2 Lifecycle, supervision, cleanup and restart

- One long-lived **editor session per (project root, server id)**, started lazily
  only when enabled, installed, trusted for the project and an open document matches.
  A session actor owns the process, reader/writer queues, pending requests and
  open-document versions; multiple requests may be in flight.
- Spawn exactly as M1C: argv array, absolute executable outside the project,
  project-root cwd, sanitized PATH, own process group, bounded queues, no shell or
  repository script. The child environment is built per §4, not inherited wholesale.
- Bounded defaults (injectable in tests): initialize has a per-descriptor **soft
  budget** (initial defaults: 30 s; 120 s for JDTLS and rust-analyzer) and a 10-minute
  hard cap. Exceeding the soft budget keeps the session `starting` with a slow-start
  reason; requests fail cleanly, the server is not killed or restarted, and it may
  still become ready later. Hard cap, user cancel or process exit fails it with manual
  Restart; initialization failure never drives an automatic restart loop. Ordinary
  requests use 10 s, shutdown 3 s, frame 16 MiB. The read-only index pool keeps its
  bounded collect deadlines but may use the same per-descriptor initialize budgets.
- Cancel superseded requests, document changes/closes, project switch and exit via
  `$/cancelRequest`; ignore late responses and stale diagnostics. A request timeout
  does not kill the server. Protocol errors, malformed frames, closed pipes or a
  blocked reader/writer are hard failures and terminate the process group.
- **Idle lifetime:** after the last matching open document closes and no request is
  in flight, an editor session stops after a 10-minute idle grace and clears its
  diagnostics/outline; any later need starts it again. The restart budget key is
  **(canonical project root, server id, trust fingerprint)**. Unexpected exit while
  documents are open gets at most one automatic restart per key in a rolling five
  minutes with backoff; the next failure becomes `failed` with manual Restart.
  Settings/trust changes and manual Restart reset the budget; five continuous
  minutes ready also reset the automatic allowance.
- Normal shutdown uses bounded LSP `shutdown`/`exit`, then process-group termination.
  Project switch, disable, trust revocation, window close and app exit close
  explicitly. The Tauri exit handler must close both LSP pools beside terminals,
  agent and session shutdown.
- **Crash/parent death and platforms.** The phase-4 platform target is Unix:
  Linux with full process groups and macOS with Unix process groups. On Linux the
  spawned child gets `PR_SET_PDEATHSIG` (SIGKILL) where available, and the client
  records an operational ownership ledger (PID/PGID, process start identity, boot ID,
  server id, project, resolved command) so the next app start can terminate still-
  matching owned groups after an unclean parent death, including grandchildren. On
  macOS the same ledger is the fallback (no `PR_SET_PDEATHSIG`); an orphan may live
  until the next app start. Verify identity before killing; never kill a reused PID.
  Windows process-group support is a no-op today and is **not supported or claimed**
  in phase 4; Windows needs job objects/tree cleanup before eligibility.

### 3.3 JSON-RPC ownership, server requests and flood bounds

- **Message ownership.** Only a response (no `method`, matching client-requested
  `id`) completes a client request. Server requests carry their own IDs and their
  replies must preserve the exact JSON type/value, including string and numeric IDs;
  IDs are independent per direction. The client uses fresh, never-reused IDs.
  Batches are rejected. Unknown/stale response IDs are ignored; malformed frames fail
  the session. The current numeric-only response matching and blocking reply path in
  M1C are not used for editor sessions.
- **Server-request allowlist:** `workspace/configuration` (return safe empty/null
  settings, bounded item count), `workspace/workspaceFolders` (single folder) and
  `window/workDoneProgress/create` (bounded token tracking; progress notifications
  may be ignored). Refuse `client/registerCapability`, `client/unregisterCapability`,
  `workspace/applyEdit`, `window/showDocument`, `window/showMessageRequest` and all
  unknown requests with JSON-RPC method-not-found. Dynamic registration is not
  advertised; accepting a registration would promise watchers/refresh handling that
  this phase does not provide. Unknown notifications are ignored or go to bounded
  logs, not to the UI as trusted instructions.
- **Bounds:** cap in-flight client requests, pending server requests/replies,
  progress tokens, queued notifications, queued diagnostics and per-event-batch size.
  The reader never blocks on a writer or on event fan-out. Diagnostics are coalesced
  per (server, document) and may replace older entries; other overflow is a bounded
  session failure. A server that stops reading stdin while flooding requests must not
  block response reads, grow the UI queue without bound or leave an unresponsive
  viewer; the session fails and its process group is reaped within the bound.
- Server-request replies and outbound client requests use the same bounded writer;
  failure to enqueue within a deadline fails the request/session as appropriate. Do
  not enqueue server replies without a bound (the current reader's blocking send is
  not acceptable). Client request IDs are never exposed to the UI; the Engine issues
  opaque UI handles (§6).

### 3.4 Workspace, document sync, positions and capability matrix

- **Workspace:** single active canonical project root. The UI sends project-relative
  paths; Engine maps to percent-encoded local `file:` URIs (reusing `uri.rs`), sends
  one workspace folder, and rejects outside paths, symlink escapes, non-file URIs and
  untitled documents. **Multi-root is unsupported**; monorepos are one root. Existing
  protected VCS/Engine-data paths and the 2 MiB editable-file cap still apply.
- **Sync decision — incremental for editor traffic.** The UI sends an ordered
  `contentChanges` array. LSP applies the array **sequentially**: each change's range
  is resolved against the document state produced by all preceding changes in that
  notification, not against the pre-notification document. The webview computes those
  sequential ranges where CodeMirror offsets are UTF-16; where that is costly for a
  multi-cursor transaction it may coalesce to a single replacement range. Engine
  revalidates and applies the array sequentially to its in-memory snapshot, then
  adapts: an Incremental server receives the validated sequential array; a Full
  server receives the resulting full text as one change. A server advertising
  `TextDocumentSyncKind.None` is unsupported for editor intelligence. Opening sends
  full text. Reconnect/restart sends `didOpen`; a mismatch can be repaired by an
  explicit full resync (a full-document ranged change for Incremental servers).
  Version increments once per accepted batch. Full-text resync is the fallback, not
  the normal path. A multi-change batch test uses a second range that is valid only
  after the first change; a 2 MiB rapid-typing test must show no whole-document
  payload on the incremental path and record latency.
- **Validation layer:** the webview computes coordinates, but **Engine revalidates
  independently** using a UTF-16-aware Rust helper. Each change is validated against
  the snapshot as it stands after the preceding changes in that notification; ranges
  must be in bounds and must not split surrogate pairs. If any change in a batch is
  invalid, the whole notification is rejected, Engine's mirror is unchanged and
  nothing is forwarded to the server (the UI resyncs with the current version).
  Lines count CRLF-normalized LF
  content. The helper converts to byte offsets only internally; it never reuses UCM
  byte columns for editor positions. Out-of-range, split-surrogate, stale or failed
  sequential changes are rejected with the expected version. Tests include a
  sequential multi-change batch, emoji/surrogate pairs, CRLF, tabs, out-of-range and
  stale changes. Servers selecting any encoding other than UTF-16 are failed visibly;
  never guess or convert implicitly. Language ids are path-aware (`.jsx` →
  `javascriptreact`, `.tsx` → `typescriptreact`), including the M1C mapping and catalog
  matching; the editor must not send a stale generic id.
- **Versioning/state:** The workspace text-document registry (§6.1) owns each open
  document's URI/path, path-aware language id, content, monotonic version, saved
  content/hash, dirty, read-only, cursor/scroll and line-ending state; Engine's LSP
  service keeps an in-memory mirror only for protocol sync and validation. The
  registry's version is the LSP `didOpen`/`didChange` version: `didOpen` starts at 1,
  each accepted change batch increments once and `didClose`/reopen resets it. `didSave`
  is sent only when the server advertises save support. External disk changes reach
  LSP only after the normal editor reload/conflict path. File create/rename/delete
  close old URIs, open new ones and clear stale diagnostics.
- **Capability matrix.** The peer must assert the exact advertised set; every row
  must have a parser/application owner and peer/live coverage.

  | Area | Client advertises / behavior | Application + tests |
  | --- | --- | --- |
  | Sync | `synchronization`: no dynamic registration, no willSave, didSave supported, no willSaveWaitUntil; Full/Incremental accepted; None unsupported; UTF-16 only | Engine applies incremental change batches **sequentially**; Full adaptation; `didOpen`/`didClose`/optional `didSave`; multi-change sequential, emoji/CRLF/out-of-range/stale tests; 2 MiB latency |
  | Diagnostics | `publishDiagnostics`: versionSupport, relatedInformation and tagSupport true; push only, no pull | Versioned replace; unversioned clear-on-change; severity/tag/source mapping; caps/coalescing; Problems/CodeMirror tests; peer |
  | Completion | `completionProvider`; additionalTextEdits and `completionItem.resolveSupport` for additionalTextEdits/documentation/detail; documentation markdown/plain; no snippet, InsertReplace or itemDefaults support | Versioned, bounded resolve of the selected/accepted item using an Engine-retained item handle; completion is not applied until required resolve succeeds; additionalTextEdits validated against the version; auto-import live TS |
  | Navigation | hover markdown/plain; definition and typeDefinition linkSupport true; references include declarations; hierarchical document/workspace symbols | Normalize Location/LocationLink/array/hierarchical; outside-project targets refused; multiple-target picker; peer/live TS |
  | Rename / WorkspaceEdit | `prepareSupport` true; `workspace.workspaceEdit.documentChanges` true, `resourceOperations` empty, `failureHandling: abort` | Accept `changes` or `documentChanges`, anchored per §5; reject resource operations; whole-set validation; peer/live |
  | Formatting | document and range formatting; no dynamic registration | Validated buffer edits; format-on-save failure fallback; serialized saves; peer |
  | Code actions | `codeActionLiteralSupport` true; `disabledSupport` true; no code-action resolve or command execution | Only complete edit-bearing literal actions apply; command-only and edit+command actions disabled; live TS quick fix |
  | Workspace/server requests | workspaceFolders/config true; applyEdit false; dynamic registration false; no watchers; server-request allowlist of §3.3 | Configuration returns safe empty settings; unsupported requests/registrations refused; protocol tests |

- **Deliberately unadvertised:** signature help, pull diagnostics, semantic tokens,
  inlay hints, code lens, document links, dynamic registrations, file operations,
  resource operations, snippets, InsertReplaceEdit, completion item defaults,
  code-action resolve, and any server-side command execution. Clients send no
  code-action resolve or `executeCommand` requests; `completionItem/resolve` is sent
  only for an advertised `resolveProvider` session as specified below.
- **When a server omits/ignores a capability:** missing diagnostic version support
  falls back to clear-on-change; missing/ignored `documentChanges` leaves `changes`,
  which is still anchored by Engine's captured versions/hashes; a Command-only code
  action cannot be executed and is shown unavailable; a completion item from a
  resolveProvider session is not applied until its required resolve succeeds, and a
  failed/invalid resolve disables that item with a reason rather than applying an
  incomplete item; code-action items requiring resolve stay unsupported; missing
  prepareRename calls rename directly if rename is supported; no didSave is sent if
  unsupported. These are explicit fallbacks, not capability assumptions.

### 3.5 Relationship to M1C index sessions

Keep the read-only M1C manager and the editor runtime as **separate session pools**,
sharing catalog, command/path safety, environment policy, protocol core (including
message/server-request rules) and position/URI helpers. This preserves UCM snapshot
semantics and M1C's read-only allowlist; one server should not hold saved-snapshot and
unsaved-buffer versions of a URI simultaneously. The cost is a second process when a
heavy server is enabled for both surfaces; measure it in verification and revisit a
shared daemon service in phase 6. Both pools obey project trust, settings and the
same lifecycle/cleanup policy.

## 4. Server supply, trust, settings and security

### Supply and configuration

- All catalog servers are **user-installed external tools**; the app ships descriptor
  data only. No server/runtime is bundled, downloaded or auto-installed. Detection
  resolves executables without starting them; version comes from `serverInfo` after a
  trusted start. Missing servers show the expected command/install hint, never a
  download button. Elucid never launches a project-local binary, repository command,
  PATH entry or repository-provided command/args/environment. A user-installed server
  may itself read `tsconfig.json`, `pyrightconfig.json`, `rust-analyzer.toml`,
  `.cargo/config.toml`, Maven/Gradle files, plugins or project scripts and may write
  caches/build outputs; that is project-code execution under user authority and must
  be disclosed by the trust prompt. Network auto-install remains off unless explicitly
  decided (§9).
- **Settings:** global user enable, command override and detection; per-project trust
  plus optional command override, stored as user-owned app data in the app DB keyed
  by canonical root/server (new migration after the current head), never in the
  repository. Language-specific initializationOptions/environment editing is not in
  phase 4; arguments may go through the command override. Editor prefs/keymap stay
  user-global localStorage. Trust/settings are the only persisted **user** LSP data;
  the crash-recovery ownership ledger is a separate operational runtime record, not
  project content or user settings, and is removed after clean shutdown.
- The existing `LanguageServersPanel` remains the single server form. Promote it into
  a discoverable Language servers dialog reachable from status bar, palette and Index
  dialog; distinguish global/project scopes and show one row per server with runtime
  state, capabilities, effective trust, startup phase and last error. Do not show
  conflicting server states in different dialogs. Extend `language_servers`/
  `set_language_server` compatibly for project trust/overrides and update DTO
  consumers/tests deliberately.

### Trust prompt, keys and disclosure

- Require **per-project, per-server trust** before any editor or index LSP process.
  The first prompt appears when a matching document is opened in the editor; it is
  skipped if the server is disabled or missing. Background index scanning never
  prompts and skips untrusted servers. The prompt names the server, resolved
  executable, argv, cwd, project, and states that the server may read project config,
  run project toolchains/build scripts/plugins, write project caches/build outputs,
  access the network and runs with the user's OS authority without sandboxing. It
  states that the first grant also lets the saved-index pool use the server.
  "Allow in this project" is the explicit grant; **initial focus is "Not now"** so
  Enter does not grant. "Not now" records a declined decision and suppresses repeated
  prompts until the user explicitly grants via the Language servers dialog (or status
  entry that opens it); both pools stay skipped while declined. Revocation is
  discoverable and stops both pools, clears diagnostics and requires re-grant.
- Trust key: canonical project root + server id + command fingerprint (canonical
  resolved executable path and exact argv). Command changes invalidate trust and
  require re-approval. This phase does **not** hash executable contents; replacing a
  project directory or executable at the same path can retain an earlier approval.
  Document that limitation, show trust/revocation clearly and re-prompt on command
  changes. If a content fingerprint is added later, define exactly which bytes are
  hashed before adopting it.

### Child environment (Critical policy)

- Build the child environment from an **explicit allowlist**, not inherit-and-scrub.
  Allow only: `HOME` (and platform equivalents), `TMPDIR`/`TMP`/`TEMP`, the sanitized
  `PATH`, locale variables, XDG directories, and a documented toolchain-discovery set
  for the five catalog servers (for example `JAVA_HOME`, `RUSTUP_HOME`, `CARGO_HOME`,
  `GOPATH`, `GOMODCACHE`, `GOROOT`, `NODE_PATH`, `NPM_CONFIG_PREFIX`; the plan pins
  the exact names). No arbitrary inherited variables; no credential/proxy variables,
  `LD_PRELOAD`, `LD_LIBRARY_PATH`, `DYLD_*`, `NODE_OPTIONS`, `JAVA_TOOL_OPTIONS` or
  `PYTHONPATH` by default. Keep an exact **deny list as defense**, including every
  `ENGINE_*` variable (notably `ENGINE_AGENT_TOKEN`, `ENGINE_OTLP_TOKEN`,
  `ENGINE_SESSION_ID`, `ENGINE_SPEECH_API_KEY`, `ENGINE_TTS_API_KEY`, recorder/OTLP
  endpoint/header variables), provider/cloud keys, `SSH_AUTH_SOCK`/
  `SSH_AGENT_PID`, `KEENABLE_API_KEY` and proxy credentials. Any variable not allowed
  is absent. No credential/environment passthrough is added in phase 4; a future
  project-scoped, user-visible environment/credential setting would have to name the
  variables, use OS keychain storage where available, and never be repository-sourced.
- This is defense in depth, not a sandbox: a server can still read files under HOME
  (including credential files) and run project code. The trust prompt must not claim
  otherwise. Sanitize bounded stderr/last-error text: strip ANSI/control codes,
  redact values of known sensitive variables and credential-shaped tokens, never
  persist logs. Tests set canary user/Engine variables in the parent and use a peer
  that echoes its environment; none may reach the child. Tests also verify the useful
  allowlisted variables still reach it.

### Spawning and server-output safety

- Spawn with argv arrays, absolute executable outside the project, project-root cwd,
  sanitized PATH, the §4 allowlist, own process group and bounded queues. The server
  and project toolchains it invokes still run with user OS authority; no OS sandbox
  is added in phase 4.
- Treat all server output as untrusted: bound frames/counts/text/log buffers and
  reject/truncate with visible reasons. Never render Markdown, logs or errors as
  HTML. Hover/completion docs use a strict safe renderer (text, code spans/fences,
  basic emphasis; raw HTML escaped/ignored; links inert and never auto-opened).
  Unknown notifications are ignored, not treated as instructions. Results may
  navigate only to files allowed by the safe project-file policy; reject outside URIs,
  protected locations, symlink escapes and over-cap files.
- No LSP-derived text edit reaches disk except through the normal editor save path;
  the server process itself can still write caches/build outputs. Always refuse
  server-initiated `workspace/applyEdit` and command-only/edit+command code actions;
  never send `workspace/executeCommand`. Validate every edit against the request-time
  anchors described in §5 before applying any part. Malformed/oversized output fails
  the server and stops its process group without crashing the UI.

## 5. Feature surface

- **Diagnostics and Problems.** Consume `textDocument/publishDiagnostics` (severity
  1-4 → error/warning/information/hint; missing severity = error; message/source/code/
  tags/related-information retained within caps). Advertise diagnostic version,
  related-information and tag support; drop a version that does not match the current
  document; if the server omits versions, clear that document's old diagnostics on
  change and await a new publish. Accept only project-valid URIs/ranges and map to
  CodeMirror lint diagnostics, underlines/gutter markers, the Problems list and status
  counts. Clear on stop/crash, idle stop, revoke, close/rename/delete, project switch
  and exit. Problems groups by file, filters by severity/source, shows counts/source
  and opens the location on selection/Enter. F8/Shift-F8 navigate diagnostics;
  status-bar counts are accessible buttons. Do not auto-open Problems on every
  publish.
- **Completion.** **Ctrl-Space on every platform** (CodeMirror's completion chord;
  Cmd-Space is macOS Spotlight and is not a default) plus automatic completion after
  identifier/trigger characters, debounced, superseding/cancelling older requests.
  Use CodeMirror's completion UI; map kinds/labels/detail/sort/filter text, safe
  documentation, `textEdit` and `additionalTextEdits` when valid for the version.
  Advertise `completionItem.resolveSupport` for `additionalTextEdits`, documentation
  and detail. This is required for the TypeScript gate: typescript-language-server
  advertises a resolveProvider and supplies auto-import `additionalTextEdits` only via
  `completionItem/resolve`. If the server advertises `resolveProvider`, Engine retains
  the original item behind a completion/item handle and a source document version; the
  UI resolves
  the selected/accepted item, acceptance waits for that resolve, and the resolved
  additional edits are validated against the same version. Resolve is versioned,
  bounded (one outstanding per completion session, capped item/response counts and
  bytes, timeout, cache, invalidated by document change/close) and never takes raw LSP
  item data from the UI. A failed or stale resolve disables that item rather than
  applying it incomplete. No snippet, InsertReplace or itemDefaults support is
  advertised; if such an item arrives it is shown/dropped with a reason rather than
  inserting raw syntax or silently misreading it. Keep the in-buffer fallback when no
  server exists and de-duplicate labels. Automatic requests fail silently/stale; only
  explicit commands show transient errors. The live TypeScript check must show
  auto-import `additionalTextEdits` obtained through `completionItem/resolve`.
- **Hover.** Pointer hover plus an explicit "Show hover" command. Convert
  MarkupContent/MarkedString to safe text/code; cancel on leave/change/version
  mismatch; show in a CodeMirror tooltip with a keyboard-opened equivalent; links are
  inert. Auto-hover timeouts are silent; explicit hover errors are transient.
- **Definition, type definition and references.** F12/commands open definitions via
  normalized Location/LocationLink/arrays; Shift-F12/a command requests references
  with declarations included. Multiple targets use an accessible quick pick; one
  target opens/reveals via the 2B seam (or moves the cursor in-file). Outside-project
  targets (stdlib/toolchain/global packages) are refused with an explicit message;
  no-target/unsupported/timeout states explain themselves. No peek/preview required.
- **Rename and workspace edits.** F2/a command checks `renameProvider` and
  `prepareRename` when advertised, shows an accessible dialog with the current symbol
  and editable new name, then calls `textDocument/rename`. On entry, Engine captures
  (a) open-document versions and (b) a read-only snapshot of the current indexed
  project file-hash map. A non-null version for an open target must equal its captured
  version; null/missing versions for open targets are accepted only while the buffer
  version is unchanged and ranges validate. Unopened targets must be in the captured
  map and their current bytes must still hash to the captured value; unopened targets
  not in that snapshot are refused. Resource operations (create/rename/delete) are
  refused. Validate the complete set, reject the whole set if any target changed while
  the request was in flight or staging, and only then open closed files as dirty tabs
  and apply all text edits; cap 20 files. Failed operations change nothing. No LSP
  edit writes directly; saving is the normal per-tab save path.
- **Formatting, format-on-save and save serialization.** Format document (and range
  formatting when advertised) requests `textDocument/formatting` with editor tab-size/
  insert-spaces options, validates/applies edits and marks dirty. Format-on-save runs
  before normal save; if it fails, times out or is unavailable, save unformatted and
  show a non-blocking notice. Per-tab save/format/auto-save operations are serialized
  through one queue: an explicit save during an in-flight format waits for its result
  (no double write); auto-save, formatting and explicit save cannot overlap; an
  in-flight workspace edit blocks overlapping saves on affected tabs. Multi-file
  results are reported per file (saved/failed/skipped) and are never described as an
  atomic save. A save during an in-flight format must not write twice.
- **Code actions and quick fixes.** Explicit invoke (Mod-. and palette) requests
  `textDocument/codeAction` with current range and diagnostic context. Show an
  accessible picker grouped by kind. Advertise code-action literal support and
  disabled support; never advertise resolve or command execution. Only complete
  literal actions with direct edits apply. A `Command`-only action, or any action with
  both an `edit` and a `command`, is displayed disabled — do not apply the edit alone
  and drop the command. Actions requiring resolve are disabled with a reason. Stage/
  validate edits like rename. No background polling or lightbulb; discovery is the
  shortcut, palette and shortcut dialog.
- **Symbols, outline, breadcrumbs, line and Quick Open.** Document symbols feed an
  Outline view (third Explorer/Tests/Outline view in the Editor sidebar, registered
  through the sidebar view registry in §6.1) and breadcrumbs above the active editor;
  workspace symbols feed go-to-symbol. LSP is primary. With no server, the existing
  saved UCM file outline may appear as a labeled "Saved index" fallback for the current
  file; workspace symbols require LSP. Quick Open (Mod-P) stays file-first and gains
  VS Code-style modes: `:` line, `@` active-file symbols, `#` workspace symbols; also
  Mod-G, Mod-Shift-O and Mod-T commands. Modes are keyboard accessible and announced;
  stale symbol responses are ignored by version; outline/breadcrumb refreshes are
  debounced/cancelled and automatic failures are silent. No unsaved content is sent to
  UCM.
- **Multi-cursor discoverability.** Keep CodeMirror multiple selections and surface
  add cursor above/below, select next/all occurrences, column selection (existing
  Alt-drag), line operations and comment toggle in the editor keymap section and
  palette. VS Code-like defaults: Mod-Alt-ArrowUp/Down, Mod-d, Mod-Shift-l, Mod-/,
  Alt-ArrowUp/Down, Shift-Alt-ArrowUp/Down, Shift-Mod-k. LSP requests use the primary
  selection.
- **Keymap, precedence and conflicts.** Use the workspace command registry (§6.1) to
  register commands for both the editor command map and palette, not the global leader
  map. Store one canonical notation (existing app form such as
  `Mod+Shift+P`; editor map supports comma alternatives but no leader/chords), translate
  to CodeMirror's `Mod-Shift-p`, validate allowed key names and detect cross-map
  conflicts. Precedence: open modal → focused CodeMirror scoped keymap (e.g. find
  panel) → editor command map → global app map → browser default. Editor-handled keys
  call `preventDefault`; the window handler must honor `event.defaultPrevented` and
  never double-act. Resolve known conflicts explicitly: Mod-g go-to-line yields while
  the find/search panel is open so its Mod-g find-next remains (test both states);
  while the editor is focused, Mod-K is bridged to the existing global project-search
  command rather than silently deleting to line end; other cross-map collisions are
  reported in KeymapDialog and must be resolved by rebinding. Ctrl-Space remains
  completion (not Cmd-Space); CodeMirror's Alt-`/Alt-i completion alternatives remain.
  Extend the accessible KeymapDialog with an Editor section (rebind capture, conflicts,
  reset, persistence for both maps). Suggested defaults: Mod-g line, Mod-Shift-o file
  symbols, Mod-t workspace symbols, F12 definition, Shift-F12 references, F2 rename,
  Shift-Alt-f format, Mod-. code actions, Mod-Shift-m Problems, F8/Shift-F8 next/prev
  problem; save stays Mod-s. Override CodeMirror's default lint-panel binding so
  Problems is the only lint surface while find-panel find-next stays intact.
- **Editor settings.** Accessible Editor settings dialog (palette and editor menu):
  word wrap, tab size, insert spaces, font size, auto-save and format-on-save, with
  reset. Apply live via CodeMirror compartments without recreating the editor and pass
  tab-size/insert-spaces to formatting. Defaults preserve current visuals (wrap off,
  current indentation/font, auto-save off, format-on-save off). Auto-save saves dirty
  open tabs after an idle delay through the guarded write path; a conflict stops
  auto-save for that tab and shows the existing error; it obeys the save serialization
  above. Store preferences in user-global localStorage
  (`engine.editor.settings.v1`); per-project editor overrides are not in phase 4.
  Editor settings are separate from LSP trust/settings.

## 6. Editor workspace APIs, Engine/Tauri typed API and event flow

### 6.1 Phase 4-owned editor workspace state and extension points

**Ownership.** Phase 4 owns the workspace text-editor state and the extension points
phase 5 consumes. Phase 5 may register its own sidebar view, decoration lane and
commands and may call these APIs, but **must not modify `CodeEditor` directly; any needed
editor behavior must go through these APIs/registries**, must not fork the
text-document registry, and must not create a second text-editor instance or a parallel
cursor/scroll/dirty store for open project text. Phase 5 may extend the workspace tab
shell for its own read-only non-text views (Markdown preview, image, Git diff) outside
the text-document registry, with their own renderers; any text document those views
open or navigate must use this registry, and they must not bypass project path/hash
policy. Phase 4 ships no phase-5 features (no Git view/lane, previews/media/diff tabs,
replace or workspace restore). Phase-4 editor settings/keymaps remain phase-4-owned and
readable by phase 5. Phase-3 context-budget handoff is not part of this API and phase 4
imports no phase-3 code. These are internal workspace extension points, not the phase-7
plugin API.

**Workspace text-document registry.** One workspace-owned service above
`EditorPane`/CodeMirror (not inside a view) is the single source of truth for open text
documents; the Engine LSP service keeps a protocol mirror. Each record exposes an
opaque session-local handle, project-relative path, path-aware language id (Engine
validates it at sync), line ending, content, monotonic version, saved content/hash,
`dirty`, load/save state, base `readOnly`, active write locks and effective `writable`,
primary cursor `{line, column}`, all selection ranges and scroll
`{topLine, topLineOffsetPx, leftPx}`. Positions are **1-based line and
1-based UTF-16 code-unit column** (LSP's 0-based positions convert at the Engine
boundary); reveal clamps out-of-range targets and returns the actual position. Every
accepted buffer transaction (typing, undo/redo, LSP edit, accepted external reload)
increments version once; that registry version is the version synced to LSP. Closing
resets it, reopening starts at 1. Cursor, selections and scroll are captured before the
CodeMirror host detaches and restored/clamped when the tab activates; inactive tabs keep
their state. Subscriptions fire (coalesced where needed) for open/close/active, content/
version/dirty and cursor/selection/scroll changes. The registry exposes open paths and
dirty state (phase 5 may consume them for its own Engine write gate; phase 4 adds no
phase-5 write policy). One text-editor host exists per active text tab; no feature may
create another for open project text documents.

**Open/active/reveal API.** The workspace service exposes:

```
openDocument({path, line?, column?, readOnly?, activate?, focus?}) -> handle
activateDocument(handle) / closeDocument(handle)
getActiveDocument() / getOpenTextDocuments() / getDocument(handle) / subscribe(listener)
reveal({handle|path, line, column?, endLine?, endColumn?, focus?, token?}) -> actual position
getCursor/setCursor, getSelection/setSelection, getScroll/setScroll
acquireDocumentWriteLock(handle, {owner, reason}) -> Promise<lockToken>
releaseDocumentWriteLock(lockToken)
```

`openDocument` enforces the same project path policy, activates an already-open path
instead of duplicating it, never silently changes an existing document's base
`readOnly` mode, and can open without activating/focusing for restore. A base
read-only document remains read-only; an already-open document's temporary
read-only/write-lock state is changed only through the explicit tokenized lock API
below (the read-only transition for an open document). `reveal` activates the target,
clamps and returns the position, and uses a monotonic token so stale requests lose.
Handles are not persisted; phase 5 snapshots paths/positions. The active document is the
active text document, or none while a non-text phase-5 tab is active. The 2B line/
column/reveal fields become optional parameters of this API. All LSP navigation,
Problems, Quick Open, test navigation and later phase-5 jumps use this same API.

**Read-only state and per-document write locks.** A document has a base `readOnly` set
at open plus additive active write locks; effective `writable` is true only when the
base is not read-only and no lock is held. A read-only document uses the same CodeMirror
host in non-editable mode (selection, copy, find and navigation remain), has no dirty
state or close guard, cannot be saved, and disables completion insertion, rename,
formatting, code-action edits and auto/format-on-save; diagnostics, hover and navigation
still work. Base read-only documents remain in all-open-tab LSP sync for diagnostics,
but mutating LSP operations are refused. The project path policy still applies.

`acquireDocumentWriteLock(handle, {owner, reason})` is the explicit read-only/write-lock
transition for an already-open document (the counterpart of open-time base `readOnly`;
a bare boolean setter is deliberately not exposed because it could release another
owner's hold). Acquisition is serialized after the current local per-tab edit/save/
format/apply pipeline, rejects if the document closes first, marks effective
`writable=false` immediately on grant, and emits state; a pending remote LSP response is
not awaited and cannot be applied once the lock is held. It returns a unique
`lockToken`; `releaseDocumentWriteLock(token)` releases only that owner's token. Closing/
replacing the document or project auto-releases its locks and emits state, and a pending
acquire rejects. Locks are session-local and not persisted. While the base `readOnly` or
any lock holds, new edits, programmatic undo/redo, save, auto-save, format/format-on-
save, completion insertion, rename, code-action edits and LSP mutating request
application are refused; diagnostics, hover and navigation remain. Locks do not change
the base `readOnly` mode, and duplicate opens never silently alter it. A lock itself does
not write or save the buffer; phase 5's Engine write guard/reservations remain phase 5's
responsibility. The shared tab/editor surface must expose the effective read-only state
and lock reasons accessibly (phase 5 may label its brief hold "applying approved
change"). Phase 5's non-text preview/image/diff tab kinds are outside this text registry
and inherently read-only; they must use the shared open/read-only/focus contract where
text is involved and must not bypass file-path or media policy.

**Sidebar view registration and activation.** A workspace-level registry owns the one
ordered view list and active view:
`registerSidebarView({id, label, icon?, order, availability?, onActivate?,
render(workspaceApi, {active, activated})})` returns a dispose function, with
`getSidebarViews()`, `getActiveSidebarView() -> {id, activated}`,
`setActiveSidebarView(id, {activation: 'user' | 'restore'})` and
`subscribe(listener)`. The activation cause is required and typed: **explicit user activation** (pointer/keyboard selection or a
user-invoked command that opens the view) may invoke `onActivate` and run the view's
discovery/status work; **automatic session restore** (`activation: 'restore'`) never
invokes `onActivate` and leaves the selected view paused/visual (`activated=false`) until
the user activates it or explicitly refreshes it. Views must not run tooling or
discovery from mount/active rendering alone. This preserves approved 2B: explicitly
opening Tests still starts its lazy discovery, while a restored Tests view is paused and
does not discover until activated or refreshed. Phase 4 migrates 2B's hard-coded
Explorer/Tests switch, view key and Tests activation accordingly; phase 5 registers Git
here and its restored Git view uses the same paused rule (phase 4 ships no Git view).
Views may expose their own explicitly-invoked Refresh action; that is a user action and
may run work. Activation state is session-only (restore resets it), while the selected
view id remains serializable through one owned storage adapter; when phase 5's workspace
snapshot becomes the persisted owner it must consume this serialization, migrate the old
key once and retire it — no dual writer.

**Gutter/decoration lane registry.** The CodeMirror host owns fixed base gutters (line
numbers/fold). Feature lanes register through
`registerDecorationLane({id, side: 'left'|'right', order, label, create(context)})` and
dispose individually. The lane context supplies the shared document registry snapshot,
line/position helpers, view-update subscriptions, focus/keyboard and action callbacks;
the lane may contribute gutter markers and inline/line decorations through this host,
not by replacing the editor. Each lane has accessible labels, a click action and a
keyboard entry; lanes compose by `(side, order, id)` and may not remove, restyle or
replace the host gutter or another lane. Diagnostics, the migrated 2B test decorations
and (later) phase-5 Git use separate lanes; phase 4 ships no Git lane. Lane marker clicks
run only that lane's action; navigation uses `reveal` with latest-explicit-token
precedence; separate commands (F8 problems, test navigation, phase-5 Git diff) stay
distinct. The 2B test decoration is migrated into a lane before phase 4 closes, and its
existing markers/tests must stay green. No phase-5 Git lane or artwork is implemented in
phase 4.

**Commands, keybindings and settings.** A workspace command registry
(`registerCommand({id, label, availability, run, defaultChords?})` returning dispose)
feeds both the command palette and keymap. Phase 4 migrates the existing app/editor
command maps and 2B's test commands into it; phase 5 registers Git/replace/context
commands there instead of editing `CodeEditor` or `keymap.ts` directly. Stable ids,
canonical chord notation, the precedence/conflict rules in §5, availability checks and
user rebinding apply. Phase 4 owns editor settings and keybinding persistence; phase 5
reads them and must not add a competing settings store.

**Phase-5 handoff notes.**
- **Restore/activation:** phase 5 opens restored text tabs through the registry and
  selects the restored sidebar view with `activation: 'restore'`; restored Tests/Git
  views render paused with an explicit activation/refresh action, and no test discovery,
  Git status or other view tooling runs from restore. Only an explicit user activation or
  explicit refresh may run it. This preserves 2B's explicit "open Tests starts
  discovery" behavior; 2B's persisted view key seeds the view id once, then the phase-5
  snapshot is the single persisted owner.
- **Applying a write:** for an approved phase-5 write, phase 5 awaits
  `acquireDocumentWriteLock` for every affected open tab and verifies all locks and clean
  state before taking its own Engine write reservations and rechecking the base hash. It
  keeps those UI locks held for the Engine write and releases every acquired lock on
  success/failure; if any acquisition is refused, the document closes or a lock is lost,
  it aborts without writing (releasing locks it already holds). Phase 4's lock is UI-side
  only and performs no disk write, hash check or Engine reservation; those remain
  phase 5's `WorkspaceWriteGuard`. Phase 5 reads open/dirty paths/versions from the
  registry for its Engine dirty mirror.
- **Views/lanes/commands:** phase 5 registers the Git sidebar view, Git decoration lane
  and Git/replace/context commands only through these registries, and uses the text
  registry/APIs for any text view. It must not add a second text-document registry,
  modify `CodeEditor` directly, or introduce another sidebar switch. Phase 5's own
  non-text preview/image/diff tabs are its tab-shell extension and stay read-only.
- **No phase-4/phase-3 expansion:** phase 5's context-budget handoff comes from phase 3,
  not this API; phase 4 imports no phase-3 code. Phase 4 does not implement workspace
  restore, snapshots, Git, previews, replace or phase-5 Engine write guard.

### 6.2 Engine/Tauri typed API and event flow

- Layering: the workspace text-document registry (§6.1) and CodeMirror
  extensions/Problems/Outline/pickers → one workspace LSP controller in `ui/src/lsp/`
  (which consumes that registry and owns no duplicate content/version state) → Tauri
  `invoke` plus one `Channel` subscription → Engine project LSP service → per-server
  editor sessions in `engine-languages`, the store and the existing read-only index
  manager. Keep the UI client seam replaceable by daemon IPC in phase 6 (like
  `TerminalClient`). The UI sees catalog server ids in `LspServerView` for display and
  settings, but feature requests never supply an executable, a server id, a method name
  or a JSON-RPC request id; Engine selects the catalog server for the language.
- **Document operations.** Typed open/change/close/resync operations carry relative
  path, the registry version and task-specific content changes (open/resync full text;
  change sequentially resolved `{range, text}` LSP-coordinate changes). Engine derives
  and validates the path-aware language id, applies/validates changes sequentially,
  returns the accepted version or an error containing the current version. All open
  text tabs (including read-only) are synchronized; operations are serialized per
  document; a request before readiness fails explicitly.
- **Feature requests and cancellation.** Feature requests begin with a typed
  operation and return an Engine-issued opaque handle; results/errors arrive on the
  project subscription under that handle. The UI may cancel with that handle; Engine
  binds it to the current project generation, verifies it is unfinished and cancels
  the corresponding session request. A new subscription supersedes old UI handles and
  cancels their outstanding requests. The UI never sends JSON-RPC request IDs.
- **Completion resolution.** When a server advertises `completionProvider.resolveProvider`,
  a completion result is a versioned Engine completion session: the result carries an
  opaque session handle and per-item resolve handles, while Engine retains the raw
  server item/data. The UI may request resolve only through a typed operation naming the
  session, item handle and source version; Engine validates the project/version,
  retains it only for the bounded session, sends `completionItem/resolve`, and returns
  the allowed resolved fields (`additionalTextEdits`, documentation, detail) through
  the event stream. Resolve responses are bounded and merged only into the matching
  item; document change/close/subscription replacement invalidates the session and
  cancels or ignores outstanding resolves. Raw LSP item data never crosses from the UI.
- **Typed DTOs (stable shape; exact serde names pinned in the plan):**

  | DTO | Required fields / contract |
  | --- | --- |
  | `ProjectGeneration` | canonical project root and monotonic generation; every operation/event is generation-scoped |
  | `LspDocumentSync` | path, version, language id (Engine-derived/path-aware), ordered `contentChanges` (each range resolved sequentially after prior changes) or full text; accepted version or current-version error |
  | `LspRequestHandle` | opaque handle, generation, kind and document; valid only for the active generation and unfinished requests; cancel authorization |
  | `LspCompletionSession` | versioned completion handle, bounded per-item resolve handles and allowed resolved fields; invalidated by document change/close/generation change; resolve requests never carry raw LSP item data from the UI |
  | `LspServerView` | id, name, languages, detected executable, global enabled/command, effective command, per-project trust/decline/grant status, startup phase, state, reason code/text, server version, capabilities, last error, index-pool detail |
  | `LspCapabilities` | typed flags per §3.4 capability matrix |
  | `LspDiagnostic` | server id, path, nullable version, range, severity, message, nullable source/code, tags, bounded related information |
  | `LspEventEnvelope` | generation, monotonic sequence, event kind and typed payload (server state, trust, coalesced diagnostics, request result/error) |

- **State precedence** for `LspServerView.state` combines global settings, detection,
  project trust and the **editor** session: `disabled` → `missing` → `needsApproval`
  (not decided, declined or invalidated) → `starting` → `ready` → `failed` (last
  attempt) → `idle` (trusted, no active session). Disabled/missing retain detection
  details; trust is not requested when disabled or missing. The index-pool state is a
  secondary field and may not turn a missing/needs-approval/disabled row into ready.
  Settings/trust changes clear failure and restart budgets; capabilities are available
  only after a successful initialize. Any aggregate capability/status surface (including
  the existing CapabilityBadge) must not present a contradictory "language servers
  ready" state; label index-pool readiness separately or adopt this precedence.
- **Events and snapshot atomicity.** A subscription returns one initial snapshot of
  server rows, diagnostics and trust, then ordered deltas with `generation` and
  `sequence`; snapshot-plus-deltas must be atomic across project switches, and the UI
  drops scenes from any other generation. Events are bounded; diagnostics are coalesced
  per (server, document) with replacement/clearing semantics. One diagnostics store in
  the UI feeds CodeMirror, Problems and status counts. Event fan-out must not grow
  without bound if the UI stops reading.
- **Persistence and migration.** Trust/settings are the only persisted user LSP data:
  extend global language-server settings and add project-scoped trust/override storage
  in the app DB migration. The operational crash-recovery ledger is not user data.
  Diagnostics, document snapshots, request handles and logs are in-memory only. Update
  `language_servers`/`set_language_server` or provide compatible replacements; add
  command-registration and `api.ts`/`api.test.ts` mirror tests. Explicit LSP shutdown
  joins the Tauri exit handler; project switch/index delete/invalid trust close both
  pools.

## 7. UI/UX, accessibility and failure states

- Mount the §6.1 workspace editor service at the workspace shell/EditorPane level (the
  2B workspace pattern) and one LSP workspace controller consuming it; expose summary
  status/counts to the App status bar and route palette commands to it. No per-file/
  per-view subscriptions or server controls. Keep the Editor tab and panel mounted while
  hidden so documents/diagnostics persist across Code-tab switches. The status bar and
  Language servers dialog use the same `LspServerView` state (primary state plus
  index-pool detail).
- Add Problems as a tab in the generic panel, preserving Terminal/Test Results,
  height/maximize/open state and legacy layouts. It opens on explicit command, status
  click or tab choice. Use semantic tab/tabpanel roles; keyboard-operable
  filters/groups; text/icons (not color alone) for severity.
- **Trust prompt behavior:** initial focus on "Not now"; "Not now" persists and
  suppresses repeats until explicit grant in the Language servers dialog; first grant
  applies to both pools; revocation is reachable from the same dialog/status. The
  prompt cannot be dismissed into an implicit grant. Background indexing never prompts.
- **Automatic vs explicit errors.** Automatic requests (automatic completion, hover
  prefetch, outline/breadcrumb refresh, workspace-symbol lookups) fail silently or mark
  results stale, with no per-request toast and rate-limited announcements. Only
  explicit user commands (rename, format, explicit hover/completion/navigation, trust,
  settings, server restart) show transient errors. Server-state transitions use a
  restrained live region.
- Discoverability: status-bar server state opens Language servers; Problems count
  opens Problems; palette entries exist for every action, disabled with specific
  reasons when unavailable; KeymapDialog has an Editor section; Quick Open announces
  its mode. Trust/settings forms have labels and confirm/cancel/reset behavior
  consistent with existing dialogs.
- Accessibility: focus return, accessible names/descriptions, Escape and full keyboard
  operation for every new dialog/popover/picker; keyboard-only trust grant/denial/
  revocation with initial focus on denial; hover has a command equivalent; Quick Open
  modes, Problems filters and server rows work by keyboard. Completion/hover popups
  are keyboard usable and do not trap focus. Severity/trust are not color-only; respect
  reduced motion. Axe-audit Problems, Language servers/trust, Editor settings, rename,
  code-action picker and Quick Open (existing jsdom exceptions) and add keyboard tests
  for trust, key conflicts, F8 and filters.
- Failure states (visible; no silent success):

  | State | UI behavior |
  | --- | --- |
  | Disabled / missing / needs approval | Commands unavailable with specific reason; detection state distinct from approval; background skips; no process before Allow. |
  | Starting (including slow start) | `starting`; explicit requests fail/disable, no repeated starts or hanging UI; server may still become ready. |
  | Capability absent | Individual command disabled with specific reason; other features remain. |
  | Explicit request timeout/cancel | Transient per-request message; server stays available; late result dropped. |
  | Automatic request failure | Silent/stale result, no toast; rate-limited state announcements only. |
  | Crash/protocol error/unsupported encoding/hard startup limit | Clear diagnostics, bounded last error, auto-restart only per budget or manual Restart; idle stop clears; no zombies. |
  | Rejected edit/path/version | No partial application; clear message; server remains usable. |
  | Oversized/flood output | Bounded result/truncation notice; protocol/overload violation terminates server; UI queue bounded. |
  | Trust revoked/disabled or declined | Stop sessions, clear diagnostics, keep tabs/editor usable; declined suppresses re-prompt. |
  | Format-on-save failure/unavailable | Save remains unformatted with a non-blocking notice; report it truthfully. |

## 8. Acceptance tests and verification

- **LSP peer/protocol tests.** Extend test-only `crates/lsp-test-server` with an
  editor mode advertising the exact capability set, publishing all diagnostic
  severities with/without versions, tags and related info; assert the exact client
  capability object, including `completionItem.resolveSupport` and `resolveProvider`.
  Completion items initially omit additionalTextEdits and supply them only on
  `completionItem/resolve`; test the resolve handshake, stale-version/session
  invalidation, failed resolve, bounded resolve count/size, and the no-resolve provider
  path. Fault/edge modes: string and numeric server request IDs, same ID
  in both directions, batches, unsupported registrations, unregistered notifications,
  malformed headers, huge/nested payloads, late/out-of-order responses, wrong
  encoding/missing capability, request/progress floods and a peer that stops reading
  stdin while flooding requests. Assert no blocking of response reads, bounded
  results, concurrent in-flight requests, cancellation, one auto-restart then manual,
  startup-failure no-loop, process-group cleanup and absence of Engine-owned secrets
  in the child. Existing M1C read-only/project-binary/fallback tests stay.
- **Trust, environment and configuration tests.** Canary user and Engine variables
  absent from the child; allowlisted toolchain variables present; malicious
  `.vscode`/`.editorconfig`/`.engine`/`tsconfig`/`.cargo/config`/package-manager files
  do not select Elucid's program/argv/cwd; PATH-symlink/executable-swap checks refuse
  project binaries. Prompt-before-start for both pools; background index never prompts
  or starts an untrusted server; "Not now" makes both pools skip and suppresses
  repeats; initial focus is denial; grant starts only the active project; command
  change invalidates trust; revoke stops both pools and clears diagnostics; keyboard-
  only grant/deny/revoke and focus return. Environment filtering is tested as defense
  in depth, not a sandbox.
- **Engine/Tauri tests.** Temp projects with the peer: lazy trusted start only with
  matching open docs; all-tab sync/versions including sequential multi-change batches;
  diagnostics snapshots/events and project-generation filtering; normalized feature
  results/caps; versioned completion-session resolve handles and invalidation; trust/
  settings persistence and migration; trust/disable/revoke/settings/project-switch/
  index-delete/exit cleanup; path/edit rejection plus save guards; index-fact
  regression while an editor session runs; Tauri command shapes and `api.ts` mirrors.
- **Lifecycle, startup and cleanup tests.** Lazy start only for trusted enabled
  servers with matching open docs; initialize longer than the soft budget can still
  complete; hard limit and manual restart; idle stop clears diagnostics; project
  switch/revoke with in-flight requests; Tauri-parent kill and SIGKILL with a
  grandchild server and ledger cleanup on next start; startup no-loop; Linux/macOS
  Unix behavior and explicit Windows unsupported scope. No server processes remain
  after checks.
- **Sync, positions and races.** Full and Incremental servers; None unsupported;
  **a sequential multi-change batch whose second range is valid only after the first
  change**, with final mirror/server content asserted and a later-invalid change
  applying nothing; incremental range validation; emoji/surrogate pairs, CRLF, out-of-
  range, split-surrogate and stale-change rejection; version acknowledgement/resync;
  rename with unopened targets and null/missing versions; request-time hash/version
  anchors; disk change between request and staging rejects the whole set; partial saves
  are reported per file; code action with both edit and command is disabled; unresolved
  code-action items and failed completion resolves are refused/disabled; completion
  auto-import via resolve only; format-on-save vs auto-save/explicit save serialization;
  no double write; multi-file edits never claim atomic saves. A 2 MiB rapid-typing
  performance test records message sizes/latency and proves no full-document payload
  on the incremental path.
- **CodeMirror integration tests.** Fake LSP transport plus real CodeMirror in
  Vitest/jsdom: diagnostics ranges/severities/clearing and stale versions; Problems
  filters/reveal; completion keyboard flow, resolve-on-acceptance and additional edits;
  safe hover with malicious HTML inert; definition/references picker; rename/format/
  code-action validation and dirty-tab staging with no partial edits; outline/
  breadcrumb/go-to-line/Quick Open modes and races; keybindings/rebinding/conflicts
  including Mod-g with find open/closed and Mod-K while editor-focused; settings
  compartments/auto-save/format-on-save; multi-cursor; unsupported/timeout states; F8
  focus. Completion resolve tests cover resolved auto-import edits, changed document
  version, failed/timeout resolve, duplicate/late resolve and unavailable handles.
- **Editor workspace API/extension points.** Open/activate/close with project path
  policy; 1-based line/UTF-16 reveal, out-of-range clamping and emoji positions;
  cursor/selection/scroll capture across tab switches and accepted external reloads;
  registry version/dirty semantics feeding LSP sync; one registry/one text-editor host;
  sidebar registration, order, availability, dispose and 2B Explorer/Tests migration;
  lane registry coexistence of tests, diagnostics and a fake later Git-style lane,
  ordering/isolation, marker click routing and keyboard access; command registration
  in palette/keymap, conflict resolution and disposal; a phase-5-style consumer
  registers a view, lane and command and uses open/active/reveal/cursor/scroll/
  readOnly/version/dirty without editing `CodeEditor` or creating a second text
  editor. One sidebar-view persistence owner, with a migration test for the future
  phase-5 snapshot takeover.
- **Per-document write locks.** Lock acquisition on an already-open document (base
  `readOnly=false`) immediately makes it non-writable and exposes an accessible lock
  reason; edit, undo/redo, save, auto-save, format, format-on-save, completion insertion,
  rename, code-action edit and LSP-mutation application are refused while diagnostics,
  hover and navigation remain. Release restores writability; multiple owners hold
  independent tokens and one owner cannot release another's; invalid/reused tokens and
  lock-loss events are safe; close/project switch auto-releases and rejects pending
  acquires; acquisition is serialized with the local save/format/edit pipeline; base
  `readOnly` is never changed by duplicate opens. Base read-only documents obey the same
  non-writable guards without a lock and remain in LSP sync for diagnostics; locks are
  additive and do not alter base mode. A phase-5-style apply flow acquires on
  clean target tabs, holds locks through a fake Engine write, releases on success and
  failure, and aborts/cleans up on failed acquisition, close or lost lock. State
  subscriptions include base read-only, lock list/reasons and effective writability.
- **Sidebar activation and restore.** Explicit user activation via click, keyboard
  selection or a user-invoked command invokes `onActivate`; 2B opening Tests still starts
  its lazy discovery. Automatic restore (`activation: 'restore'`) selects the view but
  does not invoke `onActivate` or discovery/status/Git; the view renders paused with
  `activated=false` and an explicit activation/refresh action. Clicking a restored active
  Tests view, the explicit activation action, or an explicit Refresh starts work; a
  test-only Git-style view stays paused/no-process until explicit activation. Mounting
  or merely rendering a restored view must not run tooling. Verify the 2B persisted view
  key migrates to a paused restore but explicit testing still discovers, existing test
  state survives view switches, and activation state is not persisted.
- **Accessibility tests.** Axe audits of all new surfaces and keyboard/focus tests (F8,
  Enter, Escape, focus return, mode announcements, live regions) in dark/light/
  contrast themes; trust-prompt initial focus; verify markers/severity are not
  color-only.
- **Live TypeScript project.** On an isolated copy of a small real TypeScript project
  (never the user's live project/data), with a user-installed TypeScript server:
  detect, trust (prompt first), diagnostics after a type error, auto-import completion
  obtained through `completionItem/resolve` with a validated additional edit, hover,
  cross-file definition/references, rename across an opened and an unopened project
  file, format/format-on-save failure path, a complete quick fix without code-action
  resolve, outline/breadcrumbs/go-to-line/go-to-symbol, Problems navigation,
  multi-cursor, `.jsx`/`.tsx` language ids and an emoji position.
  Confirm servers stop on project switch/exit with no leftover processes. The server
  is a user prerequisite; if absent, install it manually for verification or mark the
  gate blocked, never green. Also verify no-server and denied-trust paths.
- **Regression/gates.** Keep 2A terminal, 2B Test Explorer and existing editor/Quick
  Open/index/session behavior green; record the exact 2B interfaces rebased on. Run
  Rust workspace tests after building the peer, fmt/clippy (`-D warnings`), UI tests,
  TS build, lint and the existing Tauri build/package flow. Check no leftover server
  processes, no network/auto-install path and no phase-3 API import. Build/package
  evidence and SBOM/notices are required because the app binary/UI changes; update
  README, program/release docs and an isolated live-check record.

## 9. Open decisions for the user

> **Approved decision set:** P4-1..P4-14 are approved as recorded in the addendum
> above. The 1–10 table below is retained as historical draft detail; P4-11..P4-14
> and the phase-order decision are also approved. No further user decision is
> required for Task 0.


| # | Decision | Recommended default | Alternative / consequence |
| --- | --- | --- | --- |
| 1 | Project trust gate | Require per-project/per-server approval before any editor or index LSP process; first-use prompt on a matching document, initial focus Not now, Not now suppresses repeats, first grant also covers index enrichment; existing projects approve once. | Keep global-enable-only behavior; less UI, but enabled servers start in any project and can run project tooling. |
| 2 | Server supply | No bundled servers, no network installs; five fixed catalog entries; user installs/configures. | Bundle or offer managed installs later, with separate license/SBOM/update decision. |
| 3 | Editor/index processes | Separate editor sessions and read-only M1C index sessions; revisit in phase 6. | Shared sessions save memory but require document/snapshot arbitration and a larger refactor. |
| 4 | Multi-file edits | Request-time version/hash anchors, stage affected closed files as dirty tabs, cap 20 files, no resource operations, per-file non-atomic save reporting. | Direct hash-guarded writes to unopened files (large renames better, less review), or single-file edits. |
| 5 | Lifecycle | Per-server startup budgets, one auto-restart per project/server/fingerprint in a rolling five minutes, 10-minute idle stop, timeouts never kill. | No automatic restart/idle stop (simpler, more memory/attention). |
| 6 | Multi-root | Single active project root/workspace folder; reject outside URIs. | Add multi-root later (URI/settings/UI semantics change). |
| 7 | Repo server config | Never read `.vscode`/other repo config for commands/args/env; user-owned app settings only. | Allow reviewed import as suggestions (never executable paths) with explicit trust. |
| 8 | Editor setting scope | User-global editor prefs/keymap in localStorage; LSP trust/settings per project in app DB. | Per-project editor settings/DB storage; more UI/migration work. |
| 9 | **Completion resolve (revised)** and deferred capabilities | Support versioned, bounded `completionItem/resolve` and advertise `resolveSupport` for additionalTextEdits/documentation/detail so the TypeScript auto-import gate can pass. Still defer signature help, pull diagnostics, semantic tokens, custom servers, `executeCommand`, agent diagnostics, snippets, InsertReplaceEdit, itemDefaults and code-action resolve. | Drop the auto-import/edit completion promise and keep completion resolve out; the controller-recommended path is to support resolve. Other deferred capabilities need their own validation/security review. |
| 10 | Child environment | Explicit allowlist plus deny list; no arbitrary env/credential passthrough in phase 4. | Broader inherited environment with only Engine secrets removed (more compatible, more secret exposure). |

Also confirm the proposed behavior defaults in §5: automatic completion on, auto-save
and format-on-save off, Ctrl-Space (never Cmd-Space) for completion, and the VS Code-like
chords with the Mod-g/Mod-K resolutions. **Decision 9 is revised:** versioned, bounded
`completionItem/resolve` support is now recommended/included so the TypeScript
auto-import gate can pass; the alternative is to drop the auto-import/edit completion
promise. The phase-3 sequencing point is not an open
technical dependency: the program table records none, and phase 4 must not import
phase-3 APIs or block on phase-3 features while still following the approved phase order
(after phase 2B closes/packages and after phase 3). The phase-4/phase-5 editor workspace
API and extension-point ownership in §6.1 is fixed by controller ruling; phase 5 consumes
it rather than opening a second ownership decision.

## 10. Proposed implementation-plan outline

1. **Preconditions/approval.** Confirm phase 2B is closed/packaged and the approved
   phase order is satisfied; collect the landed 2B interfaces; add no phase-3 API
   dependency; resolve §9; write the detailed plan.
2. **Protocol, concurrency and sync core.** Thread/channel actor with the Engine Tokio
   bridge; JSON-RPC ID ownership, server-request allowlist, bounded queues and flood
   behavior; Incremental/Full sync with **sequential** multi-change validation and
   UTF-16 Engine checks; capability matrix and exact peer assertions; M1C read-only/
   profile alignment. No Tokio dependency in `engine-languages`.
3. **Process hardening and trust.** Environment allowlist/deny list and sanitized
   errors; per-server startup budgets, restart budget, idle stop, parent-death/ledger
   and Unix platform cleanup; trust prompt/copy/focus/Not now behavior, trust key and
   revocation; project settings/trust migration; canary/env/flood/lifecycle tests.
4. **Engine typed API/events.** Typed DTOs, generation/sequence atomic
   subscription, document sync/version acks, Engine-issued request handles/results/
   cancel, state precedence, diagnostics store, command/Tauri/API mirror tests.
5. **Editor workspace APIs and extension points.** Extract the workspace-owned text-
   document registry (content/version/dirty/base read-only/cursor/selection/scroll),
   open/active/reveal APIs and tokenized per-document write-lock API (with state
   subscriptions); add sidebar view registry with explicit `onActivate` vs restored-
   paused activation semantics, decoration/gutter lane registry and command/keybinding
   registry; migrate 2B's sidebar switch, Tests activation, test lane and test commands;
   document the API for phase 5; add a phase-5-style consumer contract test for APIs,
   locks and restored-view activation without editing `CodeEditor`.
6. **UI transport/controller.** Replaceable client seam, one subscription, all-open-tab
   sync, request handles/results, one diagnostics store, error semantics and tests; the
   controller consumes the workspace registry rather than duplicating document state.
7. **Diagnostics/Problems.** `@codemirror/lint` integration, version/unversioned
   fallback, markers through the lane registry, F8, Problems tab, status counts, reveal
   and accessibility.
8. **Language features.** Completion with versioned, bounded `completionItem/resolve`,
   hover, definition/type definition, references, safe pickers, rename/format/format-
   on-save, code actions/quick fixes, request-time anchors, dirty-tab staging,
   capability fallbacks, save serialization and tests.
9. **Navigation/symbols and editing surface.** Outline, breadcrumbs, document/workspace
   symbols, go-to-line, Quick Open modes, UCM fallback, editor command map, keymap
   precedence/conflicts, Editor settings dialog, multi-cursor and palette; phase 5
   extension point handoff checks.
10. **Server management and verification.** Language servers dialog with global/project
    scopes, trust prompt/revoke, state rows/errors and Index dialog migration; full
    gates plus live TypeScript, trust/env/protocol/flood/race/cleanup tests, 2A/2B/M1C
    regression, performance measurement, SBOM/notices, docs and package evidence. Phase
    4 is not complete until these pass and the editor-workspace interface contract with
    a phase-5-style consumer (including write-lock acquisition/release and
    restored-paused activation) passes.

## 11. Dependencies and licensing

- Existing Rust dependencies (`lsp-types` 0.97, `serde_json`, `url`, `nix`, workspace
  tokio) suffice; `engine-languages` remains thread/channel based with a Tokio bridge
  in Engine. Do not add another runtime or LSP runtime without review. Unix
  parent-death/process checks use existing platform support or a small reviewed
  dependency; Linux/macOS scope and Windows unsupported are explicit.
- Add `@codemirror/lint` as a direct UI dependency (MIT; currently available via the
  CodeMirror bundle). No Markdown/HTML renderer, semantic-token package or server
  bundle is planned. Tauri needs no shell plugin or new capability. Refresh
  notices/SBOM for the final dependency set; user-installed servers are not shipped
  artifacts.

## 12. Evidence references (read-only inspection at `9eccc82`)

- Program/prior design: `docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md`
  (phase table and the phase-3 no-dependency record), `docs/research/2026-12-21-elucid-workspace-program-research.md`,
  `docs/superpowers/specs/2026-12-20-editor-agent-workspace-design.md`; 2A/2B specs and
  plans in the same directories; 2B ledger `.superpowers/sdd/2026-12-21-test-explorer/progress.md`.
- LSP: `crates/languages/src/lsp/*` plus `crates/code/src/lsp.rs`; M1C plan
  `docs/superpowers/plans/2026-12-19-m1c-optional-lsp-provider.md`; peer
  `crates/lsp-test-server`; tests `crates/languages/tests/lsp_manager.rs` and
  `crates/engine/tests/lsp_lifecycle.rs`.
- Engine/store/Tauri/UI: `crates/engine/src/engine.rs`, `crates/store/src/lib.rs`,
  `crates/store/src/migrations/0004_language_servers.sql`,
  `apps/desktop/src-tauri/src/{commands,lib}.rs`,
  `ui/src/components/{CodeEditor,EditorPane,CodePane,BottomPanel,QuickOpen,KeymapDialog,LanguageServersPanel,IndexDialog}.tsx`,
  `ui/src/{App.tsx,api.ts,keymap.ts,types.ts}` and their tests.
