# Editor file operations and checkpoint restore live check

> Point-in-time check. Later commits added folder create/rename/delete, visible empty folders, CodeMirror find, session-wide restore, atomic saves and the final packaging. The current state is recorded in the [final workspace live check](2026-12-20-editor-agent-final-live-check.md) and the [build notes](../release/2026-12-20-editor-agent-build.md).

Date: 2026-12-20. Scope: real-window verification of the editor file
operations and the agent checkpoint restore added on branch
`build/engine-0.1`. The host debug binary was built after the motion commit
`65753d7` and includes the editor additions from `6c303cd` and restore from
`7295d1c`. This is a debug-window check, not a packaged-release test.

## Setup

- 1440x900 Tauri debug window on the Ubuntu 24.04.5 Xvfb/Openbox surface, with
  the same isolated XDG directories and software-rendering flags as the earlier
  editor and agent checks.
- Editor run: fresh application data at
  `/home/elam/tmp/engine-editor-e2e/data`, a two-file project at
  `/home/elam/tmp/engine-editor-e2e/project` (`src/app.ts` and `README.md`), no
  seeded provider or agent data.
- Checkpoint run: the existing data and project from the earlier agent check
  at `/home/elam/tmp/engine-agent-e2e`, which had one approved agent write of
  `src/app.js` (`console.log('agent live fixture')` to
  `console.log('agent live update')`), and one matching checkpoint.

## Editor file operations

| Step | Observed |
|---|---|
| Open the Editor workspace | Explorer showed two indexed files. Header controls: new file, terminal drawer and refresh. |
| **New file** | The form accepted `src/hello.ts`. The file was created on disk (0 bytes), the explorer count went from 2 to 3 and the tree showed the new file under `src`, and the tab opened at `src/hello.ts`. The file watcher/index refreshed without a manual rebuild ([screenshot](screenshots/2026-12-20-editor-file-created.png)). |
| **Rename** | Renaming the active `src/hello.ts` to `src/hello-renamed.ts` changed the on-disk path, the explorer row, the tab title and the active editor path ([screenshot](screenshots/2026-12-20-editor-file-renamed.png)). |
| **Delete** | The toolbar requested a confirmation containing the full path and the “cannot be undone” warning. After **Delete file**, the file was removed from disk, the explorer returned to two files, and the tab closed ([screenshot](screenshots/2026-12-20-editor-file-deleted.png)). |
| Exit | With no dirty tabs, Alt+F4 closed the window and the debug process exited 0. |

The save, delete and rename paths all use the active file hash from disk. The
automated suites cover stale-hash rejection, protected paths, traversal paths,
and destination collision; those conflict cases were not replayed in the
window.

## Checkpoint restore

The Agent tab reopened the persisted Build session. The file-change summary was
expanded to show `CHANGED src/app.js`; clicking **Restore** produced these
results:

- the UI notice reported `Restored src/app.js.`;
- `src/app.js` on disk returned to `console.log('agent live fixture')`;
- the session summary changed to two file changes and now listed both the
  original `CHANGED src/app.js` and the new `RESTORED src/app.js` entry, each
  with its own Restore control ([screenshot](screenshots/2026-12-20-agent-checkpoint-restored.png));
- the store contained the original `write` record and a new `restore` record
  with the reverse before/after content snapshots.

The restore run had no provider turn active. The engine tests cover blocking a
restore during an active turn, refusing a restore when the current file no
longer matches the checkpoint, create/delete restoration, and undoing a
restore; those edge cases were not all replayed live. Restore operates on one
recorded file change at a time; there is no session-wide “restore all” action
yet.

## Boundaries

- Debug host binary under Xvfb, not a rebuilt `.deb`, RPM, AppImage or pacman
  bundle. The existing 0.1 packages do not contain these controls.
- No folder creation, folder rename/delete, drag-and-drop or editor-native find
  was added in this increment.
- Motion was checked separately; see
  [the motion note](2026-12-20-motion-inspiration.md). The brand-hover still
  and CSS contract tests cover the motion system, not every transition or a
  recorded animation.
