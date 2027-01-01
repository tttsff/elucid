import { useEffect, useState } from 'react'
import { tauriElucidApi } from '../elucid/api'
import { ElucidController } from '../elucid/controller'
import type {
  ElucidApproval,
  ElucidAuditEntry,
  ElucidTarget,
  ElucidTargetProvider,
  ElucidTask,
} from '../elucid/types'
import { Button } from './ui/button'

const controller = new ElucidController(tauriElucidApi)

export function ElucidPanel() {
  const [targets, setTargets] = useState<ElucidTarget[]>([])
  const [tasks, setTasks] = useState<ElucidTask[]>([])
  const [approvals, setApprovals] = useState<ElucidApproval[]>([])
  const [audit, setAudit] = useState<ElucidAuditEntry[]>([])
  const [targetId, setTargetId] = useState('isolated')
  const [provider, setProvider] = useState<ElucidTargetProvider>('ssh')
  const [prompt, setPrompt] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [operationResult, setOperationResult] = useState<unknown>(null)

  const refresh = async () => {
    try {
      const [nextTargets, nextTasks, nextApprovals, nextAudit] = await Promise.all([
        controller.listTargets(),
        controller.listTasks(),
        controller.listApprovals(),
        controller.audit(),
      ])
      setTargets(nextTargets)
      setTasks(nextTasks)
      setApprovals(nextApprovals)
      setAudit(nextAudit)
      setError(null)
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  useEffect(() => {
    void refresh()
  }, [])

  const register = async () => {
    try {
      await controller.registerTarget(targetId, provider, true)
      await refresh()
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const create = async () => {
    try {
      await controller.createTask(targetId, prompt)
      setPrompt('')
      await refresh()
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const runOperation = async (taskId: string, operation: 'look' | 'act' | 'check' | 'stop') => {
    try {
      const result = await controller.computerUse(taskId, operation, { action: operation })
      setOperationResult(result)
      await refresh()
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  const decide = async (taskId: string, action: string, approved: boolean) => {
    try {
      await controller.decideApproval(taskId, action, approved)
      await refresh()
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    }
  }

  return (
    <details className="elucid-panel" aria-label="Computer Use Elucid">
      <summary>Computer Use (Elucid)</summary>
      <div className="elucid-panel-body">
        <p className="agent-hint">
          Optional external runtime. Isolated targets and explicit approvals only.
        </p>
        <label>
          Target id
          <input value={targetId} onChange={(event) => setTargetId(event.target.value)} />
        </label>
        <label>
          Provider
          <select
            value={provider}
            onChange={(event) => setProvider(event.target.value as ElucidTargetProvider)}
          >
            <option value="ssh">SSH</option>
            <option value="multipass">Multipass</option>
            <option value="external">External</option>
          </select>
        </label>
        <Button type="button" size="sm" onClick={() => void register()}>
          Register isolated target
        </Button>
        <label>
          Task prompt
          <textarea value={prompt} onChange={(event) => setPrompt(event.target.value)} />
        </label>
        <Button type="button" size="sm" disabled={!prompt.trim()} onClick={() => void create()}>
          Create task
        </Button>
        {error ? <p role="alert">{error}</p> : null}
        <h4>Targets</h4>
        <ul>
          {targets.map((target) => (
            <li key={target.id}>{target.id} · {target.provider} · isolated</li>
          ))}
        </ul>
        <h4>Tasks</h4>
        <ul>
          {tasks.map((task) => (
            <li key={task.id}>
              {task.id} · {task.state} · {task.prompt}
              <Button type="button" size="sm" variant="outline" onClick={() => void runOperation(task.id, 'look')}>Look</Button>
              <Button type="button" size="sm" variant="outline" onClick={() => void runOperation(task.id, 'act')}>Act</Button>
              <Button type="button" size="sm" variant="outline" onClick={() => void runOperation(task.id, 'check')}>Check</Button>
              <Button type="button" size="sm" variant="outline" onClick={() => void runOperation(task.id, 'stop')}>Stop</Button>
              <Button
                type="button"
                size="sm"
                variant="outline"
                onClick={() => void controller.cancelTask(task.id).then(refresh)}
              >
                Cancel
              </Button>
            </li>
          ))}
        </ul>
        <h4>Approvals</h4>
        <ul>
          {approvals.map((approval) => (
            <li key={`${approval.taskId}:${approval.action}`}>
              {approval.action} · {approval.decision}
              {approval.decision === 'pending' ? (
                <>
                  <Button type="button" size="sm" onClick={() => void decide(approval.taskId, approval.action, true)}>
                    Approve
                  </Button>
                  <Button type="button" size="sm" variant="outline" onClick={() => void decide(approval.taskId, approval.action, false)}>
                    Deny
                  </Button>
                </>
              ) : null}
            </li>
          ))}
        </ul>
        {operationResult !== null ? <pre>{JSON.stringify(operationResult, null, 2)}</pre> : null}
        <Button type="button" size="sm" variant="outline" onClick={() => void controller.undo().then(refresh)}>Undo last</Button>
        <h4>Audit</h4>
        <ol>
          {audit.map((entry) => (
            <li key={entry.sequence}>{entry.kind}: {entry.detail}</li>
          ))}
        </ol>
      </div>
    </details>
  )
}
