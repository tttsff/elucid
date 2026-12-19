import { useState } from 'react'
import {
  ExternalLink,
  Globe,
  LoaderCircle,
  RotateCw,
  TriangleAlert,
} from 'lucide-react'
import type { RecorderInjection, SessionInfo } from '../types'
import { Button } from '@/components/ui/button'

export type PreviewPaneProps = {
  session: SessionInfo | null
  opening: boolean
  disabled: boolean
  error: string | null
  onOpen: (url: string) => void
}

function previewFrameUrl(session: SessionInfo): string {
  const path = session.previewPath
  if (!path || path === '/') {
    return session.previewUrl
  }
  // Keep the iframe on the loopback preview origin: only a single-slash path is allowed.
  if (!path.startsWith('/') || path.startsWith('//')) {
    return session.previewUrl
  }
  try {
    return `${new URL(session.previewUrl).origin}${path}`
  } catch {
    return session.previewUrl
  }
}

function injectionLabel(injection: RecorderInjection | null): {
  label: string
  tone: string
} {
  switch (injection) {
    case 'injected':
      return { label: 'Recorder injected', tone: 'ready' }
    case 'missing_head':
      return { label: 'Injected without a head element', tone: 'warn' }
    case 'non_html':
      return { label: 'Page is not HTML', tone: 'muted' }
    case 'failed':
      return { label: 'Recorder injection failed', tone: 'error' }
    case null:
      return { label: 'Waiting for the first page', tone: 'muted' }
    default:
      return { label: 'Recorder status unavailable', tone: 'muted' }
  }
}

export function PreviewPane({
  session,
  opening,
  disabled,
  error,
  onOpen,
}: PreviewPaneProps) {
  const [reloadKey, setReloadKey] = useState(0)
  const previewAvailable =
    session?.capabilities.preview.state === 'available' && !!session.previewUrl
  const frameUrl = session ? previewFrameUrl(session) : ''
  const injection = injectionLabel(session?.recorderInjection ?? null)

  return (
    <section className="preview-section" aria-label="Preview">
      <header className="section-head">
        <p className="section-kicker">Loopback</p>
        <h2 className="section-title">Preview</h2>
      </header>

      {!session ? (
        <div className="preview-empty" role="status">
          <span className="preview-empty-icon" aria-hidden="true">
            <Globe size={17} />
          </span>
          <p>
            <strong>No session running</strong>
          </p>
          <p>Start a session to embed its local preview and record evidence.</p>
        </div>
      ) : (
        <>
          <div className="preview-url-box">
            <span className="preview-url-label">Live URL</span>
            <code className="preview-url">{frameUrl}</code>
          </div>
          <div className="preview-meta">
            <span>Session</span>
            <code title={session.sessionId}>{session.sessionId}</code>
          </div>
          <div className="preview-status" data-status={session.recorderInjection ?? 'pending'}>
            <span
              className={`preview-status-dot preview-status-${injection.tone}`}
              aria-hidden="true"
            />
            <span>{injection.label}</span>
          </div>

          {previewAvailable ? (
            <>
              <div className="preview-toolbar" role="toolbar" aria-label="Preview toolbar">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="preview-tool"
                  disabled={disabled}
                  onClick={() => setReloadKey((key) => key + 1)}
                >
                  <RotateCw aria-hidden="true" />
                  Reload
                </Button>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="preview-tool"
                  disabled={opening || disabled}
                  aria-busy={opening}
                  onClick={() => onOpen(session.previewUrl)}
                >
                  {opening ? (
                    <LoaderCircle className="spin" aria-hidden="true" />
                  ) : (
                    <ExternalLink aria-hidden="true" />
                  )}
                  {opening ? 'Opening…' : 'Open externally'}
                </Button>
              </div>
              <iframe
                key={`${session.sessionId}:${reloadKey}`}
                className="preview-frame"
                title="Application preview"
                src={frameUrl}
                sandbox="allow-scripts allow-same-origin allow-forms allow-popups allow-modals allow-downloads"
              />
            </>
          ) : (
            <div className="preview-fallback" role="status">
              <span className="preview-fallback-icon" aria-hidden="true">
                <TriangleAlert size={17} />
              </span>
              <p>
                <strong>No embeddable web preview</strong>
              </p>
              <p>
                This session has no preview target. Open the loopback URL or use
                the terminal view.
              </p>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="preview-tool"
                disabled={opening || disabled}
                aria-busy={opening}
                onClick={() => onOpen(session.previewUrl)}
              >
                {opening ? (
                  <LoaderCircle className="spin" aria-hidden="true" />
                ) : (
                  <ExternalLink aria-hidden="true" />
                )}
                {opening ? 'Opening…' : 'Open externally'}
              </Button>
            </div>
          )}
        </>
      )}

      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  )
}
