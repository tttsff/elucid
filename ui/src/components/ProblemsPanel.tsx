import { useMemo, useState } from 'react'
import type { LspDiagnostic } from '../lspClient'

export type ProblemItem = {
  path: string
  diagnostic: LspDiagnostic
}

const SEVERITY_LABELS: Record<number, string> = {
  1: 'Error',
  2: 'Warning',
  3: 'Information',
  4: 'Hint',
}

export function ProblemsPanel({
  items,
  onReveal,
}: {
  items: ProblemItem[]
  onReveal: (item: ProblemItem) => void
}) {
  const [severity, setSeverity] = useState<'all' | '1' | '2' | '3' | '4'>('all')
  const filtered = useMemo(
    () =>
      severity === 'all'
        ? items
        : items.filter((item) => item.diagnostic.severity === Number(severity)),
    [items, severity],
  )
  const groups = useMemo(() => {
    const result = new Map<string, ProblemItem[]>()
    for (const item of filtered) {
      result.set(item.path, [...(result.get(item.path) ?? []), item])
    }
    return [...result.entries()]
  }, [filtered])

  return (
    <section className="problems-panel" aria-label="Problems">
      <div className="problems-toolbar">
        <strong>Problems</strong>
        <span>{filtered.length}</span>
        <label>
          Severity{' '}
          <select
            aria-label="Filter problems by severity"
            value={severity}
            onChange={(event) =>
              setSeverity(event.target.value as typeof severity)
            }
          >
            <option value="all">All</option>
            <option value="1">Errors</option>
            <option value="2">Warnings</option>
            <option value="3">Information</option>
            <option value="4">Hints</option>
          </select>
        </label>
      </div>
      {filtered.length === 0 ? (
        <p className="index-muted">No problems reported.</p>
      ) : (
        <div className="problems-list">
          {groups.map(([path, group]) => (
            <section key={path} aria-label={path}>
              <h4>{path}</h4>
              <ul>
                {group.map((item, index) => {
                  const diagnostic = item.diagnostic
                  const line = (diagnostic.range?.start.line ?? 0) + 1
                  const column = (diagnostic.range?.start.character ?? 0) + 1
                  return (
                    <li key={`${diagnostic.message}-${line}-${column}-${index}`}>
                      <button
                        type="button"
                        onClick={() => onReveal(item)}
                        aria-label={`Reveal ${diagnostic.message} at ${path}:${line}:${column}`}
                      >
                        <span className={`problem-severity is-${diagnostic.severity}`}>
                          {SEVERITY_LABELS[diagnostic.severity] ?? 'Problem'}
                        </span>
                        <span>
                          {line}:{column} — {diagnostic.message}
                        </span>
                      </button>
                    </li>
                  )
                })}
              </ul>
            </section>
          ))}
        </div>
      )}
    </section>
  )
}
