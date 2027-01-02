import { Dialog } from '@base-ui/react/dialog'
import { Clock, LoaderCircle, Play, Trash2, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import {
  addAgentTask,
  getAgentTaskRuns,
  getAgentTasks,
  getAiProviders,
  onAgentTaskFired,
  removeAgentTask,
  runAgentTaskNow,
  type AgentTask,
  type AgentTaskRun,
} from '../api'
import type { AiProvider } from '../types'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'

export type ScheduledTasksDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  projectRoot: string | null
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The scheduled task request failed.'
}

function formatWhen(timestamp: number): string {
  if (!Number.isFinite(timestamp)) return 'unknown'
  return new Date(timestamp).toLocaleString()
}

export function ScheduledTasksDialog({
  open,
  onOpenChange,
  projectRoot,
}: ScheduledTasksDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [tasks, setTasks] = useState<AgentTask[] | null>(null)
  const [runs, setRuns] = useState<AgentTaskRun[] | null>(null)
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [title, setTitle] = useState('')
  const [when, setWhen] = useState('every weekday at 9')
  const [prompt, setPrompt] = useState('')
  const [consentRemote, setConsentRemote] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const refresh = useCallback(async () => {
    const [nextTasks, nextRuns] = await Promise.all([
      getAgentTasks(),
      getAgentTaskRuns(),
    ])
    setTasks(nextTasks)
    setRuns(nextRuns)
  }, [])

  useEffect(() => {
    if (!open) return
    let cancelled = false
    let unlisten: (() => void) | null = null
    setError(null)
    setNotice(null)
    void refresh().catch((reason: unknown) => {
      if (!cancelled) setError(errorMessage(reason))
    })
    void getAiProviders()
      .then((next) => {
        if (!cancelled) setProviders(next)
      })
      .catch(() => undefined)
    void onAgentTaskFired(() => {
      void refresh().catch(() => undefined)
    })
      .then((stop) => {
        if (cancelled) stop()
        else unlisten = stop
      })
      .catch(() => undefined)
    return () => {
      cancelled = true
      unlisten?.()
    }
  }, [open, refresh])

  const defaultProvider = providers.find((provider) => provider.isDefault)
  const needsConsent = defaultProvider ? !defaultProvider.local : false

  async function createTask() {
    if (busy !== null) return
    setBusy('add')
    setError(null)
    setNotice(null)
    try {
      const created = await addAgentTask({
        title: title.trim(),
        when: when.trim(),
        prompt: prompt.trim(),
        consentRemote: needsConsent ? consentRemote : true,
      })
      setTitle('')
      setPrompt('')
      setNotice(
        `Scheduled “${created.title}” — ${created.when}. The task runs read-only in the background while Elucid is open.`,
      )
      await refresh()
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function runNow(id: string) {
    if (busy !== null) return
    setBusy(`run:${id}`)
    setError(null)
    setNotice(null)
    try {
      const run = await runAgentTaskNow(id)
      setNotice(
        run.status === 'ok'
          ? `Task finished: ${run.output.slice(0, 160)}`
          : `Task ${run.status}: ${run.error ?? 'no details'}`,
      )
      await refresh()
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function remove(id: string) {
    if (busy !== null) return
    setBusy(`remove:${id}`)
    setError(null)
    setNotice(null)
    try {
      await removeAgentTask(id)
      await refresh()
      setNotice('Scheduled task removed.')
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog web-access-dialog"
          aria-label="Scheduled agent tasks"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Clock size={16} aria-hidden="true" /> Scheduled agent tasks
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Run a read-only agent prompt on a schedule. Each run is saved
                as a normal agent session, sends a desktop notification, and
                sends the answer back to the phone chat when a task was created
                with <code>/schedule</code>.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close scheduled agent tasks"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="web-access-body">
            {projectRoot ? null : (
              <p className="web-access-hint">
                Open a project before scheduling an agent task.
              </p>
            )}
            <form
              className="mcp-server-form"
              onSubmit={(event) => {
                event.preventDefault()
                void createTask()
              }}
            >
              <label className="web-access-path">
                <span>Title (optional)</span>
                <Input
                  value={title}
                  disabled={busy !== null}
                  placeholder="Morning digest"
                  autoComplete="off"
                  onChange={(event) => setTitle(event.target.value)}
                />
              </label>
              <label className="web-access-path">
                <span>Schedule</span>
                <Input
                  value={when}
                  disabled={busy !== null}
                  placeholder="every weekday at 9 · in 30 minutes · at 15:30"
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => setWhen(event.target.value)}
                />
              </label>
              <label className="web-access-path">
                <span>Prompt (runs read-only in Ask mode)</span>
                <textarea
                  className="scheduled-task-prompt"
                  value={prompt}
                  disabled={busy !== null}
                  rows={3}
                  placeholder="Review open TODOs and recent changes, then summarize what needs attention."
                  onChange={(event) => setPrompt(event.target.value)}
                />
              </label>
              {needsConsent ? (
                <label className="web-access-path">
                  <span>
                    <input
                      type="checkbox"
                      checked={consentRemote}
                      disabled={busy !== null}
                      onChange={(event) =>
                        setConsentRemote(event.target.checked)
                      }
                    />{' '}
                    Allow sending this prompt to the remote AI provider{' '}
                    {defaultProvider?.name ?? ''}
                  </span>
                </label>
              ) : null}
              <div className="web-access-actions">
                <Button
                  type="submit"
                  size="sm"
                  disabled={
                    busy !== null ||
                    !projectRoot ||
                    prompt.trim().length === 0 ||
                    when.trim().length === 0 ||
                    (needsConsent && !consentRemote)
                  }
                >
                  <Clock size={13} aria-hidden="true" />
                  Schedule task
                </Button>
              </div>
              <p className="web-access-hint">
                Schedules: in 30 minutes · at 15:30 · every day at 09:00 ·
                every weekday at 9 · every monday at 9. Tasks run while Elucid
                is open. From your phone, use{' '}
                <code>/schedule &lt;when&gt; | &lt;prompt&gt;</code>.
              </p>
            </form>

            {error ? (
              <p className="web-access-error" role="alert">
                {error}
              </p>
            ) : null}
            {notice ? (
              <p className="web-access-notice" role="status">
                {notice}
              </p>
            ) : null}

            <h3 className="omni-model-title">Scheduled tasks</h3>
            {tasks === null ? (
              <p className="web-access-hint">
                <LoaderCircle
                  size={13}
                  aria-hidden="true"
                  className="index-spin"
                />{' '}
                Loading tasks…
              </p>
            ) : tasks.length === 0 ? (
              <p className="web-access-hint">
                No scheduled agent tasks yet. Create one above.
              </p>
            ) : (
              <div className="scheduled-task-list">
                {tasks.map((task) => (
                  <section
                    key={task.id}
                    className="mcp-server-card"
                    aria-label={task.title}
                  >
                    <header className="mcp-server-card-head">
                      <div>
                        <strong>{task.title}</strong>
                        <span>
                          {task.when} · next {formatWhen(task.nextAtMs)}
                        </span>
                        <code>{task.prompt}</code>
                      </div>
                      <div className="web-access-actions">
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={busy !== null}
                          onClick={() => void runNow(task.id)}
                        >
                          {busy === `run:${task.id}` ? (
                            <LoaderCircle
                              size={12}
                              aria-hidden="true"
                              className="index-spin"
                            />
                          ) : (
                            <Play size={12} aria-hidden="true" />
                          )}
                          Run now
                        </Button>
                        <Button
                          type="button"
                          variant="destructive"
                          size="sm"
                          disabled={busy !== null}
                          onClick={() => void remove(task.id)}
                        >
                          <Trash2 size={12} aria-hidden="true" />
                          Remove
                        </Button>
                      </div>
                    </header>
                    <p className="web-access-hint">
                      {task.deliverTo
                        ? `Sends the result to ${task.deliverTo.platform}`
                        : 'Desktop notification'}{' '}
                      · last run:{' '}
                      {task.lastRunAtMs
                        ? formatWhen(task.lastRunAtMs)
                        : 'never'}{' '}
                      · status: {task.lastStatus ?? 'not run yet'}
                      {task.lastError ? ` · ${task.lastError}` : ''}
                    </p>
                  </section>
                ))}
              </div>
            )}

            <h3 className="omni-model-title">Recent runs</h3>
            {runs === null ? null : runs.length === 0 ? (
              <p className="web-access-hint">No runs recorded yet.</p>
            ) : (
              <div className="scheduled-task-list">
                {runs.slice(0, 8).map((run) => (
                  <section key={run.id} className="mcp-server-card">
                    <header className="mcp-server-card-head">
                      <div>
                        <strong>{run.title}</strong>
                        <span>
                          {formatWhen(run.atMs)} · {run.status}
                          {run.sessionId
                            ? ` · session ${run.sessionId.slice(0, 8)}`
                            : ''}
                        </span>
                      </div>
                    </header>
                    {run.output ? (
                      <pre className="agent-command">{run.output}</pre>
                    ) : null}
                    {run.error ? (
                      <p className="web-access-error">{run.error}</p>
                    ) : null}
                    {run.deliveryError ? (
                      <p className="web-access-error">
                        Chat delivery: {run.deliveryError}
                      </p>
                    ) : null}
                  </section>
                ))}
              </div>
            )}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
