# Elucid workspace program — post-0.1 follow-up design

Date: 2026-12-21. Status: architecture approved; phase 1 delivered; phase 2
specs approved and implementation plans in review. Branch
`build/engine-0.1`, existing worktree only. This
program extends the delivered
[post-0.1 editor/agent design](2026-12-20-editor-agent-workspace-design.md) and
the [Universal Engine design](2026-12-19-universal-engine-design.md). It is not
an approved new release version.

The approved phase order is still followed. A 2026-12-21 user decision splits
phase 2 into two independently specified sub-phases (2A terminal workspace and
2B Test Explorer) and defers remote access until after phase 8. The session
daemon remains phase 6; remote access becomes the deferred phase 9 and needs
its own spec, security review and verification.

The visible product name is Elucid. Package and binary names, the app
identifier, `.engine/` data, desktop-entry filenames, the AppImage file name
and historical records retain the Engine identity for compatibility. The
package version remains `0.1.0` unless the user approves a release version
before final packaging.

## Goals

1. Make the launch path `choose project → start → running` with automatic
   detection and a single Start action. A saved user plan remains the default
   source; the launcher still shows detection and offers an explicit Use
   detected action. Advanced plan controls remain available for projects that
   need them.
2. Raise the editor to a VS Code-class daily editing surface while keeping the
   tested CodeMirror editor, using LSP for language intelligence and
   VS Code/JetBrains patterns for navigation, diagnostics, problems and tests.
3. Make the terminal a first-class multi-session workspace: multiple terminals,
   resizable and maximizable panes, search/scrollback and session restoration.
4. Add a native Test Explorer with editor-style test discovery, gutter
   decorations, run profiles, result/output views and agent access.
5. Give the agent Agent Skills-compatible skills and a durable memory that
   follows the user across projects.
6. Adopt the valuable parts of Tern: local terminal/panel UX, session
   restoration, git/file/markdown workspace features, the session daemon,
   remote access and a Tern-inspired plugin SDK.
7. Research and add other high-value gaps identified in the
   [program research record](../../research/2026-12-21-elucid-workspace-program-research.md).
8. Verify every phase with Rust/UI tests, live windows and package evidence,
   and keep README, plans, designs, SBOM/notices and release notes in sync.

## Decisions already made

- **Editor:** CodeMirror + LSP. A literal VS Code fork or a Monaco replacement
  is out of scope. VS Code/VSCodium is a feature and UX reference; no
  proprietary code or brand assets are copied.
- **Tests:** Follow established editors: Test Explorer, gutter run/status
  decorations, result/output panel, provider-driven discovery and run profiles.
  The native Test Explorer is the product surface; Vitest UI is not embedded as
  the core experience.
- **Tern:** The program includes the Tern-inspired session daemon, remote
  access and plugin SDK, staged and separately specified. It does not promise
  that existing Tern plugins or native Tern mobile clients work unchanged.
  Remote access is deferred to phase 9 after the local program at the user's
  request (2026-12-21); the session daemon remains phase 6 and the plugin SDK
  remains phase 7.
- **Agent skills:** Use the Agent Skills specification (`SKILL.md`, progressive
  disclosure, project/user/bundled scopes, optional cross-client directories).
  Obsidian-skills, Hermes and DSH are references. Hermes memory is not imported
  automatically.
- **Visible brand:** Elucid remains the visible product name; package identity
  remains Engine.
- **Delivery:** All work stays on `build/engine-0.1` in the existing worktree,
  in phases. Each phase gets its own written spec and implementation plan and
  ends with its own verification. No new branch or worktree is created.

## Workstreams and phases

Each phase is a separately specified and packageable increment. The order
minimizes rework and gets the user-facing launch improvement first.

| Phase | Scope | Depends on | Main verification |
| --- | --- | --- | --- |
| **1. One-click launcher** | Auto-open on project choice, show the saved launch when one exists or the best current detection otherwise, one Start action; manual plan/fields in an advanced dialog; fix unnecessary dev build prep. | — | Detection tests, App/UI tests, live Next.js launch, package. |
| **2. Terminal workspace + Test Explorer** | **2A terminal workspace:** multiple terminal tabs, add/close/rename/restart, drag/keyboard resize, maximize, search, links, shell integration; shared bottom panel with Terminal and Test Results tabs; transport seam for the future daemon. **2B Test Explorer:** tree, gutter icons, inline status, test output and run/watch/coverage profiles; Vitest and Cargo providers first, CTRF and generic fallback. Specs: [2A](2026-12-21-terminal-workspace-design.md), [2B](2026-12-21-test-explorer-design.md). | Phase 1 | PTY lifecycle tests, Playwright/UI tests, test-runner integration tests, live terminal+test run. |
| **3. Agent skills and global memory** | Agent Skills discovery/catalog/loading/manager UI/import; project, user and bundled scopes; validation/trust rules; global user profile and memory; project memory; session search across projects; memory tools and UI; export/import/delete; automatic learning only with visible review or explicit opt-in. | Phase 2 panel conventions where useful | Rust skills/memory tests, UI tests, scripted-provider agent tests, real-window skill load and cross-project recall. |
| **4. Editor and code intelligence** | LSP diagnostics/completion/hover/definition/references/rename/formatting/code actions; Problems panel; editor keybindings and settings; go-to-line/symbol, outline/breadcrumbs; multi-cursor discoverability; quick fixes and format-on-save. | Phase 2 bottom panel; Phase 3 no dependency | LSP mock/peer tests, CodeMirror integration tests, accessibility, live TypeScript project. |
| **5. Tern local workspace features + continuous discovery** | Tabs/workspace restore, terminal scrollback/restore work, read-only Git status/diff/gutter, Markdown/media previews, project-wide replace, agent context attachments/targeted patch/hunk review, session restore and other ranked gaps. | Phases 2–4 | Feature-specific tests, UI tests, live checks; research record for newly selected features. |
| **6. Session daemon** | A single-instance session daemon owns persistent terminals and supervised run sessions (and later feasible agent work), restores state after window close, serves authenticated local IPC; optional at-login service. | Phase 2 terminal abstraction and Phase 5 restore; must settle DB/evidence ownership | Lifecycle/cleanup tests, reconnect tests, IPC permission tests, cross-window live checks, security review. |
| **7. Tern-inspired plugin SDK** | Manifest (`plugin.toml`-like), host/window split, commands/keybindings, status, command lenses, custom blocks/views, hooks, plugin manager/trust/capabilities, plugin data; integration points for tests/editor/terminal. | Phase 6 daemon; Phase 4 editor; Phase 2 terminal; Phase 3 skills for discovery if needed | Runtime feasibility spike, manifest/loader tests, sandbox/budget tests, capability tests, live plugin examples, security review. |
| **8. Final hardening and package (local program)** | Full regression, accessibility, security review, docs, SBOM/notices, release notes and clean-install package checks for the local program (phases 1–7). | Phases 1–7 | Full Rust/UI gates, live checks, package/clean-install evidence. |
| **9. Remote access (deferred)** | Engine desktop clients paired with a remote session daemon over SSH with pinned host keys; no public listener or cloud relay by default; native mobile/relay decisions remain separate. | Phase 6 daemon and after phase 8, at the user's 2026-12-21 request | Own spec, security review, cross-host live pairing/package evidence. |

### Phase 6 session-daemon target architecture

The target is a local **session daemon** that owns processes which must survive
a window close. The Tauri window becomes a client for those sessions. The
current in-process Engine remains the implementation until the daemon phase;
phase 2 must not couple the terminal UI directly to PTYs, so a session-service
seam can later switch to the daemon.

The daemon phase spec must resolve, before implementation:

- which services move first: terminals, then run sessions/preview, then agent
  turns (if feasible);
- ownership of the SQLite store and evidence writes, so there is exactly one
  writer and evidence remains continuous across window close;
- IPC authentication (owner-only local socket/named pipe plus token and peer
  checks), single-instance lock, startup-at-login opt-in, explicit
  shutdown/restart of the daemon and cleanup of owned process trees;
- how a window reconnects and restores tabs, scrollback, working directories
  and the current session without duplicating or losing a process;
- a transport-ready authenticated local IPC boundary; remote pairing and
  transport belong to the deferred phase 9 and must not be added implicitly
  to this phase.

### Phase 7 target architecture

Tern's essential pattern is a host half running where panes run (the daemon)
and a window half running in each window, with a catalog shared between them.
Engine will use that split, with explicit capability grants instead of Tern's
no-permission trust model. Plugins are off by default and are trusted only by
explicit installation/enablement. Plugin code must not grant agent approvals,
bypass project path guards or read/write outside granted capabilities.

The first plugin scope is commands/keybindings/status, command lenses, custom
blocks/views, terminal hooks and extension points for tests/editor. Full
Surface Protocol/native-pixel parity, a marketplace, remote plugin
distribution and binary compatibility with existing Tern plugins are not
promised. A phase-7 feasibility decision must compare a Tern-style embedded
Luau runtime with an Engine-native TypeScript/window runtime (and a hybrid) on
sandboxing, packaging, cross-platform support, developer experience and
capability enforcement before any plugin API is frozen.

### Phase 9 remote-access target architecture (deferred)

Remote access is deferred to phase 9, after the local phase 8 package, at the
user's request (2026-12-21). It will be specified separately and must inherit
the phase 6 authenticated daemon seam. The retained requirements are:

- start with paired Engine desktop clients over the user's SSH, pin host keys,
  use explicit pairing and authentication, and keep no public listener or cloud
  relay by default;
- native iPhone/Android clients and a Stencil-style relay are separate
  decisions outside the first remote milestone;
- remote clients are explicit, revocable and local-first by default; no
  automatic exposure of the daemon to a network;
- the remote work needs its own security review, cross-host live tests and
  package evidence, and is not implied by the phase 6 daemon.

## Editor and test UX requirements

The user explicitly asked for test running to work the way established editors
do. The Test Explorer, gutter decorations and result views below are therefore
requirements, not optional polish.

### Editor

The editor continues to use CodeMirror 6. LSP is the source of language
intelligence. The first editor spec will define exact request support and
privacy/approval behavior. The minimum target is:

- diagnostics in the editor and a Problems list;
- completion, hover, definition, references, rename, formatting and code
  actions with explicit user invocation;
- go-to-line, go-to-symbol, outline/breadcrumbs and Quick Open integration;
- VS Code-like keybindings for multi-cursor, line operations, comments,
  rename, definition, format and quick fixes, plus command-palette entries and
  an accessible keymap dialog;
- editor settings for wrapping, tab size, font size, auto-save and
  format-on-save;
- existing save guards, dirty-tab protection, project path policy and external
  write handling remain in force for every LSP edit.

### Test Explorer

The test experience must match how VS Code, JetBrains, neotest and Zed expose
tests, not merely provide a "run tests" terminal button:

- **Test Explorer tree** grouped by file/suite/test, with per-test and per-run
  status, counts, duration, filtering and refresh.
- **Gutter and inline decorations** in the editor for test declarations and
  results, with run/debug actions at the test location.
- **Test Results/Output** in the bottom panel, beside Terminal and Problems,
  with failure message, stack, expected/actual diff, stdout/stderr and
  click-through to the failing line.
- **Run profiles** inspired by VS Code's `TestRunProfile`: Run, Watch and
  Coverage first; Debug only when a compatible debug adapter is configured.
  Debug/DAP integration is a separately planned feature, not a fabricated
  button.
- Run All, Run Selected, Rerun Failed, Stop and provider-specific filters.
- Provider architecture so Vitest, Jest, Playwright, Cargo and pytest can be
  added without rewriting the UI. Vitest and Cargo are the first providers;
  CTRF and native JSON are the preferred result formats, with generic command
  output as fallback.
- Tests run in the project root without requiring an active preview session.
  Each run is recorded as a command Action/evidence, cancellable, and isolated
  from unrelated supervised session nodes.
- The agent can inspect test results and is allowed to run tests only through
  the existing approval policy. Test failures can be used as context for
  fixes; the requested tests are not silently skipped.
- No embedded Vitest UI requirement. A later optional "open Vitest UI" link is
  allowed but not the product test surface.

## Security and trust requirements

- Local-first remains the default. For the deferred phase 9, remote access is
  off by default; it is explicit, paired and authenticated, uses pinned host
  keys and does not open a public listener or cloud relay by default.
- Plugin installation is an explicit trust decision. Capabilities are declared
  and visible. Plugins cannot bypass the agent's per-call approval gate,
  project path guards, secret handling or the test/command approval policy.
- Skills and memory are untrusted/content-like context. Skill instructions
  cannot grant permissions. Memory entries are not instructions. Neither may
  contain API keys, passwords or other secrets; validation and secret scanning
  are required before storage.
- The user's existing Hermes memory is not imported automatically. Any import
  is explicit, previewable and reversible.
- The session daemon and remote service need their own security review before
  shipping. The existing loopback preview/CSP/approval boundaries are not
  weakened to make remote or plugins easier.
- OS-level sandboxing for agent commands remains a separate high-risk feature;
  approvals are not described as sandboxing.

## Delivery and verification

- Each phase gets its own spec and implementation plan, written before code.
  The program is not claimed complete until all agreed phases are delivered or
  explicitly descoped by the user.
- Every phase runs the relevant Rust tests, UI tests, typecheck/lint and a
  real-window check; package/clean-install evidence is required for the final
  package and for phases that change the shipped binary.
- Docs, plan, design record, SBOM/notices and release notes are updated with
  each phase. New dependencies require licence review and a refreshed SBOM.
- The visible product name remains Elucid. Package identity remains Engine.
- Read-only project exploration and the user's live data are not mutated
  during checks; reproduction uses isolated data copies.
- External decisions remain external: new release version, signing/notarization,
  AUR publication, other distro clean installs, and credential-dependent model
  evaluations.

## Phase 1

Phase 1 is specified separately in
[one-click launcher design](2026-12-21-one-click-launcher-design.md). It was
implemented, independently reviewed and packaged on 2026-12-21; its evidence
is in
[the phase-1 release record](../../release/2026-12-21-one-click-launcher.md).

## Phase 2

Phase 2 is split into two separately specified sub-projects:

- [2A terminal workspace and shared bottom panel](2026-12-21-terminal-workspace-design.md)
  ([implementation plan](../plans/2026-12-21-terminal-workspace.md));
- [2B editor-style Test Explorer](2026-12-21-test-explorer-design.md)
  ([implementation plan](../plans/2026-12-21-test-explorer.md)).

Both specs are approved and both implementation plans are under review. Later
phases are developed from their own specs.
