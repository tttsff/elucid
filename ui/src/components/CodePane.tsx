import { CircleAlert, FileCode2, LoaderCircle } from 'lucide-react'
import type { SourceContent, SourceRef } from '../types'

export type CodePaneProps = {
  source: SourceContent | null
  location: SourceRef | null
  loading?: boolean
  error?: string | null
}

export function CodePane({
  source,
  location,
  loading = false,
  error,
}: CodePaneProps) {
  const lines = source ? source.content.split(/\r?\n/) : []
  const locationLabel = location
    ? `${location.path}:${location.startLine}`
    : 'No source selected'

  return (
    <section className="pane code-pane" aria-label="Source code">
      <header className="pane-header">
        <div>
          <p className="pane-kicker">Read-only</p>
          <h2 className="pane-title">Code</h2>
        </div>
        <span className="pane-count code-location">{locationLabel}</span>
      </header>

      {!location ? (
        <div className="empty-state code-empty">
          <span className="empty-icon" aria-hidden="true">
            <FileCode2 size={18} />
          </span>
          <h3>Unknown location</h3>
          <p>
            This step is real evidence, but its code location could not be
            resolved.
          </p>
        </div>
      ) : loading && !source ? (
        <div className="empty-state code-empty" role="status">
          <span className="empty-icon" aria-hidden="true">
            <LoaderCircle className="spin" size={18} />
          </span>
          <h3>Reading source…</h3>
          <p>{location.path}</p>
        </div>
      ) : error ? (
        <div className="empty-state code-empty" role="alert">
          <span className="empty-icon" aria-hidden="true">
            <CircleAlert size={18} />
          </span>
          <h3>Source unavailable</h3>
          <p>{error}</p>
        </div>
      ) : !source ? (
        <div className="empty-state code-empty" role="status">
          <span className="empty-icon" aria-hidden="true">
            <FileCode2 size={18} />
          </span>
          <h3>Source unavailable</h3>
          <p>{location.path}</p>
        </div>
      ) : (
        <div className="code-scroll">
          <div className="code-lines">
            {lines.map((line, index) => {
              const lineNumber = index + 1
              const highlighted = lineNumber === location.startLine
              return (
                <div
                  key={lineNumber}
                  className="code-line"
                  data-line={lineNumber}
                  data-highlighted={highlighted ? 'true' : undefined}
                  aria-current={highlighted ? 'location' : undefined}
                >
                  <span
                    className="line-number"
                    data-line-number={lineNumber}
                    aria-hidden="true"
                  >
                    {lineNumber}
                  </span>
                  <code className="line-code">{line}</code>
                </div>
              )
            })}
          </div>
        </div>
      )}
    </section>
  )
}
