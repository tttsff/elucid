import { CircleAlert, LoaderCircle } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import {
  getLanguageServers,
  setLanguageServer,
  subscribeEditorLsp,
} from '../api'
import type { LanguageServerState, LanguageServerStatus } from '../types'
import { editorLspClient } from '../lspClient'

export type LanguageServersPanelProps = {
  active: boolean
  revision: string
  projectRoot?: string | null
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
  editorState,
  onStart,
  onStop,
  onGrant,
  onDecline,
}: {
  server: LanguageServerStatus
  busy: boolean
  editorState?: string
  onApply: (id: string, enabled: boolean, command: string) => Promise<void>
  onStart: (id: string) => Promise<void>
  onStop: (id: string) => Promise<void>
  onGrant: (id: string) => Promise<void>
  onDecline: (id: string) => Promise<void>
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
      <div className="language-server-editor-controls">
        <span aria-live="polite">
          Editor: {editorState ?? 'stopped'}
        </span>
        <Button
          type="button"
          variant="outline"
          size="xs"
          aria-label={`Start editor for ${server.name}`}
          disabled={busy || editorState === 'starting' || editorState === 'ready'}
          onClick={() => void onStart(server.id)}
        >
          Start editor
        </Button>
        <Button
          type="button"
          variant="secondary"
          size="xs"
          aria-label={`Allow editor for ${server.name}`}
          disabled={busy}
          onClick={() => void onGrant(server.id)}
        >
          Allow & start
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          aria-label={`Decline editor for ${server.name}`}
          disabled={busy}
          onClick={() => void onDecline(server.id)}
        >
          Decline
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          aria-label={`Stop editor for ${server.name}`}
          disabled={busy}
          onClick={() => void onStop(server.id)}
        >
          Stop editor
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
  projectRoot = null,
}: LanguageServersPanelProps) {
  const [loaded, setLoaded] = useState<LoadedServers | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [busyServerId, setBusyServerId] = useState<string | null>(null)
  const [refreshToken, setRefreshToken] = useState(0)
  const [editorStates, setEditorStates] = useState<Record<string, string>>({})
  const [approvalServer, setApprovalServer] =
    useState<LanguageServerStatus | null>(null)
  const notNowRef = useRef<HTMLButtonElement>(null)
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

  useEffect(() => {
    if (!active) return
    let current = true
    void subscribeEditorLsp((event) => {
      if (!current) return
      const kind =
        typeof event.event === 'string'
          ? event.event
          : Object.keys(event.event ?? {})[0]
      const state =
        kind === 'ready'
          ? 'ready'
          : kind === 'error'
            ? 'error'
            : kind === 'closed'
              ? 'stopped'
              : null
      if (state) {
        setEditorStates((previous) => ({
          ...previous,
          [event.serverId]: state,
        }))
      }
    }).catch((error) => setActionError(errorMessage(error)))
    return () => {
      current = false
    }
  }, [active])

  async function start(serverId: string) {
    setActionError(null)
    setBusyServerId(serverId)
    try {
      await editorLspClient.start(serverId)
      setEditorStates((previous) => ({ ...previous, [serverId]: 'starting' }))
    } catch (error) {
      const message = errorMessage(error)
      setActionError(message)
      if (message.includes('approval required')) {
        const server = servers.find((candidate) => candidate.id === serverId)
        if (server) setApprovalServer(server)
      }
    } finally {
      setBusyServerId(null)
    }
  }

  async function stop(serverId: string) {
    setActionError(null)
    setBusyServerId(serverId)
    try {
      await editorLspClient.stop(serverId)
      setEditorStates((previous) => ({ ...previous, [serverId]: 'stopped' }))
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setBusyServerId(null)
    }
  }

  async function grant(serverId: string) {
    setActionError(null)
    setBusyServerId(serverId)
    try {
      await editorLspClient.setTrust(serverId, 'granted')
      await editorLspClient.start(serverId)
      setEditorStates((previous) => ({ ...previous, [serverId]: 'starting' }))
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setBusyServerId(null)
    }
  }

  async function decline(serverId: string) {
    setActionError(null)
    setBusyServerId(serverId)
    try {
      await editorLspClient.setTrust(serverId, 'declined')
      await editorLspClient.stop(serverId)
      setEditorStates((previous) => ({ ...previous, [serverId]: 'stopped' }))
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setBusyServerId(null)
    }
  }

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

  useEffect(() => {
    if (approvalServer) notNowRef.current?.focus()
  }, [approvalServer])

  return (
    <section className="index-section language-servers" aria-label="Language servers">
      <div className="index-section-heading">
        <h3>Language servers</h3>
        <span>{servers.length}</span>
      </div>
      <p className="index-muted language-servers-note">
        Optional servers are user-installed tools. Elucid never downloads them or runs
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
              editorState={editorStates[server.id]}
              onStart={start}
              onStop={stop}
              onGrant={grant}
              onDecline={decline}
            />
          ))}
        </div>
      ) : null}
      {approvalServer ? (
        <div
          className="language-server-approval-backdrop"
          role="presentation"
          onClick={() => setApprovalServer(null)}
        >
          <div
            role="dialog"
            aria-modal="true"
            aria-labelledby="language-server-approval-title"
            className="language-server-approval"
            onClick={(event) => event.stopPropagation()}
          >
            <h3 id="language-server-approval-title">
              Allow {approvalServer.name} in this project?
            </h3>
            <p>
              The server may read project configuration, run project toolchains,
              write caches/build outputs, access the network and use your OS
              authority without sandboxing.
            </p>
            <dl>
              <dt>Executable</dt>
              <dd>{approvalServer.executable ?? 'Not detected'}</dd>
              <dt>Command</dt>
              <dd><code>{approvalServer.effectiveCommand}</code></dd>
              <dt>Project</dt>
              <dd>{projectRoot ?? 'Current project'}</dd>
            </dl>
            <div className="language-server-approval-actions">
              <Button
                ref={notNowRef}
                type="button"
                variant="secondary"
                onClick={() => {
                  const server = approvalServer
                  setApprovalServer(null)
                  void decline(server.id)
                }}
              >
                Not now
              </Button>
              <Button
                type="button"
                onClick={() => {
                  const server = approvalServer
                  setApprovalServer(null)
                  void grant(server.id)
                }}
              >
                Allow in this project
              </Button>
            </div>
          </div>
        </div>
      ) : null}
    </section>
  )
}
