import { CheckCircle2, CircleAlert, LoaderCircle, Play, ShieldAlert, Square, XCircle } from 'lucide-react'
import type { ApiCheckResult, ApiPreparedView } from '../types'
import { Button } from './ui/button'

export type ApiRunOutcome = 'passed' | 'failed' | 'error' | 'skipped'

export type ApiRunRow = {
  requestId: string
  name: string
  method: string
  outcome: ApiRunOutcome
  status: number | null
  durationMs: number | null
  checks: ApiCheckResult[]
  error: string | null
}

export type ApiCollectionRunState = {
  collectionId: string
  collectionName: string
  total: number
  rows: ApiRunRow[]
  running: boolean
  stopped: boolean
  approval: ApiPreparedView | null
}

function runTotals(rows: ApiRunRow[]) {
  const count = (outcome: ApiRunOutcome) => rows.filter((row) => row.outcome === outcome).length
  return {
    passed: count('passed'),
    failed: count('failed'),
    errors: count('error'),
    skipped: count('skipped'),
  }
}

function OutcomeIcon({ outcome }: { outcome: ApiRunOutcome }) {
  if (outcome === 'passed') return <CheckCircle2 size={14} aria-hidden="true" />
  if (outcome === 'failed') return <XCircle size={14} aria-hidden="true" />
  return <CircleAlert size={14} aria-hidden="true" />
}

const OUTCOME_LABEL: Record<ApiRunOutcome, string> = {
  passed: 'Passed',
  failed: 'Failed',
  error: 'Error',
  skipped: 'Skipped',
}

export function ApiCollectionRun({
  run,
  onStop,
  onApprove,
  onCancelApproval,
  onClose,
  onSelectRequest,
}: {
  run: ApiCollectionRunState
  onStop: () => void
  onApprove: () => void
  onCancelApproval: () => void
  onClose: () => void
  onSelectRequest: (id: string) => void
}) {
  const totals = runTotals(run.rows)
  const done = run.rows.length
  const allPassed = !run.running && totals.failed === 0 && totals.errors === 0 && totals.skipped === 0
  return (
    <div className="api-run-view">
      <div className="api-view-intro">
        <div>
          <p className="api-view-kicker">Collection run</p>
          <h3>{run.collectionName}</h3>
          <p className="api-muted" role="status">
            {run.running
              ? `Running request ${Math.min(done + 1, run.total)} of ${run.total}…`
              : `${run.stopped ? 'Stopped after' : 'Ran'} ${done} of ${run.total} requests.`}
          </p>
        </div>
        <div className="api-run-actions">
          {run.running ? (
            <Button variant="outline" size="sm" onClick={onStop}>
              <Square size={13} aria-hidden="true" />
              Stop
            </Button>
          ) : (
            <Button variant="ghost" size="sm" onClick={onClose}>
              Close
            </Button>
          )}
        </div>
      </div>

      {!run.running ? (
        <p className={`api-run-summary${allPassed ? ' is-passed' : ' is-failed'}`} role="status">
          {allPassed ? <CheckCircle2 size={15} aria-hidden="true" /> : <XCircle size={15} aria-hidden="true" />}
          {totals.passed} passed · {totals.failed} failed · {totals.errors} error
          {totals.errors === 1 ? '' : 's'}
          {totals.skipped > 0 ? ` · ${totals.skipped} skipped` : ''}
        </p>
      ) : null}

      {run.approval ? (
        <div className="api-approval" role="group" aria-label="Destination approval">
          <div className="api-approval-copy">
            <ShieldAlert size={18} aria-hidden="true" />
            <div>
              <strong>Trust {run.approval.origin}?</strong>
              <p>
                The next request in this run contacts{' '}
                {run.approval.addressClasses.map((item) => item.label).join(', ') || 'an unknown address'}.
                Elucid remembers this approval for the project until you revoke it in History.
              </p>
            </div>
          </div>
          <div className="api-approval-actions">
            <Button size="sm" onClick={onApprove}>
              <ShieldAlert size={14} aria-hidden="true" />
              Trust and continue
            </Button>
            <Button variant="ghost" size="sm" onClick={onCancelApproval}>
              Stop run
            </Button>
          </div>
        </div>
      ) : null}

      <ol className="api-run-list">
        {run.rows.map((row) => (
          <li key={row.requestId} className={`api-run-row is-${row.outcome}`}>
            <div className="api-run-row-head">
              <span className={`api-run-outcome is-${row.outcome}`}>
                <OutcomeIcon outcome={row.outcome} />
                {OUTCOME_LABEL[row.outcome]}
              </span>
              <span className={`api-method api-method-${row.method.toLowerCase()}`}>{row.method}</span>
              <button
                type="button"
                className="api-run-request"
                onClick={() => onSelectRequest(row.requestId)}
              >
                {row.name}
              </button>
              <span className="api-run-meta">
                {row.status !== null ? row.status : ''}
                {row.durationMs !== null ? ` · ${row.durationMs} ms` : ''}
              </span>
            </div>
            {row.error ? <p className="api-inline-error">{row.error}</p> : null}
            {row.checks.length > 0 ? (
              <ul className="api-check-result-list">
                {row.checks.map((check) => (
                  <li key={check.id} className={check.passed ? 'is-passed' : 'is-failed'}>
                    {check.passed ? (
                      <CheckCircle2 size={13} aria-hidden="true" />
                    ) : (
                      <XCircle size={13} aria-hidden="true" />
                    )}
                    <span className="api-visually-hidden">{check.passed ? 'Passed:' : 'Failed:'}</span>
                    <span>{check.label}</span>
                    {!check.passed && check.actual !== null ? <code>got {check.actual}</code> : null}
                    {!check.passed && check.message ? (
                      <span className="api-muted">{check.message}</span>
                    ) : null}
                  </li>
                ))}
              </ul>
            ) : row.outcome === 'passed' || row.outcome === 'failed' ? (
              <p className="api-muted">No checks; judged by the status code.</p>
            ) : null}
          </li>
        ))}
        {run.running && !run.approval ? (
          <li className="api-run-row api-run-pending">
            <LoaderCircle className="spin" size={14} aria-hidden="true" />
            Sending…
          </li>
        ) : null}
      </ol>
      {run.rows.length === 0 && !run.running ? (
        <p className="api-muted">
          <Play size={13} aria-hidden="true" /> Nothing ran.
        </p>
      ) : null}
    </div>
  )
}
