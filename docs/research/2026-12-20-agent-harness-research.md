# Agent harness research

Research memo for the post-0.1 editor/agent goal, 2026-12-20. "Observed" is
based on current vendor documentation; "Recommendation" is an assessment for
Engine. Cursor is documented below under its current product name, Grok Build,
because the desktop app was renamed on 2026-11-30.

## Observed

Coding agents now share a shape: permission-shaped modes, a reviewable plan,
reversible edits, and rules/skills/MCP. They differ on trust boundaries,
execution location, and undo reach.

| Harness | Modes and context | Tools, terminal, approvals | Changes, recovery, parallelism | Reuse and memory |
|---|---|---|---|---|
| **Cursor → Grok Build** | Agent, Ask, Plan, Debug; Plan gates edits; local Instant Grep index, explicitly no stored embeddings.[2][3] | Local shell, browser, MCP; Run Modes: Auto-review (sandbox plus backend classifier), Allowlist, Run Everything.[4][5] | File checkpoints restore files only; background and cloud subagents.[5][6] | Rules and AGENTS.md, SKILL.md, MCP; transcript search.[5][7][8][9] |
| **Lovable** | Chat, Plan, Build; plan approved before Build; conversation carries across modes.[10][11] | Hosted project plus code editor; no user terminal is documented — the agent runs scripts in an isolated Linux environment — plus browser/frontend/edge checks; local MCP in desktop with approval cards.[13][16][17][58] | Every change is a version; full-project revert restores code only; read-only background subagents.[12][14] | Instructions, memory, skills, AGENTS.md; hosted MCP connectors.[15][16][54] |
| **Hermes Agent** | Plan via `/plan`; otherwise direct execution; toolsets gate capability.[18][23] | Local/container/SSH shell, browser, code execution; approvals smart (auxiliary model), manual, or off; fail-closed; hardline blocklist.[18][19] | Opt-in shadow-Git checkpoints; rollback preserves hand edits; up to 10 background subagents, cron.[21][22] | Bounded MEMORY.md/USER.md plus SQLite FTS5 sessions; SKILL.md, MCP, ACP/TUI/desktop.[18][20][23] |
| **Claude Code** | Manual, Accept edits, Plan, Auto (plus dontAsk/bypass); Plan is read-only.[24] | Shell and tools; allow/ask/deny rules with OS sandbox; hooks; background commands.[24] | File checkpoints with rewind code/conversation/summarize; Bash-only files and subagent edits escape checkpoints; subagent worktrees.[25][26] | CLAUDE.md/AGENTS.md plus glob rules, auto memory, skills, MCP.[24][25][26][27] |
| **OpenAI Codex** | Plan and Goal/Persistent mode; AGENTS.md; workspace tools.[28][32] | Integrated terminal, OS sandbox, approval policy; desktop defaults to Auto-review (separate AI reviewer); permission profiles.[29][30][32][33] | Review pane stages/reverts per hunk and includes non-agent changes; managed worktrees; parallel threads.[29][31] | Memories, skills, MCP, subagents; archived/resumable sessions.[32] |
| **OpenCode** | Build and Plan primary agents, plus subagents; subagents always run in background.[34] | Shell runs with host authority; ordered allow/ask/deny; default allows broad access and asks only for `.env` reads; durable approvals.[35] | Snapshots implement /undo and /redo; Git-limited; do not capture processes or databases.[36] | AGENTS.md, skills, MCP.[37][38][55] |
| **Cline** | Plan and Act; Plan cannot edit or run commands.[39] | Local terminal; per-tool Auto Approve and YOLO; approving a subagent grants all its actions; subagents get no MCP tools.[40][42] | Shadow-Git checkpoint after each tool call; compare/restore per point.[41] | No codebase indexing; reads on demand; Memory Bank markdown; rules/skills/MCP.[42][43][44][56][57] |
| **Aider** | Code, Ask, Architect, Help; architect uses planner and editor models; repo map is a graph-ranked symbol summary.[45][47] | SEARCH/REPLACE-style edits, `/run`, `/test`, `/lint`; user adds files explicitly; no approval layer documented.[47] | Auto-commits each edit to real Git; `/undo` and `/diff`; single-agent; docs surface no subagent/MCP manager.[46] | Git history is the memory; no agent memory or skills documented.[45][46] |
| **Antigravity (Google)** | CLI modes: Plan, default, accept-edits, auto; artifact-first plans, diffs, browser recordings, interactive HTML.[48][50] | In-app browser and browser subagent; terminal sandbox; Deny > Ask > Allow; auto evaluates safe commands.[49][51] | Implementation-plan approval with Proceed; per-file/hunk review; background subagents and swarms on isolated worktrees.[48][49][51] | Rules, skills, MCP; App, CLI, IDE, SDK, cloud agents.[49] |

GitHub Copilot is the managed-cloud pole: IDE agent mode approves commands by
default, while cloud agents run in hosted sandboxes with network allowlists.[52][53]

Plan is now a permission boundary: Lovable's Plan never changes code, Claude's
Plan is read-only, Grok Build builds only after plan approval, and Antigravity
waits for review.[11][24][2][51] Approvals are splitting into deterministic
policy and optional model review; vendors warn that reviewers are fallible and
not boundaries.[4][19][30][35][51] Context is search-first rather than
vector-first: Grok Build stores no embeddings, Cline advertises no indexing, and
Aider uses a graph-ranked symbol map.[3][43][47] Undo stops at the filesystem,
and parallel writers are being pushed into worktrees.[13][25][31][36] The
dominant layout is an agent panel beside code, with a diff/review pane and
terminal drawer.[49][32][5]

## Recommendation for Engine

Engine should compete on evidence-first local execution, not another chat panel.
Its existing UCM, preview proxy, Story, explanation and provider adapters are
stronger raw material than a generic agent loop. Turn them into one closed
loop: edit, run, observe, verify, and attach proof.

**Prioritized features.** P0: a real editor, integrated terminal and agent
panel; Ask/Plan/Build; a tool broker with approvals; checkpoints and diff
review; UCM-backed context with citations; Story and preview exposed to the
agent as read-only evidence tools. P1: plan artifacts, AGENTS.md rules, SKILL.md
skills, session history/FTS, memory, MCP, background tasks, reusable
test/lint actions. P2: subagents in worktrees, scheduled automation, team
policy, ACP/remote clients, and a local-provider-only profile.

**Architecture.** Run the agent in a dedicated Rust host as a Tauri sidecar. It
owns sessions, model adapters, tools, approvals, PTYs, checkpoints, MCP, and an
append-only event log; React sends intents and renders projections. Use an
authenticated Unix socket or named pipe, never a listening TCP port. This
isolates crashes, survives webview reloads, and gives tests, CLI and ACP one
authority boundary.

Model `Session → Turn → Step → ToolCall/Approval → ChangeSet/Artifact`. Store
structured records in SQLite (WAL, FTS5) and large patches, screenshots and
terminal logs in a content-addressed blob store. Record actor, mode, policy
decision and checkpoint ID on every mutation so audit and replay are queries.

Route every capability through one broker: read/search, edit/patch, shell/PTY,
preview/Story and MCP. Use `deny > ask > allow` with managed > project > user
precedence. Approval cards show argv, working directory, environment changes,
network destinations and sandbox status; timeouts deny. Repo rules, MCP
descriptions, web content and model output never change policy. Presets: Ask
(read-only), Plan (read-only except plan files), Build (workspace edits under
checkpoint; shell, network and MCP ask), Debug (Build plus preview/Story).

Snapshot before every mutating tool into a shadow Git store, and keep an
agent-write ledger so default restore never silently overwrites user edits;
offer an explicit discard-all. Aggregate subagent edits into turn diffs, with
file/hunk accept or revert. UCM and tree-sitter should return ranked spans with
path, symbol, line range and provenance; the agent still verifies with grep/read.
Keep the index local and secret-excluding. Make the existing explanation
capability a tool that cites spans or Story events, and require attached tests
or runtime evidence for "done" — or flag verification as skipped.

Expand the read-only view into a real editor (CodeMirror 6 or Monaco) with tabs,
search and diff. Add a terminal drawer with separate user and agent PTY tabs, an
agent panel with mode/model/context/plan/timeline, and an Evidence panel fed by
preview and Story. The agent may drive the preview only with explicit consent
and should return a bundle: screenshot, console, network, repro steps, command
results. Follow AGENTS.md, SKILL.md and MCP rather than inventing formats.
Read-only explorer and verifier subagents come before writers; writers run only
in worktrees, with child approvals routed to the parent and no blanket spawn
approval.

## Roadmap

| Phase | Deliverables | Testable exit criteria |
|---|---|---|
| 0. Foundation (2 weeks) | Rust host, event log, provider streaming, Ask mode, UCM context, citations | Deterministic replay passes; 20-question eval cites real file/line ranges; zero write tools are registered. |
| 1. Editor + Plan (3 weeks) | Editable editor/search, plan artifact, plan approval, AGENTS.md rules | Ask cannot mutate; Plan writes only plan files; editing an approved plan invalidates approval; save, dirty state and rule provenance are visible. |
| 2. Build + terminal + trust (4 weeks) | Tool broker, PTY terminal, approvals, checkpoints, diff review, audit | Scripted multi-file repair completes; one shell command is denied; restore keeps unrelated user edits; crash/restart preserves the log; `.env` and symlink reads are denied. |
| 3. Context + extensions (3 weeks) | Hybrid UCM retrieval, skills, MCP allowlists, session history, memory, background tasks | MCP allow/deny tests pass; skill bodies load only when invoked; session search finds old runs; a background run survives window close and can be cancelled. |
| 4. Evidence + subagents (4 weeks) | Preview/Story tools, evidence bundles, read-only subagents, worktree writers, verification gate | Seeded UI bug produces screenshot, console and network evidence; fix and verifier pass; two writers merge or are rejected in isolation; prompt-injection fixtures cannot change policy. |

## Security and privacy tradeoffs

Default to friction on shell, network and outside-workspace access; workspace
edits can be auto-applied only because they are checkpointed. Auto-review
reduces prompts but adds a cloud dependency and can approve the wrong action;
make it opt-in and never call it a boundary. Local-first is local execution,
not local inference: show per-workspace dataflow, keep keys in the OS keychain,
redact logs/evidence, and offer a local-provider-only profile. A terminal has
the user's authority; OS sandboxing, narrow deny rules, fail-closed approvals and
process-tree kills matter more than command-string heuristics. Checkpoints are
not transactions: label database, network, process and out-of-workspace effects
that cannot be restored. Treat repo files, web pages, preview DOM, MCP
descriptions and skills as untrusted input; show provenance, require explicit
installation, and route subagent approvals to the user.

## Engine-tailored decisions

- **Adapter to Engine's current state:** Engine already runs an authoritative
  Rust core inside the Tauri process. For the first cut, implement the agent host
  in `engine` (same authority boundary, no second process), with an append-only
  event model and a tool broker designed so it can move to a dedicated sidecar
  later. Do not start with a separate sidecar unless a concrete crash-isolation
  or CLI requirement forces it.
- **Native agent first:** the native tool broker + approvals + checkpoints is the
  default. A0 Lite via ACP is an optional backend; see the companion
  [Agent Zero Lite and REA memo](2026-12-20-agent-zero-lite-and-rea.md).
- **Use the existing editor implementation:** CodeMirror 6, file tree, open-file
  tabs, hash-guarded saves and the Editor tab are already implemented
  (`13161f6` backend, `684aa37` UI). Next: new/rename/delete and search inside
  the editor, then the terminal and agent panels.

## Sources

1. [Cursor is now Grok Build](https://grok.com/news/cursor-is-now-grok-build)
2. [Agent mode — Grok Build](https://docs.grok.com/build/agents-window/help/ai-features/agent.md)
3. [Search — Grok Build](https://docs.grok.com/build/agents-window/agent/tools/search.md)
4. [Run modes — Grok Build](https://docs.grok.com/build/agents-window/agent/security/run-modes.md)
5. [Grok Build agent](https://docs.grok.com/build/agents-window/agent/overview.md)
6. [Agents Window subagents](https://docs.grok.com/build/agents-window/subagents.md)
7. [Rules — Grok Build](https://docs.grok.com/build/agents-window/rules.md)
8. [Agent skills — Grok Build](https://docs.grok.com/build/agents-window/skills.md)
9. [MCP — Grok Build](https://docs.grok.com/build/agents-window/mcp.md)
10. [Implement changes in Build mode — Lovable](https://docs.lovable.dev/features/agent-mode.md)
11. [Plan a change in Plan mode — Lovable](https://docs.lovable.dev/features/plan-mode.md)
12. [Version history — Lovable](https://docs.lovable.dev/features/projects/history.md)
13. [Test and verify your app — Lovable](https://docs.lovable.dev/features/testing.md)
14. [Subagents — Lovable](https://docs.lovable.dev/features/subagents.md)
15. [Memory — Lovable](https://docs.lovable.dev/features/memory.md)
16. [Lovable desktop app](https://docs.lovable.dev/integrations/desktop-app.md)
17. [Generate files and analyze data — Lovable](https://docs.lovable.dev/features/generate-files.md)
18. [Features Overview — Hermes Agent](https://hermesagent.com/docs/user-guide/features/overview)
19. [Security — Hermes Agent](https://hermesagent.com/docs/user-guide/security)
20. [Persistent Memory — Hermes Agent](https://hermesagent.com/docs/user-guide/features/memory)
21. [Subagent Delegation — Hermes Agent](https://hermesagent.com/docs/user-guide/features/delegation)
22. [Checkpoints and /rollback — Hermes Agent](https://hermesagent.com/docs/user-guide/checkpoints-and-rollback)
23. [Skills System — Hermes Agent](https://hermesagent.com/docs/user-guide/features/skills)
24. [Configure permissions — Claude Code](https://code.claude.com/docs/en/permissions.md)
25. [Checkpointing — Claude Code](https://code.claude.com/docs/en/checkpointing.md)
26. [Create custom subagents — Claude Code](https://code.claude.com/docs/en/sub-agents.md)
27. [How Claude remembers your project](https://code.claude.com/docs/en/memory.md)
28. [Developer commands — Codex](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli)
29. [Code review — Codex](https://learn.chatgpt.com/docs/code-review.md?surface=app)
30. [Auto-review — Codex](https://learn.chatgpt.com/docs/sandboxing/auto-review.md)
31. [Worktrees — Codex](https://learn.chatgpt.com/docs/environments/git-worktrees.md)
32. [Customization — Codex](https://learn.chatgpt.com/docs/customization/overview.md)
33. [Integrated terminal — Codex](https://learn.chatgpt.com/docs/integrated-terminal.md)
34. [Agents — OpenCode](https://opencode.ai/docs/agents/)
35. [Permissions — OpenCode](https://opencode.ai/docs/permissions/)
36. [Snapshots — OpenCode](https://opencode.ai/docs/snapshots/)
37. [Instructions — OpenCode](https://opencode.ai/docs/instructions/)
38. [MCP servers — OpenCode](https://opencode.ai/docs/mcp-servers/)
39. [Plan & Act Mode — Cline](https://docs.cline.bot/core-workflows/plan-and-act)
40. [Auto Approve & YOLO Mode — Cline](https://docs.cline.bot/features/auto-approve)
41. [Checkpoints — Cline](https://docs.cline.bot/core-workflows/checkpoints)
42. [Subagents — Cline](https://docs.cline.bot/features/subagents)
43. [Cline Enterprise](https://docs.cline.bot/enterprise-solutions/overview)
44. [Memory Bank — Cline](https://docs.cline.bot/best-practices/memory-bank)
45. [Chat modes — Aider](https://aider.chat/docs/usage/modes.html)
46. [Git integration — Aider](https://aider.chat/docs/git.html)
47. [Repository map — Aider](https://aider.chat/docs/repomap.html)
48. [Artifacts — Antigravity](https://antigravity.google/docs/artifacts/)
49. [Choose your Antigravity](https://antigravity.google/docs/overview/)
50. [Choose an execution mode — Antigravity CLI](https://antigravity.google/docs/cli/modes/)
51. [Verification and guardrails — Antigravity](https://antigravity.google/docs/learn/verification-and-guardrails/)
52. [Using agent mode in your IDE — GitHub Copilot](https://docs.github.com/en/copilot/how-tos/copilot-in-your-ide/use-copilot-agents/use-agent-mode)
53. [About cloud sandboxes for GitHub Copilot](https://docs.github.com/en/copilot/concepts/security-governance-and-network-settings/about-cloud-sandboxes)
54. [Define reusable instructions with skills — Lovable](https://docs.lovable.dev/features/skills.md)
55. [Skills — OpenCode](https://opencode.ai/docs/skills/)
56. [Skills — Cline](https://docs.cline.dev/customization/skills)
57. [MCP — Cline](https://docs.cline.bot/mcp/mcp-overview)
58. [View and edit your project's code — Lovable](https://docs.lovable.dev/features/code-mode.md)
