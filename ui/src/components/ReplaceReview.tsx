import type { ReplaceOutcome, ReplacePlan } from '../types'
import { Button } from './ui/button'

function matchLabel(count: number): string {
  return `${count} ${count === 1 ? 'match' : 'matches'}`
}

export function ReplaceReview({
  plan,
  busy,
  onApply,
  onUndo,
  onCancel,
  outcome = null,
  undone = false,
  error = null,
}: {
  plan: ReplacePlan
  busy: boolean
  onApply: () => void
  onUndo: () => void
  onCancel: () => void
  outcome?: ReplaceOutcome | null
  undone?: boolean
  error?: string | null
}) {
  const files = new Set(plan.matches.map((item) => item.path))
  const fileLabel = `${files.size} ${files.size === 1 ? 'file' : 'files'}`
  return (
    <section className="replace-review" aria-label="Review literal replace">
      <header className="replace-review-head">
        <span className="replace-review-title">Literal replace</span>
        <span className="replace-review-count">
          {matchLabel(plan.matches.length)} in {fileLabel}
        </span>
      </header>
      <p className="replace-review-change">
        <code>{plan.query.query}</code>
        <span aria-hidden="true">→</span>
        <code className="replace-review-replacement">
          {plan.replacement.length > 0 ? plan.replacement : '(remove)'}
        </code>
        {plan.query.caseSensitive ? (
          <span className="replace-review-option">match case</span>
        ) : null}
        {plan.query.wholeWord ? (
          <span className="replace-review-option">whole word</span>
        ) : null}
      </p>
      <p className="replace-review-note">
        {outcome
          ? `Replaced ${outcome.applied} ${outcome.applied === 1 ? 'match' : 'matches'}${
              outcome.skipped > 0
                ? `; ${outcome.skipped} other ${outcome.skipped === 1 ? 'file' : 'files'} unchanged`
                : ''
            }. Undo restores the exact files while this plan stays in the session.`
          : undone
            ? `Restored ${fileLabel} to their pre-replace content.`
            : 'Literal matching only; regex and hybrid modes never run. Nothing is written until you apply.'}
      </p>
      {error ? (
        <p className="replace-review-error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="replace-review-actions">
        {outcome ? (
          <>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={onUndo}
            >
              Undo
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={busy}
              onClick={onCancel}
            >
              Done
            </Button>
          </>
        ) : undone ? (
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={onCancel}
          >
            Close
          </Button>
        ) : (
          <>
            <Button
              type="button"
              size="sm"
              disabled={busy || plan.matches.length === 0}
              onClick={onApply}
            >
              {busy ? 'Replacing…' : 'Apply replace'}
            </Button>
            <Button
              type="button"
              size="sm"
              variant="outline"
              disabled={busy}
              onClick={onCancel}
            >
              Cancel
            </Button>
          </>
        )}
      </div>
    </section>
  )
}
