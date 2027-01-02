# Parallel read-only subagents

The native Elucid agent can start up to three **read-only subagents** in
parallel with the `run_subagents` tool. Each subagent gets fresh context (it
does not see the parent conversation), its own short system prompt, and only
read-only tools. This mirrors the fresh-context review and parallel research
pattern used by newer coding harnesses while staying inside Elucid's project
guard and approval model.

## Tool contract

```json
{
  "tool": "run_subagents",
  "arguments": {
    "tasks": [
      { "title": "Data model", "prompt": "Read src/store.rs and list the tables and their purpose." },
      { "title": "API routes", "prompt": "Find every HTTP route in src/api and report path + handler with line numbers." }
    ]
  }
}
```

- **At most 3 tasks**, each with a non-empty `prompt` (up to 4000 characters);
  `title` is optional (defaults to `Subagent 1`, `Subagent 2`, …).
- **Allowed tools for a subagent:** `read_file`, `list_files`,
  `search_project`, and — when enabled for the turn — `web_search`, `web_open`
  and `web_snapshot`. `web_action` is intentionally excluded because it would
  need approval; write tools, shell commands, tests and memory writes are
  excluded too.
- If a model tries a disallowed tool anyway, the call is rejected with a short
  message listing allowed tools; the file is never written and no approval is
  requested. A subagent cannot call `run_subagents` recursively.
- Each subagent has at most **8 tool rounds** and a 2048-token completion limit
  per model call. The parent cancellation flag stops in-flight subagents at the
  next stream chunk/round.
- The agent works in Ask mode for each subagent regardless of the parent's mode,
  so project path guards and read/write classification remain authoritative.

## Execution and results

The parent turn persists its **Run N subagents** tool call first, so the UI
shows a running tool block while subagents work. Subagents run concurrently
(on the same async task through `tokio::join!` for 1–3 futures), and their
model requests are recorded in the session's normal usage meter.

When they finish, the parent receives one bounded tool result (max 20,000
characters) with a section per subagent:

```text
## 1. Data model
Status: ok · 2 round(s) · 1 tool call(s)
<findings with paths and line numbers>

## 2. API routes
Status: ok · 3 round(s) · 2 tool call(s)
<findings>
```

Failed or cancelled subagents keep their own status and error text; the tool
status is `ok` when at least one subagent succeeded, `error` when all failed and
`cancelled` when all were cancelled. Tool metadata includes
`kind: "subagents"` and a per-subagent summary (`title`, `status`, `rounds`,
`toolCalls`) for UI/tests.

The parent system prompt tells the model to give each subagent a self-contained
question and to review findings itself before acting. Subagents are research
and review helpers, not writers: apply changes in the parent turn through the
normal approval flow.

## Tests

- `crates/engine/tests/subagents_live.rs` runs a fake OpenAI-compatible provider
  over HTTP and verifies two subagents run concurrently (max in-flight requests
  = 2), read real project files, report back to the parent, cannot write files
  even when instructed (no approval requested, file absent), and that invalid
  task lists (4 tasks) return an explicit error to the parent.
- Registry unit tests in `crates/engine/src/agent.rs` cover the tool schema,
  mode availability and tool summary.
