# Editor and PTY terminal manual check

> Point-in-time check. Later commits added the native folder picker/Start flow, PTY natural-exit and background-process cleanup, atomic saves and the final packaging. The current state is recorded in the [final workspace live check](2026-12-20-editor-agent-final-live-check.md) and the [build notes](../release/2026-12-20-editor-agent-build.md).

Date: 2026-12-20. Scope: source-tree real-window check of the post-0.1 editor
and the new integrated PTY terminal (`c19ec25`). This is not a packaged-release
verification.

## Build and environment

- Host debug binary from branch `build/engine-0.1` at `c19ec25`, built with
  `cargo build -p engine-desktop` after `npm --prefix ui run build`.
- Xvfb 21.1.11 from the Ubuntu 24.04.5 rootfs, TCP display `:98`, with
  Openbox from the same rootfs. The Tauri window was 1440x900.
- App launch flags: `GDK_BACKEND=x11`,
  `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`,
  `WEBKIT_DISABLE_COMPOSITING_MODE=1`,
  `WEBKIT_DISABLE_DMABUF_RENDERER=1`, `LIBGL_ALWAYS_SOFTWARE=1`.
- Isolated `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_CONFIG_HOME` and
  `XDG_STATE_HOME` under `/home/elam/tmp/engine-pty-e2e`; no host Engine data
  was used.
- Project opened from the app: `/home/elam/tmp/engine-pty-e2e/project`
  (two text files). Shell launched: `/bin/fish`, inherited from the host
  environment.

## Result

| Step | Observed |
|---|---|
| Clean app data, fresh launch | The project path is an empty placeholder, manual program/arguments/port are empty, and no project, session or action is prefilled ([clean first-run screenshot](screenshots/2026-12-20-clean-first-run-editor.png)). |
| Open project | The Index became ready in the window (`2 files`, `5 UCM nodes`, `3 edges`). |
| Editor tab | The Explorer listed `README.md` and the `src` directory. The Explorer header showed the terminal toggle. |
| Terminal toggle | The Editor drawer started a real PTY shell (`/bin/fish`) with cwd set to the project root and state `RUNNING`. |
| Input and output | Clicking the terminal body moved focus to xterm (status bar changed to `INSERT`). Typing `printf 'ENGINE_TERMINAL_OK\n'` produced the echoed command and `ENGINE_TERMINAL_OK` ([terminal screenshot](screenshots/2026-12-20-editor-terminal-typed.png)). |
| Window close with the terminal open | Openbox Alt+F4 closed the app through the Tauri exit handler. The debug process exited 0, the window disappeared and the app log stayed empty. |

## Boundaries

- This check used a debug binary and Xvfb, not a rebuilt `.deb`/AppImage and not
  a clean-install rootfs; package verification is still pending.
- The app exited cleanly with a live terminal; the check did not independently
  prove that background descendants of a shell are reaped, because process
  namespaces hide the test descendants from the outer shell.
- Terminal copy/paste, shell selection and terminal-specific keybindings are not
  implemented yet.
- The Editor still exposes only read/create-safe-save, not a full file-manager
  workflow; new-file/rename/delete controls are pending.
