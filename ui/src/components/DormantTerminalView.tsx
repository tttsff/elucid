import { useState } from 'react'
import { stripTerminalAnsi, type DormantTerminalHistory } from '../terminal/history'

export function DormantTerminalView({
  tab,
  projectRoot,
  onStart,
  onClear,
}: {
  tab: { id: string; title: string; cwd: string; history?: DormantTerminalHistory }
  projectRoot: string
  onStart: (cwd: string) => void
  onClear: (id: string) => void
}) {
  const [query, setQuery] = useState('')
  const history = stripTerminalAnsi(tab.history?.data ?? '')
  const visible = query ? history.split('\n').filter((line) => line.includes(query)) : history.split('\n')
  return (
    <section className="dormant-terminal" aria-label={`Dormant terminal ${tab.title}`}>
      <p role="status">
        Saved from the previous Elucid session; no shell is running.
      </p>
      <p>Saved cwd: {tab.cwd || projectRoot}</p>
      <input
        aria-label="Search dormant history"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
      />
      <pre>{visible.join('\n')}</pre>
      <button type="button" onClick={() => void navigator.clipboard?.writeText(history)}>
        Copy history
      </button>
      <button type="button" onClick={() => onStart(tab.cwd || projectRoot)}>
        Start shell
      </button>
      <button
        type="button"
        onClick={() => {
          onClear(tab.id)
          onStart(tab.cwd || projectRoot)
        }}
      >
        Start and clear history
      </button>
    </section>
  )
}
