import { History, LoaderCircle, RefreshCw, ShieldCheck, Trash2, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  clearApiHistory,
  getApiHistory,
  getApiTrustedOrigins,
  revokeApiOrigin,
} from '../api'
import { addressClassLabel, errorMessage, formatBytes, formatTimestamp, statusTone } from '../apiFormat'
import type { ApiHistoryEntry, ApiOriginGrant } from '../types'
import { Button } from './ui/button'
import { confirmAction } from '../confirm'

export type ApiHistoryPanelProps = {
  onError: (message: string | null) => void
}

export function ApiHistoryPanel({ onError }: ApiHistoryPanelProps) {
  const [history, setHistory] = useState<ApiHistoryEntry[]>([])
  const [origins, setOrigins] = useState<ApiOriginGrant[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [revision, setRevision] = useState(0)

  useEffect(() => {
    let cancelled = false
    void Promise.all([getApiHistory(), getApiTrustedOrigins()])
      .then(([nextHistory, nextOrigins]) => {
        if (cancelled) return
        setHistory(nextHistory)
        setOrigins(nextOrigins)
        setLoading(false)
        setError(null)
      })
      .catch((reason: unknown) => {
        if (cancelled) return
        setError(errorMessage(reason, 'The API history could not be loaded.'))
        setLoading(false)
      })
    return () => {
      cancelled = true
    }
  }, [revision])

  function refresh() {
    setLoading(true)
    setError(null)
    setRevision((current) => current + 1)
  }

  async function handleClearHistory() {
    if (!(await confirmAction('Clear all stored API request history for this project?'))) return
    setBusy('history')
    setError(null)
    onError(null)
    try {
      const next = await clearApiHistory()
      setHistory(next)
    } catch (reason) {
      setError(errorMessage(reason, 'The API history could not be cleared.'))
    } finally {
      setBusy(null)
    }
  }

  async function handleRevoke(origin: string) {
    setBusy(origin)
    setError(null)
    try {
      const next = await revokeApiOrigin(origin)
      setOrigins(next)
    } catch (reason) {
      setError(errorMessage(reason, 'The trusted origin could not be revoked.'))
    } finally {
      setBusy(null)
    }
  }

  return (
    <div className="api-history-view">
      <div className="api-view-intro">
        <div>
          <p className="api-view-kicker">History and trust</p>
          <h3>What Elucid remembers about API traffic</h3>
          <p className="api-muted">
            History keeps request metadata, a redacted URL, status, duration and byte count.
            Request bodies, response bodies, headers and resolved variables are never stored.
          </p>
        </div>
        <Button variant="outline" size="sm" onClick={refresh} disabled={loading}>
          <RefreshCw size={14} aria-hidden="true" />
          Refresh
        </Button>
      </div>

      {error ? (
        <div className="api-alert api-alert-error" role="alert">
          <span>{error}</span>
        </div>
      ) : null}

      {loading ? (
        <div className="api-state" role="status">
          <LoaderCircle className="spin" size={18} aria-hidden="true" />
          Loading API history…
        </div>
      ) : (
        <>
          <section className="api-history-section" aria-labelledby="api-history-title">
            <div className="api-section-head">
              <div>
                <p className="api-view-kicker">Requests</p>
                <h4 id="api-history-title">Recent traffic</h4>
              </div>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => void handleClearHistory()}
                disabled={history.length === 0 || busy === 'history'}
              >
                <Trash2 size={14} aria-hidden="true" />
                Clear history
              </Button>
            </div>
            {history.length === 0 ? (
              <div className="api-empty-card">
                <History size={18} aria-hidden="true" />
                <p>No API requests have been recorded for this project yet.</p>
              </div>
            ) : (
              <div className="api-history-list">
                {history.map((entry) => (
                  <article key={entry.id} className="api-history-row">
                    <div className="api-history-topline">
                      <span className={`api-method api-method-${entry.method.toLowerCase()}`}>
                        {entry.method}
                      </span>
                      <span className={`api-status api-status-${statusTone(entry.status)}`}>
                        {entry.status === null ? 'Failed' : `${entry.status} ${entry.statusText ?? ''}`}
                      </span>
                      <span className="api-history-time">{formatTimestamp(entry.timestampMs)}</span>
                    </div>
                    <code className="api-history-url">{entry.url}</code>
                    <div className="api-history-meta">
                      {entry.title ? <span>{entry.title}</span> : null}
                      <span>{entry.durationMs} ms</span>
                      <span>{formatBytes(entry.responseBytes)}</span>
                      {entry.error ? <span className="api-inline-error">{entry.error}</span> : null}
                    </div>
                  </article>
                ))}
              </div>
            )}
          </section>

          <section className="api-history-section" aria-labelledby="api-origins-title">
            <div className="api-section-head">
              <div>
                <p className="api-view-kicker">Approvals</p>
                <h4 id="api-origins-title">Trusted origins</h4>
              </div>
            </div>
            <p className="api-muted api-section-copy">
              A trusted origin skips the per-request confirmation for its address class. Revoke
              trust here and the next request to that origin asks again.
            </p>
            {origins.length === 0 ? (
              <div className="api-empty-card">
                <ShieldCheck size={18} aria-hidden="true" />
                <p>No API origins are trusted yet. Each new origin asks before Elucid sends.</p>
              </div>
            ) : (
              <div className="api-origin-list">
                {origins.map((origin) => (
                  <div key={origin.origin} className="api-origin-row">
                    <div>
                      <code className="api-origin-name">{origin.origin}</code>
                      <p className="api-muted">
                        {origin.classes.map(addressClassLabel).join(' · ')} · trusted{' '}
                        {formatTimestamp(origin.approvedAtMs)}
                      </p>
                    </div>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => void handleRevoke(origin.origin)}
                      disabled={busy === origin.origin}
                      aria-label={`Revoke trust for ${origin.origin}`}
                    >
                      {busy === origin.origin ? (
                        <LoaderCircle className="spin" size={14} aria-hidden="true" />
                      ) : (
                        <X size={14} aria-hidden="true" />
                      )}
                      Revoke
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </section>
        </>
      )}
    </div>
  )
}
