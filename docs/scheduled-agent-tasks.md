# Scheduled agent tasks

Scheduled agent tasks let Elucid run a read-only agent prompt on its own while
the app is open. Each run gets a fresh normal agent session, so you can read
the full reasoning and tool calls later, and receives a desktop notification.

Open **Agent panel → clock icon (Scheduled agent tasks)** to create and manage
them. The same feature is available from a paired phone chat with `/schedule`
and `/tasks`.

## Creating a task

- **Title** (optional): defaults to the first 60 characters of the prompt.
- **Schedule**: `in 30 minutes`, `at 15:30`, `every day at 09:00`,
  `every weekday at 9`, `every monday at 9` (English or Swedish phrasing
  understood by the reminder parser, e.g. `varje vardag klockan 9`).
- **Prompt**: what the agent should do. It runs in **Ask mode** (read-only:
  files, search, web tools when enabled) so it can never hang waiting for a
  tool approval. It cannot edit files or run commands.
- **Remote consent**: when the default AI provider is a cloud provider, the
  dialog requires an explicit checkbox before a task can be scheduled. Local
  models need no consent.

From a phone chat, first open a project (`/open /path/to/project`) and send:

```text
/schedule every weekday at 9 | Review open TODOs and recent changes, then summarize what needs attention.
```

The schedule and prompt are separated by `|`. The result is sent back to that
same chat and also shown on the desktop. Use `/tasks` to list tasks (id,
schedule, delivery target and last status) and `/tasks cancel <id>` (prefix is
enough) to remove one.

## What happens on a run

1. The task is claimed before execution, so a recurring task is never started
   twice by overlapping scheduler ticks. One-off tasks are removed; recurring
   tasks advance to their next local wall-clock time (DST-aware via the voice
   scheduler's `next_run`).
2. If the task's project is not the active project, Elucid opens it first.
3. A new agent session is created in Ask mode and renamed `Scheduled: <title>`.
4. The normal agent turn runs with the task's saved provider override (if any)
   and remote consent. The final assistant answer is captured (tool calls and
   interim text are ignored). The turn has a 15-minute timeout and can be
   cancelled with the normal stop action.
5. The result is stored in **Recent runs** (newest first, last 50):
   status `ok` / `error` / `cancelled`, answer, error, session id and chat
   delivery error if delivery failed.
6. If the task was created with `/schedule`, the title and answer (up to 3500
   characters, split per platform message limit) are sent back to that chat.
   If the platform is disconnected, the turn result is still saved and the
   delivery error is shown in the task's last error / run history.
7. A desktop notification shows the title and a short answer or error excerpt.

Tasks run while the Elucid desktop app is open. They are not a system cron
service; starting the app restores the persisted tasks from
`agent.tasks.v1` in the app settings store and continues their schedules.

## UI and commands

| Where | Action |
| --- | --- |
| Agent panel → **Scheduled agent tasks** | Create a task, see next run, last status, **Run now**, **Remove**, and recent run output. |
| Phone `/schedule <when> \| <prompt>` | Create a task bound to the current project and chat; result is sent back to the chat. |
| Phone `/tasks` | List tasks and their delivery target / last status. |
| Phone `/tasks cancel <id>` | Remove a scheduled task by full or prefix id. |

Engine API: `Engine::add_agent_task`, `list_agent_tasks`,
`remove_agent_task`, `agent_task_runs`, `agent_task_run_now`,
`run_due_agent_tasks` (scheduler loop) and `run_due_agent_tasks_at` (tests).
Tauri commands: `agent_tasks`, `agent_task_add`, `agent_task_remove`,
`agent_task_runs`, `agent_task_run_now`.
