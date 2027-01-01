# Elucid UI

The desktop frontend for Elucid: React 19 + TypeScript + Vite. `npm run build` writes
production assets to `ui/dist`, which the Tauri desktop shell (`apps/desktop`) embeds at
compile time.

## Commands

From this directory (or with `npm --prefix ui` from the repository root):

```sh
npm ci
npm test -- --run
npm run lint
npm run build
npm run dev
```

`npm run build` runs the TypeScript project checks and then Vite. `npm run dev` serves the
UI in a browser; Tauri commands are unavailable there, so use the desktop app for anything
that needs the backend.

## Layout

```text
src/api.ts            Tauri command and event bindings
src/types.ts          Shared request/response types
src/components/       Dialogs, sidebar views, palette, top bar and panels
src/editor/           CodeMirror setup, git gutter and diff helpers
src/terminal/         xterm.js views, history store and OSC/link handling
src/workspace/        Editor workspace state and persistence
src/styles.css        Design tokens and surfaces for dark, light and high-contrast themes
```

## Behaviour notes

- **Keyboard first.** Every screen action is reachable from the command palette
  (`Mod+Shift+P`), including controls inside open dialogs. Keybindings are remappable, and
  dialogs trap focus, return focus and expose labels for assistive technology.
- **Themes.** Dark, light and high-contrast themes share one token set in `src/styles.css`;
  contrast and focus rings are covered by the axe-core test suite.
- **Preview and Story.** The preview iframe is sandboxed on the loopback preview surface;
  recorded UI, network, backend and data steps are shown as a source-linked Story.
- **Editor.** Read-only source view with Shiki highlighting, a CodeMirror editor with safe
  saves, Markdown preview, a read-only Changes (Git) view with opt-in trust and Git gutter
  marks, Quick Open (`Mod+P`) and literal find-and-replace with review and undo.
- **Terminal.** Multi-tab project-root shells in xterm.js. With "Remember terminal
  history" enabled, idle/closed tabs are stored locally (bounded and stripped of ANSI) and
  offered as a searchable, read-only view that can open a fresh shell.
- **Agent.** Ask/Plan are read-only; Build reads automatically and asks before every file
  write or command. Approvals show a diff and approved writes can be restored per change or
  for the session (raw checkpoints are opt-in). Messages and tool calls stream over a Tauri
  channel.
- **API workspace.** Requests with variables, secrets and checks, collection runs, OpenAPI,
  cURL and Postman import, docs and history; contacting a new origin requires explicit consent.
- **Voice.** Dictate in the Agent composer, or use the compact always-on-top voice mode
  with local TinyASR / MiniCPM-o or an API provider.
- **Plugins and remote hosts.** Add a `plugin.json`, grant only the capabilities you trust,
  enable and run commands (also in the palette). Remote hosts are pinned by SSH host key
  and verified through the system `ssh` client.
