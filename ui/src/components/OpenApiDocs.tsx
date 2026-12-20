import type { RapiDocElement } from 'rapidoc'
import { LoaderCircle } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { openDocumentationUrl } from '../api'
import type { Theme } from '../theme'

export type OpenApiDocsProps = {
  spec: unknown
  theme: Theme
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The OpenAPI document could not be rendered.'
}

export default function OpenApiDocs({ spec, theme }: OpenApiDocsProps) {
  const hostRef = useRef<HTMLDivElement | null>(null)
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    const host = hostRef.current
    if (!host) return
    host.replaceChildren()
    const brand = theme === 'light' ? '#4f7d00' : theme === 'contrast' ? '#ffe600' : '#c7f56b'
    const scheme = theme === 'light' ? 'light' : 'dark'
    void import('rapidoc')
      .then(() => {
        if (cancelled || !host.isConnected) return
        setError(null)
        const element = document.createElement('rapi-doc') as RapiDocElement
        const attributes: Record<string, string> = {
          'allow-try': 'false',
          'allow-authentication': 'false',
          'allow-server-selection': 'false',
          'allow-spec-url-load': 'false',
          'allow-spec-file-load': 'false',
          'allow-spec-file-download': 'false',
          'allow-search': 'true',
          'persist-auth': 'false',
          'mcp': 'false',
          'mock-server': 'false',
          'show-header': 'false',
          'show-info': 'true',
          'show-components': 'true',
          'show-method-in-nav-bar': 'as-colored-text',
          'nav-item-overflow': 'wrap',
          'layout': 'column',
          'render-style': 'read',
          'sort-endpoints-by': 'path',
          'theme': brand,
          'color-scheme': scheme,
        }
        for (const [name, value] of Object.entries(attributes)) {
          element.setAttribute(name, value)
        }
        element.style.width = '100%'
        element.style.height = '100%'
        element.style.display = 'block'
        const rootStyle = getComputedStyle(document.documentElement)
        const inherited: Record<string, string> = {
          '--background': 'var(--panel)',
          '--foreground': 'var(--ink-body)',
          '--heading-color': 'var(--ink-primary)',
          '--sidebar': 'var(--code-bg)',
          '--sidebar-foreground': 'var(--ink-primary)',
          '--font-sans': rootStyle.getPropertyValue('--font-sans').trim(),
          '--font-mono': rootStyle.getPropertyValue('--font-mono').trim(),
        }
        if (!inherited['--font-sans']) delete inherited['--font-sans']
        if (!inherited['--font-mono']) delete inherited['--font-mono']
        for (const [token, value] of Object.entries(inherited)) {
          element.style.setProperty(token, value)
        }
        host.appendChild(element)
        try {
          const result = element.loadSpec(JSON.parse(JSON.stringify(spec)) as unknown)
          if (result && typeof result.catch === 'function') {
            void result.catch((reason: unknown) => {
              if (!cancelled) setError(errorMessage(reason))
            })
          }
        } catch (reason) {
          setError(errorMessage(reason))
        }
        setLoading(false)
      })
      .catch((reason: unknown) => {
        if (cancelled) return
        setError(errorMessage(reason))
        setLoading(false)
      })

    const interceptClick = (event: MouseEvent) => {
      const anchor = event
        .composedPath()
        .find((node): node is HTMLAnchorElement => node instanceof HTMLAnchorElement)
      if (!anchor) return
      const href = anchor.getAttribute('href')
      if (!href || href.startsWith('#')) return
      event.preventDefault()
      event.stopPropagation()
      try {
        const url = new URL(href, window.location.href)
        if (url.protocol === 'http:' || url.protocol === 'https:') {
          void openDocumentationUrl(url.toString()).catch(() => undefined)
        }
      } catch {
        // A malformed or non-web link is not opened from documentation.
      }
    }
    host.addEventListener('click', interceptClick, true)
    return () => {
      cancelled = true
      host.removeEventListener('click', interceptClick, true)
      host.replaceChildren()
    }
  }, [spec, theme])

  return (
    <div className="api-docs-view" aria-label="OpenAPI documentation">
      {loading ? (
        <div className="api-docs-loading" role="status">
          <LoaderCircle className="spin" size={16} aria-hidden="true" />
          Loading the OpenAPI renderer…
        </div>
      ) : null}
      {error ? (
        <div className="api-docs-error" role="alert">
          {error}
        </div>
      ) : null}
      <div ref={hostRef} className="api-docs-host" />
    </div>
  )
}
