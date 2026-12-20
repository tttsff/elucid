# Engine editor and agent workspace — post-0.1 design

Date: 2026-12-20. Status: implemented design record for the completed post-0.1
editor/agent workspace on branch `build/engine-0.1`; it extends, and does not
replace, the approved
[Universal Engine design](2026-12-19-universal-engine-design.md). It is not an
approved release specification for a new version. The final agent-integration
decisions are in the
[agent integration decision record](../../research/2026-12-20-agent-integration-decisions.md).
The visible product name for this build is Elucid. The window title, in-app
brand and all four Linux desktop-entry display names (deb, rpm, AppImage,
pacman) use Elucid; the codebase, Rust crates, package (`engine-bin`), binary
(`engine-desktop`), app identifier (`dev.engine.desktop`), `.engine/` workspace
folder, desktop-entry filenames, AppImage file name and package version keep
the Engine identity for compatibility.

## Goals

Add an in-app developer workspace while preserving the existing
evidence-first UCM, Story, Preview, search, run-session, AI and history
features:

- edit project text files in a real multi-file editor;
- create, rename and delete files through the same guarded backend;
- run a real project-root shell in an integrated PTY terminal;
- run a native, approval-gated agent over the active project with durable
  sessions, tool calls, file snapshots, restore and command execution;
- keep the first-run state empty and unrelated to development fixtures;
- give state changes restrained, accessible motion; and
- keep the work testable, reviewable and eventually packageable without
  bundling secrets or unsafe ambient authority.

## Architecture

```
React/TypeScript UI (ui/)
  Workspace regions: Local Control | Observed Story | Source & Editing
  CodePane tabs: Code | Structure | Editor | Agent | API
  AgentPanel, EditorPane, CodeEditor, InteractiveTerminal
  ApiWorkspace, ApiHistoryPanel, OpenApiDocs, QuickOpen
  WorkspaceOnboarding, PreviewFocusDialog, WebAccessDialog
  VoiceSettingsDialog, SpeakButton
        │ Tauri commands + channels
        ▼
engine-desktop (apps/desktop/src-tauri)
        │
        ▼
Engine (crates/engine)
  safe file API ── Store (SQLite, schema 12) ── AgentRuntime, VoiceRuntime, ApiRuntime
  PTY manager      run plans / sessions / evidence     │
  index/search     AI providers                         ▼
        │                                  native agent tool loop
        ▼                                  optional turn-local Obscura MCP child
engine-http native API runner: policy, DNS pinning, approvals and redaction
engine-speech native capture, WAV/resampling and OpenAI-compatible STT/TTS
engine-launch process supervision, portable-pty, preview gateway
```

### Workspace focus and onboarding

- The three workspace regions can each collapse into a 44px labelled strip;
  the remaining flexible region takes the extra width. The last open region
  cannot be collapsed. Collapsed components stay mounted so editor buffers and
  agent state survive. Preferences are stored under `engine.workspace.layout.v1`.
- Zen mode hides the top bar, status bar, Local Control and Observed Story via
  CSS and `hidden`, leaving the code workspace full-size; Escape exits unless a
  dialog or editable field owns the key. Entering zen opens a collapsed code
  region if necessary.
- Preview can expand into an in-app Base UI dialog that reuses the same preview
  component and fills the dialog body with the iframe. Closing restores the
  rail preview. This is in-app focus, not an OS fullscreen window.
- Before a project is open, the central region is one designed onboarding card
  with a folder-chooser call to action, the selected path, a Start hint and a
  four-step explanation. Local Control shows only its Start form; empty
  Story/Code/Preview shells are not rendered.
- Story selection clears stale structure targets, switches to Code, falls back
  to action-level `sourceRefs` when a step is unlocated, and auto-selects the
  first located step when a story loads.
- Browser evidence with no source-map, OTLP or React-fiber source gets a
  conservative inferred fallback at Story read time. Next.js App Router and
  Pages Router navigation URLs map to the matching page component. A click or
  submit label that appears literally in one component chunk maps to that
  chunk; generic tag labels and ambiguous matches stay unknown. The browser
  recorder labels the nearest interactive control and excludes `aria-hidden`
  decoration. Fallback references use `resolvedBy = next-route` or
  `static-ui-label`, never overwrite a runtime source, and repair existing
  stored actions. See the [source-fallback record](../../research/2026-12-20-story-source-fallback.md).

### Project selection and editor files

- **Open project** launches the native OS folder chooser through the Tauri
  dialog plugin; the chosen path is shown before **Start** opens it. A typed
  path and the typed-path command remain. Switching projects and closing the
  window guard unsaved editor buffers.
- `read_file`/`write_file` accept project-relative UTF-8 text only, resolve
  inside the canonical project root, reject protected VCS and Engine-data
  locations, and cap files at 2 MiB. Overwrites require the hash of the version
  being replaced.
- `delete_file` and `rename_file` use the same path and hash checks. Rename
  requires an unoccupied destination; parent directories must already exist.
  Final symlink paths are refused for delete/rename so a link cannot cause its
  target to be removed or moved.
- Saves stage into a fsynced same-directory scratch file and atomically replace
  the target; mode, owner and group are preserved and a writable parent folder
  is required. Files with multiple hard links are refused for writes. File and
  folder renames use a no-replace operation, and the scan never accounts the
  scratch prefix. The index report also returns policy-visible folders, so
  empty folders remain visible.
- The explorer is driven by the indexed editable files and folders; the
  watcher refreshes it after local edits. Editor buffers are keyed by path and
  hold the saved content and file hash separately from the live content.
  Closing a dirty tab requires a confirmed discard. Create, rename and delete
  are disabled while the active file has unsaved changes. Files and folders can
  be created, renamed (including a new parent path) and deleted; folder
  deletion requires confirmation and refuses dirty open tabs. In-editor find is
  provided by CodeMirror search.
- CodeMirror 6 and each language grammar load lazily. Other editor tabs and
  language grammars are split from the initial bundle. The editor remains
  plain-text editable for unsupported languages.
- New files are created empty and opened immediately; rename and delete update
  the filesystem and the UI, and the watcher reconciles the explorer.
- **Quick Open** (`Mod+P`, also a command-palette entry) fuzzy-searches the
  indexed editable files, excludes policy-excluded files, supports arrow keys
  and Enter, opens the selected file in the Editor and focuses CodeMirror. The
  list has loading/error/no-project/no-match states. Go-to-line and
  go-to-symbol remain future work.

### Terminal

- One PTY per project, opened from the Explorer and backed by project-root
  commands through `portable-pty`; xterm.js is lazy-loaded with the drawer.
- Input, resize and output flow over a Tauri channel and startup input/resize
  are queued. A separate waiter removes a naturally exited shell from the
  manager and terminates the shell session's processes, including background
  jobs that keep the PTY open; closing the drawer, switching projects or exiting
  the app also cleans up the session.
- Terminal commands are separate from the agent's captured `run_command` tool:
  the terminal is interactive and unapproved; the agent command tool runs with
  explicit approval, a process group, a 120 s timeout and bounded output.

### Native agent

- Sessions belong to the active project and persist their mode, messages and
  file changes. One agent turn runs at a time in an Engine; switching project
  cancels the turn.
- Ask and Plan are read-only. Build reads automatically and requires one
  approval per write or command. Every approved write records before/after
  content and hashes; restoring a record requires the current file to match the
  after-state and writes a new `restore` record.
- Tool protocol: an assistant answer ends with a fenced `engine-tool` JSON
  block containing `tool` and `arguments`. The engine executes one tool per
  assistant reply and sends the result back as a user-role tool message. The
  protocol is provider-neutral but is not native provider tool calling; real
  model reliability must be tested separately.
- Tools: `read_file`, `list_files`, `search_project`, `write_file`,
  `run_command`, plus opt-in `web_search`, `web_open`, `web_snapshot` and
  `web_action`. The command tool uses `program` plus `args`, never a shell
  string, and runs in the project root with a captured process group.
- Web access is off by default under `agent.web.*` settings. Engine launches a
  user-selected Obscura binary as a turn-local `mcp` stdio child with an
  isolated temporary profile, no private-network allowance, no proxy/stealth
  identity and only the fixed Obscura tools needed by the four wrappers.
  `web_search` and page reads are automatic when enabled; every
  `web_action` (click, fill, select, check, uncheck, press) requires approval
  showing the page, title, target and value. Search uses Obscura's Keenable
  provider with a separate opt-in and query-egress warning. The
  [agent web record](../../research/2026-12-20-agent-web-obscura.md) records
  tests, live checks and limits.
- Remote providers require explicit per-message consent. Anthropic and Gemini
  profiles require a saved key. Provider keys and environment state are never
  handed to the agent process; the agent calls the Engine's existing provider
  runtime directly. A local provider needs no key.
- File-change restore works per record and across the whole session. A
  session-wide restore groups changes by path, checks every affected file
  before writing, refuses all paths on a conflict, is idempotent and records a
  restore entry for each changed path. Neither restore mode can roll back
  external effects of shell commands.
- Native provider tool calling, an optional A0 Lite ACP backend, a general MCP
  host and REA are deliberately not included. The narrow Obscura MCP subprocess
  bridge described above is the only MCP surface; see the
  [agent integration decision record](../../research/2026-12-20-agent-integration-decisions.md)
  and its web amendment.

### Agent voice

- Dictation is native: cpal captures a selected input backend/device, the
  callback downmixes bounded frames, and the Engine converts a 60-second maximum
  clip in memory to a 16 kHz mono PCM16 WAV. No raw audio is written to disk or
  kept after the request. A network or backend failure does not silently switch
  to another endpoint.
- One STT endpoint and one TTS endpoint are configured in `voice.settings.v1`
  (OpenAI-compatible `/audio/transcriptions` and `/audio/speech`; optional
  model/voice, `language`/`languages` dialect, backend/device). Optional bearer
  keys are environment-only (`ENGINE_SPEECH_API_KEY`,
  `ENGINE_TTS_API_KEY`), not stored in the database or exposed to the webview.
  The input backend selector exposes each available PulseAudio/ALSA backend;
  native PipeWire was removed from the final packaged feature set because its
  `libspa-sys` bindgen stage could not be built against Ubuntu 24.04's PipeWire
  1.0.5 headers. PipeWire desktops use the PulseAudio compatibility server. The
  selector was added after the live check found that the automatic development
  PipeWire host listed a virtual monitor but delivered a `DeviceNotAvailable`
  stream error, while the PulseAudio host captured it.
- Remote STT requires a per-recording consent checkbox and remote TTS a
  per-message confirmation; the Engine enforces both before any request. Loopback
  endpoints bypass ambient proxies, redirects are not followed, and response
  sizes are bounded.
- The transcript is an editable review. Insert appends it to the Agent composer;
  Send remains separate and is disabled while a recording, transcription or
  review is active. The UI cancels capture when the Agent tab or Source &
  Editing pane is hidden and does not switch sessions during a voice operation.
- Read-aloud is explicit on final assistant messages only. Tool calls and code
  blocks are skipped, playback is interruptible, and the shared stop event
  prevents two replies from reading over each other. No global shortcut, input
  level meter, streaming ASR or automatic read-aloud is included in this
  increment. See the [agent voice record](../../research/2026-12-20-agent-voice.md).

### API workspace

- A native Rust runner in `crates/http` is the only send path. It permits HTTP(S),
  rejects URL credentials/fragments and transport headers, caps request/response
  bodies and headers, disables redirects and proxies, pins DNS, and classifies
  every resolved address. Metadata, link-local, unspecified, multicast,
  broadcast, reserved and documentation addresses are hard-denied.
- `.engine/api/workspace.json` holds collections, requests and one variable set.
  Secret variables are keyed in the OS keychain and never written to the file,
  history or workspace view. `{{name}}` substitution covers URL, headers and
  body; unresolved variables fail before sending. Literal sensitive header
  values are rejected at save time.
- Send is a prepare/approve/execute sequence. A new origin and address class
  require explicit trust; grants are stored per project and can be revoked.
  Prepared requests expire after five minutes. History stores request metadata,
  a redacted URL, status, duration and byte count only.
- The **API** tab expands across Story and Code while active. It provides Client,
  OpenAPI docs and History views plus collections, request/response editing,
  variable/secret management and trusted origins. The workspace dirty flag feeds
  the close and project-switch guards.
- OpenAPI 3.0/3.1 YAML/JSON import resolves local `$ref`s, rejects external
  `$ref`s and generates saveable requests for parameters, security placeholders
  and JSON/form/text bodies with a report. Swagger 2.0 is rendered as docs but
  not imported. Docs are read-only RapiDoc 15.2.1 (lazy, 737 kB minified): Try-it,
  authentication, server selection, spec URL/file loading, mock server and MCP
  are disabled. Documentation links open only through a validated HTTP(S)
  command. RapiDoc is themed from Engine tokens and follows dark/light/contrast.
- This is Engine JSON, not OpenCollection YAML; there is one variable set, no
  named environments, no collection runner/scripts/tests, no OAuth2 flows, no
  multipart uploads and no in-docs Try-it. RapiDoc was the research fallback;
  Scalar's CSP/isolation spike remains uncompleted.

### Agent Zero Lite decision

The [A0 Lite and REA research](../../research/2026-12-20-agent-zero-lite-and-rea.md)
found that a0lite's ACP mode has no permission prompts, no structured diffs or
MCP surface, requires Python 3.12+ and a POSIX host, and would need a
credential-isolating broker and OS sandbox to be safe inside the desktop app.
The post-0.1 implementation therefore takes the **local-equivalent route**: the
native Engine agent is the in-app agent. A0 Lite remains an optional ACP backend
and a separate packaging/compatibility project, not the security foundation.
REA and general MCP servers remain optional external tool providers through a
future general MCP client. Obscura is the documented narrow exception for agent
web access. The final decisions, including the native tool-calling scope and
future acceptance criteria, are recorded in the
[agent integration decision record](../../research/2026-12-20-agent-integration-decisions.md).

### Motion

Motion is CSS-native: shared timing and spring tokens, transform/opacity
entrances, icon feedback, a sliding active-tab indicator, a pending-approval
pulse and a working shimmer. No animation library or new runtime dependency is
included. The motion contract is guarded by tests and the explicit
`prefers-reduced-motion` rules; the existing global duration override remains.
See the [motion research note](../../research/2026-12-20-motion-inspiration.md).

## Security and privacy boundaries

- Project file operations are confined to the active canonical project root.
  Protected VCS/Engine-data locations and boundary escapes are rejected.
- Agent writes and commands require explicit Build approval; Ask/Plan cannot
  mutate. Cancellation and project switching stop the active turn.
- Agent command output is bounded; provider responses and command logs are not
  treated as trusted instructions outside the tool loop.
- Web page content, search snippets and browser tool output are untrusted data.
  Engine exposes no page JavaScript evaluation, cookie/storage access, downloads
  or generic MCP tool calls. Obscura runs with the user's OS authority (no OS
  sandbox), so upstream's V8 isolation warning remains a documented residual
  risk. Search queries leave the machine only after the separate search opt-in.
- API origin approvals are per project and address class; private, loopback,
  shared and public destinations are classified before the request. History is
  metadata-only. Request/response bodies and headers are never persisted.
  API variables marked secret are kept in the OS keychain; the workspace file
  contains only their names. The keyring crate must use its platform native
  backends; a session-only fallback is explicit in the UI when unavailable.
- RapiDoc docs never send requests: Try-it/authentication/mock/network features
  are disabled, external `$ref`s are rejected, and documentation links are
  opened through a validated HTTP(S) `open_documentation_url` command. The
  existing CSP remains unchanged.
- Remote model use requires per-message consent. Provider credentials stay in
  the Engine provider runtime.
- Voice audio is captured natively and held only in memory. Remote STT/TTS
  consent is enforced per use in Rust; optional speech API keys remain in the
  Engine environment and are never sent to the webview. Read-aloud omits tool
  output and code, and a failed local endpoint does not fall back to a remote
  one.
- A local command approved by the user runs with the user's OS authority; it
  is not OS-sandboxed. This, unknown-project command execution and a0lite's
  unsandboxed terminal are explicit trust decisions.
- Evidence, search and AI data remain scoped to the active project; released
  0.1 behavior and migrations are preserved.
- Diagnostics, retention and provider state are not populated on a fresh
  install except by explicit user action.

## Verification strategy

- Rust: unit and integration tests for file safety, hashes, atomic saves,
  hard links, no-replace renames, folder operations, per-record and
  session-wide restore conflicts, approvals, denial/cancellation, command
  execution, legacy plan upgrade, duplicate port validation, port reservation
  and retry, PTY lifetime/background cleanup and store migration.
- UI: component tests for the editor, terminal drawer, agent panel, approvals,
  restore, workspace focus/onboarding, preview focus, web settings, motion
  contract and accessibility. Axe checks disable only color-contrast and
  synthetic-region rules, and some components are checked standalone.
- API: `engine-http` policy/execution tests and Engine integration tests for
  workspace save/secret absorption, origin approval, redacted history, literal
  sensitive-header refusal, OpenAPI docs/import, Swagger docs, external `$ref`
  rejection and unresolved variables. UI tests cover the API workspace client,
  history, CodePane tab and dirty guard; a debug live check verifies keychain
  persistence, approval/send, history and RapiDoc/Swagger rendering.
- Quick Open: fuzzy/path/state tests, EditorPane external-open focus, an App
  Mod+P integration test and a real-window debug check.
- Story source fallback: Engine integration tests for Next App/Pages routes and
  literal/ambiguous/generic click labels, a jsdom recorder-label test and a
  debug live check on the user's Next project; the final package's clean-install
  `.deb` also carries the same fallback.
- Voice: Engine/cpal WAV and resampling tests, HTTP request-shape tests,
  settings/consent integration tests, and UI tests for settings, recording,
  transcript review and read-aloud. A real-window virtual-microphone/scripted-
  endpoint check is recorded in the [agent voice record](../../research/2026-12-20-agent-voice.md);
  a physical microphone and real speech model were not available here.
- Tauri: command names and channel wiring; real-window debug checks cover the
  end-to-end path. Packaging and clean-install checks are recorded in the
  [Elucid/source-fallback build notes](../../release/2026-12-20-elucid-story-fallback-build.md)
  and the earlier [final branch build notes](../../release/2026-12-20-engine-0.1-final-build.md);
  the later focus and Obscura web checks are in their own live-check records.
- Real model evaluation is separate from scripted-provider integration tests;
  no real-model quality claim is made from the scripted checks.

## Open items

- The latest branch Linux packages are in
  `target/post-0.1-bundle/2026-12-20-89b347d/` and recorded in the
  [Elucid/source-fallback build notes](../../release/2026-12-20-elucid-story-fallback-build.md).
  They add the Elucid visible brand and Story source fallback; the
  clean-installed `.deb` verified those with a copy of the user's data, and all
  four desktop entries display Elucid. The earlier `3f8407e` packages and
  [final branch build notes](../../release/2026-12-20-engine-0.1-final-build.md)
  remain the comprehensive clean-install evidence for pane collapse/zen, API,
  Quick Open and OpenAPI; the earlier `27b25f2` packages, its
  [build notes](../../release/2026-12-20-editor-agent-build.md) and the
  [earlier live-window check](../../research/2026-12-20-editor-agent-final-live-check.md)
  are preserved. Voice and web remain host-live-checked. Native PipeWire is not
  compiled and the packaged voice backends are PulseAudio and ALSA. macOS
  packaging, other-distro clean-install checks, signing/notarization and
  distribution credentials remain external decisions.
- The whole-app range review for `0fcdcec..bba4b71` is complete. Its low
  backend items and the pre-existing cross-process port race were closed in
  follow-up commits; see the [range review](../../research/2026-12-20-post-0.1-range-review.md).
- The native tool protocol, A0 Lite ACP, general MCP and REA decisions remain
  final for this branch; the narrow Obscura MCP exception and its criteria are
  recorded in the [agent integration decision record](../../research/2026-12-20-agent-integration-decisions.md).
  Real-model quality/native-tool and web-tool reliability remains unrun without
  credentials. Obscura bundling, Keenable terms, OS sandboxing and a configurable
  search provider remain external/open decisions recorded in the
  [agent web record](../../research/2026-12-20-agent-web-obscura.md).
- API and Quick Open limitations are recorded in the
  [API workspace record](../../research/2026-12-20-api-workspace.md) and
  [Quick Open record](../../research/2026-12-20-quick-open.md): no named
  environments or OpenCollection YAML, no Swagger import, no OAuth2/scripts/
  multipart/collection runner/docs Try-it, metadata-only history, and no
  go-to-line/go-to-symbol. RapiDoc is the read-only docs fallback; Scalar's
  spike remains future.
- Voice limitations are recorded in the
  [agent voice record](../../research/2026-12-20-agent-voice.md): physical
  microphone/real-model checks, OS-keychain storage for optional remote speech
  keys, multiple speech profiles, streaming ASR/input level, global
  push-to-talk and native PipeWire packaging (the final package uses PulseAudio
  and ALSA; PipeWire desktops use the PulseAudio compatibility server) remain
  follow-ups or documented limits.
- Drag-and-drop in the explorer is not implemented; cross-folder moves use the
  rename fields. It remains an optional future convenience, not part of the
  requested P1 acceptance.
- Engine's own licence, AUR publication and signed/attested releases remain
  external decisions.
