# Agent Zero Lite and REA integration research

Research memo for the post-0.1 editor/agent goal, 2026-12-20. External facts
were checked against the upstream sources below; Engine-internal design points
are marked as assessment. This is a design input, not an approved specification
yet. The final branch decisions and future acceptance criteria are in the
[agent integration decision record](2026-12-20-agent-integration-decisions.md);
the open questions below are retained as research history.

## Agent Zero Lite (a0lite)

Sources: [repository](https://github.com/agent0ai/a0lite),
[ACP plugin](https://github.com/agent0ai/a0lite/blob/main/a0lite/plugins/a0lite/acp/extensions/acp.py),
[ACP tests](https://github.com/agent0ai/a0lite/blob/main/tests/test_acp.py),
[pyproject](https://github.com/agent0ai/a0lite/blob/main/pyproject.toml),
[MIT license](https://github.com/agent0ai/a0lite/blob/main/LICENSE).

Verified facts:

- MIT, Python 3.12+, no third-party Python dependencies. One terminal tool, a
  persistent shell, extensions/plugins, skills, compaction, background jobs and
  provider plugins. It is a terminal agent, not an editor component.
- It ships a real ACP mode: an ACP client starts `a0lite acp` and speaks
  line-delimited JSON-RPC over standard input/output. The router starts one
  isolated worker process per session. Supported methods are `initialize`,
  `session/new`, `session/resume`, `session/set_config_option`, `session/prompt`
  and `session/cancel`.
- The ACP implementation is intentionally small. It emits only
  `agent_message_chunk`, `tool_call` (id/title/status) and
  `tool_call_update`. It does not expose structured tool inputs/outputs, file
  edits, diffs, plan or thought updates. It ignores `mcpServers`; there is no
  MCP client. Tool-call titles are untrusted model-supplied summaries.
- There are no permission prompts. The terminal tool executes as soon as the
  model asks. The project trust system gates project instructions/configs and
  skills, not terminal execution. `session/request_permission` from ACP v1 is not
  emitted and the router does not currently route agent-to-client requests back
  to a worker.
- Chat history lives under `<A0LITE_HOME>/chats/<id>/`; the ACP layer itself
  does not replay history on resume. Chat and workspace trust state need
  Engine-owned management if a0lite is adopted.
- It is POSIX-oriented (ptys, Unix sockets, paths, bash); Windows is documented
  as WSL-only. Linux and macOS fit the current Engine target.

### ACP-based integration: what it would and would not give us

The ACP route is the cleanest way to run the real a0lite as an in-app engine:
Engine would launch a bundled Python/a0lite sidecar, capture JSON-RPC messages,
store a transcript, and render messages/tool statuses in an agent panel. It is a
useful optional backend, but it is not a drop-in Cursor/Lovable agent:

| Capability | a0lite via ACP today | Engine must add for a complete editor agent |
| --- | --- | --- |
| Multi-file editing | Through the terminal; no edit events | File snapshots, change detection, grouped edits and diff display |
| Visible diffs | None | Shadow content store and diff UI |
| Checkpoints/rollback | None | Engine snapshots before turns/tools and restore UI; document that network/process side effects cannot be rolled back |
| Commands and tests | Persistent bash; no structured raw output | A tool bridge or output viewer, or post-turn transcript grouping |
| Approvals | None | A pre-execution approval gate and/or OS sandbox; reacting to an ACP tool call is too late |
| Background jobs | Exists inside a0lite; no ACP task API | Task list/kill and correlation of unsolicited updates |
| Skills | Project `.a0lite`/`.agents` discovery; needs trust | Skill catalog, trust management and a user-visible consent flow |
| MCP/REA | Not available through ACP | Separate native agent MCP client or an a0lite plugin/bridge |
| Credential isolation | The terminal can read its environment and config | A loopback LLM broker with scoped capability tokens; never hand upstream API keys to the agent process |

The a0lite terminal process can also disable a plugin from a project-controlled
configuration root. An approval plugin is useful, but it is not a hard security
boundary. An OS sandbox and process-group kill are still needed for untrusted
workspaces.

### Credentials and packaging

- Directly injecting the Engine provider keys into a0lite's environment or
  `.env` is unsafe: the agent's terminal can read them and return them to the
  model. The safer design is an Engine-hosted loopback OpenAI-compatible broker
  holding the real key; a0lite gets a per-session capability token and points at
  the broker. The token must be scoped and budgeted and must be treated as an
  authorization capability, not a secret.
- System Python is not a dependable cross-platform app dependency. Bundling
  `python-build-standalone` would add roughly a Python runtime to each package,
  plus CPython and bundled-component notices. Packaging/signing must cover the
  interpreter and every platform binary. Windows would still need a0lite/WSL or
  a native Engine agent.
- Any a0lite redistribution must carry its MIT notice and any bundled Python or
  third-party notices.

## REA

Sources: [repository](https://github.com/morluto/rea),
[README](https://raw.githubusercontent.com/morluto/rea/main/README.md),
[MCP contracts](https://github.com/morluto/rea/blob/main/docs/reference/mcp-contracts.md),
[third-party notices](https://github.com/morluto/rea/blob/main/THIRD_PARTY_NOTICES.md).

- REA is MIT for REA-authored code; bundled third-party components keep their own
  terms and notices. It is a Node-based MCP server and CLI for native binaries,
  JavaScript/Electron, .NET, websites, Android and runtime/network
  investigation, with an evidence/limitations ledger.
- a0lite cannot use REA through ACP today (no MCP client). REA would belong to a
  native Engine agent through an MCP client, or to a separately managed MCP
  process that Engine can opt into.
- Reusing REA is not neutral. It can read files, launch external analysis tools,
  drive browsers/ADB and handle untrusted samples. It is high risk and must be
  opt-in per workspace, with approvals, output treated as untrusted input, and
  ideally a VM/container for untrusted targets. Commercial tools (IDA, Hopper,
  JEB) are not licensed by REA; do not bundle or auto-install them. A
  user-installed, pinned REA MCP server reduces redistribution/update
  obligations.
- For the initial Engine agent, REA should be an optional tool provider rather
  than a built-in default. An MCP client and explicit per-server consent are
  prerequisites.

## Recommendation

**Do not make a0lite the foundation of Engine's agent.** Build a native Engine
agent with an Engine-owned tool layer, transcript store, approvals, snapshots and
diff/checkpoint UI, credential storage and provider streaming. That gives a
Cursor-like, local-first workflow, works on all Engine targets, and lets REA be
added as an optional MCP provider.

At the same time, keep a0lite as a realistic optional backend: its ACP mode is a
small, clean integration surface and would let technically comfortable users run
the actual Agent Zero Lite. If it is added, ship it as a separate phase with a
bundled Python runtime (or an explicit external-Python requirement), a dedicated
A0LITE_HOME, a credential broker/no-key-exposure rule, a pre-execution approval
plugin or OS sandbox, and Engine-owned snapshots/diffs. Do not label the native
agent as Agent Zero Lite and do not claim approval isolation for a0lite until it
is actually enforced.

For Engine itself the recommended order is:

1. Editor workspace with safe file editing, file tree, tabs and save
   (implemented backend: `13161f6`; UI pending).
2. Interactive PTY terminal inside the app.
3. Native Engine agent: sessions, provider streaming, workspace context/tools,
   approvals, diffs/checkpoints and test/command workflows. Reuse the existing
   UCM/index/search/evidence/AI infrastructure.
4. Optional ACP backend bridge for a0lite (Linux/macOS first), and optional MCP
   provider support, then REA as an explicit, high-risk opt-in.
5. Motion/design polish and packaging, clean-install and real-window
   verification.

## Open questions before writing the final spec

These questions were answered for this branch in the
[agent integration decision record](2026-12-20-agent-integration-decisions.md):
native Engine agent first; mutating tools require per-action approval in Build;
no a0lite runtime is bundled; and a future ACP bridge would need a bundled
Python runtime or an explicit external-Python requirement plus the documented
security gates.
