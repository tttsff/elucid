# Terminal workspace and shared bottom panel — phase 2A design

Date: 2026-12-21. Status: design approved by the user; delivered on 2026-12-22
at `2fbcf8a` (see the
[terminal workspace build notes](../../release/2026-12-21-terminal-workspace.md)).
Implementation plan:
[terminal workspace plan](../plans/2026-12-21-terminal-workspace.md). This is
phase 2A of the
[Elucid workspace program](2026-12-21-elucid-workspace-program-design.md)
(phase 2 is split into the terminal workspace and the
[Test Explorer](2026-12-21-test-explorer-design.md)). Branch
`build/engine-0.1`, existing worktree only.

The visible product name is Elucid; package identity remains Engine; the
package version remains `0.1.0` until a release version is approved. Remote
access is phase 10 and is deferred at the user's request until after the
program's other phases, including NVIDIA NOCA.

## Purpose and success criteria

The editor terminal should become a normal editor workspace: several
terminals in one panel, resizable and maximizable, with search, links,
shell-integration state and reliable session lifecycle. The user should be
able to keep a terminal running while switching files, workspace tabs or
hiding the panel, without the UI accidentally terminating it. The right-rail
session command runner stops being a second “Terminal” and is named
**Commands**.

Phase 2A success means:

- the editor can open several terminals, switch between them without losing
  their xterm buffers, and close/restart them explicitly;
- the bottom panel can be resized with mouse and keyboard, maximized and
  restored, and remembers its height;
- search and URL links work in the active terminal;
- supported shells emit cwd/prompt/command integration events, and the UI uses
  them for tab state; unsupported/disabled shells still work as plain shells;
- hiding the panel, entering zen mode, or switching Code/Structure/Agent tabs
  does not end a terminal session;
- switching projects or closing a terminal tab does not silently kill a live
  shell, and the user is told when a project switch will end terminal sessions;
- the terminal UI talks to a small `TerminalClient` seam that the phase 6
  session daemon can replace without rewriting the UI.

## Non-goals

- Session daemon and process survival across window close/restart: phase 6.
- Remote access/SSH/mobile: phase 10, deferred.
- Terminal command blocks, command lenses, AI command suggestions or pane
  splits: Tern local/plugin phases.
- Terminal profiles beyond the user's default shell, or a full settings
  manager for shells.
- Windows/PowerShell shell-integration support in this phase. Plain shells
  remain usable everywhere; the integration helper is scoped to bash, zsh and
  fish on Unix-like hosts.
- Changes to the preview/session command runner beyond renaming it to
  **Commands**.

## Current code seams

- `crates/engine/src/pty.rs` already has a multi-session `TerminalManager`:
  each PTY has an id, shell, cwd, reader/writer and process-group cleanup.
  `Engine::open_terminal` does not require a run session and a Tauri Channel
  streams `TerminalEvent::Output`/`Exit` events.
- `ui/src/components/InteractiveTerminal.tsx` owns one xterm instance and one
  PTY. It currently opens on mount and closes the PTY on unmount, including
  when the drawer is hidden by zen mode.
- `ui/src/components/EditorPane.tsx` has the left Explorer sidebar (190 px),
  the editor surface and an `editor-terminal-drawer` with a fixed
  `flex: 0 0 245px` height. The Editor tab stays mounted while hidden in
  `CodePane`, but the terminal drawer itself is conditionally unmounted.
- The right-rail App pane has a separate `TerminalPane` that runs a command
  with the active run-session environment and records an Action. It is not an
  interactive shell and will be renamed **Commands**.
- The existing app keymap, command palette and workspace layout helpers are
  the integration points for panel commands and persistence.

## UX and component anatomy

### Sidebar and bottom panel

The Editor tab keeps its left sidebar with Explorer and, from phase 2B, Tests.
The phase 2A terminal opens a **bottom panel** below the editor surface inside
`editor-work`. The panel is hidden initially. Its header contains:

- the panel tab list: `Terminal` in phase 2A, and a `Test Results` tab added by
  phase 2B;
- an overflow/menu action for terminal settings such as automatic shell
  integration;
- **Maximize/Restore** and **Close panel** controls.

The current Explorer header terminal button becomes the panel toggle:

- If the panel is closed, it opens on Terminal and adds no terminal tab until
  the empty state's **New terminal** action is used.
- If the panel is open on Tests, it selects Terminal.
- If the panel is open on Terminal, it closes the panel; open terminal
  processes are not ended.
- Its accessible label is `Terminal`; `aria-pressed` reflects whether the
  terminal panel tab is active.

The Add button in the terminal tab strip creates a new terminal. The panel
can be closed and reopened with the tab list intact. The Tests/Test Results
integration is owned by phase 2B and must use the same panel component.

The right-rail App pane tab and heading change from `Terminal` to **Commands**.
The existing command-palette entry `view.terminal` becomes “Show the Commands
tab”; the new bottom panel receives separate command-palette entries for
“Toggle terminal panel”, “New terminal”, “Search terminal” and related
actions. Existing key bindings that open the right-rail pane point at
Commands; no existing terminal shortcut is silently repurposed.

### Terminal tabs

The terminal tab strip has, in order:

- each terminal tab (title, status mark, close button);
- a **+** action for a new terminal.

A tab click focuses that terminal. Arrow keys, Home/End move between tabs
with roving focus; Enter/Space activates. Middle-click is not required. A
double-click on the title starts rename; an explicit tab menu offers Rename,
Restart, Close and Close others. An empty name restores the automatic title.

Default title: the shell basename, the current cwd basename when known, or
`Terminal N`. A shell title reported via OSC 0/2 may become the automatic
title; a manual name always wins. **Phase-2A ruling/status (2026-12-22):** the
shipped phase 2A keeps `Terminal N`; the shell/cwd-basename automatic-title
preference is carried to **phase 5**, not phase 2B (ledger ruling R8). The tab tooltip shows the shell and current
cwd. The status mark distinguishes starting, prompt-idle/running, exited and
failed. A failed/open-error terminal stays in the strip with an error action
so the user can retry.

New terminal:

- opens in the active terminal's reported cwd when shell integration has
  provided one; otherwise the project root;
- uses the default shell unless the request specifies a shell;
- starts at the project root; existing terminal sessions are left alone.

Close tab:

- cancels nothing else; it closes only that PTY and tab;
- prompts if the shell is still live, because closing it terminates its
  foreground process group; an already-exited tab closes without a prompt;
- moves focus to the next/previous tab or the New terminal action.

Restart:

- is available for exited/failed terminals and via the menu for live ones
  (with a close confirmation);
- uses the same tab identity, title and last known cwd;
- starts a new PTY and replaces the xterm buffer for that tab.

### Panel resizing and maximize

The bottom panel is a flex item below `.editor-main`; it must not be a fixed
245 px drawer. Height:

- default 245 px, minimum 140 px, maximum 80% of the editor-work height;
- drag the horizontal separator with pointer capture;
- the separator is a keyboard separator (`role="separator"`,
  `aria-orientation="horizontal"`, accessible value/min/max) and responds to
  ArrowUp/ArrowDown; Home/End select min/max; double-click toggles
  maximize/restore;
- **Maximize** expands the panel over the editor-work area and **Restore**
  returns to the previous height;
- height/maximized/open state is persisted in the existing workspace layout
  storage (or an equivalent versioned localStorage key) and restored on the
  next app start. Terminal process sessions themselves are not restored in
  phase 2A.

Fit/resize events go to xterm and the active PTY while the panel is visible or
hidden. When hidden, no PTY is closed and output continues to be buffered by
the mounted xterm instance.

### Search and links

Use the maintained xterm add-ons `@xterm/addon-search` and
`@xterm/addon-web-links` (MIT; xterm 6-compatible), rather than reimplementing
terminal search or URL handling.

Search:

- a search toggle/button and a keyboard command open a search bar for the
  active terminal; the bar supports next/previous, case-sensitive, whole-word
  and regex options (as exposed by the addon), with an accessible result
  status and close/Escape return focus;
- searching applies to the active tab and does not change the terminal buffer;
- the global editor search must not steal input from a focused terminal.

Links:

- plain HTTP(S) URLs in terminal output are recognized; opening a link goes
  through the existing safe external opener, never through a raw `window.open`
  or a shell command;
- `file://` or arbitrary schemes are not auto-opened; if they are rendered at
  all they require an explicit safe action in a later feature;
- URLs are styled as links and keyboard/menu activation is possible;
- OSC 8 hyperlinks and path links beyond this safe URL provider are deferred
  to the Tern command-lens phase.

Search/link add-ons add frontend dependencies. They require license/notice
review and an SBOM refresh in the implementation; no new backend dependency is
expected for search/links.

## Session lifecycle

A terminal session is owned by the project workspace while the app window is
open. The UI must keep the session manager and every tab's xterm view mounted
when:

- another terminal tab is active;
- the bottom panel is closed;
- the panel is hidden in zen mode;
- another CodePane workspace tab (Code/Structure/Agent) is visible;
- the Editor pane is collapsed.

Only these actions end a PTY in phase 2A:

- closing its tab;
- a confirmed project switch/project close;
- window/app teardown (including the existing Engine shutdown path).

The current conditional render `terminalOpen && !zen` and the
`InteractiveTerminal` cleanup that calls `closeTerminal` on unmount are
replaced. A hidden terminal view must remain mounted with a hidden container;
its cleanup disposes only the xterm instance, not the PTY. The terminal
manager owns `closeTerminal` and calls it from explicit close/project actions.

Project switching is guarded. The App keeps a terminal-session summary
reported by the Editor's terminal manager (at least open count and whether
any shell is live). Before opening another project, the existing unsaved
buffer guard is extended with a clear “open terminal sessions will end”
confirmation. If the user confirms, the terminal manager closes those PTYs;
if not, the project switch is cancelled. The project switch must not be
blocked solely because an idle shell exists. The App remains responsible for
the existing active-run-session block.

The window-close cleanup remains. A future daemon phase will replace the
in-process lifetime and make terminals survive/reattach across windows; phase
2A must document that distinction in the UI/README rather than claim
persistence.

## Terminal client seam

The UI uses a small transport interface instead of calling Tauri terminal
commands from every xterm view:

```ts
export type TerminalClient = {
  open(
    request: TerminalOpenRequest,
    onEvent: (event: TerminalEvent) => void,
  ): Promise<TerminalInfo>
  write(terminalId: string, data: string): Promise<void>
  resize(terminalId: string, cols: number, rows: number): Promise<void>
  close(terminalId: string): Promise<void>
}
```

The phase 2A adapter wraps the existing `api.ts` functions. The workspace
manager owns the tab list, local session ids, pending input/resize queues, and
event-to-tab routing. xterm views are presentation/input surfaces and must not
own PTY lifetime. A future daemon client can implement the same interface
with attach/replay support; phase 2A is not a daemon implementation.

The existing Engine `TerminalManager` remains the local owner of PTY sessions;
its existing per-session cleanup on close/project/app exit is retained. The
new UI seam must make the future ownership switch explicit, not hide it.

## Shell integration

Shell integration is a phase 2A feature because later Tern command lenses and
blocks depend on prompt/command boundaries. It must be safe and optional:

- The terminal parses OSC 0/2 (title), OSC 7 (cwd) and OSC 133 (prompt/
  command start/end) sequences. These events update the tab's cwd/title and
  busy/idle state; they do not execute or import anything.
- Engine ships app-managed integration helpers for **bash, zsh and fish** on
  Unix-like hosts. The helpers are static app assets, are not downloaded, and
  emit OSC 7 and OSC 133 around the user's normal prompt and commands.
- Integration is enabled by default where supported and has a clear setting to
  disable it. It must not edit user rc files. The shell bootstrap must source
  the user's normal startup configuration and preserve any pre-existing
  prompt/precmd/preexec hooks by chaining rather than replacing them. If the
  helper cannot be loaded or the shell is unsupported, the terminal falls back
  to an ordinary shell and reports the fallback in the terminal menu.
- The terminal request carries an integration flag; the `TerminalInfo`/event
  stream reports whether integration is active so the UI does not infer it
  from output.
- Supported-shell tests must spawn bash/zsh/fish when present and verify
  prompt, cwd and command-status events while preserving user hook behavior.
  Shells not installed in a test environment are skipped with an explicit
  skip, not a false pass.
- PowerShell/Windows integration is out of scope for this phase; plain shells
  and OSC parsing continue to work.

This is the minimum shell integration needed for cwd-aware tabs/new terminals
and for later command lenses; command blocks, clickable command output and
AI command suggestions remain later work.

## Persistence and settings

- Bottom-panel open/maximized/height and terminal tab title/name/active tab
  are UI state. Height/open/max/active panel tab are persisted; terminal tab
  metadata is persisted only where it can be restored without a PTY. Phase 2A
  does not present fake restored shells: after a restart, the terminal panel
  starts with its stored layout and no newly claimed live sessions.
- Terminal settings (automatic shell integration, maybe default shell later)
  are app/user-scoped, not written into project files. The terminal menu is the
  phase 2A settings surface; a fuller editor settings screen is phase 4.
- Session restore/daemon readopt is phase 5/6.

## Accessibility and visual rules

- The panel and tab strip use semantic tablist/tab/tabpanel associations with
  roving focus and keyboard operation.
- The resize separator is keyboard adjustable and announces its value.
- The xterm input keeps `screenReaderMode` enabled and an accessible input
  label; focus returns predictably after tab close, search close and panel
  toggle.
- Status is conveyed by text/aria-label as well as color; the terminal,
  search bar, panel controls and empty/error states must pass axe checks in
  dark, light and contrast themes.
- Use the existing tokens, border/hairline and focus styles; no unrelated
  redesign.

## Testing and live checks

- Unit tests for the workspace manager and tab state machine using a mocked
  `TerminalClient`: add/close/rename/restart, per-tab output isolation,
  hide/show without close, project-close close, pending input/resize routing.
- Component tests for the terminal panel/tab strip, keyboard tab navigation,
  resize separator (mouse and keyboard), maximize/restore, search, URL handler
  and error/empty states.
- Engine/PTY tests for multiple simultaneous sessions, close semantics and
  process-group cleanup; a regression test that hiding a panel or entering zen
  does not call `close_terminal`.
- Shell integration tests that start supported shells in a pseudo-terminal and
  assert OSC 7/133 events with user hooks preserved; skip unavailable shells
  explicitly.
- App tests for project-switch confirmation with open/live terminals and for
  the rename of the right-rail pane to Commands.
- A live check with two terminals, tab switching, drag/keyboard resize,
  maximize, search, a URL link, shell-integration cwd/status and a project
  switch with a live shell; screenshots.
- Package evidence and refreshed notices/SBOM for the two xterm add-ons; no
  regression of the phase-1 package tests.

## Out of scope

- Session daemon/reattach or process survival across window close (`phase 6`).
- Remote access (`phase 10`, deferred).
- Command lenses/blocks, clickable command output, fuzzy command history,
  splits and AI suggestions (later Tern/plugin phases).
- Windows/PowerShell shell-integration helpers.
- New shell profiles or a full terminal settings dialog.

## Acceptance summary

The Editor offers a multi-tab terminal panel, with one terminal view per tab
kept alive while hidden, drag/keyboard resizing, maximize/restore, terminal
search and safe links. A terminal keeps running across tabs/panel hide/zen and
is ended only by explicit tab/project/window action. Supported shells provide
cwd/prompt/command integration without editing user rc files. The right-rail
session runner is clearly labelled Commands. The local PTY ownership is
behind a transport seam ready for the phase 6 daemon and the UI makes no claim
of remote or cross-window persistence in this phase.

## Sources

- [xterm.js and its maintained add-ons](https://github.com/xtermjs/xterm.js)
  (MIT): the current app uses `@xterm/xterm` 6 and `@xterm/addon-fit`; search
  and web links are the maintained add-ons proposed here.
- [VS Code terminal shell integration](https://code.visualstudio.com/docs/terminal/shell-integration)
  for the prompt-command integration pattern; no proprietary code is copied.
- [Tern terminal documentation](https://docs.stencil.so/tern/guide/terminal.md)
  and the [Tern architecture](https://docs.stencil.so/tern/concepts/architecture.md)
  for the session/daemon and terminal-workspace reference.
- [Elucid workspace program research](../../research/2026-12-21-elucid-workspace-program-research.md).
