# Phone & messaging

Elucid can run your agent from a phone through ordinary chat apps. Open
**Tools and settings → Phone & messaging**, enable the gateway, configure one
or more platforms, and start it. Elucid must stay open while the gateway runs;
the agent keeps using the same projects, sessions, tools, models and approval
rules as the desktop app.

## Supported platforms

| Platform | How it connects | Notes |
| --- | --- | --- |
| **Telegram** | Bot API long polling | Create a bot with [@BotFather](https://t.me/BotFather). Supports approval buttons and photos. |
| **Discord** | Gateway WebSocket + REST | Create a bot, enable **Message Content Intent**, invite it to a server or DM it. Supports approval buttons and image attachments. |
| **Slack** | Socket Mode | Needs an app-level token (`connections:write`) and bot token (`chat:write`, `files:read`, channel/DM history scopes). No public URL required. Supports buttons and images. |
| **Matrix / Element** | Client API `/sync` | Homeserver URL and bot access token. Optionally list rooms to join; leave empty to use already-joined rooms. Supports images. |
| **Mattermost** | REST polling | Server URL, access token and channel IDs. |
| **Rocket.Chat** | REST polling | Server URL, user ID, personal access token and room IDs. |
| **Zulip** | REST polling | Site URL, bot email and API key. Answers direct messages and stream messages that mention the bot. |
| **ntfy** | JSON stream + publish | Works with the ntfy phone app. Treat the topic name as a password because anyone with the topic can chat with the agent. |
| **IRC** | Plain TCP | Host:port, nickname and channel. Plain TCP only; do not use it for secrets on untrusted networks. |
| **Bridge / Webhook** | Local HTTP on `127.0.0.1:3919` | Token-protected endpoint for WhatsApp, Signal, iMessage, LINE or custom scripts. |

Platform selections and tokens are stored in `<Elucid data dir>/messaging.json`
with owner-only permissions. Pairing grants and chat/session bindings live in
`messaging-state.json` in the same directory.

## Security and pairing

- A platform can optionally list **Allowed user IDs**. Matching IDs are allowed
  immediately.
- Otherwise, a new chat receives an 8-character **pairing code**. Open Elucid →
  **Phone & messaging** and approve or decline it. Codes expire after one hour;
  a sender can request one code per ten minutes and at most three per platform.
- Approved users are listed in the dialog and can be revoked immediately.
- ntfy and the local Bridge authenticate the channel itself (secret topic or
  Bearer token), so they do not use chat-user pairing; keep those secrets safe.
- Every tool that needs approval on the desktop still needs approval from the
  phone. Telegram, Discord and Slack show **Approve** / **Deny** buttons; every
  platform also accepts `/approve <code>` and `/deny <code>`.
- Messages are never written to the gateway log; only connection and command
  activity is logged.

## Commands

| Command | Action |
| --- | --- |
| `/help` | List commands. |
| `/whoami` | Show your platform user ID, name and chat ID. |
| `/open [path]` | Show the active project or open a folder by absolute (or `~/…`) path. |
| `/new` | Start a fresh Build session for this chat. |
| `/sessions` | List recent sessions in the open project. |
| `/resume <id>` | Switch this chat to an existing session by id prefix. |
| `/status` | Show project, session, mode, model, queue and pending approvals. |
| `/model [name\|id\|model]` | List providers or select the provider/model for this chat. |
| `/mode [ask\|plan\|build]` | Show or change the session mode. |
| `/stop` | Interrupt the running turn. |
| `/approve [code]`, `/deny [code]` | Resolve a pending tool approval. |
| `/schedule <when> \| <prompt>` | Create a read-only scheduled agent task in the current project and send its result back to this chat (e.g. `/schedule every weekday at 9 \| Review open TODOs`). |
| `/tasks` | List scheduled agent tasks with schedule, delivery target and last status. |
| `/tasks cancel <id>` | Remove a scheduled task; a unique id prefix is enough. |
| `/reset` | Unlink the chat's session; the next message starts a new one. |

Any non-command message runs an agent turn. While a turn is running, new
messages are queued and run in order; `/stop` interrupts the current turn.
Images sent to the bot are attached to the agent request, so local vision
models (including Local uncensored models with a pinned mmproj projector and
MiniCPM-o) and cloud vision providers can see them. Scheduled agent tasks run
in Ask mode while Elucid is open and deliver their answer back to the chat; see
[docs/scheduled-agent-tasks.md](scheduled-agent-tasks.md).

## Bridge protocol

The **Bridge / Webhook** platform listens on `127.0.0.1:<listen_port>` (default
`3919`). Every request needs `Authorization: Bearer <token>` (or
`X-Elucid-Token: <token>`).

Send a message into Elucid:

```sh
curl -sS -X POST http://127.0.0.1:3919/v1/message \
  -H "Authorization: Bearer $ELUCID_BRIDGE_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"conversation_id":"whatsapp:+46123","sender_id":"whatsapp:+46123","sender_name":"Me","text":"Run the tests"}'
```

`images` may contain up to four `data:image/...;base64,...` URLs. When
`outbound_url` is not set, replies and approval buttons are queued and returned
by polling:

```sh
curl -sS http://127.0.0.1:3919/v1/outbox \
  -H "Authorization: Bearer $ELUCID_BRIDGE_TOKEN"
```

The response is `{"ok":true,"messages":[{"conversationId":"…","text":"…","buttons":[{"value":"ap:…:y","label":"Approve"}]}]}`.
Draining the outbox clears it. To approve or deny from a bridge, send a normal
inbound message with `/approve <code>` or `/deny <code>` (the prompt text also
contains the code); bridges that render buttons can parse the code from the
button value between `ap:` and `:y`/`:n`. If `outbound_url` is configured, each
reply chunk is POSTed there as JSON instead.
