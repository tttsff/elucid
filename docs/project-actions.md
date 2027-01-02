# Project actions (`elucid.json`) and permission modes

Elucid reads an optional `elucid.json` file in the open project root to share
named actions with everyone working in the repository, and lets each agent
session choose how much it may do without asking.

> Inspired by the permission-mode and project-configuration ideas in
> [T3 Code](https://github.com/pingdotgg/t3code) (MIT License, Copyright (c) 2026
> T3 Tools Inc.). Elucid's implementation, file format, identifiers and UI are
> original and use Elucid naming; no T3 Code branding, logos or trademarks are
> used.

## `elucid.json`

```json
{
  "defaultPermissionMode": "auto_accept_edits",
  "actions": [
    {
      "id": "dev",
      "name": "Dev server",
      "command": "npm run dev",
      "icon": "play",
      "previewUrl": "http://localhost:5173"
    },
    {
      "name": "Tests",
      "command": "npm test",
      "icon": "test"
    }
  ]
}
```

- `actions` — up to 50 project actions.
  - `name` — required display name (maximum 80 characters).
  - `command` — required shell command run in the project root (`sh -lc` on
    Unix, `cmd /C` on Windows; maximum 2000 characters, no NUL bytes).
  - `id` — optional stable identifier using letters, digits, `-` and `_`
    (maximum 64 characters). When omitted, Elucid derives a lowercase slug from
    `name` and adds `-2`, `-3`, … if needed. Action commands use these ids.
  - `icon` — `play` (default), `test`, `lint`, `configure`, `build` or `debug`.
  - `previewUrl` — optional `http`/`https` URL. When an action succeeds, the
    output panel offers **Open preview**.
- `defaultPermissionMode` — `supervised` (default), `auto_accept_edits` or
  `full_access`. New sessions created in the project inherit it.

A malformed file or an invalid action is shown as an error in the Agent panel
and on the phone gateway instead of being silently ignored; valid parts are not
executed while the file is invalid.

### Running actions

Actions appear as buttons in the Agent panel's **Actions** row when a project
has `elucid.json`. Clicking one runs its command in the project root with a
120-second timeout, captures up to 64 KiB of stdout and stderr, and shows the
exit code, duration and output. Processes are placed in their own process group
so a timeout also stops child processes. Actions are explicit user clicks;
running a command listed in a checked-in file is equivalent to running it in a
terminal, so review `elucid.json` changes like any other code.

## Permission modes

Choose **Permissions** next to the Ask / Plan / Build selector in the Agent
panel. The mode is stored per session and shown in `/status` on the phone
gateway.

| Mode | File writes | Commands and other tools |
| --- | --- | --- |
| **Supervised** (default) | Ask first | Ask first |
| **Auto-accept edits** | Save automatically | Ask first |
| **Full access** | Save automatically | Run without approval prompts |

- Existing path safety, command block rules and project boundaries still apply
  in every mode; Full access only removes the interactive approval question for
  the sandboxed tools.
- Changing the mode is refused while a turn is running.
- `elucid.json` can set the default for new sessions, but the desktop selector
  and `/permissions` can override any session afterwards.
- From the phone gateway, `/permissions` shows the current mode and
  `/permissions supervised|edits|full` changes it (supervised is recommended for
  untrusted chats).
- **Full access** is explicit per session and shows a warning in the UI and in
  the chat confirmation. Prefer Supervised or Auto-accept edits unless you
  trust both the project and the provider.
