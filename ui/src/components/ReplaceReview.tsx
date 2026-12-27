import type { ReplacePlan } from '../types'

export function ReplaceReview({
  plan,
  busy,
  onApply,
  onUndo,
  onCancel,
}: {
  plan: ReplacePlan
  busy: boolean
  onApply: () => void
  onUndo: () => void
  onCancel: () => void
}) {
  const files = new Set(plan.matches.map((item) => item.path))
  return (
    <section className="replace-review" aria-label="Review literal replace">
      <h3>Literal replace</h3>
      <p>
        {plan.query.query} → {plan.replacement} · {plan.matches.length} matches in {files.size} files
      </p>
      <p>Only literal matching is available; regex and hybrid modes never run.</p>
      <button type="button" disabled={busy} onClick={onApply}>
        Apply replace
      </button>
      <button type="button" disabled={busy} onClick={onUndo}>
        Undo
      </button>
      <button type="button" disabled={busy} onClick={onCancel}>
        Cancel
      </button>
    </section>
  )
}
