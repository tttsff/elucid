import { CircleAlert, LoaderCircle } from 'lucide-react'
import { useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { getLanguageServers, setLanguageServer } from '../api'
import type { LanguageServerState, LanguageServerStatus } from '../types'

export type LanguageServersPanelProps = {
  active: boolean
  revision: string
}

type LoadedServers = {
  key: string
  servers: LanguageServerStatus[]
  error: string | null
}

const STATE_LABELS: Record<LanguageServerState, string> = {
  disabled: 'Disabled',
  missing: 'Missing',
  idle: 'Idle',
  starting: 'Starting',
  ready: 'Ready',
  failed: 'Failed',
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function ServerRow({
  server,
  busy,
  onApply,
}: {
  server: LanguageServerStatus
  busy: boolean
  onApply: (id: string, enabled: boolean, command: string) => Promise<void>
}) {
  const [enabled, setEnabled] = useState(server.enabled)
  const [command, setCommand] = useState(server.configuredCommand ?? '')

  useEffect(() => {
    setEnabled(server.enabled)
    setCommand(server.configuredCommand ?? '')
  }, [server.id, server.enabled, server.configuredCommand])

  return (
    <form
      className="language-server-row"
      role="group"
      aria-label={`${server.name} settings`}
      onSubmit={(event) => {
        event.preventDefault()
        if (busy) return
        if (command.trim().length === 0) setCommand('')
        void onApply(server.id, enabled, command)
      }}
    >
      <header className="language-server-header">
        <div className="language-server-heading">
          <h4>{server.name}</h4>
          <span className="language-server-languages">
            {server.languages.length > 0 ? server.languages.join(', ') : '—'}
          </span>
        </div>
        <span
          className={`language-server-state is-${server.state}`}
          aria-label={`State: ${STATE_LABELS[server.state]}`}
        >
          {STATE_LABELS[server.state]}
        </span>
      </header>

      <dl className="language-server-details">
        <div>
          <dt>Executable</dt>
          <dd>{server.executable ?? 'Not detected'}</dd>
        </div>
        <div>
          <dt>Effective command</dt>
          <dd>{server.effectiveCommand}</dd>
        </div>
        {server.reason ? (
          <div className="language-server-reason">
            <dt>Reason</dt>
            <dd>{server.reason}</dd>
          </div>
        ) : null}
      </dl>

      <div className="language-server-fields">
        <label className="language-server-enable">
          <input
            type="checkbox"
            checked={enabled}
            aria-label={`Enable ${server.name}`}
            onChange={(event) => setEnabled(event.target.checked)}
          />
          <span>Enabled</span>
        </label>
        <label className="language-server-command">
          <span>Command override</span>
          <input
            type="text"
            value={command}
            aria-label={`Command for ${server.name}`}
            placeholder={server.defaultCommand}
            spellCheck={false}
            onChange={(event) => setCommand(event.target.value)}
          />
        </label>
        <Button
          type="submit"
          variant="secondary"
          size="sm"
          aria-label={`Apply ${server.name}`}
          aria-disabled={busy}
        >
          {busy ? 'Applying…' : 'Apply'}
        </Button>
      </div>
      <p className="language-server-default">
        Default: <code>{server.defaultCommand}</code>
      </p>
    </form>
  )
}

export function LanguageServersPanel({
  active,
  revision,
}: LanguageServersPanelProps) {
  const [loaded, setLoaded] = useState<LoadedServers | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [busyServerId, setBusyServerId] = useState<string | null>(null)
  const [refreshToken, setRefreshToken] = useState(0)
  const requestKey = `${revision}:${refreshToken}`
  const servers = loaded?.servers ?? []
  const loading = active && loaded?.key !== requestKey
  const loadError = loaded?.error ?? null

  useEffect(() => {
    if (!active) return
    let current = true
    const key = requestKey
    void getLanguageServers()
      .then((next) => {
        if (!current) return
        setLoaded({ key, servers: next, error: null })
      })
      .catch((error) => {
        if (!current) return
        setLoaded((previous) => ({
          key,
          servers: previous?.servers ?? [],
          error: errorMessage(error),
        }))
      })
    return () => {
      current = false
    }
  }, [active, requestKey])

  async function apply(serverId: string, enabled: boolean, command: string) {
    setActionError(null)
    setBusyServerId(serverId)
    try {
      const next = await setLanguageServer({
        id: serverId,
        enabled,
        command: command.trim().length === 0 ? null : command,
      })
      setLoaded((current) => ({
        key: requestKey,
        servers: next,
        error: current?.error ?? null,
      }))
      setRefreshToken((value) => value + 1)
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setBusyServerId(null)
    }
  }

  return (
    <section className="index-section language-servers" aria-label="Language servers">
      <div className="index-section-heading">
        <h3>Language servers</h3>
        <span>{servers.length}</span>
      </div>
      <p className="index-muted language-servers-note">
        Optional servers are user-installed tools. Engine never downloads them or runs
        commands supplied by the repository.
      </p>

      {loadError ? (
        <div className="index-banner is-error" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          <span>Could not load language servers: {loadError}</span>
          <Button
            variant="outline"
            size="xs"
            aria-label="Retry language servers"
            onClick={() => setRefreshToken((value) => value + 1)}
          >
            Retry
          </Button>
        </div>
      ) : null}

      {actionError ? (
        <p className="index-banner is-error" role="alert">
          <CircleAlert size={15} aria-hidden="true" />
          {actionError}
        </p>
      ) : null}

      {loading && servers.length === 0 ? (
        <div className="index-loading" role="status">
          <LoaderCircle size={16} aria-hidden="true" className="index-spin" />
          Loading language servers…
        </div>
      ) : null}

      {!loading && servers.length === 0 && !loadError ? (
        <p className="index-muted">No language servers reported.</p>
      ) : null}

      {servers.length > 0 ? (
        <div className="language-server-list">
          {servers.map((server) => (
            <ServerRow
              key={server.id}
              server={server}
              busy={busyServerId === server.id}
              onApply={apply}
            />
          ))}
        </div>
      ) : null}
    </section>
  )
}
