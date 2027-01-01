import { useCallback, useEffect, useRef, useState } from 'react'
import {
  workspacePreferences,
  workspaceSetPreferences,
  workspaceSnapshotForgetGlobal,
  workspaceSnapshotList,
} from '../api'
import type { WorkspacePreferences, WorkspaceSnapshotSummary } from '../types'
import { confirmAction } from '../confirm'

export function ResumeCard({
  onResume,
}: {
  onResume: (candidate: WorkspaceSnapshotSummary) => Promise<void>
}) {
  const [candidates, setCandidates] = useState<WorkspaceSnapshotSummary[]>([])
  const [preferences, setPreferences] = useState<WorkspacePreferences | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const forgetFocus = useRef<HTMLButtonElement | null>(null)

  const reload = useCallback(async () => {
    try {
      const [nextCandidates, nextPreferences] = await Promise.all([
        workspaceSnapshotList(),
        workspacePreferences(),
      ])
      setPreferences(nextPreferences)
      setCandidates(nextPreferences.rememberWorkspace ? nextCandidates : [])
      setError(null)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    }
  }, [])

  useEffect(() => {
    void reload()
  }, [reload])

  async function resume(candidate: WorkspaceSnapshotSummary) {
    setBusy(true)
    setError(null)
    try {
      await onResume(candidate)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  async function forget(candidate: WorkspaceSnapshotSummary) {
    if (!(await confirmAction(`Forget the saved workspace for ${candidate.projectRoot}?`))) return
    setBusy(true)
    try {
      await workspaceSnapshotForgetGlobal(candidate.id)
      await reload()
      forgetFocus.current?.focus()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  async function toggleRemember(checked: boolean) {
    if (!preferences) return
    setBusy(true)
    try {
      const next = { ...preferences, rememberWorkspace: checked }
      await workspaceSetPreferences(next)
      setPreferences(next)
      if (!checked) setCandidates([])
      else await reload()
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  if (!preferences?.rememberWorkspace || candidates.length === 0) return null
  return (
    <section className="resume-card" aria-label="Resume workspace">
      <div className="resume-card-head">
        <div>
          <h2 className="pane-kicker">Resume workspace</h2>
          <p className="models-launch-copy">
            Open a saved workspace explicitly. Nothing starts automatically.
          </p>
        </div>
        <label className="resume-card-remember">
          <input
            type="checkbox"
            checked={preferences.rememberWorkspace}
            disabled={busy}
            onChange={(event) => void toggleRemember(event.target.checked)}
          />
          Remember workspace
        </label>
      </div>
      <ul className="resume-card-list">
        {candidates.map((candidate) => (
          <li key={candidate.id}>
            <span className="resume-card-path" title={candidate.projectRoot}>
              {candidate.projectRoot}
            </span>
            <span className="resume-card-meta">
              {candidate.tabCount} tab{candidate.tabCount === 1 ? '' : 's'}
              {candidate.hasHistory ? ' · saved terminal history' : ''}
            </span>
            <button
              type="button"
              className="ai-small-button"
              disabled={busy}
              onClick={() => void resume(candidate)}
            >
              Resume
            </button>
            <button
              ref={forgetFocus}
              type="button"
              className="ai-small-button is-quiet"
              disabled={busy}
              onClick={() => void forget(candidate)}
            >
              Forget
            </button>
          </li>
        ))}
      </ul>
      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  )
}
