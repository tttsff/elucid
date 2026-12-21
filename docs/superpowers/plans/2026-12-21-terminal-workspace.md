# Terminal Workspace and Shared Bottom Panel Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the editor's single fixed terminal drawer with a multi-tab, resizable/maximizable terminal workspace in a reusable bottom panel, preserving terminals across UI hiding, with search, links, shell integration and a daemon-ready transport seam.

**Architecture:** A `TerminalClient` adapter wraps the existing Tauri PTY channel commands; a terminal workspace controller owns tab/PTY lifetime and routes events while xterm views stay mounted but hidden. A reusable controlled `BottomPanel` owns tab presentation, resize/maximize and layout persistence. Shell integration is launched by the Engine and surfaced through xterm OSC handlers; no daemon or remote transport is added.

**Tech Stack:** React 19, TypeScript, Vite, Vitest/Testing Library, xterm.js 6 with `@xterm/addon-fit`, `@xterm/addon-search` and `@xterm/addon-web-links`, Tauri Channel invoke, Rust portable-pty Engine, `cargo test`.

**Spec:** [Terminal workspace and shared bottom panel — phase 2A design](../specs/2026-12-21-terminal-workspace-design.md)

**Program context:** [Elucid workspace program design](../specs/2026-12-21-elucid-workspace-program-design.md)

## Global Constraints

- Work only on existing branch `build/engine-0.1` in the existing worktree. Do not create branches or worktrees; do not push, merge, sign or publish.
- Phase 2A only. Do not implement the session daemon (phase 6), NVIDIA NOCA (phase 8) or remote access (phase 10, deferred). A terminal does not survive closing the app or switching projects.
- Never edit the user's real shell rc files. Shell integration must fall back to an ordinary shell and must be disableable. No Windows/PowerShell integration in this phase.
- A live PTY must not be closed by panel close, zen mode, Code/Structure/Agent tab switching, or a hidden/collapsed editor. Only explicit tab close, confirmed project switch/close, or app teardown may end it.
- Keep `.editor-main`/Explorer editor behavior and phase-1 launcher behavior intact. The right-rail session command runner is renamed **Commands**; it remains a command runner, not an interactive shell.
- New packages must be MIT-compatible, pinned, license-reviewed, and added to notices/SBOM. xterm.js and its maintained add-ons are MIT.
- Use the repository's existing themes/tokens and accessible labels. Do not redesign unrelated surfaces.
- The package version remains `0.1.0` unless a release version is approved. Do not touch the user's live project or live app data; use isolated copies for live checks.
- Use these gates: `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `(cd ui && npm exec tsc -- -b)`, `npm --prefix ui test -- --run`, `npm --prefix ui run lint`, `npm --prefix ui run build`.

## Review Focus

- Closing the panel, hiding it, entering zen, or switching workspaces must not end any live terminal; the xterm views must stay mounted and retain their buffers and output.
- A project switch (typed path, chosen folder, or launcher path) with a live/open terminal must ask before ending sessions; cancelling leaves every session alive.
- Shell integration must preserve pre-existing prompt/precmd/preexec hooks, source the user's normal startup files without editing them, and fall back cleanly when disabled or unsupported.
- A new terminal opened from a shell whose cwd is outside the project must use that last reported cwd rather than silently resetting; a shell without integration uses the project root.
- URL handling must open only HTTP(S) through the safe external opener; `file:`, `javascript:`, command and arbitrary schemes must not execute or open.
- Search must target the active terminal and keyboard focus must return predictably after close/search/tab operations; hidden terminals must not steal focus.

## File Structure

- `ui/src/terminal/terminalClient.ts` — `TerminalClient` interface and Tauri adapter.
- `ui/src/terminal/workspace.ts` — terminal tab model/controller and output buffering.
- `ui/src/terminal/osc.ts` — OSC 7/133 parsing and URL-safe link filtering; pure and unit-tested.
- `ui/src/terminal/settings.ts` — persisted app-level terminal settings (automatic shell integration).
- `ui/src/components/BottomPanel.tsx` and `ui/src/components/bottomPanelLayout.ts` — reusable controlled panel, resize/maximize, persisted layout, tests.
- `ui/src/components/TerminalWorkspace.tsx`, `TerminalTabs.tsx`, `TerminalView.tsx`, `TerminalSearchBar.tsx` — terminal surface; tests beside them.
- `ui/src/components/EditorPane.tsx`, `EditorPane.test.tsx` — panel integration, project session summary, remove old drawer.
- `ui/src/components/InteractiveTerminal.tsx` and its test — removed/replaced by the workspace pieces.
- `ui/src/App.tsx`, `ui/src/keymap.ts`, `ui/src/components/TerminalPane.tsx`, `ui/src/components/KeymapDialog.tsx` — Commands rename and command-palette terminal actions.
- `ui/src/styles.css` — panel, tabs, search, responsive and focus styles.
- `crates/engine/src/shell_integration.rs`, `crates/engine/assets/shell-integration/{bash,zsh,fish}` — helper assets and launch preparation.
- `crates/engine/src/pty.rs`, `crates/engine/src/engine.rs`, `crates/engine/tests/pty.rs`, `crates/engine/tests/shell_integration.rs` — terminal request/launch and integration tests.
- `ui/src/types.ts`, `ui/src/api.ts` — request/result fields for shell integration.
- `apps/desktop/src-tauri/src/commands.rs` — pass the integration flag if the terminal command signature changes.
- `ui/package.json`, `ui/package-lock.json`, notices/SBOM, README, release/live-check records — dependencies and evidence.

## Task 1: Shared bottom panel shell and layout persistence

**Files:**
- Create: `ui/src/components/bottomPanelLayout.ts`
- Create: `ui/src/components/BottomPanel.tsx`
- Test: `ui/src/components/bottomPanelLayout.test.ts`
- Test: `ui/src/components/BottomPanel.test.tsx`
- Modify: `ui/src/styles.css`

**Interfaces:**
- Produces `BottomPanelLayout` (`open`, `activeTab`, `height`, `maximized`), `BOTTOM_PANEL_LAYOUT_STORAGE_KEY`, `BOTTOM_PANEL_DEFAULT_HEIGHT = 245`, `BOTTOM_PANEL_MIN_HEIGHT = 140`, `clampBottomPanelHeight(height: number, containerHeight: number): number`, `loadBottomPanelLayout(tabIds: string[]): BottomPanelLayout`, `saveBottomPanelLayout(layout: BottomPanelLayout): void`, and `useBottomPanelLayout(tabIds: string[]): { layout: BottomPanelLayout; setLayout: (next: BottomPanelLayout) => void; toggle: () => void; openTab: (id: string) => void }`.
- Produces `BottomPanelTab = { id: string; label: string; content: ReactNode }` and `BottomPanelProps = { layout: BottomPanelLayout; onLayoutChange: (next: BottomPanelLayout) => void; tabs: BottomPanelTab[]; ariaLabel?: string }`.
- The component always renders every tab's content, including when `layout.open === false`; only CSS attributes hide it. This is how terminal views survive a closed panel.

- [ ] **Step 1: Write failing layout tests**

In `bottomPanelLayout.test.ts`, test that:
- a missing/corrupt storage value returns closed, first tab active, 245 px, not maximized;
- a stored active tab missing from `tabIds` falls back to the first tab;
- `clampBottomPanelHeight` clamps below 140, above 80% of the container, and leaves an in-range value unchanged;
- saving then loading round-trips open/active/height/maximized under `engine.workspace.bottomPanel.v1`;
- `useBottomPanelLayout(['terminal'])`'s `openTab('terminal')` opens the panel on that tab, and `toggle()` flips open without changing height/maximized.

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/bottomPanelLayout.test.ts)`
Expected: FAIL because the module does not exist.

- [ ] **Step 2: Write failing component tests**

In `BottomPanel.test.tsx`, render two tabs with content that records mounts/unmounts. Assert:
- both tab contents stay in the DOM and only the active tabpanel is visible;
- clicking a tab calls `onLayoutChange` with the new active id;
- Close calls `onLayoutChange` with `open:false` and does not remove/unmount either tab's content;
- Maximize/Restore flips `maximized` and preserves `height`;
- the separator has `role="separator"`, `aria-orientation="horizontal"`, accessible value/min/max, ArrowUp/ArrowDown/Home/End keyboard updates the height, and double-click toggles maximize;
- dragging past the minimum/maximum is clamped.

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/BottomPanel.test.tsx)`
Expected: FAIL because `BottomPanel` does not exist.

- [ ] **Step 3: Implement the layout module**

Implement the storage load/save parser defensively (ignore malformed JSON/types; never throw on unavailable localStorage) and the React hook. Use the existing `workspaceLayout.ts` storage style. Persist `{open, activeTab, height, maximized}` under the key above and restore the first tab when the stored active tab is gone. Use `min(80% of measured container height, ...)` for the upper bound; the panel component supplies the measured height. Height changes written through the layout update path must clamp when a container height is known.

- [ ] **Step 4: Implement `BottomPanel`**

Render a `section` with an accessible `aria-label` (default `Bottom panel`), a tablist of `role="tab"` buttons, tabpanels with `role="tabpanel"`/`aria-labelledby`, Maximize/Restore and Close controls, and a horizontal separator only when open. Keep the section and all tabpanels mounted with `hidden` when closed; do not return `null`. Measure the parent height with `ResizeObserver`, clamp heights, and persist through `onLayoutChange`. Support pointer capture drag and the keyboard separator behavior. Use CSS classes `bottom-panel`, `is-maximized`, `bottom-panel-head`, `bottom-panel-tabs`, `bottom-panel-body`, `bottom-panel-separator`; add focused styles consistent with existing focus rings.

- [ ] **Step 5: Run the two test files and fix failures**

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/bottomPanelLayout.test.ts src/components/BottomPanel.test.tsx)`
Expected: both suites pass.

- [ ] **Step 6: Commit**

```bash
git add ui/src/components/bottomPanelLayout.ts ui/src/components/BottomPanel.tsx ui/src/components/bottomPanelLayout.test.ts ui/src/components/BottomPanel.test.tsx ui/src/styles.css
git commit -m "feat: add the reusable resizable bottom panel"
```

## Task 2: Terminal client and workspace controller

**Files:**
- Create: `ui/src/terminal/terminalClient.ts`
- Create: `ui/src/terminal/workspace.ts`
- Create: `ui/src/terminal/settings.ts`
- Test: `ui/src/terminal/workspace.test.ts`
- Test: `ui/src/terminal/settings.test.ts`
- Modify: `ui/src/types.ts`

**Interfaces:**
- `TerminalClient` exactly:
  ```ts
  open(request: TerminalOpenRequest, onEvent: (event: TerminalEvent) => void): Promise<TerminalInfo>
  write(terminalId: string, data: string): Promise<void>
  resize(terminalId: string, cols: number, rows: number): Promise<void>
  close(terminalId: string): Promise<void>
  ```
  and `tauriTerminalClient` implementing it via `openTerminal/writeTerminal/resizeTerminal/closeTerminal`.
- `TerminalTab` fields: `id`, `ptyId: string | null`, `generation: number`, `title`, `customTitle: string | null`, `shell`, `cwd`, `shellIntegration: boolean`, `status: 'starting'|'running'|'exited'|'failed'`, `exit: {code:number|null; signal:string|null}|null`, `error: string|null`, `promptState: 'idle'|'running'|'unknown'`.
- `useTerminalWorkspace({ client, projectRoot, shellIntegration, createId? }): TerminalWorkspaceController`, where the controller exposes `tabs`, `activeId`, `activeTab`, `addTab(): Promise<void>`, `closeTab(id): Promise<void>`, `restartTab(id): Promise<void>`, `activateTab(id): void`, `renameTab(id, title: string | null): void`, `write(id, data): void`, `resize(id, cols, rows): void`, `setTitle(id, title): void`, `setCwd(id, cwd): void`, `setPromptState(id, state): void`, `attach(id, listener: (event: TerminalEvent) => void): () => void`, `liveCount: number`, and `closeAll(): Promise<void>`.
- `openTab` opens with an initial 80x24 PTY and default shell; new tabs inherit the active tab's `cwd` when known, else `projectRoot`. The inherited/last cwd is sent in the open request as optional `TerminalOpenRequest.cwd`; Task 5's Engine honors it. Default titles are `Terminal 1`, `Terminal 2`, …; custom names win over OSC titles. The controller buffers terminal events per tab until a view attaches, so early output is never dropped. `generation` increments on restart so views can reset their xterm buffer.
- `settings.ts` exports `TerminalSettings = { shellIntegration: boolean }`, `DEFAULT_TERMINAL_SETTINGS = { shellIntegration: true }`, `loadTerminalSettings()`, `saveTerminalSettings(settings)`, and `useTerminalSettings(): { settings: TerminalSettings; setShellIntegration(value: boolean): void }`, stored under a versioned localStorage key with defensive parsing.

- [ ] **Step 1: Write failing controller tests**

Use `renderHook` with a fake `TerminalClient` whose `open` promises are controlled by the test. Assert:
- `addTab` opens a PTY with `{cols:80, rows:24, cwd:projectRoot, shellIntegration:true}`, sets the tab running from the returned `TerminalInfo`, and makes it active; two tabs have distinct ids and default titles.
- output delivered before `attach` is flushed to the listener in order after attach; output for one tab never reaches another tab's listener.
- an exit event updates `status`, `exit` and that tab's listener; `restartTab` closes the old PTY, increments the same tab id's `generation`, opens a new PTY with that tab's last known cwd and keeps the title.
- `closeTab` calls `close` only for that PTY, removes only that tab and activates a neighbor; closing the last tab leaves no active tab; `closeAll` closes every live PTY.
- `renameTab(id, 'build')` prevents later `setTitle` from changing the title; `renameTab(id, null)` restores automatic title behavior.
- `setCwd` updates the tab and a subsequent new tab uses that cwd in its open request even when it is outside `projectRoot`.
- `shellIntegration:false` is sent when the setting is disabled.
- disposing the hook closes open PTYs (the unmount cleanup).

Run: `(cd ui && ./node_modules/.bin/vitest run src/terminal/workspace.test.ts)`
Expected: FAIL because the controller does not exist.

- [ ] **Step 2: Write failing settings tests**

In `settings.test.ts` assert that a missing/corrupt value returns `{shellIntegration:true}`, a disabled value round-trips through the versioned key, and `useTerminalSettings().setShellIntegration(false)` persists and updates the hook value.

Run: `(cd ui && ./node_modules/.bin/vitest run src/terminal/settings.test.ts)`
Expected: FAIL.

- [ ] **Step 3: Add the API request/result fields**

Add optional `cwd?: string` and `shellIntegration?: boolean` to `TerminalOpenRequest`, and optional `shellIntegration?: boolean` to `TerminalInfo` in `ui/src/types.ts` (the Engine returns it). Do not change the existing output/exit event shape.

- [ ] **Step 4: Implement `TerminalClient`, settings and the controller**

Implement the Tauri adapter, the settings loader/hook and a controller hook that creates/updates tab state with immutable updates. Store per-tab event listeners and a per-tab early-event queue; attach flushes the queue, and the queue has a documented bound (1 MiB) that discards the oldest decoded chunks only if it overflows. Keep raw PTY lifetime in this controller, not in views. On hook unmount, close all open PTYs. Use an injected `createId` when supplied and `crypto.randomUUID()` otherwise so tests are deterministic. Ignore late open/exit results for a tab already closed or for a stale generation; close a PTY that resolves after the tab was closed/restarted.

- [ ] **Step 5: Run the tests and typecheck**

Run: `(cd ui && ./node_modules/.bin/vitest run src/terminal/workspace.test.ts src/terminal/settings.test.ts && npm exec tsc -- -b)`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add ui/src/terminal/terminalClient.ts ui/src/terminal/workspace.ts ui/src/terminal/settings.ts ui/src/terminal/workspace.test.ts ui/src/terminal/settings.test.ts ui/src/types.ts
git commit -m "feat: add a terminal client seam and multi-session controller"
```

## Task 3: Terminal workspace UI with tabs, search and safe links

**Files:**
- Create: `ui/src/components/TerminalWorkspace.tsx`
- Create: `ui/src/components/TerminalTabs.tsx`
- Create: `ui/src/components/TerminalView.tsx`
- Create: `ui/src/components/TerminalSearchBar.tsx`
- Create: `ui/src/terminal/osc.ts`
- Test: `ui/src/components/TerminalWorkspace.test.tsx`
- Test: `ui/src/components/TerminalView.test.tsx`
- Test: `ui/src/terminal/osc.test.ts`
- Modify: `ui/package.json`, `ui/package-lock.json`, `ui/src/styles.css`

**Interfaces:**
- `TerminalWorkspaceProps = { controller: TerminalWorkspaceController; theme: Theme; commands?: TerminalCommandRequest | null }`; `TerminalCommandRequest = { id: 'toggle'|'new'|'search'; token: number }`.
- `TerminalView` props `{ tab: TerminalTab; controller: TerminalWorkspaceController; theme: Theme; active: boolean; onSearchReady?: (handle: TerminalSearchHandle) => void }`; `TerminalSearchHandle` has `searchNext(query: string, options: TerminalSearchOptions): void`, `searchPrevious(...)`, `clearSearch(): void`.
- `osc.ts` exports `parseOsc7Cwd(data: string): string | null`, `parseOsc133State(data: string): 'prompt-start'|'prompt-end'|'command-start'|'command-end'|null`, `parseOsc133Exit(data: string): number | null`, and `openTerminalUrl(uri: string, event: { preventDefault(): void }, opener?: (url: string) => Promise<void>): boolean`. Only `http:` and `https:` are opened; only after `preventDefault`; no `window.open`.

- [ ] **Step 1: Write failing pure OSC/link tests**

In `osc.test.ts` assert:
- OSC 7 payloads `file://host/path`, `file:///path/with%20space` and invalid values produce the expected `cwd` or null; only `file` URIs are accepted and percent-encoding is decoded.
- OSC 133 `A`, `B`, `C`, `D;0` and `D;1` map to the expected states/exit codes, and unknown payloads return null.
- `openTerminalUrl` returns true for `https://example.com` and `http://localhost:3000/x`, calls the opener and prevents the default; returns false and does **not** call the opener for `file:///etc/passwd`, `javascript:alert(1)`, `mailto:` and relative/unsupported values.

Run: `(cd ui && ./node_modules/.bin/vitest run src/terminal/osc.test.ts)`
Expected: FAIL.

- [ ] **Step 2: Write failing workspace tests**

Mock xterm (`Terminal`, `FitAddon`, `SearchAddon`, `WebLinksAddon`) as the existing `InteractiveTerminal.test.tsx` does, extending it for the search/link add-ons and parser handlers. With a fake client/controller assert:
- New terminal adds a tab and focuses its xterm; each tab has a hidden `TerminalView` that remains mounted when another tab is active.
- Switching tabs calls `fit`/focus for the new active view and leaves the previously active view's xterm/buffer mounted.
- Closing a live tab prompts; cancelling leaves the tab/PTY; confirming calls `controller.closeTab`. An exited tab closes without a prompt.
- Rename via double-click commits a name and Escape cancels; Restart is offered for exited tabs; Search opens its bar and Next/Previous invoke the add-on for the active tab only; Escape closes the bar and returns focus to the xterm.
- URL link handler uses the safe `openTerminalUrl`; a `file:` link does not call the opener.
- The empty state offers New terminal; the tab strip exposes tabs/tabpanels semantics and Arrow/Home/End navigation.
- Shell integration OSC handlers update title/cwd/prompt state through the controller; a manual rename remains authoritative.

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/TerminalWorkspace.test.tsx src/components/TerminalView.test.tsx)`
Expected: FAIL.

- [ ] **Step 3: Add the xterm add-ons**

Add exact, compatible MIT versions of `@xterm/addon-search` and `@xterm/addon-web-links` to `ui/package.json`/lockfile; verify they install with the existing `@xterm/xterm` 6 and `@xterm/addon-fit`. Import their CSS only if required. Do not add a product dependency for code generation or a branded test UI.

- [ ] **Step 4: Implement the TerminalView**

Create one xterm per `TerminalView` with `FitAddon`, `SearchAddon`, `WebLinksAddon`, and the existing theme colors (extract `terminalTheme` or move it to a shared terminal module). Use `screenReaderMode` and the accessible textarea label. Subscribe with `controller.attach(tab.id, ...)`: write output, report exit and handle early events. On data/resize call the controller. Reset the xterm when `tab.generation` changes (restart) and style a status/error overlay from the tab state without removing the terminal. Use a ResizeObserver and fit on active/show/theme/font-ready; never call `controller.closeTab` in the view cleanup. Expose the search handle and a safe web-link handler; register OSC 0/2 via the title handlers, OSC 7 and OSC 133 (and ignore other OSC sequences). Only render live xterm content for the active tab's visible area but keep each view mounted.

- [ ] **Step 5: Implement `TerminalWorkspace`, tabs, search and controls**

Render the tab strip with role=tablist, Add, per-tab close, rename input, status mark/accessible text, and a menu for Restart/Close/Rename. Render an empty state when no tabs. Keep the active `TerminalView` visible and the others hidden; on add, focus; on close, focus the next/previous tab or the Add button. Keep a per-workspace search-open state and query; show `TerminalSearchBar` only for the active tab with next/previous/case/whole-word/regex options and Escape returning focus. Add a "New terminal" action and a live-region status for add/close/exit errors. Implement `TerminalSearchBar` as labelled controls with `aria-label`s.

- [ ] **Step 6: Run the UI tests and typecheck**

Run: `(cd ui && ./node_modules/.bin/vitest run src/terminal/osc.test.ts src/components/TerminalWorkspace.test.tsx src/components/TerminalView.test.tsx && npm exec tsc -- -b)`
Expected: PASS.

- [ ] **Step 7: Commit**

```bash
git add ui/src/components/TerminalWorkspace.tsx ui/src/components/TerminalTabs.tsx ui/src/components/TerminalView.tsx ui/src/components/TerminalSearchBar.tsx ui/src/terminal/osc.ts ui/src/components/TerminalWorkspace.test.tsx ui/src/components/TerminalView.test.tsx ui/src/terminal/osc.test.ts ui/package.json ui/package-lock.json ui/src/styles.css
git commit -m "feat: add multi-tab terminal workspace search and links"
```

## Task 4: Editor integration, project lifecycle and Commands rename

**Files:**
- Modify: `ui/src/components/EditorPane.tsx`, `ui/src/components/EditorPane.test.tsx`
- Remove: `ui/src/components/InteractiveTerminal.tsx`, `ui/src/components/InteractiveTerminal.test.tsx`
- Modify: `ui/src/App.tsx`, `ui/src/App.test.tsx`
- Modify: `ui/src/keymap.ts`, `ui/src/components/TerminalPane.tsx`, `ui/src/components/TerminalPane.test.tsx`, `ui/src/components/KeymapDialog.tsx` (labels)
- Modify: `ui/src/styles.css` (remove obsolete drawer rules; add integration layout)

**Interfaces:**
- `EditorPaneProps` adds `terminalCommand?: TerminalCommandRequest | null` and `onTerminalSessionsChange?: (summary: { open: number; live: number }) => void`.
- `App` holds the terminal command request nonce and a terminal-session summary ref for the `openProjectAt` guard. `EditorPane` reports summary changes after every controller change and passes commands to `TerminalWorkspace`.
- `App` command IDs `terminal.toggle`, `terminal.new`, `terminal.search`; palette labels `Toggle terminal panel`, `New terminal`, `Search terminal`. Requests select the editor workspace first. The Commands pane command retains its keymap id `view.terminal` but is labelled `Show the Commands tab`.

- [ ] **Step 1: Write failing EditorPane integration tests**

Mock the terminal client and assert:
- the Explorer terminal button opens the shared `BottomPanel` on the Terminal tab; closing the panel does not call `closeTerminal`; reopening shows the same tab(s);
- entering zen/`active={false}` or switching a code workspace tab hides the panel but no close call is made; the panel remains in the DOM with its tab content;
- the button label/`aria-pressed` reflects open-on-Terminal, and a second click closes;
- project/unmount cleanup calls close on live PTYs; hiding does not;
- `onTerminalSessionsChange` reports open/live counts;
- the old fixed `editor-terminal-drawer`/single `InteractiveTerminal` is gone and only the new workspace mounts.

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/EditorPane.test.tsx)`
Expected: FAIL.

- [ ] **Step 2: Write failing project-switch and Commands tests**

In `App.test.tsx` (extend the existing project/session tests) assert:
- with an open live terminal, opening another project shows a confirmation; cancelling makes no `openProject` call and no terminal close; confirming opens the project;
- only an idle/zero-terminal case has no terminal confirmation;
- both choosing a folder and opening a typed path use the terminal guard;
- the right-rail tab/heading/command label is **Commands** and the old `Show the Terminal tab` label is gone; the session command runner still runs and stops;
- the three terminal palette commands reach the Editor/terminal workspace and are disabled without a project; `terminal.new` adds a tab without a session and `terminal.search` opens the search bar.

Run: `(cd ui && ./node_modules/.bin/vitest run src/App.test.tsx -t "terminal" src/components/TerminalPane.test.tsx)`
Expected: FAIL for the new assertions.

- [ ] **Step 3: Integrate the workspace into EditorPane**

Use `const { settings: terminalSettings } = useTerminalSettings()`, `useTerminalWorkspace({client: tauriTerminalClient, projectRoot, shellIntegration: terminalSettings.shellIntegration})` and `useBottomPanelLayout(['terminal'])` at EditorPane. Render `BottomPanel` unconditionally inside the editor-work container with a Terminal tab whose content is the workspace; pass `open={layout.open && !zen}` and keep the content mounted. Replace the old `terminalOpen` state and conditional `InteractiveTerminal` block; remove the old lazy import. The sidebar terminal button should open the panel on Terminal, or switch to Terminal when another tab is open, or close when already on Terminal; never close a PTY. Report open/live counts with an effect and expose the command request handler. Set the panel height as controlled by the layout.

- [ ] **Step 4: Add the App guard and command requests**

Add the terminal summary ref/callback, require confirmation in `openProjectAt` when any terminal tabs are open/live, and update the App tests. Add the palette commands and request state; selecting the editor workspace and expanding the code pane before setting a request. Add their empty default keymap entries/labels so the KeymapDialog can show them and the user may bind them. Keep `view.terminal` pointing at the Commands pane, but rename its label and the pane/tab/aria text. Ensure the current session-only command runner still requires a session.

- [ ] **Step 5: Delete the superseded terminal component**

Delete `InteractiveTerminal.tsx` and its test only after EditorPane no longer imports them and the new tests cover their behaviors. Remove obsolete `.editor-terminal-*` styles and keep the new panel/tab styles; do not leave dead CSS.

Run: `(cd ui && ./node_modules/.bin/vitest run src/components/EditorPane.test.tsx src/components/TerminalPane.test.tsx src/App.test.tsx src/a11y.test.tsx)`
Expected: PASS.

- [ ] **Step 6: Typecheck, lint and build**

Run: `(cd ui && npm exec tsc -- -b && npm run lint && npm run build)`
Expected: no errors; report existing warnings verbatim.

- [ ] **Step 7: Commit**

```bash
git add ui/src/components/EditorPane.tsx ui/src/components/EditorPane.test.tsx ui/src/App.tsx ui/src/App.test.tsx ui/src/keymap.ts ui/src/components/TerminalPane.tsx ui/src/components/TerminalPane.test.tsx ui/src/components/KeymapDialog.tsx ui/src/styles.css
git rm ui/src/components/InteractiveTerminal.tsx ui/src/components/InteractiveTerminal.test.tsx
git commit -m "feat: integrate the terminal workspace into the editor"
```

## Task 5: Safe shell integration for bash, zsh and fish

**Files:**
- Create: `crates/engine/src/shell_integration.rs`
- Create: `crates/engine/assets/shell-integration/bash.sh` (or bootstrap plus asset as needed)
- Create: `crates/engine/assets/shell-integration/zsh.zsh`
- Create: `crates/engine/assets/shell-integration/fish.fish`
- Modify: `crates/engine/src/lib.rs`, `crates/engine/src/pty.rs`, `crates/engine/src/engine.rs`, `apps/desktop/src-tauri/src/commands.rs`
- Modify: `ui/src/terminal/settings.ts`, `ui/src/components/TerminalView.tsx`, `ui/src/components/TerminalWorkspace.tsx`, `ui/src/components/EditorPane.tsx`
- Test: `crates/engine/tests/shell_integration.rs`
- Test: `ui/src/terminal/osc.test.ts` (extend handlers/unit tests as needed)
- Modify: `crates/engine/tests/pty.rs`

**Interfaces:**
- Add `shellIntegration: bool` to the UI `TerminalOpenRequest` (default sent as the current setting) and `TerminalInfo` (Engine reports whether integration was actually launched). The Engine's `TerminalOpenRequest` gets the same field, defaulting to false for existing callers unless the launcher opts in.
- The Engine's `TerminalOpenRequest` also accepts `cwd: Option<PathBuf>` (serde-optional; omitted means the project root). `TerminalManager::open` starts the shell in that directory after verifying it is an existing directory; an invalid/missing requested cwd falls back deterministically to the project root (and is visible to tests), while the project root remains the default for existing callers. New terminals/restarts therefore launch in the last known cwd, including a cwd outside the project.
- `shell_integration::prepare(shell: &str, data_dir: &Path, enabled: bool) -> PreparedShellIntegration` returns the shell args/env and `active` flag; unsupported shells/disabled return no args/env and `active=false`. `PreparedShellIntegration` has `args: Vec<String>`, `env: Vec<(String, String)>`, and `active: bool`.
- The three helpers are static embedded assets; first use writes them into the app data directory (never into the project) and returns the path. Bash uses a bootstrap that sources the user's normal startup and then the helper; zsh uses a bootstrap `ZDOTDIR` that sources the user's normal startup and helper; fish appends via `--init-command`. The helpers emit OSC 7 and OSC 133 A/B/C/D and preserve pre-existing prompt hooks. If anything cannot be safely prepared, return inactive and launch the plain shell.

- [ ] **Step 1: Write failing Rust integration tests**

In `shell_integration.rs`, create an isolated temporary data dir and a temporary HOME with `.bashrc`/`.zshrc` that set a custom prompt hook writing a sentinel file. Open a terminal through `Engine::open_terminal` with integration enabled and a shell name. Assert:
- the shell runs, a simple command produces output, OSC 7 reports the cwd and OSC 133 A/B/C/D arrives;
- a request `cwd` outside the project is honored for the initial shell cwd; an invalid requested path falls back to the project root without an error panic;
- the user's prompt hook sentinel runs (hooks were preserved, not replaced);
- opening with integration disabled or an unsupported shell still produces a working plain shell and reports inactive;
- no file under the temporary project is modified; helper files are under the data dir;
- unsupported/unavailable shells are skipped explicitly (`if which shell`), not passed vacuously.

Run: `cargo test -p engine --test shell_integration -- --nocapture`
Expected: FAIL because the module/assets/field do not exist.

- [ ] **Step 2: Implement the module and launch plumbing**

Embed the three helpers with `include_str!`. Use a stable, versioned data-dir subpath and atomic write (temp + rename) so a concurrent terminal cannot read a partial helper. Prepare the shell args/env in `TerminalManager::open`; add a boolean to `TerminalOpenRequest`/`TerminalInfo` and pass it through `Engine::open_terminal` and Tauri commands. Accept the optional `cwd` request field and set the child's working directory/starting path to the validated existing directory; fall back to the project root when invalid. For an unrecognized/unsupported shell, launch the normal shell. Keep existing session env behavior unchanged. Ensure the helper path is passed via environment/arguments without shell interpolation.

Implement helpers with the exact observable contract above and tests for hook chaining. Bash may use `--rcfile` with a bootstrap that sources the user's `.bashrc`, `PROMPT_COMMAND` chaining for D/OSC7/A and `PS0` for B/C; zsh uses `precmd`/`preexec` hooks through the bootstrap; fish uses `fish_prompt`/`fish_preexec`/`fish_postexec` event handlers. Do not modify rc files. When a shell cannot support the needed hook safely, leave it inactive.

- [ ] **Step 3: Wire the settings menu and OSC state**

Use the `settings.ts` module and `useTerminalSettings` created in Task 2. Add a terminal menu checkbox `Automatic shell integration` backed by `setShellIntegration` (applies to newly opened terminals; existing live sessions keep their reported state). Pass the setting in every `controller.addTab` request and read `info.shellIntegration` into the tab; show an accessible "Shell integration unavailable" note in the tab tooltip/menu when inactive. Register/verify OSC 7/133 handling in `TerminalView` and use the parsed cwd/prompt state; keep OSC 0/2 title handling. Test disabled/fallback behavior.

- [ ] **Step 4: Run Rust and UI tests**

Run: `cargo test -p engine --test pty --test shell_integration`, then `(cd ui && ./node_modules/.bin/vitest run src/terminal/osc.test.ts src/components/TerminalWorkspace.test.tsx src/components/TerminalView.test.tsx)`.
Expected: supported shells pass with the user hooks preserved; unavailable shells are explicitly skipped; unsupported/disabled fallback passes.

- [ ] **Step 5: Commit**

```bash
git add crates/engine/src/shell_integration.rs crates/engine/assets/shell-integration crates/engine/src/lib.rs crates/engine/src/pty.rs crates/engine/src/engine.rs apps/desktop/src-tauri/src/commands.rs crates/engine/tests/shell_integration.rs crates/engine/tests/pty.rs ui/src/terminal/settings.ts ui/src/components/TerminalView.tsx ui/src/components/TerminalWorkspace.tsx ui/src/components/EditorPane.tsx ui/src/types.ts ui/src/api.ts
git commit -m "feat: add safe terminal shell integration"
```

## Task 6: Verification, docs and package evidence

**Files:**
- Modify: `README.md`, `docs/release/2026-12-21-terminal-workspace.md` (new), `docs/research/2026-12-21-terminal-workspace-live-check.md` (new), notices/SBOM files, package scripts if needed.
- Modify: the phase-2A/phase-2 status references in `docs/superpowers/`/release records.
- No new product behavior unless a review finding requires a fix.

- [ ] **Step 1: Run the complete gates**

Run, in order:
1. `cargo fmt --all -- --check`
2. `cargo test --workspace`
3. `cargo clippy --workspace --all-targets -- -D warnings`
4. `(cd ui && npm exec tsc -- -b)`
5. `npm --prefix ui test -- --run`
6. `npm --prefix ui run lint`
7. `npm --prefix ui run build`

Record exact counts and any pre-existing warnings/errors; do not claim a gate passed if it was skipped or only a subset ran.

- [ ] **Step 2: Run a real-window live check**

Launch the built app against an isolated copy of a project/data directory. Verify with screenshots/notes: two terminals, tab switching with retained scrollback, drag and keyboard resize/maximize, close panel/reopen, zen/code-tab switch without process death, search next/previous, safe URL link behavior, shell-integration cwd/prompt state and hook preservation, and cancel vs confirm on a project switch with a live shell. Check the Commands rename and that a preview session is unaffected. Do not use the live project/data directly.

- [ ] **Step 3: Package and inspect evidence**

Build the package using the established packaging path, refresh SBOM/notices for the two MIT xterm add-ons, verify artifact hashes and installed-package launch. Record unsigned/not-published status and any clean-install limits. Do not sign, publish or push.

- [ ] **Step 4: Write docs and release record**

Document the terminal workspace, Commands rename, shell-integration setting, the no-daemon/no-remote lifetime, and known limits. Link the specs/plan and live-check record. State phase 2A status separately and do not claim phase 2B or the full phase 2 is delivered.

- [ ] **Step 5: Commit**

```bash
git add README.md docs/release/2026-12-21-terminal-workspace.md docs/research/2026-12-21-terminal-workspace-live-check.md notices* SBOM* ui/package.json ui/package-lock.json
git commit -m "docs: record terminal workspace verification"
```
