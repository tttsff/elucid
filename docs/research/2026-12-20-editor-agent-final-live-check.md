# Final editor/agent workspace live-window check

Date: 2026-12-20. Scope: the final follow-up round on branch
`build/engine-0.1`: native folder selection, folder operations, in-editor
find, and session-wide checkpoint restore. This is a host debug-build check
under Xvfb/Openbox with a scripted local provider; the packaged checks are
separate and recorded in the
[build notes](../release/2026-12-20-editor-agent-build.md).

## Setup

- Host debug binary from the final branch tree after the UI follow-ups, built
  with `npm --prefix ui run build` and `cargo build -p engine-desktop`.
- Isolated app data and project at `/home/elam/tmp/engine-final-check`; the
  project contained `README.md` and `src/app.ts`.
- Agent check used `/home/elam/tmp/engine-agent-e2e`, whose isolated database
  already had the loopback `live-stub` provider. A scripted HTTP/SSE server on
  `127.0.0.1:18091` returned two `write_file` tool calls in one turn followed
  by a final answer. This is not a real language model.
- The X11 window was activated explicitly before each interaction after the
  native dialog closed; without that, xdotool input could go to the previous
  window rather than Engine. This was an automation detail, not an app error.

## Observed

| Step | Result |
|---|---|
| Open project | **Open project** launched the native GTK folder chooser titled **Choose project folder** ([chooser](screenshots/2026-12-20-final-folder-chooser.png)). After selecting the project folder, the path field contained the selected path and **Start** appeared; no project opened until Start was pressed ([selected path](screenshots/2026-12-20-final-folder-selected.png)). Start opened the project and the index reached ready. |
| New folder | The Explorer's **New folder** action opened a form. Creating `src/new-folder` placed an empty folder on disk and showed it in the tree under src ([created folder](screenshots/2026-12-20-final-folder-created.png)). |
| Rename folder | The per-row rename action opened a form prefilled with `src/new-folder`; changing it to `src/renamed-folder` renamed the directory on disk and updated the tree. |
| Delete folder | The per-row delete action showed a full-width confirmation naming the folder. Confirming removed the folder; the desktop directory listing no longer contained it ([confirmation](screenshots/2026-12-20-final-folder-delete-confirm.png)). |
| In-editor find | Opening `src/app.ts` and pressing Ctrl+F opened CodeMirror's find panel in place. Typing `value` highlighted the match. The panel was first checked with the default light controls; the theme was then extended for Engine's dark/light/contrast variables and rechecked with readable dark fields and buttons ([find](screenshots/2026-12-20-final-editor-find.png)). |
| Agent two-write turn | In a new Build session, one prompt produced two sequential `write_file` approvals. Both are recorded per call; the provider was called after each decision. Two files were written and the session showed **2 file changes** with **Restore all changes** ([two changes](screenshots/2026-12-20-final-agent-two-files.png)). |
| Session-wide restore | **Restore all changes** opened the confirmation message. The first run exposed that the confirmation could open below the scroll fold; the auto-scroll dependency was fixed and the final build showed the complete confirmation with its **Restore all** and **Cancel** actions ([final confirmation](screenshots/2026-12-20-final-restore-all-confirm.png)). Confirming the earlier build's same flow restored both files, removed the created file, showed **Restored 2 files to the state before this session.** and listed four change records ([restore result](screenshots/2026-12-20-final-restore-all-done.png)). |
| Exit | The final debug runs closed through Alt+F4 with exit code 0. |

The two-write turn also exposed a UI race worth fixing: the first approval's
asynchronous response could arrive after a second approval request, so approval
busy state and pending-approval clearing are now scoped by call id. The new UI
regression test keeps the second approval enabled while the first approval
response is still pending.

## Boundaries

- The provider was scripted, not a real model; no real-model tool reliability or
  native provider tool-calling claim is made.
- Session-wide restore was exercised for a successful two-path restore. The
  Rust tests cover blocked conflicts, all-path preflight, idempotency and a
  prior per-change restore; those conflict variants were not replayed in the
  window.
- Folder creation/rename/delete and the folder chooser were exercised live;
  drag-and-drop is not implemented (moves use the rename fields).
- The PTY process-group and background-job cleanup is covered by the Rust
  integration tests. The prior real-window PTY/agent checks remain in the
  point-in-time notes linked from the root README.
- One earlier debug invocation closed with a transient exit code 139 during
  GTK/WebKit teardown after a long mixed editor sequence; three final debug runs
  (including the native chooser plus find and the agent restore path) exited 0,
  and the packaged checks recorded in the build notes completed normally. No
  reproducible app failure was found.
