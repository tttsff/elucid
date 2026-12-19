import { RotateCw, Square, Terminal } from 'lucide-react'
import type { ReadinessCheck, SessionInfo, SessionNodeInfo } from '../types'
import { Button } from '@/components/ui/button'

export type SessionPanelProps = {
  session: SessionInfo | null
  logs: string[]
  logsError: string | null
  selectedNodeId: string | null
  busy: boolean
  stopDisabled?: boolean
  error: string | null
  onSelectNode: (nodeId: string) => void
  onRestart: (nodeId: string) => void
  onStop: () => void
  onToggleValues: (enabled: boolean) => void
}

function readinessLabel(check: ReadinessCheck): string {
  switch (check.kind) {
    case 'tcp':
      return `TCP ${check.port} (${check.timeoutMs} ms)`
    case 'http':
      return `HTTP ${check.port}${check.path} (${check.timeoutMs} ms)`
    case 'log':
      return `Log "${check.pattern}" (${check.timeoutMs} ms)`
    case 'process':
      return `Process (${check.timeoutMs} ms)`
  }
}

function nodeStateLabel(node: SessionNodeInfo): string {
  return node.state.replaceAll('_', ' ')
}

export function SessionPanel({
  session,
  logs,
  logsError,
  selectedNodeId,
  busy,
  stopDisabled = false,
  error,
  onSelectNode,
  onRestart,
  onStop,
  onToggleValues,
}: SessionPanelProps) {
  if (!session) {
    return (
      <section className="session-panel" aria-label="Session">
        <header className="section-head">
          <p className="section-kicker">Processes</p>
          <h2 className="section-title">Session</h2>
        </header>
        <p className="session-empty">No session running.</p>
      </section>
    )
  }

  const selected =
    session.nodes.find((node) => node.id === selectedNodeId) ?? session.nodes[0] ?? null

  return (
    <section className="session-panel" aria-label="Session">
      <header className="section-head session-panel-head">
        <div>
          <p className="section-kicker">Processes</p>
          <h2 className="section-title">Session</h2>
        </div>
        <div className="session-head-actions">
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="session-values"
            aria-pressed={session.valuesMode}
            disabled={busy}
            title="Capture redacted request/response bodies for new requests in this session"
            onClick={() => onToggleValues(!session.valuesMode)}
          >
            {session.valuesMode ? 'Values on' : 'Values off'}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="session-stop"
            disabled={stopDisabled}
            onClick={onStop}
          >
            <Square aria-hidden="true" />
            Stop
          </Button>
        </div>
      </header>

      <ul className="session-nodes" aria-label="Session nodes">
        {session.nodes.map((node) => (
          <li key={node.id}>
            <button
              type="button"
              className={`session-node${selected?.id === node.id ? ' is-selected' : ''}`}
              aria-pressed={selected?.id === node.id}
              onClick={() => onSelectNode(node.id)}
            >
              <span className={`session-node-state state-${node.state}`}>
                {nodeStateLabel(node)}
              </span>
              <span className="session-node-label">{node.label}</span>
              {node.pid !== null ? <span className="session-node-pid">pid {node.pid}</span> : null}
              {Object.keys(node.ports).length > 0 ? (
                <span className="session-node-ports">
                  {Object.entries(node.ports)
                    .map(([name, port]) => `${name}:${port}`)
                    .join(' ')}
                </span>
              ) : null}
            </button>
          </li>
        ))}
      </ul>

      {session.prepLogs.length > 0 ? (
        <div className="session-prep-logs">
          <div className="session-logs-head">
            <span>Preparation logs</span>
            <span>{session.prepLogs.length} lines</span>
          </div>
          <pre className="session-logs" aria-label="Preparation logs">
            {session.prepLogs.join('\n')}
          </pre>
        </div>
      ) : null}

      {selected ? (
        <div className="session-detail">
          <div className="session-detail-head">
            <strong>{selected.label}</strong>
            {selected.restartable ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="session-restart"
                disabled={busy}
                onClick={() => onRestart(selected.id)}
              >
                <RotateCw aria-hidden="true" />
                Restart
              </Button>
            ) : null}
          </div>
          {selected.error ? (
            <p className="session-node-error" role="alert">
              {selected.error}
            </p>
          ) : null}
          <ul className="session-readiness">
            {selected.readiness.map((check) => (
              <li key={`${check.kind}-${'port' in check ? check.port : check.timeoutMs}`}>
                {readinessLabel(check)}
              </li>
            ))}
          </ul>
          <div className="session-logs-head">
            <span>
              <Terminal size={12} aria-hidden="true" /> Node logs
            </span>
            <span>{logs.length} lines</span>
          </div>
          {logsError ? (
            <p className="form-error" role="alert">
              {logsError}
            </p>
          ) : null}
          <pre className="session-logs" aria-label="Node logs">
            {logs.length > 0 ? logs.join('\n') : 'No output yet.'}
          </pre>
        </div>
      ) : null}

      {error ? (
        <p className="form-error" role="alert">
          {error}
        </p>
      ) : null}
    </section>
  )
}
