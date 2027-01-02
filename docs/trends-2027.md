# Agent harness trends and model landscape (January 2027)

Research snapshot taken on 2027-01-02 from GitHub repository search, project
READMEs and Hugging Face trending/search APIs. It records what other agent
harnesses ship, what Elucid already had before v0.11.0, what was added in
v0.11.0 and what remains on the roadmap.

## Harnesses reviewed

| Project | What stood out | Elucid before v0.11.0 | v0.11.0 |
| --- | --- | --- | --- |
| **jcode** | Parallel agents share one daemon; when one edits a file another read, the other is notified; agents can DM each other. | Isolated Git worktrees per parallel session, but no in-session subagents. | `run_subagents`: up to 3 read-only subagents in parallel with fresh context. |
| **ECC** | "Optimize the context window, persist everything else": plan → test → implement → fresh-context review → verify → remember; 72 agents and 330 skills. | Skills, memory, context budgets, review by starting another session. | Fresh-context parallel review through `run_subagents`. |
| **Omnigent / Lody / dsh-Go** | Meta-harness over Claude Code, Codex, Cursor, OpenCode, Pi and ACP agents; switch agents mid-chat; `@Role` fan-out in Git worktrees; usable from terminal, browser and phone. | Native agent only; phone control through 10 chat platforms; worktree isolation for parallel sessions. | Subagents + scheduled read-only agent tasks delivered to chat. External ACP agents remain roadmap. |
| **Agent Client Protocol (ACP) & agentclientprotocol/registry** | One JSON-RPC protocol connects editors, GUIs and harnesses to any agent (`claude-code-acp`, `codex-acp`, etc.). Microsoft's Agent Host Protocol adds synchronized multi-client session state. | No ACP client or server. | Roadmap: ACP client as a meta-harness tool/provider and exposing Elucid as an ACP agent. |
| **herdr** | Detachable background runtime for agent terminals, multi-machine reconnects, agents can spawn panes and prompt each other. | Single-instance daemon for terminal/run sessions, SSH remote hosts, desktop app must stay open for gateway/schedulers. | Scheduled tasks run while Elucid is open; fully detachable/headless scheduler remains roadmap. |
| **Emdash** | Parallel agents in separate Git worktrees; tickets from Linear/GitHub/Jira fed to agents; diff/PR/CI review in app. | Parallel sessions already get Git worktree copies, reserved ports and apply-workspace flow. | — |
| **NanoClaw / OpenClaw** | Always-on assistant; scheduled tasks, container isolation per agent, many chat channels. | 10 chat platforms + voice schedules/reminders; no scheduled *agent* prompts. | Persistent scheduled agent tasks with desktop notification, saved session history and phone delivery. |
| **Qwen Code / Claude Code / Codex / OpenCode** | Subagents for parallel research, structured user questions (`AskUserQuestion` / `request_user_input`), MCP tools, skills, `/rewind`, model switching. | Native tool loop with approvals, MCP (stdio + Streamable HTTP), skills, memory, sessions, permission modes, plan/ask/build. | Read-only parallel subagents. Structured `ask_user` questions and rewind remain roadmap. |
| **herdr / dsh-Go / ECC plugin ecosystems** | Plugin markets, MCP config import from Claude Code/Codex, skills managers. | MCP server dialog with approval per server/tool; skill import/export. | Roadmap: one-click MCP/skill config import. |

## Local model landscape

Hugging Face trending and search on 2027-01-02 showed these newest uncensored or
agent-oriented releases:

- **Qwen4 35B-A3B Uncensored** (AtomicChat, Apache-2.0): already in Elucid's catalog.
- **Muse-Glimmer 1.5 30B Uncensored** (AtomicChat, Apache-2.0): already in the catalog.
- **Qwen3.8 27B** and **DeepSeek-V4-Pro Qwen3.5 9B/4B** uncensored quants: already in the catalog.
- **MiniCPM-o 5.5 Uncensored** (AtomicChat): already Elucid's local omni voice/vision/TTS model.
- **NVIDIA Nemotron Labs Dory 2.0 4B** (OpenMDW-1.1) — a looped-transformer 4B
  model with strong coding/reasoning benchmarks. Its abliterated GGUF by
  `javiermtinez` is 2.7–4.4 GB in Q4_K_M–Q8_0 and was **added in v0.11.0** as
  *NVIDIA Dory 2.0 4B Uncensored* (needs a recent llama.cpp with Dory 2.0
  support, so it is listed as an alternative after the safe fallback entry).
- **DeepSeek-V4.1-Flash-1214 Uncensored** (121B-class, multiple 50–200 GB shards,
  >500 GB total): too large for a desktop picker; skipped.
- **GLM-5.4 Uncensored**, **Hy4.1-flash Uncensored**, **NemoChonk-Nano 95B-A7B**:
  server/workstation class (40 GB+ even at low quants); skipped.
- **Ajax-9B** (Qwen3.5 9B fine-tune, Apache-2.0): aimed at the Odysseus harness,
  requires a separate LoRA adapter and its own router/tool format; skipped for
  Elucid's native engine-tool protocol.

### Multimodal local models

The bigger gap was not another text model but vision. Every catalog family
already published an `mmproj` projector on Hugging Face, yet Elucid only passed
the text weights to llama-server. v0.11.0 pins each projector (file, size,
SHA-256), downloads/verifies it together with the quant, passes `--mmproj` to
llama-server and shows a **Vision** badge and projector size in the UI. That
turns the same local uncensored models into screenshot/photo-capable vision
models for the Agent panel, Voice Code and the phone gateway.

## Gaps still worth building

1. **ACP/meta-harness support** — run external Claude Code, Codex, Gemini,
   OpenCode or Pi agents inside Elucid, and expose Elucid as an ACP agent to
   editors/meta-harnesses (the largest ecosystem gap).
2. **Structured user questions** — an `ask_user` tool with choices and free
   text, mirroring Codex `request_user_input` and Claude Code
   `AskUserQuestion` (approval cards already cover yes/no but not open answers).
3. **Shared cross-agent memory** — Elucid has project/global memory and memory
   import, but not a live shared memory contract with other harnesses
   (EverOS/memU/agentmemory direction).
4. **Automatic model fallback/quota resume** — retry or switch provider on rate
   limits and context overflow; Lody/dsh-Go style mid-chat handoff.
5. **Detachable/headless scheduler and daemon** — run scheduled tasks, messaging
   and agents with the window closed (herdr/OpenClaw direction).
6. **Collaboration and share links** — live session sharing/forking with
   read-only web replay (Omnigent/Lody).
7. **MCP elicitation/apps and config import** — use MCP UI/elicitation and
   import existing Claude Code/Codex `.mcp.json` servers in one click.
8. **Local model runtime extras** — LoRA adapters (needed for Ajax-like models),
   speculative decoding (`dflash`/MTP draft heads), and background model
   downloads with resume across restarts.

## Implemented in v0.11.0

- **Parallel read-only subagents** (`run_subagents` tool): up to 3 fresh-context
  subagents with only read-only project/web tools, streamed usage accounting,
  parent cancellation, and aggregated findings with file/line references.
- **Scheduled agent tasks**: persistent once/daily/weekdays/weekly prompts that
  run read-only in Ask mode, save a normal agent session (`Scheduled: …`), keep
  run history, notify the desktop, and deliver results to the phone chat that
  created them via `/schedule <when> | <prompt>`; `/tasks` lists and cancels.
- **Local vision + new model**: pinned `mmproj` projectors for all eight
  existing catalog families, `--mmproj` launch support, Vision UI badge, and
  NVIDIA Dory 2.0 4B Uncensored with four verified quants.
