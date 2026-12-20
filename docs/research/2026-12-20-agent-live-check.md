# Native agent live-window check

> Point-in-time check. Later commits added per-record restore, session-wide restore, the folder picker/Start flow and the final packaging. The current state is recorded in the [final workspace live check](2026-12-20-editor-agent-final-live-check.md) and the [build notes](../release/2026-12-20-editor-agent-build.md).

Date: 2026-12-20. Scope: real-window verification of the native agent backend
and the Agent workspace introduced in `292bc27` and `9f36b5f`. This is a
debug-build integration check, not a packaged-release or real-model evaluation.

## Setup

- Host debug binary built from branch `build/engine-0.1` at `9f36b5f` after
  `npm --prefix ui run build`. Tauri window 1440x900 on the Ubuntu 24.04.5
  rootfs Xvfb display with Openbox, same X11 flags as the terminal check.
- Isolated application data at
  `/home/elam/tmp/engine-agent-e2e/data`; the database was created by the app on
  first launch (schema 12, no agent rows) and then received one provider record
  directly through SQLite: `live-stub`, OpenAI-compatible, model
  `scripted-model`, base URL `http://127.0.0.1:18091`, local, no API key.
- The local endpoint was a small scripted HTTP/SSE server, not a real model. It
  returned four scripted assistant messages in order: a `write_file` tool block
  for `src/app.js`, a final answer, a `run_command` tool block for
  `sh -c "printf 'AGENT_LIVE_OK'"`, and a final answer.
  Seeding the provider directly was a harness shortcut; the provider-editing UI
  was not part of this check.
- Project: `/home/elam/tmp/engine-agent-e2e/project` with
  `src/app.js` containing `console.log('agent live fixture')`. Agent mode:
  Build.

## Observed

| Step | Result |
|---|---|
| Fresh Agent tab | The Agent workspace showed `No sessions yet`, Ask/Plan/Build mode buttons with Build selected, provider `Live stub · local`, and the empty-state guidance. |
| New session and prompt | `New` created session `3b3cb91b-...`; the composer became enabled. Typing the prompt and pressing Enter persisted the user message and started the agent turn. |
| Write approval | The provider's `write_file` tool call appeared as an **Awaiting approval** card with a unified diff. No file change happened before approval ([approval screenshot](screenshots/2026-12-20-agent-write-approval.png)). |
| Approve write | After **Approve**, the provider was called again with the tool result. `src/app.js` became `console.log('agent live update')`; the final assistant message appeared, the session title changed to the prompt, and the file-change summary showed one change. |
| Run-command approval | A second prompt produced a **Run command** approval card showing the program, args and project cwd. After **Approve**, the command ran and returned exit code 0; the final answer reported `AGENT_LIVE_OK` ([command screenshot](screenshots/2026-12-20-agent-command-approved.png)). |
| Restart persistence | Closing and relaunching the app with the same data reopened the project and Agent tab with the previous session automatically selected, its messages, tool cards, diffs and file-change summary present ([history screenshot](screenshots/2026-12-20-agent-history-after-restart.png)). |
| Graceful exit | With no active turn, Alt+F4 through Openbox closed the window and the debug process exited 0. |

Database evidence after the run:

- `agent_sessions`: 1 Build session, provider `live-stub`, model
  `scripted-model`.
- `agent_messages`: 8 rows (user, assistant tool call, tool result, final
  assistant, repeated for the second prompt).
- `agent_file_changes`: 1 row for `src/app.js`, action `write`,
  before hash `6d7de63f...e7236`, after hash `75ae09a7...342c3`, with the old and
  new content stored for future restoration.

## Boundaries

- This is the host debug binary under Xvfb, not a rebuilt `.deb`/AppImage and not
  a clean-install test of new packages.
- The provider was scripted, not a real language model. The check proves the UI,
  Tauri command/channel, engine, tool loop, approval, file write and process
  execution are connected; it does not measure how reliably a real model follows
  Engine's `engine-tool` JSON protocol or how well it edits real code.
- Remote-provider consent, approval denial, cancellation and concurrent-turn
  rejection have automated Rust/UI coverage, but only the local approval path
  was exercised live.
- File changes are snapshotted and listed, but a restore/rollback command and UI
  are not implemented yet.
- The Agent Zero Lite ACP bridge is not implemented; the native agent above is
  the current in-app agent implementation.
- Shell commands run as captured processes with a 120 second timeout and bounded
  log lines, not an interactive terminal.
