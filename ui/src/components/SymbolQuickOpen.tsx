import { useEffect, useRef, useState } from 'react'
import { editorLspClient } from '../lspClient'
import { isImeKey } from '../imeComposition'

type SymbolResult = {
  name: string
  uri: string
  line: number
  character: number
}

type SymbolResponseItem = {
  name: string
  uri?: string
  line?: number
  character?: number
  location?: {
    uri: string
    range?: {
      start: { line: number; character: number }
    }
  }
}

function pathFromUri(root: string, uri: string): string {
  const prefix = `file://${root.replace(/\/$/, '')}/`
  if (!uri.startsWith(prefix)) return ''
  return decodeURIComponent(uri.slice(prefix.length))
}

export function SymbolQuickOpen({
  projectRoot,
  serverId,
  onClose,
  onReveal,
}: {
  projectRoot: string
  serverId: string
  onClose: () => void
  onReveal: (path: string, line: number, column: number) => void
}) {
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<SymbolResult[]>([])
  const [active, setActive] = useState(0)
  const [error, setError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => inputRef.current?.focus(), [])
  useEffect(() => {
    let cancelled = false
    const timer = setTimeout(() => {
      void editorLspClient
        .requestLsp<SymbolResponseItem[]>(serverId, 'workspace/symbol', { query })
        .then((items) => {
          if (cancelled) return
          setResults(
            (items ?? [])
              .map((item) => ({
                name: item.name,
                uri: item.location?.uri ?? item.uri ?? '',
                line: item.location?.range?.start.line ?? item.line ?? 0,
                character:
                  item.location?.range?.start.character ?? item.character ?? 0,
              }))
              .filter((item) => item.uri && item.name)
              .slice(0, 60),
          )
          setError(null)
        })
        .catch((reason: unknown) => {
          if (!cancelled) setError(String(reason))
        })
    }, 150)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [query, serverId])

  function reveal(item: SymbolResult) {
    const path = pathFromUri(projectRoot, item.uri)
    if (path) onReveal(path, item.line + 1, item.character + 1)
    onClose()
  }

  return (
    <div className="palette-backdrop" role="presentation" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Quick open symbols"
        className="palette quick-open"
        onClick={(event) => event.stopPropagation()}
      >
        <input
          ref={inputRef}
          value={query}
          aria-label="Symbol search"
          placeholder="Type a symbol name…"
          onChange={(event) => {
            setQuery(event.target.value)
            setActive(0)
          }}
          onKeyDown={(event) => {
            if (isImeKey(event)) return
            if (event.key === 'ArrowDown') {
              event.preventDefault()
              setActive((current) => Math.min(current + 1, results.length - 1))
            } else if (event.key === 'ArrowUp') {
              event.preventDefault()
              setActive((current) => Math.max(current - 1, 0))
            } else if (event.key === 'Enter' && results[active]) {
              event.preventDefault()
              reveal(results[active])
            } else if (event.key === 'Escape') {
              event.preventDefault()
              onClose()
            }
          }}
        />
        {error ? <p role="alert">{error}</p> : null}
        <ul role="listbox" aria-label="Symbols">
          {results.map((item, index) => (
            <li key={`${item.uri}-${item.name}-${index}`}>
              <button
                type="button"
                role="option"
                aria-selected={index === active}
                onMouseEnter={() => setActive(index)}
                onClick={() => reveal(item)}
              >
                {item.name} — {pathFromUri(projectRoot, item.uri)}:
                {item.line + 1}:{item.character + 1}
              </button>
            </li>
          ))}
        </ul>
      </div>
    </div>
  )
}
