import { ExternalLink, Globe, LoaderCircle } from 'lucide-react'
import type { SessionInfo } from '../types'
import { Button } from '@/components/ui/button'

export type PreviewPaneProps = {
  session: SessionInfo | null
  opening: boolean
  disabled: boolean
  error: string | null
  onOpen: (url: string) => void
}

export function PreviewPane({
  session,
  opening,
  disabled,
  error,
  onOpen,
}: PreviewPaneProps) {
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
          <p>
            Start a manual session to open the preview in your browser. M0 uses
            the system browser, not an embedded frame.
          </p>
        </div>
      ) : (
        <>
          <div className="preview-url-box">
            <span className="preview-url-label">Live URL</span>
            <code className="preview-url">{session.previewUrl}</code>
          </div>
          <div className="preview-meta">
            <span>Session</span>
            <code title={session.sessionId}>{session.sessionId}</code>
          </div>
          <Button
            type="button"
            variant="outline"
            className="preview-button"
            disabled={opening || disabled}
            aria-busy={opening}
            onClick={() => onOpen(session.previewUrl)}
          >
            {opening ? (
              <LoaderCircle className="spin" aria-hidden="true" />
            ) : (
              <ExternalLink aria-hidden="true" />
            )}
            {opening ? 'Opening…' : 'Open in browser'}
          </Button>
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
