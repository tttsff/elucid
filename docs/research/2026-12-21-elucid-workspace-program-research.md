# Elucid workspace program — research and gap record

Date: 2026-12-21. Branch `build/engine-0.1` at `5422115`, no new branch or
worktree. This is the research basis for the follow-up program requested after
the Elucid/source-fallback package: a simpler project launch, a stronger
editor, multiple/resizable terminals, editor-style test running, agent skills,
global memory, and the parts of Tern that Engine does not yet have, including
the session daemon, remote access and plugin SDK. The program design is in
[the program design](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md).

This record separates observations from recommendations. The user explicitly
asked for test running to follow how established editors do it. External docs
are a moving target; access date for all links is 2026-12-21.

## 1. Current Engine baseline

### Launch and run plan

- `ui/src/components/StartForm.tsx` shows the project chooser, then a separate
  manual session form with Program, Port and Arguments and its own Start. It
  also has a `Start project` button when a typed path differs from the open
  project.
- `ui/src/components/RunPlanScreen.tsx` shows a second start path, `Run plan`,
  with saved/detected plan details, `Use this plan`, `Confirm` and
  `Start plan`, plus plan title, node program/arguments/working directory/
  environment/ports/dependencies/readiness and preparation fields. The user
  currently sees both this and the manual form before starting.
- `crates/launch/src/detect.rs` already detects package scripts (`dev`, `start`,
  `serve`), package-manager lockfiles, framework ports, Compose, Makefile,
  README commands, Dockerfile ports and adapter plans. The detection is
  evidence-backed.
- The build preparation is added to every package candidate when a `build`
  script exists and no `dist` exists (`wants_build` in `detect.rs`). That adds
  an unnecessary production build to a development candidate such as
  `npm run dev`; it is the wrong required work for a dev launch. The current
  `detect_package_script_*` tests expect this for a start candidate and need a
  per-candidate prep test.
- `RunPlanView` returns saved and detected plans, `changed`,
  `confirmationRequired` and the diff. The backend requires a saved, confirmed
  plan (`confirm_run_plan` and `start_plan`). The interaction is safe, but the
  UI exposes too many steps.
- Project statistics (files/UCM nodes/edges) and the session/preview panes are
  visible before a session, contributing to the pre-start density.

### Terminal

- `crates/engine/src/pty.rs` has a multi-session `TerminalManager` keyed by
  UUID. Each session has its own PTY, reader/writer, waiter and cleanup.
- `crates/engine/src/engine.rs` already exposes `open_terminal`,
  `write_terminal`, `resize_terminal` and `close_terminal`, plus a separate
  non-interactive `run_terminal_command`.
- `ui/src/components/InteractiveTerminal.tsx` opens exactly one PTY per mounted
  component and closes it on unmount. `ui/src/components/EditorPane.tsx` mounts
  it in one `editor-terminal-drawer` with a fixed `flex: 0 0 245px` height.
  There is no tab bar, drag resize, maximize or terminal search.
- The App pane in the right rail has a separate `TerminalPane` command form that
  records a terminal command as an Action. Two different things are called
  Terminal in the current UI.

### Editor

- `ui/src/components/CodeEditor.tsx` is CodeMirror 6 with `basicSetup`, custom
  theme, Shiki highlighting, lazy language grammars and a save keymap. It has
  line numbers, folding, find/replace, multiple selections, bracket matching
  and the CodeMirror completion package, but no UI for multi-cursor
  discoverability, diagnostics, LSP completion/hover/definition/references,
  rename, formatting, problems, go-to-line/symbol, editor settings or split
  view.
- `crates/languages/src/lsp/` has an opt-in, fixed-catalog LSP manager currently
  used for index facts. Its documented allowlist is read-only: symbols,
  definitions, references, type definitions, hover and call hierarchy. The
  design explicitly excludes diagnostics, completion, rename, edits, formatting
  and code actions today.
- `ui/src/components/EditorPane.tsx` has a file explorer, tabs, dirty guards,
  save conflict handling, external write refresh and Quick Open integration.

### Agent

- `crates/engine/src/agent.rs` implements Ask/Plan/Build, a provider-driven
  text-fence tool loop, approvals for write/command, durable sessions/messages,
  per-write checkpoints and a root `AGENTS.md` instruction file.
- The nine tools are `read_file`, `list_files`, `search_project`, `write_file`,
  `run_command`, `web_search`, `web_open`, `web_snapshot`, `web_action`.
- There is no skills discovery/loading, no skill manager, no cross-project
  memory or user profile, no cross-session search tool and no general agent
  memory tool. Sessions are project-scoped in SQLite.
- The prior
  [harness/editor gap analysis](2026-12-20-harness-editor-research.md) already
  identified explicit context attachments, targeted patch/hunk review,
  approval ergonomics, LSP diagnostics, git, terminal tabs and session restore
  as the next high-value gaps.

### Tests and plugins

- There is no Test Explorer, test result panel or editor test decoration.
  Existing test commands can only be run through the generic command runner or
  shell. There is no test provider abstraction.
- There is no session daemon, remote client, plugin manager, plugin manifest or
  plugin runtime.

## 2. Editor research

### Codium / VS Code evidence

The installed VSCodium is 1.140.06880 (commit
`807ba2d6075c29587f884698cd7370c81ab0724c`, x64), application path
`/home/elam/.local/opt/resources/app`. REA analyzed it with
`analyze_javascript_application`:

- Evidence ID: `ev_c5389437e8f448e71949a186bcd8f5f3619d802f7f4a0334435d4938ab1fbb3f`
- Provider: REA JavaScript application analyzer v1
- Subject SHA-256:
  `197215d02f535980a52a67b6fdc67093675bd0811d6bfc24a2c001188ea3ef9d`
- 4,540 relevant files; 3,473 parsed JavaScript files; 1,067 modules; 16,648
  findings; 43 parse failures; 22,892,106 visited AST nodes and 205,275,365 text
  bytes; see the preserved
  [REA summary JSON](2026-12-21-codium-rea-summary.json) for exact counts.
- The analysis is static. Its limitations include inert JavaScript/HTML, no
  execution or runtime registration, unresolved dynamic IPC, and 6,879 retained
  resource/budget limitations. It is evidence of the installed application and
  extension structure, not a census of runtime UI behavior. The full evidence is
  `/home/elam/tmp/rea-codium.json` (175,140,749 bytes; SHA-256
  `54c4c79ff33922e19e0c7c75dc6b6c424108f834c64262e30d63db63fef46752`), outside
  the repository and not committed.

The installed app carries built-in extensions for `git`, `git-base`, `github`,
`markdown-basics`, `markdown-language-features`, `markdown-math`,
`mermaid-markdown-features`, `ms-vscode.js-debug`,
`ms-vscode.js-debug-companion`, `terminal-suggest`,
`typescript-language-features`, `typescript-basics` and `javascript`, among
others. This confirms that VS Code's editor quality comes from a small editor
core plus a large set of feature providers (language services, git, markdown,
debug and terminal extensions), not from one monolithic editor file.

The VS Code feature pattern relevant to Engine is:

- diagnostics as errors/warnings in the editor with a Problems list;
- IntelliSense, hover, go-to-definition, find references and rename;
- formatters and code actions;
- Quick Open, go to line, go to symbol, outline/breadcrumbs;
- Test Explorer and the Testing API (see section 5);
- integrated terminal with multiple tabs and tasks;
- git status/diff and markdown/media preview provided by separate providers.

### Chosen editor direction

The user chose **CodeMirror + LSP** rather than replacing the editor with
Monaco or forking VS Code. The research recommendation is to preserve the
tested CodeMirror editor, tabs, save guards, Shiki themes and bundle, and add a
controlled LSP bridge plus CodeMirror extensions. VS Code/Codium is a feature
reference and REA evidence source; no proprietary Cursor/JetBrains code or
brand assets are copied. CodeMirror, Shiki and the MIT-licensed VS Code source
are the only reference implementations in scope.

A literal VS Code fork would replace Elucid's Tauri/React shell and its
evidence-first workspace. It is not part of this program. Monaco is not
adopted after the user's choice.

### Editor feature target

The working list, to be refined in the editor phase spec:

- LSP diagnostics with editor squiggles and a Problems list (phase 4).
- LSP completion, signature help where supported, hover, definition,
  references and rename. Rename/formatting apply to buffers only after an
  explicit user action and still go through the normal dirty/save guards.
- formatting and code actions.
- go-to-line and go-to-symbol in the editor; outline/breadcrumbs from UCM/LSP.
- VS Code-like default keybindings for multi-cursor, move/copy line, comment,
  rename, go to definition, format and quick fix; command-palette entries.
- editor preferences (font, tab size, wrapping, auto-save, format on save).
- later: split editor, git gutter/status/diff and markdown/media preview as
  Tern/VS Code-inspired workspace features.

The existing LSP allowlist must be extended deliberately: read-only requests
(diagnostics, completion, hover, symbols/definitions/references) are lower risk
than workspace edits. Any formatting/rename/code-action path must never let an
LSP response bypass the editor's dirty guards, file path policy or user
approval.

## 3. Tern research

Tern is an MIT-licensed native terminal workspace. Its documentation describes
a session daemon that owns panes, a multi-window replicated UI, multiple
tabs/splits, terminal shell integration and command lenses, files and editor
blocks, git blocks, agents, remote hosts/phones, and a Luau plugin SDK with
host and window halves.

### Adopted local capabilities

- **Multiple terminals and tabs:** Engine already has multiple PTYs in the
  backend; the UI does not expose them.
- **Resize and maximize:** Tern's split/keyboard feel is the reference for a
  draggable and keyboard-accessible terminal drawer and maximized terminal.
- **Session restore:** Tern restores tabs, working directories and scrollback.
  Engine can initially restore the UI state and shell working directory; true
  process survival needs the session daemon (phase 6).
- **File/editor/git/markdown previews:** git changes/diff, markdown and media
  previews are high-value workspace additions.
- **Shell integration/search/links:** terminal search, links and shell prompt
  awareness are useful; command lenses and blocks are plugin-era features.

### Session daemon and remote access

Tern's daemon runs panes in a separate process so closing a window does not
kill shells or agents. A host half of a plugin runs in that daemon; the window
half runs in each UI window. Remote hosts use SSH setup with pinned host keys,
QUIC transport and an optional relay; mobile clients use pairing.

The Engine program will stage this rather than clone all of it in one step:

1. A local session daemon must own at least terminals and supervised run
   sessions, and allow an Engine window to reconnect with screen/scrollback and
   session state restored.
2. Remote access should start with **paired Engine desktop clients over the
   user's SSH** (Tern's setup precedent), pinned host keys, no public listener
   and no cloud relay by default. Native iPhone/Android clients and a cloud
   relay are not part of the first remote milestone.
3. Tern's daemon owns the authoritative screens, so a plugin block survives a
   window close. Engine's host/window plugin split will depend on this daemon.
4. Engine's evidence and SQLite database have a single-writer constraint; the
   daemon phase spec must settle ownership of PTYs, run sessions, preview
   gateway, evidence writes and the database before implementation. No work may
   create two independent DB writers.

### Plugin SDK

Tern's plugin package has `plugin.toml` schema 1, up to two Luau entries
(`host.luau` and `window.luau`), optional styles, block declarations, lens
`match` globs, data/KV folders, resource/CPU/time limits and a catalog shared
between daemon and windows. Its host half adds block types, command lenses,
pane hooks and spawn/reopen filters; its window half adds commands, key binds,
overrides, routing, chrome, layout and styles. Tern explicitly trusts installed
plugins as user-run code; its Luau sandbox is for robustness, not a security
boundary.

For Engine:

- Preserve the **host/window split** and the manifest/catalog concepts where
  they fit Engine's daemon and UI.
- The first plugin scope should include commands/keybinds, status, command
  lenses, custom blocks/views, terminal hooks and editor/test extension points.
  Full Surface Protocol / native-pixel parity is not promised in the first
  plugin milestone.
- Engine should add **explicit capability grants and trust** rather than
  copying Tern's no-permission model: plugins are off by default, installation
  is explicitly trusted, declared capabilities are visible, and plugin code
  cannot grant agent approvals, read secrets without a grants, or bypass the
  file/path policy. This is an intentional improvement on Tern, not a
  compatibility claim.
- The implementation runtime is a phase-7 decision gate. A Tern-compatible
  Luau host (e.g. via an embedded Rust Luau runtime) is the reference option;
  a browser-side window runtime and an Engine-native TypeScript alternative
  must be evaluated for sandboxing, package size, cross-platform behavior,
  developer experience and capability enforcement before any plugin API is
  committed. Existing Tern plugins are not claimed to run unchanged.

## 4. Agent skills and global memory research

### Agent Skills

The Agent Skills specification defines a skill as a directory with a required
`SKILL.md`:

- YAML frontmatter with required `name` and `description`, optional `license`,
  `compatibility`, `metadata`, `allowed-tools`.
- Optional `scripts/`, `references/` and `assets/` directories.
- Progressive disclosure: catalog metadata is available at session start; the
  full body is loaded only on activation; resources are loaded only when
  referenced.
- Client guidance recommends project and user scopes, including the
  cross-client `.agents/skills/` convention and client-specific paths. Project
  skills override user skills for duplicate names.

DSH's installed skills subsystem (version in the local DSH tree) is a concrete
implementation: local providers scan project `.dsh/skills` and
`.agents/skills`, then custom, user, and bundled roots; a catalog lists
model-invocable name/description only; a `skill` tool loads the selected body
and reports resources; invocation policy has separate model/user flags; the
local filesystem provider watches roots and rejects invalid names.

Hermes documents and implements `MEMORY.md` (2,200 chars) and `USER.md`
(1,375 chars) as bounded, always-injected snapshots, plus `session_search` over
SQLite/FTS5 and an Agent Skills-compatible `skill_view`/`skill_manage` system.
Hermes also has write-approval gating, external skill directories, background
review/skill nudges and a skills hub. Its memory is deliberately curated rather
than an unbounded chat log in the prompt.

The Obsidian skills repository is MIT-licensed (Copyright 2026 Steph Ango).
It contains seven Agent Skills under `plugins/obsidian/skills/`:
`obsidian-markdown`, `obsidian-bases`, `json-canvas`, `obsidian-cli`,
`obsidian-headless`, `defuddle` and `knap`. Install docs show both plugin
packaging and copying skill folders into client skill directories. Some skills
depend on external CLIs; they are not implicitly installed by a skills import.

### Engine design consequences

- Use the Agent Skills spec as the skill format, with project, user and bundled
  scopes. Scan the client-native paths plus `.agents/skills` and optionally
  explicit external directories (for example `.claude/skills` and
  `~/.codex/skills`) without silently treating every configured agent path as
  trusted.
- Inject only skill names/descriptions into the agent catalog; add a `skill`
  tool to load the full body and referenced resources on demand. An explicit
  user activation path and a skill picker in the agent composer are required.
- Add a Skill manager UI with source, enabled/disabled, validation problems,
  create/edit, import from folder (including nested Obsidian layout), reveal,
  reload and logs. Skills cannot grant permissions; project/external skill
  content is untrusted instructions. Scripts in a skill are not auto-run.
- The user's Hermes memory is not imported automatically. If import/export is
  added it must be explicit, previewable and reversible.
- Memory should have two layers: a bounded global user profile and memory that
  is injected in every project, plus a larger searchable archive. Project
  memory is scoped to a project. A memory tool supports add/patch/remove and
  search/list; a session-search tool covers cross-project conversation history.
- Because the user wants the app to remember across projects, global memory is
  independent of the active project. Agent sessions may remain project-scoped,
  but global profile/memory and cross-project session search are not.
- Add a Memory UI with scope, source/session, last-used, edit, delete, export,
  import and "clear all", plus a visible policy for automatic capture. Any
  automatic memory/skill review must be opt-in or reviewable and must not save
  secrets, credentials or raw large outputs.
- Keep memory and skills separate: procedural workflows belong in skills;
  stable facts/preferences/lessons belong in memory; full session history
  belongs in searchable storage, not the system prompt.

## 5. Test experience research

The instruction is to design test running the way established editors do, not
as a single Run button in the terminal.

### Editor precedents

- **VS Code Testing API:** test providers create a `TestController`, publish a
  tree of `TestItem`s, and expose `TestRunProfile`s with Run, Debug or Coverage
  kinds. Users start tests from the Test Explorer, editor decorations or
  commands; results update the tree and editor, and failures can show output
  and diffs.
- **JetBrains:** gutter icons next to test classes/methods change with state
  (not run, passed, failed); tests can be run or debugged from the gutter; the
  test results tool window shows a tree, filters, output, history and rerun
  failed.
- **Neotest:** adapters parse tests/build commands/results; consumers provide a
  summary tree, run/watch/output and file-to-file navigation.
- **Zed:** language extensions define runnables via syntax queries; the task
  runner runs tests/checks/lint with language-specific tasks.
- **Vitest:** built-in JSON reporter and optional Vitest UI; the UI is a
  web-based report, not the editor's native test tree.

### Engine test design target

- A native **Test Explorer** view (in the editor sidebar or an obvious
  activity surface) with a tree grouped by file, suite and test. Status,
  duration, counts and filter.
- Toolbar actions: Run All, Run Selected, Rerun Failed, Stop, Refresh; run
  profiles where supported.
- **Run/Debug/Coverage profiles** modeled on the VS Code Testing API. Run and
  Watch are the first required profiles; Coverage is provider-dependent; Debug
  is exposed only when a compatible debug adapter is configured. Debugger/DAP
  integration may be a later phase and must not be faked.
- **Gutter and inline decorations** in the CodeMirror editor: run icon at test
  declarations, status/duration after runs, failure markers, and a way to run
  or debug from the gutter. This is explicitly requested by the JetBrains/Zed
  pattern and must not be only a separate panel.
- A bottom **Test Results/Output** panel with failure message, stack trace,
  expected/actual diff, stdout/stderr, duration and click-through to the test
  and failure line. The bottom panel should also host Terminal and Problems.
- Test discovery for built-in providers (initially Vitest and Cargo at least)
  and a generic command fallback. Later Jest, Playwright and pytest. Providers
  may use native JSON or CTRF; no project-config mutation is required for
  discovery or reporting.
- Test commands run in the project root without requiring a running preview
  session. They are recorded as command Actions/evidence and visible to the
  agent with the normal approval policy. The agent must be able to inspect
  failing tests and propose/apply fixes, but running tests is an execution
  action and must not bypass approvals.
- A test run must be cancellable, must not kill unrelated session nodes, and
  must handle watch runs without unbounded memory/output.
- The first Test Explorer implementation should not embed Vitest UI as a
  requirement. An optional "Open Vitest UI" deep link may be added later; the
  native Test Explorer is the product surface.

## 6. Recommendations and scope boundaries

1. Keep the existing branch and package identity; no new branch/worktree.
2. Use CodeMirror + LSP for the editor; no literal VS Code/Monaco fork.
3. Adopt Tern's local terminal/workspace ideas first (tabs, resizing, restore,
   split/zoom, file/git/markdown previews), then the session daemon, remote
   desktop access and plugin SDK as separately specified phases.
4. Use the Agent Skills spec for skills and a Hermes/DSH-inspired progressive
   memory/session-search design; do not silently import Hermes memory.
5. Build a native, editor-style Test Explorer with provider discovery, gutter
   decorations and result/output views; Vitest/CTRF first; do not make an
   embedded web test UI the core.
6. Do not promise native Tern plugin compatibility or mobile clients in the
   first plugin/remote milestones. Do not copy proprietary editors.
7. Each phase needs its own detailed spec and implementation plan, with tests,
   real-window checks, package evidence and documentation.

## Sources

- Tern docs: [overview](https://docs.stencil.so/tern/), [tabs/panes/sessions](https://docs.stencil.so/tern/guide/tabs-panes-sessions.md),
  [terminal](https://docs.stencil.so/tern/guide/terminal.md), [files/editor](https://docs.stencil.so/tern/guide/files.md),
  [git](https://docs.stencil.so/tern/guide/git.md), [remote](https://docs.stencil.so/tern/guide/remote.md),
  [architecture](https://docs.stencil.so/tern/concepts/architecture.md),
  [security](https://docs.stencil.so/tern/concepts/security.md),
  [commands](https://docs.stencil.so/tern/guides/commands.md) and
  [command lenses](https://docs.stencil.so/tern/guides/lenses.md).
- Agent Skills: [specification](https://agentskills.io/specification),
  [adding skills support](https://agentskills.io/client-implementation/adding-skills-support).
- [Obsidian skills](https://github.com/obsidianmd/obsidian-skills) and its MIT
  [LICENSE](https://github.com/obsidianmd/obsidian-skills/blob/main/LICENSE).
- Hermes: [persistent memory](https://hermes-agent.nousresearch.com/docs/user-guide/features/memory),
  [skills](https://hermes-agent.nousresearch.com/docs/user-guide/features/skills);
  also the installed source under `/home/elam/.hermes/hermes-agent`.
- DSH installed skills subsystem documentation in the local DSH package, and
  the installed `dsh-doc` skill.
- VS Code: [Testing API](https://code.visualstudio.com/api/extension-guides/testing).
- JetBrains: [run tests](https://www.jetbrains.com/help/idea/performing-tests.html)
  and [test results](https://www.jetbrains.com/help/idea/viewing-and-exploring-test-results.html).
- [neotest](https://github.com/nvim-neotest/neotest) and
  [Zed tasks](https://zed.dev/blog/zed-decoded-tasks).
- [Vitest UI](https://vitest.dev/guide/ui), [CTRF](https://ctrf.io/).
- Installed VSCodium 1.140.06880 REA evidence summary:
  [2026-12-21-codium-rea-summary.json](2026-12-21-codium-rea-summary.json).
