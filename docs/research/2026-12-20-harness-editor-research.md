# Engine against leading coding-agent harnesses and editors

> Later on 2026-12-20 the workspace focus/onboarding and Obscura web
> increments were added on the same branch (`4b25105`, `78bbde8`). The remaining
> harness recommendations in this report (Quick Open, explicit context
> attachments, hunk-level review, approval scopes and agent access to Story
> evidence) are still open unless noted in the plan. This memo is the research
> basis, not a completed-feature claim.

Research and gap analysis for `/home/elam/Developer/engine/.worktrees/engine-0.1`
(Tauri 2, Rust, React 19, CodeMirror 6, PTY terminal, Story/event capture,
native agent with approvals and checkpoints).

Date: 2026-12-20. Worktree: `build/engine-0.1` at `c4249e0`, clean at the start
of this review. This is a read-only review; no Engine file was changed by this
research and no branch was switched. I read
the README, `ui/README.md`, the UI sources and tests, the design spec, and the
existing research/review records. I could not drive the packaged GUI in this
session; visual evidence is taken from the committed screenshots noted below.
Vendor docs were read directly and are linked; they are a moving target as of
the access date.

## Implementation update (2026-12-20)

**Quick Open (Mod+P, fuzzy path over the indexed editable files)** is now
implemented, tested and live-checked; the editor also focuses the opened
CodeMirror view. See the
[Quick Open implementation and live check](2026-12-20-quick-open.md). The
remainder of this report is preserved as the gap snapshot that drove the work.
Still open from the ranked list are go-to-line and go-to-symbol, explicit
context attachments, hunk-level review, approval scopes/rules, LSP diagnostics
and agent access to Story/preview evidence. The workspace focus/onboarding and
source-navigation gaps were closed before this pass.

## Bottom line

Engine is not missing an editor or an agent loop: it has both. The biggest gaps
are in the **workspace shell** (layout, preview placement, Story-to-source
navigation, onboarding) and in the **agent's context, review and trust loop**.
The native agent has approvals, durable sessions and file checkpoints, and
provider portability is genuinely good, but it has no explicit context
attachment, no diff-review UI at hunk granularity, no approval rules/sandboxing,
no MCP/skills/subagents, and no way for the agent to read the Story or preview
evidence that is Engine's differentiator.

Several of the user's complaints are also internal spec drift: the approved
design requires a resizable, collapsible three-pane workspace, maximizable
panes and resize/maximize keybindings, but the implementation uses one fixed CSS
grid with no pane controls. The [design spec](file://../../docs/superpowers/specs/2026-12-19-universal-engine-design.md)
says at line 194 ("Three-pane workspace ... resizable and collapsible"), line
230 ("all can be maximized/restored"), line 250 (narrow-window collapse), and
lines 264–265 (`Space H/J/K/L` resize, `Space m` maximize).

## 1. Verified Engine baseline

### Workspace and layout

- `App.tsx:1382-1468` renders a fixed `rail | story | code` workspace. The rail
  stacks Project & session, Run plan, Session and an App pane with Preview and
  Terminal. `.workspace` hard-codes the three columns
  (`ui/src/styles.css:339-347`); `.rail` scrolls vertically (`:349-354`).
- Preview is not a first-class pane. It lives inside that rail and its iframe is
  a fixed 300 px high (`ui/src/styles.css:1267-1275`). In the 1600x1000 packaged
  first-run and agent screenshots the Preview header is below the fold or cut
  off. See `docs/release/screenshots/engine-0.1-final-packaged-first-run.png` and
  `...agent-approval.png`.
- There is no pane resize, collapse, maximize or editor zen control. The design
  spec's resize/maximize shortcuts are absent from `ui/src/keymap.ts`; that file
  instead binds `view.terminal` to `Space m` (line 26), the chord the spec
  reserves for maximize. Any layout work must resolve that conflict.
- The section labels the user cites are the pane kickers: "Local control"
  (`StartForm.tsx:66`), "Observed" / "Story" (`StoryPane.tsx:169-170`) and
  "Source & editing" (`CodePane.tsx:171`). They are not collapsible sections.

### Editor

- CodeMirror 6 with `basicSetup` (`CodeEditor.tsx:295-300`), lazy grammars,
  dark/light/contrast themes, accessible label and save chord. In-file
  find/replace works and is tested (`CodeEditor.test.tsx`).
- File explorer, multi-file tabs, dirty markers, guarded close, external/agent
  write refresh, CRLF handling, create/rename/delete of files and folders, empty
  folders, 2 MiB cap, traversal/symlink protection, hash-guarded atomic saves.
- CM `basicSetup` does enable multiple selections and rectangular selection, and
  the default keymap adds multi-cursor commands, but there is no product-level
  test, docs or discoverability for multi-cursor.
- Not present: quick open/go-to-file, go-to-line, go-to-symbol in the editor,
  editor outline or breadcrumbs, split editors, LSP diagnostics/quick fixes or
  completion, editor preference settings (tab size, wrapping, font, autosave),
  and project-wide search-and-replace. The Structure tab does expose UCM files,
  outlines and symbol context, separately from the open editor.

### Story and navigation

- Story actions and steps are clickable lists (`StoryPane.tsx:238-241` and
  `:299-314`). Clicking a step sets it selected and switches the Code workspace
  to the Code tab (`App.tsx:848-853`); this path has a regression test
  (`App.test.tsx:640-676`). The test builds on a story step that has a resolved
  source.
- The likely cause of the reported "Story event" bug is visible in the same
  code. Selecting an action only selects the action and clears any selected step
  (`App.tsx:838-846`); it never resolves a source, although the action carries
  `sourceRefs`. The Code pane therefore keeps showing "No source selected"
  (`CodePane.tsx:263-286`) until a step is explicitly clicked. There is no test
  for clicking the action/event row.
- A second, smaller source gap: the location is only
  `step.source ?? step.callSite` (`App.tsx:515-523`). If a step has usable frame
  paths but neither field is populated, the UI does not try the frames. Some UI
  evidence can be in this state. The story poll can additionally clear a selected
  step if an in-flight poll returns a story without it (`App.tsx:294-304`).
- Recommended fix: one resolver over action/step (`action.sourceRefs`, then
  `step.source`, then `step.callSite`, then the first application frame).
  Selecting an action should auto-select its best-located step (or at least
  navigate to the action source), and the poll should not clear a selection
  owned by a newer click. Add tests for action-click navigation and
  frames-only steps. This is a code-level diagnosis; the exact click path should
  be confirmed once in the GUI.

### Agent

The native agent is a real local agent loop but a deliberately limited one.

- Five text-fenced tools: `read_file`, `list_files`, `search_project`,
  `write_file`, `run_command` (`crates/engine/src/agent.rs:482-523`). There is no
  targeted patch/edit tool; a write replaces the whole file.
- Ask/Plan/Build, per-call approval for writes and commands, remote-provider
  consent, durable sessions/messages, per-write file checkpoints and individual
  or session-wide restore. Plan mode produces conversational advice; there is no
  saved plan artifact or approval gate. Writes and commands always ask; there
  are no session "allow" scopes, command rules, deny lists or OS sandbox.
- Root `AGENTS.md` is loaded as guidance (`agent.rs:879-948`); there are no
  nested instructions, skills, auto-memory, session search or compaction UX.
  Token usage is not displayed and history is trimmed silently to the profile
  budget in `agent_provider_messages` (`agent.rs:833-876`).
- The composer is a plain textarea (`AgentPanel.tsx:1268-1366`). No @ files,
  symbols, selections, Story steps, diagnostics, images or URLs can be attached
  as explicit context. The agent can only discover context through its tools.
- The provider layer is portable: OpenAI-compatible (including local endpoints),
  Anthropic and Gemini, with keychain keys and local models. However tool calls
  are provider-neutral text, at most one per reply. Native tool-calling APIs,
  parallel tool calls and external-agent/ACP integration are not used.
- Not present: MCP, skills, hooks, subagents, worktrees, agent web/browser tools,
  voice input, conversation rewind/branching. The previous design decision
  record deliberately excluded A0 Lite/ACP, MCP and REA for this branch
  (`docs/research/2026-12-20-agent-integration-decisions.md`); these are future
  phases, not regressions.

### Preview, terminal, search, persistence, tests

- Preview is embedded in the rail with reload / open-external, recorder status,
  sandboxing and loopback behavior; its toolbar and states are tested. It has no
  larger/resizable mode and is effectively off-screen in the packed workspace
  until the rail is scrolled.
- The PTY terminal is a single drawer inside the Editor tab, with a close
  control; no tabs, split, search, link handling, profiles or shell integration.
  The separate Preview/Terminal tab runs commands for a session and is not an
  interactive agent-visible terminal.
- Search is strong: hybrid/literal/regex over UCM chunks with 27 evaluated
  cases, plus a keyboard search overlay. Project-wide replace is absent.
- Persistence covers backend run sessions, agent sessions/messages, index and
  evidence. The UI persists only theme and keymap. There is no restore of the
  last project, open tabs, layout, window geometry or unsent editor contents; the
  editor starts fresh on restart and asks before discarding unsaved tabs.
- Tests exist for the editor (21 EditorPane tests, 3 CodeEditor tests), Story step
  selection, agent approvals/checkpoints, preview states and command palette.
  There are no tests for pane size/collapse/maximize, preview size, the first-run
  empty state, action-click navigation or session restore.

## 2. Table stakes in current harnesses and editors

This is a summary of official documentation; links are in section 7.

| Area | What leading tools provide | Engine now |
|---|---|---|
| Focus/zen and panes | VS Code toggles UI elements, has Zen Mode, maximizes panels and editor groups, resizable editor groups, persisted layout. Helix has window splits; Neovim has sessions. | No pane controls; fixed grid. |
| Quick open and navigation | VS Code Quick Open, Go to Symbol, breadcrumbs and outline; Zed file/text finder, project search, go-to-symbol and outline panel. | Strong search overlay; UCM outline in Structure; no quick open/go-to-line/go-to-symbol in the editor. |
| Editing | VS Code multi-cursor, split editors, find/replace in file and across files, compare files. | Multi-cursor via CodeMirror basicSetup (undocumented/untested); in-file find/replace; no split, no project replace. |
| Language intelligence | Zed and Helix consume LSP diagnostics; OpenCode feeds LSP diagnostics into the agent; VS Code surfaces Problems and quick fixes. | Read-only LSP requests for definition/references/hover/etc.; explicitly no diagnostic stream, completion, formatting or code actions. |
| Persistence | VS Code Hot Exit and window restore; Neovim `:mksession`; JetBrains Local History tracks edits independently of Git. | Theme/keymap only in UI; no hot exit; backend sessions do persist. |
| Terminal | VS Code multiple tabs, split panes, profiles and shell integration; Codex's terminal output is readable by the agent. | One user PTY, not agent-readable; separate non-interactive command tab. |
| Git/diff | VS Code Source Control and compare; VS Code/Zed agent review with per-hunk keep/undo; Codex worktrees; Claude worktree sessions. | No Git UI at all. Agent diff appears only before/after a tool and plan changes; no changed-files review surface. |
| Approvals and isolation | VS Code permission levels, scoped/remembered approvals and terminal rules, plus an OS sandbox; Claude permission modes and Bash sandboxing; OpenCode ordered allow/ask/deny rules with saved approvals; Codex sandbox/approval presets. | Per-call Ask/Plan/Build approval with content diffs; no rules, saved approvals, permission profiles or sandbox. |
| Agent context | Zed @-mentions for files, directories, symbols, threads, skills, diagnostics, branch diffs and URLs, plus selection/image context; Claude memory/rules/skills; Codex AGENTS.md + memories + skills; Continue models/rules/MCP. | No explicit attachments; AGENTS.md only. |
| Extensibility | MCP in Claude, Codex, Zed, OpenCode, Cline, Goose, Continue; skills and rules in most; Goose recipes and Summon subagents. | No MCP, skills, hooks or plugin surface. |
| Parallelism | Claude subagents/worktrees; Zed parallel threads and worktree isolation; Codex worktrees; OpenCode subagents; Roo/Cline subtasks. | Single agent session, single project/session model, no worktrees. |
| Checkpoints and review | Claude rewind (code, conversation, summarization); Cline shadow-Git checkpoints after tool use; VS Code checkpoints/working set and hunk review; Zed hunk accept/reject. VS Code and Claude explicitly warn that checkpoints do not reverse terminal/network/external effects. | File-level per-change and session-wide restore; no hunk accept/reject, conversation rewind, or compaction/review UI. |
| Browser/web/voice | Cline browser tools; VS Code browser tools; Zed can attach URLs as context; VS Code Voice Mode and local dictation; Aider `/voice`. | Preview is human-only; no agent browser/web tools; no voice. |
| Provider portability | Engine compares well: OpenAI-compatible/local, Anthropic and Gemini. ACP/external agents are a further layer in Zed and Cline. | Good provider coverage, but text tool protocol limits native tool use. |
| Remote/cloud | GitHub Copilot coding agent runs in cloud sandboxes/GitHub Actions with concurrent agent sessions. | Local-first is the product boundary; do not chase this. |

## 3. Ranked missing work

### 3.1 Must-fix: reported by the user

| Rank | Item | Why it is blocking | Feasibility | Risk | Rough effort |
|---|---|---|---|---|---|
| 1 | Pane layout foundation: resizable panes, per-pane collapse, maximize/restore, editor zen, focus and accessible splitter controls, persisted geometry | Direct request; also required by the design spec. It is the prerequisite for a larger editor and preview. | High: React/CSS only; reuse existing panes. | Medium UX/regression risk; resolve `Space m` conflict, focus, narrow windows and axe tests. | 6–10 engineer-days |
| 2 | First-class larger, resizable Preview (move out of the narrow scrolling rail; split against Story; optional expand/maximize) | Preview is a core loop yet effectively below the fold at 1440–1600 px; at 300 px wide it is not usable for real apps. | High–medium: mostly layout; Tauri iframe security model unchanged. | Medium: do not hide Story/Code by default; preserve iframe focus/recorder behavior. | 3–6 days |
| 3 | Fix Story event/action → source navigation and step location fallback; auto-select a source when an action is selected | Core evidence-to-source promise fails with "No source selected" and no recovery hint. | High: resolver plus tests. | Low; poll races and missing locations need tests. | 1–2 days |
| 4 | Redesign no-project empty state | Current workspace looks active before a project exists; three panes show contradictory guidance ("Open a project" / "No source selected" / no session). | High: hide inactive chrome and center the project chooser with the welcome copy. | Low; avoid losing typed-path/manual controls. | 2–4 days |
| 5 | Regression tests for all of the above plus layout persistence | These are exactly the gaps the existing tests do not cover. | High. | Low. | 2–3 days |

### 3.2 Optional high-value additions, ranked

Effort is for this repository's Rust/React stack, not a generic IDE.

| Rank | Feature | Value to Engine | Feasibility | Risk | Effort |
|---|---|---|---|---|---|
| 1 | **Agent context attachments**: @file/@symbol/@selection, Story step and preview-evidence chips; show approximate context/token usage | Very high; the best harnesses' main quality lever and a natural use of UCM/Story. Explicit context improves answers and reduces tool wandering. | High–medium: Engine already has index, symbol and Story data; needs Rust context builder + chips + consent display. | Medium: accidental secret/context leakage, remote consent clarity, token bloat. | 5–8 days |
| 2 | **Post-write diff review** with changed-files pill and per-hunk Keep/Undo in addition to existing restore | High trust gap; approvals review intent, not a clean final changeset. | Medium: diffs already computed; hunk reverse application and concurrency guards are the work. | Medium–high: wrong reverse patch can destroy work; must refuse on drift, keep file-level guarantee. | 5–9 days |
| 3 | **Approval ergonomics**: allow-for-session, remembered command prefixes and an explicit deny/ask policy, still ask-first by default | High usability; every write/command prompts today. Best harnesses offer scoped, reviewable approvals. | High: policy evaluation in the existing approval path; no sandbox needed for this slice. | Medium security: saved rules must be inspectable/revocable; never let repo guidance change policy. | 4–6 days |
| 4 | **Quick Open** (Mod+P fuzzy path), go-to-line and go-to-symbol | High editor table stake; small and immediately useful with the existing file index/UCM. | High. | Low; index-not-ready states and keyboard focus. | 3–5 days |
| 5 | **LSP diagnostics / Problems list** in the editor | High for coding credibility; read-only diagnostics fits Engine's existing opt-in LSP approach. | Medium: add push/pull diagnostics to the allowlisted client, Tauri events, CodeMirror lint markers, Problems UI. | Medium: server lifecycle, version mismatch, noisy/stale diagnostics, performance. | 5–8 days |
| 6 | **Session restore**: last project, open tabs, layout, viewport, last selected agent session; clean buffers first | High everyday value; backend already persists sessions but opening the app starts empty. | High for clean state; medium for hot-exit drafts. | Low for clean restore; secret/oversized draft storage needs care. | 3–5 days |
| 7 | **Editor outline/breadcrumbs** using UCM symbols | Medium-high; closes a navigation gap without full LSP completion. | High: file outline data already exists. | Low; symbol ranges/staleness. | 3–5 days |
| 8 | **Read-only Story/preview evidence tools for the agent** (selected action, story steps, console/network, preview metadata; later browser control with explicit consent) | High and uniquely Engine; turns evidence into verified agent conclusions. | Medium: data mostly exists; safest first version is read-only. | Medium–high: data volume/PII, prompt injection from page content, loopback-only enforcement, consent. | 5–10 days |
| 9 | **Targeted edit/patch tool** in addition to whole-file write | High agent quality and cost; full-file rewrites are error-prone and token-hungry. | Medium: Rust patch application plus checkpoint integration. | Medium: no-replace, drift/conflict, line-ending handling. | 4–7 days |
| 10 | **Native tool calling** behind the existing broker, with the text protocol kept as fallback | Very high for reliability, latency, multi-tool use; the largest architectural parity gap. | Medium–low: provider-specific APIs; keep one tool contract. | High: provider differences, local models without tool support, regression risk. | 2–4 weeks |
| 11 | **MCP client + skills/rules** (read-only tools first; per-server and per-tool consent) | High ecosystem value, but only after context/review/approval basics. | Low–medium: needs tool broker, schema conversion, stdio/HTTP lifecycle, allowlists. | High: untrusted servers, prompt injection, tool-result context, secret handling. | 2–4 weeks |
| 12 | **Terminal upgrades**: tabs, split, search, links, profiles; optionally expose terminal output to the agent | Medium-high; current single drawer is usable but thin; Codex reads terminal output. | Medium: portable-pty already works; multi-PTY lifecycle and UI. | Low–medium: kill cleanup, resource limits, cross-tab state. | 5–8 days |
| 13 | **Read-only Git status/branch/diff** for project and agent changes (not a full Git client) | Medium-high for coders; today no Git awareness at all. | Medium: invoke `git` without a shell, parse porcelain/diff; decide how it interacts with Engine's project path guards. | Medium: repositories/worktrees/submodules and destructive commands; approvals must remain independent. | 5–8 days |
| 14 | **Project-wide replace** (with hash guards and automatic checkpoints) | Medium; search is strong but recovery/replace matters in an editor. | Medium: reuses search results and safe file writes. | Medium: bulk destructive edit, unsaved buffers, index mismatch. | 3–5 days |
| 15 | **Plan artifacts** in Plan mode (saved, edited, explicitly approved; approval invalidates on edit) | Medium-high harness parity; today Plan is only prose. | High: session/store already supports messages and checkpoints. | Low–medium: plan file location and permission rules. | 3–5 days |
| 16 | **Editor split view, settings and project replace** (editor settings UI for wrapping, tab size, font, autosave; keymap coverage for new commands) | Medium for this product; expected by editor-native users. | Medium–high; CodeMirror supports the primitives but state/sync/UX add up. | Low–medium. | 1–2 weeks |
| 17 | **Subagents and worktrees** | High long-term, low near-term fit: Engine assumes one open project and one active run session, and has no Git UI. Subagent write isolation would require a multi-session model. | Low: large concurrency, approvals, checkpoint and merge work. Start with read-only subagents only. | High. | 3–6+ weeks |
| 18 | **OS-level sandboxing** for agent commands | High safety ceiling, separate from approvals; approvals are not a boundary. Platform work is significant. | Low: macOS/Linux/Windows differ; Engine already handles safe project paths but arbitrary shell is host-authority. | High: false sense of security, platform regressions. | 2–6 weeks |
| 19 | **Voice** | Low-medium for a local coding workspace; dictation of the composer is more valuable than full voice mode. | Medium using OS/web speech APIs; privacy and model-quality questions. | Medium (microphone, off-device audio, consent). | 5–10 days for dictation; more for a voice loop |
| 20 | **ACP/external agent bridge and cloud agents** | Strategic but contrary to current local-first, native-agent decision; GitHub Copilot's cloud agent is a different product model. | Low near term; ACP protocol + agent lifecycle + UI. | High scope/complexity. | 4+ weeks |

## 4. Recommended scope

### One branch increment (the user's reported issues, plus small safe parity)

Scope this branch to the shell, the reported navigation/empty-state bugs, and one
or two small safe parity wins:

1. Pane layout: resize, collapse, maximize/restore, editor zen and accessible
   keyboard splitters; persist sizes and collapsed state. Resolve the existing
   `Space m` conflict before adding commands and expose new commands in the
   palette/keymap.
2. Promote Preview out of the rail into a resizable primary pane, with a
   "maximize preview" action; keep Story visible by default and make both
   collapsible. Verify recorder-injection and iframe focus behavior is unchanged.
3. Fix action/step Story navigation and the frames fallback; add the GUI
   regression tests.
4. Replace the no-project workspace with a single centered welcome/project
   chooser; show Session/Run plan/Preview/Story/Code only when meaningful.
5. Quick Open (Mod+P), go-to-line and go-to-symbol. This is cheap, uses existing
   index data, and substantially changes the "code editor" first impression.
6. If capacity remains after 1–5, add clean session restore (project/tabs/layout)
   and new tests.

Do **not** put LSP diagnostics, hunk review, agent context attachment, native
tool calling, MCP or subagents in this same increment. The first five items are
a coherent UX branch with low architectural risk. Everything below is a
following phase.

### Following phases

- **Next: agent quality and trust.** Context attachments, post-write hunk review,
  session-scoped/prefix approval policies, targeted patch tool, then LSP
  diagnostics and editor outline. These make the native agent feel like a peer
  agent without changing its authority model.
- **Then: agent runtime and evidence.** Native tool calling behind the broker
  (fallback retained), read-only Story/preview tools, MCP client and skills/rules.
  This is where Engine can beat generic harnesses: an agent that can inspect the
  live evidence and cite it, rather than just read files.
- **Then: workspace breadth.** Terminal tabs/search, read-only Git status/diff,
  project replace, split editor and editor settings, plan artifacts, basic
  session/hot-exit restore.
- **Defer:** worktrees/subagents, OS sandbox, voice, external ACP agents, cloud
  execution. Each is a product-sized feature, not a checkbox. In particular, do
  not add worktrees until Engine has a Git story and multi-session model; do not
  call approval prompts "sandboxing" without an OS boundary.

## 5. Design notes for the immediate increment

- **Layout model.** Give each pane explicit state (size, collapsed/maximized,
  focus) rather than scattering booleans. Use CSS grid variables/fr tracks with
  pointer and keyboard splitters, minimum widths, and a collapsed rail/header.
  Persist layout separately from content. Keep a single "maximized pane" at a
  time. Add ARIA splitter semantics, focus restoration and axe coverage. Editor
  zen should hide the Explorer/tab chrome and terminal drawer inside the Code
  workspace; maximizing the Code pane then provides the full-window mode.
- **Preview placement.** Recommended default: a center column with Preview above
  Story and a horizontal splitter; Local Control remains a collapsible left rail;
  Source & Editing remains right. This preserves the "use the app, read the
  Story, inspect the source" loop while making Preview usable. Validate with
  real use; a detached Tauri window is not needed for this increment and adds
  security/state complexity.
- **Story navigation.** Implement a pure location resolver and tests before
  touching polling. Auto-selecting the first located step when an action is
  chosen aligns the Action list with the expected behavior. If an action has only
  `sourceRefs`, open the file at the referenced line; use the UCM node when
  available. Do not show "No source selected" when the selected evidence has a
  source path anywhere; show an honest "No source location for this step" when
  none exists.
- **Empty state.** Reuse the Story welcome copy, but put it at the workspace
  level before a project exists. Hide or disable Run plan, Session, Preview,
  Story and Code until project open. Keep Open project and typed path; disabled
  manual fields need a reason. After open, show the existing no-actions guidance
  plus a path to Quick Open/Structure. This removes contradictory copy and the
  premature "No source selected".
- **Session restore.** Restore only clean, verifiable state at first: last
  project, open tabs reloaded from disk with current hashes, layout and agent
  session. Do not persist unsaved content until drafts have a clear privacy,
  conflict and shutdown design.
- **Tests.** Add App-level tests for action-click navigation, no-project
  view, pane collapse/maximize/persistence, preview size/expand and keyboard
  splitters. The existing Story test is step-only (`App.test.tsx:640-676`); keep
  it and extend it. The 21 EditorPane tests currently test files and forms, not
  layout.

## 6. Strengths to preserve

- Evidence-first identity: Story, source resolution, preview proxy, run plans,
  UCM and search are genuinely differentiating; do not turn Engine into a
  generic IDE clone.
- Provider portability and local-only execution. Keep the OpenAI-compatible,
  Anthropic, Gemini and local-model paths; do not couple the agent to one
  vendor's remote agent.
- The approval-before-write model, durable agent sessions/messages and file
  checkpoints. Extend them; don't replace them with an opaque tool loop.
- Safety work already done on project-relative paths, hash-guarded saves,
  symlink/traversal checks, bounded files and no-shell command arguments. New
  agent tools should reuse those guards.
- The deliberate decision not to bundle ACP/MCP/REA in this branch remains
  defensible. Add those after context/review/approval is solid and as explicit
  future phases, not as an accidental incomplete surface.

## 7. Official sources consulted (access date 2026-12-20)

**Editors**

- VS Code Custom Layout (Zen Mode, hide/resize panes, maximize panel, editor
  groups, split editors, persisted layout):
  https://code.visualstudio.com/docs/configure/custom-layout
- VS Code Code Navigation (Quick Open, breadcrumbs, go to symbol, diagnostics,
  references): https://code.visualstudio.com/docs/editing/editingevolved
- VS Code Basic Editing (multi-cursor, find/replace, Hot Exit, search across
  files and replace, compare files):
  https://code.visualstudio.com/docs/editing/codebasics
- VS Code approvals and permissions (session scopes, terminal rules, sandbox):
  https://code.visualstudio.com/docs/agents/run/approvals
- VS Code review and revert agent changes (hunk review, multi-diff, checkpoints):
  https://code.visualstudio.com/docs/agents/run/review-code-edits
- VS Code browser tools:
  https://code.visualstudio.com/docs/agents/run/browser-tools
- VS Code voice support and local dictation:
  https://code.visualstudio.com/docs/configure/accessibility/voice
- Zed Agent Panel (@ context, selection/images, checkpoints, parallel threads,
  worktrees, per-hunk review, terminal threads, tool permissions, MCP):
  https://zed.dev/docs/ai/agent-panel
- Zed Finding & Navigating (file/text finder, project search, symbols,
  outline): https://zed.dev/docs/finding-navigating
- Zed Diagnostics (LSP diagnostics, quick fixes):
  https://zed.dev/docs/diagnostics
- Helix documentation (multiple selections, splits, LSP, pickers):
  https://docs.helix-editor.com/master/print.html
- Neovim sessions (`:mksession`):
  https://neovim.io/doc/user/starting.html
- JetBrains Local History:
  https://www.jetbrains.com/help/pycharm/local-history.html

**Agent harnesses**

- Claude Code checkpointing (rewind code/conversation, summarize):
  https://code.claude.com/docs/en/checkpointing
- Claude Code sandboxing (not a security boundary; files/network limits):
  https://code.claude.com/docs/en/sandboxing
- Claude Code memory (CLAUDE.md/AGENTS.md, rules, auto memory):
  https://code.claude.com/docs/en/memory
- Claude Code subagents:
  https://code.claude.com/docs/en/sub-agents
- Claude Code worktrees:
  https://code.claude.com/docs/en/worktrees
- Codex worktrees:
  https://learn.chatgpt.com/docs/environments/git-worktrees?surface=app
- Codex integrated terminal (agent can read terminal output):
  https://learn.chatgpt.com/docs/integrated-terminal
- Codex customization (AGENTS.md, memories, skills, MCP, subagents):
  https://learn.chatgpt.com/docs/customization/overview
- Cline overview (browser tools, approvals):
  https://docs.cline.bot/cline-overview
- Cline checkpoints (shadow-Git snapshots after tool use):
  https://docs.cline.bot/core-workflows/checkpoints
- Roo Code `new_task` subtasks:
  https://docs.roocode.com/advanced-usage/available-tools/new-task
- goose extensions and Summon (MCP extensions, recipes, subagent delegation):
  https://goose-docs.ai/docs/getting-started/using-extensions and
  https://goose-docs.ai/docs/mcp/summon-mcp/
- Continue config (agents = models + rules + tools/MCP; context providers):
  https://docs.continue.dev/reference
- Aider voice-to-code: https://aider.chat/docs/usage/voice.html
- OpenCode agents/subagents, permissions and LSP diagnostics:
  https://opencode.ai/docs/agents/ ,
  https://opencode.ai/docs/permissions/ and
  https://opencode.ai/docs/lsp/
- GitHub Copilot on GitHub.com and Mobile (cloud/agent execution contrast):
  https://docs.github.com/en/copilot/concepts/copilot-surfaces/copilot-on-github

**Engine records used**

- `README.md` (post-0.1 workspace status, limitations, test coverage).
- `ui/README.md` (UI runtime contract and MCP/ACP scope).
- `docs/superpowers/specs/2026-12-19-universal-engine-design.md` (workspace
  layout and keybindings promised in sections around lines 194–265).
- `docs/research/2026-12-20-agent-integration-decisions.md` (ACP/MCP/A0 scope
  decisions) and `docs/research/2026-12-20-agent-harness-research.md` (prior
  harness comparison).
- Packaged screenshots `engine-0.1-final-packaged-first-run.png`,
  `engine-0.1-final-packaged-agent-approval.png` and
  `engine-0.1-final-packaged-find-light.png` under `docs/release/screenshots/`.

## 8. Method limits

- The GUI was not launched, so the Story click diagnosis and layout observations
  are based on source inspection, tests and committed screenshots. Confirm the
  action-vs-step click path once in a running window.
- No real-model agent evaluation was run; the five-tool protocol, context and
  approval behavior are as read from code and tests. The missing native
  tool-calling ability is clear; how much it hurts depends on the model and
  provider.
- Effort estimates are rough engineer-days for the current stack and should be
  refined against the next plan. "High risk" means user-visible correctness or
  security work, not just code volume.
- Vendor docs are current as of the access date; feature names and availability
  can change, and some are previews/rollouts.
- An unrelated untracked `opencollection-schema-0.16.1.tgz` appeared in the
  worktree root at 18:07 during this session. I did not create or remove it; no
  Engine source or documentation was edited by this research.
