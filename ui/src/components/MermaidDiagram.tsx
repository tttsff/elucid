import { useEffect, useState } from 'react'
import { renderMermaid } from '../mermaid/client'
import type { MermaidResult } from '../mermaid/render'

/** Smallest share of its natural size a wide diagram shrinks to before it scrolls. */
const MIN_SCALE = 0.6

export function MermaidDiagram({ source }: { source: string }) {
  const [drawn, setDrawn] = useState<{ source: string; result: MermaidResult } | null>(null)

  useEffect(() => {
    let controller = new AbortController()
    const draw = () => {
      controller.abort()
      controller = new AbortController()
      const { signal } = controller
      void renderMermaid(source, signal).then((result) => {
        if (result && !signal.aborted) setDrawn({ source, result })
      })
    }
    draw()
    // The colours are read from the active theme's design tokens.
    const observer = new MutationObserver(draw)
    observer.observe(document.documentElement, { attributeFilter: ['data-theme'] })
    return () => {
      observer.disconnect()
      controller.abort()
    }
  }, [source])

  const result = drawn?.source === source ? drawn.result : null
  if (!result) {
    return (
      <p className="mermaid-diagram-status" role="status">
        Drawing diagram…
      </p>
    )
  }
  if (!result.ok) {
    return (
      <>
        <div className="mermaid-diagram-error" role="alert">
          <strong>This Mermaid diagram could not be drawn</strong>
          <pre>{result.message}</pre>
        </div>
        <pre>
          <code className="language-mermaid">{source}</code>
        </pre>
      </>
    )
  }
  // An <img> never runs scripts or loads anything external, whatever the SVG contains.
  return (
    <div className="mermaid-diagram">
      <img
        src={`data:image/svg+xml;charset=utf-8,${encodeURIComponent(result.svg)}`}
        alt={result.label}
        width={result.width}
        height={result.height}
        style={{ minWidth: result.width * MIN_SCALE }}
        decoding="async"
      />
    </div>
  )
}
