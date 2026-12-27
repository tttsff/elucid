import { useState } from 'react'
import type { AgentChangeSetDecision, AgentChangeSetView } from '../types'

export function ChangeSetReview({
  view,
  busy,
  onDecision,
}: {
  view: AgentChangeSetView
  busy: boolean
  onDecision: (decision: AgentChangeSetDecision) => void
}) {
  const [selected, setSelected] = useState<Set<string>>(
    () => new Set(view.hunks.map((hunk) => hunk.id)),
  )
  return (
    <section className="change-set-review" aria-label="Review change set">
      <h3>{view.path}</h3>
      <p>Base {view.baseHash} · {view.format.lineEnding}{view.format.bom ? ' · BOM' : ''}</p>
      {view.secretWarning ? <p role="alert">Possible secret in proposed content</p> : null}
      <ul>
        {view.hunks.map((hunk) => (
          <li key={hunk.id}>
            <label>
              <input
                type="checkbox"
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
      <button type="button" disabled={busy} onClick={() => onDecision('deny')}>
        Deny
      </button>
      <button
        type="button"
        disabled={busy || selected.size === 0}
        onClick={() => onDecision({ apply: { hunkIds: [...selected] } })}
      >
        Apply selected
      </button>
    </section>
  )
}
