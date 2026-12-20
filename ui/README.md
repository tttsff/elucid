# Elucid UI (Engine 0.1 codebase)

Elucid is the visible product name for the Engine 0.1 codebase. This is the desktop web UI for Elucid's M0–M2 development. It is a React 19 + Vite + TypeScript app styled with Tailwind CSS v4 and vendored shadcn/ui components on Base UI primitives. Geist and Geist Mono are bundled locally. It includes the M0 Story/Preview/Code flow, the M1B Index report, background status polling and Code/Structure navigation, the M1C Language servers panel in the Index dialog, the M1D keyboard-first search overlay with on-device model setup and coverage status, and the M2 run-plan/confirmation editor, capability summary, supervised session panel with logs/restart/stop, embedded Preview/Terminal tabs, terminal command runner and startup error surface.

## Commands

From this directory (or with `npm --prefix ui` from the repository root):

```sh
npm ci
npm test -- --run
npm run build
npm run lint
npm run dev
```

`npm run build` runs TypeScript project checks and then Vite. The production assets are written to `ui/dist` and are embedded in the Tauri desktop shell by the `engine-desktop` crate.

## Runtime contract

The UI calls these Tauri commands through `src/api.ts`:

`open_project`, `start_manual`, `stop_session`, `list_actions`, `get_story`, `read_source`, `open_external`, `index_status`, `index_report`, `rebuild_index`, `cancel_index`, `delete_index`, `set_include_excluded`, `language_servers`, `set_language_server`, `structure_overview`, `file_outline`, `symbol_context`, `search`, `search_status`, `prepare_search_model`, `use_search_model_directory`, `get_run_plan`, `save_run_plan`, `confirm_run_plan`, `start_plan`, `session_status`, `restart_node`, `capabilities`, `session_logs`, `run_terminal_command`, `startup_status`, `read_file`, `write_file`, `delete_file`, `rename_file`, `create_folder`, `rename_folder`, `delete_folder`, `open_terminal`, `write_terminal`, `resize_terminal`, `close_terminal`, `agent_sessions`, `agent_session`, `agent_create_session`, `agent_set_mode`, `agent_delete_session`, `agent_send`, `agent_approve`, `agent_cancel`, `agent_restore_file_change`, `agent_restore_session_changes`, `web_status`, `set_web_settings`, `voice_status`, `voice_set_settings`, `voice_devices`, `voice_start_recording`, `voice_stop_recording`, `voice_cancel_recording`, `voice_speak`, `api_workspace`, `api_save_workspace`, `api_set_secret`, `api_clear_secret`, `api_prepare_request`, `api_approve_prepared`, `api_execute_prepared`, `api_spec_view`, `api_import_openapi`, `api_history`, `api_clear_history`, `api_trusted_origins`, `api_revoke_origin`, `open_documentation_url`.

Requests and responses use the camelCase/snake_case shapes in `src/types.ts`. During browser-only development the Tauri invoke bridge is absent, so the UI will report command errors; use the desktop shell for a real session.

Search is available from the top-bar **Search project** button, `Ctrl/Cmd+K`, or `/` outside text fields. The overlay autofocuses the query, supports Hybrid/Literal/Regex modes, arrow-key result navigation, Enter to open code and Escape to close; results load the Code tab at the matching path and line. The model panel reports download/verification/embedding state, license and source, can prepare the on-device EmbeddingGemma 2 model, and accepts a verified local model directory. Search stays usable without a model (lexical fallback), and the UI reports the coverage and warnings honestly.

The M2 surfaces are:

- **Run plan.** Detected candidates show their file evidence, commands and warnings. *Use this plan* saves a candidate; the plan editor changes the title, node and prep commands, working directory, environment, ports and dependency edges. Detection changes are shown as a concrete executable/evidence diff and require explicit reconfirmation before Start; saved edits are kept. A saved plan must be saved and explicitly confirmed before *Start plan* becomes available; editing disables start until save and confirm. The manual command form saves a manual plan and it must still be confirmed before a plan start.
- **Capabilities.** The top-bar capability summary reports reading/index coverage, search/model state, language servers, launch, preview, recorder injection, OTLP, correlation, runtime adapters and AI from real Engine state, with unavailable/not-configured states and reasons.
- **Session.** The session panel reports per-node state, pid, ports, readiness, errors, the bounded live node log and the bounded tail of successful preparation logs. It offers node restart and stop. Crash recovery, dependent restarts and stop ordering are Engine side.
- **Preview/Terminal.** The embedded preview iframe uses a sandbox and the exact loopback preview surface; the external browser fallback remains. The Terminal tab runs a program with separate arguments in the active session environment and shows its output, exit status, failure reason, duration and Action id. Stop remains available while a command is running and cancels it through the Engine session; a command has a 600 s bound. The command is recorded as a command/process Action; environment values are not rendered.
- **Startup.** A data-directory or single-instance initialization failure is shown as an error screen instead of a half-working workspace.

This section describes the M2 baseline. M3–M5 and the post-0.1 editor/agent workspace are complete for this branch as documented below and in the [root README](../README.md); search chunking, the model artifact and the retrieval evaluation remain documented in the [search README](../crates/search/README.md).

## M3 UI additions

- The capability badge separates runtime adapters, browser adapters and attached agents.
- The Story step detail shows React component/handler/stack labels for captured UI events, inferred handler source provenance, bounded raw evidence, values payload previews and library-frame collapse.
- The Session panel toggles values capture off/on for the active session; the Story pane only shows redacted payloads stored by the Engine.
- The Code/Story/UCM drift behavior is unchanged; source drift warns while raw evidence remains inspectable.

## Post-0.1 editor/agent additions (complete for this branch)

- **Open project** opens the native OS folder chooser and shows the selected
  path before **Start** opens it. A manual path and the typed-path command
  remain. Folder selection uses `@tauri-apps/plugin-dialog`; the backend
  registers `tauri-plugin-dialog` and allows `dialog:allow-open`.
- The Editor workspace also has an interactive **Terminal** drawer, toggled from
  the Explorer header. It starts a real project-root PTY shell without needing a
  running session, streams output through a Tauri channel, forwards input and
  resize events back, queues input/resize during startup, and closes its shell
  on drawer close, project switch or app exit. A separate waiter removes
  naturally exited shells and terminates background jobs in the shell session.
  The renderer is xterm.js, lazy-loaded with the drawer; the core and xterm.js
  chunk are separate from the initial UI bundle. See the
  [editor and PTY terminal manual check](../docs/research/2026-12-20-editor-terminal-manual-check.md)
  and the final [workspace live check](../docs/research/2026-12-20-editor-agent-final-live-check.md).

- The **Editor** tab in the Code workspace provides a collapsible file explorer built from the indexed editable text files and policy-visible folders (including empty folders), multi-file tabs with dirty markers, guarded close prompts, and save with the hash of the version that was read. Files and folders can be created, renamed and deleted; folder actions have confirmation, per-row rename/delete controls, and open tabs follow renames. The read-only Code and Structure tabs remain available for evidence and UCM navigation. Ctrl/Cmd+F opens CodeMirror find.
- The editor uses CodeMirror 6. The editor core and each language grammar are loaded on demand, so the main UI bundle does not carry the editor. Dark, light and high-contrast themes use semantic syntax tokens; unsupported languages remain plain-text editable.
- The file APIs (`read_file`, `write_file`, `delete_file`, `rename_file`) accept project-relative UTF-8 files only, reject traversal/symlink escapes and protected VCS or Engine-data locations, cap files at 2 MiB, and require an expected hash for overwrites, deletes and renames. Create mode requires an existing parent directory. Final symlink paths are refused for delete and rename so a link cannot cause its target to be removed or moved. Saves use a fsynced same-directory scratch file and atomic replacement; mode, owner and group are preserved, writable parent folders are required, and writes to multiply hard-linked files are refused. File and folder renames use a no-replace operation. The Editor can create empty files and folders, rename the active saved file or a folder, and delete the active file or a folder after confirmation; empty folders appear in the tree and scratch files never appear. Unsaved files and stale hashes are refused.
- **Quick Open** opens from `Mod+P` or the command palette, filters the indexed editable files with fuzzy path matching, supports arrow navigation and Enter, and opens the selected file in the Editor while focusing CodeMirror. Excluded files never appear. Go-to-line and go-to-symbol are not implemented yet. See the [Quick Open record](../docs/research/2026-12-20-quick-open.md).
- `view.editor` (default `Space b`) opens the Editor tab. Visible Editor controls are also collected into the command palette through the screen-control path.
- The **Agent** tab exposes native Engine agent sessions over the active project. Ask and Plan are read-only; Build reads automatically and asks for approval before every file write or command. Messages and tool calls stream over a Tauri channel; write approvals show a diff, and approved writes are snapshotted as file changes. The session file-change summary can restore an individual checkpoint or **Restore all changes** for the session. Session-wide restore preflights every path, refuses the whole operation on a conflict, is idempotent and records each restored path; shell command side effects are not reverted. Sessions and their message/file-change history persist in the store. Remote providers require per-message consent. `view.agent` defaults to `Space g`. The Agent workspace is a native Engine agent, not an Agent Zero Lite, general MCP or REA integration. Its opt-in web access runs a narrow allowlisted Obscura MCP stdio child for that feature only; the [decision record](../docs/research/2026-12-20-agent-integration-decisions.md) and [agent web record](../docs/research/2026-12-20-agent-web-obscura.md) explain the choices. Web access is off by default and configured from the Agent toolbar; searches, page reads, approvals and connection status are surfaced in the UI. The editor, terminal, native agent and motion work are included in the post-baseline packages described in the [build notes](../docs/release/2026-12-20-editor-agent-build.md).
- The code tab list is an ARIA tablist with roving focus. Motion is CSS-native and honours `prefers-reduced-motion`; see [the motion inspiration note](../docs/research/2026-12-20-motion-inspiration.md). Reduced-motion removes decorative icon travel and panel animation while retaining the active-tab underline and status text.

- **Workspace focus and onboarding.** Local Control, Observed Story and Source & Editing each collapse to a labelled strip; zen mode hides chrome and side panes; the Preview header expands an in-app iframe dialog. Before a project opens, the central area is the unified project-onboarding card. Story action clicks clear stale structure targets, open Code and use action-level source fallback when needed.
- **Agent web access.** A Configure dialog in the Agent toolbar enables web access, optional Keenable search, and an external Obscura binary path. `web_open`/`web_snapshot`/`web_search` read without approval once enabled; every `web_action` approval shows the page URL, title, action, target and value. The UI warns about prompt injection, query egress, and the external-binary requirement.
- **Agent voice.** The Agent composer has a Dictate button, a live recording timer/device status and a Cancel action. Stop uploads the in-memory recording to the configured OpenAI-compatible STT endpoint and shows an editable transcript review; only **Insert** appends it to the composer, and Send is disabled while a recording/transcription/review is active. Remote STT requires a per-recording checkbox, which Rust enforces. The Voice settings dialog configures separate STT/TTS endpoints, language-hint dialect, TTS voice/format/provenance, and input backend/device selection; optional remote API keys are environment-only. Final assistant messages get explicit Read aloud buttons (local/remote TTS consent, Stop, shared stop event), while tool calls and code blocks are never read. Leaving the Agent tab or collapsing Source & Editing cancels a recording and stops read-aloud. See the [agent voice record](../docs/research/2026-12-20-agent-voice.md) and [voice research](../docs/research/2026-12-20-voice-research.md).

- **API workspace.** The API tab (also a top-bar API button) expands across the Story and Code regions. It loads `.engine/api/workspace.json` and provides collections, a request editor, headers/body, variables and keychain-backed secrets, a response viewer, OpenAPI 3.x docs and import, Swagger 2.0 docs, history and trusted origins. New-origin sends require an explicit **Trust and send** step and show the address classes; approvals are remembered until revoked. Request/response bodies and headers never enter history. The docs view uses lazy RapiDoc with Try-it/authentication/mock/network disabled; `$ref`s are project-local. The API workspace dirty state feeds the existing close and project-switch guards. The keychain backend now uses native platform storage with a session fallback, not the keyring mock. See the [API workspace record](../docs/research/2026-12-20-api-workspace.md).

## M4 UI additions

- AI sheet: provider settings (add/edit/delete/default, key status, test, model fetch, local/remote badge), evidence preview with token usage and sources, per-send remote consent, streaming answer labelled AI-generated with provider/model, clickable citations (unmatched flagged), sources used, retry, stop, follow-up turns and local history delete/clear.
- Command palette, keymap help/rebind with Standard reset, Navigate/Insert status bar, Space-leader chords, and dark/light/high-contrast theme cycle.
- Data & diagnostics: retention policy, evidence usage, prune now, guarded delete-evidence and diagnostics JSON export.
- Keyboard shortcuts are paused for bare keys and the leader while typing; modified shortcuts remain global. Remaps and theme persist in local storage.
