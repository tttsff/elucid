# Agent integration decisions after the editor/agent branch

Decision record, 2026-12-20. This closes the three P1 questions in the
[editor/agent workspace plan](../superpowers/plans/2026-12-20-editor-agent-workspace.md):
native provider tool calling, an optional Agent Zero Lite ACP backend, and
MCP/REA tool providers. It builds on the
[A0 Lite and REA research](2026-12-20-agent-zero-lite-and-rea.md), the
[workspace design](../superpowers/specs/2026-12-20-editor-agent-workspace-design.md), and
the implementation and tests on `build/engine-0.1`.

## Decision summary

| Area | Decision for this branch | Reason |
| --- | --- | --- |
| Native provider tool calling | Keep the provider-neutral `engine-tool` text protocol; do not claim native tool calling | Provider transports and streaming are text-only today; adding tool-call messages and tool-result roles for OpenAI-compatible, Anthropic and Gemini requires contract changes and real-provider evaluation that this environment cannot perform |
| Agent Zero Lite | Keep the native Engine agent as the in-app agent; no bundled or required a0lite ACP bridge | a0lite's ACP mode has no pre-execution approval, structured diffs, snapshots, MCP client or credential isolation; it adds a Python runtime and still needs Engine-owned security and restore layers |
| MCP | No general MCP host in this branch; one narrow Obscura subprocess bridge for opt-in agent web access (amended below) | The user explicitly requested Obscura browsing; read/search run automatically and page actions require approval. A general MCP host, arbitrary servers, remote MCP and an Engine MCP server remain out of scope |
| REA | No REA dependency, auto-install or bundled commercial tooling | REA is high-risk opt-in tooling; it needs an MCP client, sandbox/permission design and user-installed third-party components with their own licences |
| Bob | Not integrated | The [Obscura and Bob analysis](2026-12-20-obscura-bob-rea.md) found Bob is a 3D modeling/path-tracing CLI, not an editor component; the user chose to skip it |

These are final decisions for the current branch, not claims that the features
are impossible or undesirable. The acceptance criteria below define when a
future branch should implement them.

## Native provider tool calling

Current state:

- `engine-ai` sends plain messages (`ChatRequest { messages, max_tokens }`) to
  OpenAI-compatible, Anthropic and Gemini endpoints and parses text/streamed
  text replies. It has no tool-definition or tool-result message contract.
- The native Engine agent parses a fenced `engine-tool` JSON block from an
  assistant reply, executes one tool per reply, and feeds the result back as a
  tool message. The engine validates arguments, requires approval for writes
  and commands, records snapshots and keeps the turn; the UI displays diffs,
  tool cards and checkpoint restore.
- The protocol is deliberately provider-neutral and works with local or remote
  text models. Its reliability as a model-driven tool protocol is covered by
  scripted provider tests, not by a real-model quality benchmark.

Why not in this branch:

1. Native tool calling is provider-specific at the wire level. OpenAI-compatible
   endpoints differ in `tools`/`tool_choice`, streaming delta shapes, tool-call
   IDs and result roles; Anthropic and Gemini use different content-block and
   function-call formats. A single training-free request shim would be easy to
   get subtly wrong.
2. The agent loop, approval UI, snapshots and restore are built around a
   validated text payload. Native tool arguments arrive as untrusted JSON and
   need the same validation, UI and checkpoint treatment before they can be
   exposed.
3. A scripted local stub can prove parsing, but not that real models reliably
   choose and format tools, recover from invalid arguments or behave under
   cancellation. No remote model credential or stable real-model harness is
   available in this environment, so a native-tool claim would be unverified.

Future acceptance criteria:

- a provider capability flag and a documented fallback to the text protocol;
- explicit tests for each provider's request and streaming response shape,
  malformed arguments, missing IDs, cancellation and partial streams;
- one execution path that still validates arguments and enforces per-write and
  per-command approval, snapshots, diffs and restore for native tool calls;
- a real-model matrix (including invalid calls and provider quirks) on the
  supported providers before a UI label claims native tool calling; and
- no provider key or environment secret passed to a command or local model.

## Agent Zero Lite and ACP

The [research memo](2026-12-20-agent-zero-lite-and-rea.md) records the upstream
ACP surface and its security gaps: no ACP permission request, no structured
file-edit events, no ACP MCP client, one isolated worker per session, chat
history outside the ACP resume path, Python 3.12+ and POSIX-oriented shell/PTY
assumptions. The agent's terminal can read its environment, so handing it a
provider key would let it read and disclose that key.

The branch therefore provides a native, Engine-owned agent with approvals,
diff display, durable sessions, snapshots, per-record and session-wide restore,
cancellation, provider streaming and explicit remote consent. That is a
functional local equivalent, not a literal a0lite integration, and the UI says
so. The [editor plan](../superpowers/plans/2026-12-20-editor-agent-workspace.md)
and [design record](../superpowers/specs/2026-12-20-editor-agent-workspace-design.md) use
the same distinction.

A future ACP bridge would need all of the following before it could be shipped
as more than an explicitly experimental, externally installed sidecar:

- a bundled or clearly declared Python 3.12+ runtime and packaging notices;
- an Engine-owned loopback provider broker with scoped, budgeted capability
  tokens, or a no-key mode, so the child process never sees upstream keys;
- a pre-execution approval gate or OS sandbox; an ACP notification after a
  terminal call is too late;
- Engine-owned transcript capture, cancellation, process-group cleanup,
  snapshots/diffs and restore, because a0lite's ACP surface has none of these;
- Windows status (WSL-only upstream) and explicit Linux/macOS packaging scope;
  and
- tests proving secrets cannot be reached by the terminal and an approval
  cannot be bypassed.

Until then, no feature is labelled "Agent Zero Lite" and no approval-isolation
claim is made for an ACP child.

## MCP and REA

> **Amendment, 2026-12-20:** The user requested Obscura web access after this
> decision. Engine now contains an allowlisted Obscura MCP stdio subprocess
> client for that feature only; see the
> [agent web access record](2026-12-20-agent-web-obscura.md). It is not a
> general MCP host: each Engine tool maps to a fixed Obscura tool, page actions
> require approval, the browser process is turn-local, and no arbitrary MCP
> server can be registered. The general-MCP acceptance criteria below still
> apply to any wider MCP integration.

The current agent tools are Engine-owned (`read_file`, `list_files`,
`search_project`, `write_file`, `run_command`) plus the opt-in web tools
(`web_search`, `web_open`, `web_snapshot`, `web_action`), all under the active
project and approval rules. There is no general MCP host, remote MCP or REA
integration.

A future MCP client should make each server an explicit opt-in with a visible
server identity, per-workspace consent, isolated configuration and secrets,
bounded/normalized tool output as untrusted data, and tests for cancellation
and unavailable servers. A read-only MCP server exposing UCM, search and
recorded evidence to external developer tools remains the planned post-0.1
interface; it must not expose environment variables or unredacted evidence by
default.

REA can read files, launch external analyzers, drive browsers/ADB and process
untrusted samples. It should arrive as an opt-in MCP provider, ideally from a
user-installed pinned server (not an automatic download or install), with
explicit warnings not to use it on untrusted targets without a VM/container.
Commercial tools such as IDA, Hopper or JEB are not licensed by REA and must
not be bundled or auto-installed.

## Real-model and environment boundary

All agent protocol tests in this branch use a scripted provider. No real remote
model credential was available, and the real-model quality and native-tool
benchmarks remain open. This record intentionally does not claim model quality,
native-tool reliability or a real A0/MCP integration. The verified guarantees
are the Engine-owned tool loop, approval/snapshot/restore behavior, remote-use
consent, cancellation and the tests listed in the build notes.
