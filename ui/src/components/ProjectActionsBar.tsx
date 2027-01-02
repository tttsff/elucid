import {
  Bug,
  FlaskConical,
  Hammer,
  ListChecks,
  LoaderCircle,
  Play,
  Settings2,
  Wrench,
} from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  getProjectConfig,
  openExternal,
  runProjectAction,
  type ProjectActionRunView,
  type ProjectActionView,
  type ProjectConfigView,
} from '../api'
import { Button } from './ui/button'

export type ProjectActionsBarProps = {
  projectRoot: string | null
  disabled?: boolean
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The project action failed.'
}

function actionIcon(icon: string) {
  switch (icon) {
    case 'test':
      return <FlaskConical size={13} aria-hidden="true" />
    case 'lint':
      return <ListChecks size={13} aria-hidden="true" />
    case 'configure':
      return <Settings2 size={13} aria-hidden="true" />
    case 'build':
      return <Hammer size={13} aria-hidden="true" />
    case 'debug':
      return <Bug size={13} aria-hidden="true" />
    default:
      return <Play size={13} aria-hidden="true" />
  }
}

export function ProjectActionsBar({
  projectRoot,
  disabled = false,
}: ProjectActionsBarProps) {
  const [config, setConfig] = useState<ProjectConfigView | null>(null)
  const [busyId, setBusyId] = useState<string | null>(null)
  const [result, setResult] = useState<ProjectActionRunView | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    setResult(null)
    setError(null)
    setBusyId(null)
    if (!projectRoot) {
      setConfig(null)
      return
    }
    void getProjectConfig()
      .then((next) => {
        if (!cancelled) setConfig(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          setConfig(null)
          setError(errorMessage(reason))
        }
      })
    return () => {
      cancelled = true
    }
  }, [projectRoot])

  if (!projectRoot) return null
  if (error) {
    return (
      <p className="ai-warning project-actions-error" role="alert">
        Project actions: {error}
      </p>
    )
  }
  if (!config) return null
  if (config.error) {
    return (
      <p className="ai-warning project-actions-error" role="alert">
        <code>elucid.json</code>: {config.error}
      </p>
    )
  }
  if (!config.exists || config.actions.length === 0) return null

  async function run(action: ProjectActionView) {
    if (busyId !== null) return
    setBusyId(action.id)
    setError(null)
    setResult(null)
    try {
      setResult(await runProjectAction(action.id))
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusyId(null)
    }
  }

  return (
    <div className="project-actions" aria-label="Project actions">
      <span className="project-actions-label">
        <Wrench size={12} aria-hidden="true" /> Actions
      </span>
      <div className="project-actions-buttons">
        {config.actions.map((action) => (
          <Button
            key={action.id}
            type="button"
            variant="outline"
            size="sm"
            disabled={disabled || busyId !== null}
            title={action.command}
            aria-label={`Run ${action.name}`}
            onClick={() => void run(action)}
          >
            {busyId === action.id ? (
              <LoaderCircle size={13} aria-hidden="true" className="index-spin" />
            ) : (
              actionIcon(action.icon)
            )}
            {action.name}
          </Button>
        ))}
      </div>
      {result ? (
        <div
          className="project-action-result"
          role="status"
          aria-label={`Result of ${result.name}`}
        >
          <div className="project-action-result-head">
            <strong>{result.name}</strong>
            <span>
              {result.timedOut
                ? 'Timed out'
                : result.success
                  ? `Exit ${result.exitCode ?? 0}`
                  : `Exit ${result.exitCode ?? 'none'}`}
              {' · '}
              {result.durationMs} ms
            </span>
            {result.previewUrl && result.success ? (
              <Button
                type="button"
                variant="secondary"
                size="sm"
                onClick={() => void openExternal(result.previewUrl ?? '')}
              >
                Open preview
              </Button>
            ) : null}
            <Button
              type="button"
              variant="ghost"
              size="sm"
              aria-label="Dismiss action output"
              onClick={() => setResult(null)}
            >
              Close
            </Button>
          </div>
          {result.stdout ? (
            <pre>
              {result.stdout}
              {result.stdoutTruncated ? '\n[output truncated]' : ''}
            </pre>
          ) : null}
          {result.stderr ? (
            <pre className={result.success ? '' : 'is-error'}>
              {result.stderr}
              {result.stderrTruncated ? '\n[output truncated]' : ''}
            </pre>
          ) : null}
          {!result.stdout && !result.stderr ? (
            <p className="ai-muted">No output.</p>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}
