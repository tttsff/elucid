import { useState } from 'react'
import type { AgentChangeSetDecision, AgentChangeSetResult, AgentChangeSetView } from '../types'

export function HunkReview({
  view,
  busy,
  interrupted = false,
  result,
  onDecision,
}: {
  view: AgentChangeSetView
  busy: boolean
  interrupted?: boolean
  result?: AgentChangeSetResult | null
  onDecision: (decision: AgentChangeSetDecision) => void
}) {
  const [selected, setSelected] = useState<Set<string>>(
    () => new Set(view.hunks.map((hunk) => hunk.id)),
  )
  return (
    <section className="hunk-review" aria-label="Review hunks" aria-busy={busy}>
      <h3>{view.path}</h3>
      <p>
        {view.format.lineEnding}
        {view.format.bom ? ' · BOM' : ''}
        {view.format.finalNewline ? ' · final newline' : ''}
      </p>
      {view.secretWarning ? <p role="alert">Possible secret in proposed content</p> : null}
      {interrupted ? <p role="status">Interrupted by application exit</p> : null}
      {result ? (
        <p role="status">
          {result.status}: {result.applied} applied, {result.rejected} rejected
        </p>
      ) : null}
      <ul>
        {view.hunks.map((hunk) => (
          <li key={hunk.id}>
            <label>
              <input
                type="checkbox"
                disabled={interrupted}
                checked={selected.has(hunk.id)}
                onChange={() =>
                  setSelected((current) => {
                    const next = new Set(current)
                    if (next.has(hunk.id)) next.delete(hunk.id)
                    else next.add(hunk.id)
                    return next
                  })
                }
              />
              {hunk.old} → {hunk.new}
            </label>
          </li>
        ))}
      </ul>
      <div>
        <button type="button" disabled={busy || interrupted} onClick={() => onDecision('deny')}>
          Deny all
        </button>
        <button
          type="button"
          disabled={busy || interrupted}
          onClick={() => onDecision({ apply: { hunkIds: view.hunks.map((hunk) => hunk.id) } })}
        >
          Accept all
        </button>
        <button
          type="button"
          disabled={busy || interrupted || selected.size === 0}
          onClick={() => onDecision({ apply: { hunkIds: [...selected] } })}
        >
          Apply selected
        </button>
      </div>
    </section>
  )
}
