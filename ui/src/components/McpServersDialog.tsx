import { Dialog } from '@base-ui/react/dialog'
import { LoaderCircle, Plug, TriangleAlert, X } from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import {
  approveMcpServer,
  getMcpServers,
  removeMcpServer,
  saveMcpServer,
  setMcpServerEnabled,
  testMcpServer,
} from '../api'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type {
  McpServerView,
  McpTestResult,
  McpTransport,
} from '../types'

export type McpServersDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  onServersChange?: (servers: McpServerView[]) => void
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The MCP server settings could not be updated.'
}

function transportSummary(transport: McpTransport): string {
  if (transport.type === 'http') return transport.url
  return [transport.command, ...transport.args].join(' ')
}

function serverLabel(server: McpServerView): string {
  if (!server.approved) return 'Needs review'
  if (!server.enabled) return 'Approved · off'
  return 'On'
}

export function McpServersDialog({
  open,
  onOpenChange,
  onServersChange,
}: McpServersDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [servers, setServers] = useState<McpServerView[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [kind, setKind] = useState<'stdio' | 'http'>('stdio')
  const [command, setCommand] = useState('')
  const [args, setArgs] = useState('')
  const [url, setUrl] = useState('')
  const [secretName, setSecretName] = useState('')
  const [secretValue, setSecretValue] = useState('')
  const [tests, setTests] = useState<Record<string, McpTestResult>>({})

  const applyServers = useCallback(
    (next: McpServerView[]) => {
      setServers(next)
      onServersChange?.(next)
    },
    [onServersChange],
  )

  useEffect(() => {
    if (!open) return
    let cancelled = false
    void getMcpServers()
      .then((next) => {
        if (!cancelled) applyServers(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [applyServers, open])

  async function addServer() {
    if (busy) return
    setBusy('add')
    setError(null)
    setNotice(null)
    try {
      const transport: McpTransport =
        kind === 'http'
          ? { type: 'http', url: url.trim() }
          : {
              type: 'stdio',
              command: command.trim(),
              args: args.trim() ? args.trim().split(/\s+/) : [],
            }
      const secrets =
        secretName.trim().length > 0
          ? [{ name: secretName.trim(), value: secretValue }]
          : []
      const saved = await saveMcpServer({
        name: name.trim(),
        transport,
        secrets,
      })
      applyServers([...(servers ?? []), saved])
      setName('')
      setCommand('')
      setArgs('')
      setUrl('')
      setSecretName('')
      setSecretValue('')
      setNotice('Server saved. Test it, review every tool, then approve it.')
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function runTest(id: string) {
    if (busy) return
    setBusy(`test:${id}`)
    setError(null)
    setNotice(null)
    try {
      const result = await testMcpServer(id)
      setTests((current) => ({ ...current, [id]: result }))
      setNotice(
        result.ok
          ? 'Test finished. Read every tool description before approving.'
          : null,
      )
      if (!result.ok) setError(result.error ?? 'The server test failed.')
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function approve(id: string) {
    if (busy) return
    setBusy(`approve:${id}`)
    setError(null)
    setNotice(null)
    try {
      const saved = await approveMcpServer(id)
      applyServers((servers ?? []).map((server) => (server.id === id ? saved : server)))
      setNotice('Server approved. Turn it on to offer its tools to the agent.')
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function toggle(server: McpServerView) {
    if (busy) return
    setBusy(`enable:${server.id}`)
    setError(null)
    setNotice(null)
    try {
      const saved = await setMcpServerEnabled(server.id, !server.enabled)
      applyServers((servers ?? []).map((item) => (item.id === server.id ? saved : item)))
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  async function remove(id: string) {
    if (busy) return
    setBusy(`remove:${id}`)
    setError(null)
    setNotice(null)
    try {
      applyServers(await removeMcpServer(id))
      setTests((current) => {
        const next = { ...current }
        delete next[id]
        return next
      })
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setBusy(null)
    }
  }

  const loading = servers === null && error === null

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog web-access-dialog"
          aria-label="Agent MCP servers"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Plug size={16} aria-hidden="true" /> Agent MCP servers
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Let the agent use tools from servers you add. No server is
                configured by default. Each server is approved separately, and
                every tool call still waits for your approval.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close agent MCP servers"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="web-access-body">
            <div className="web-access-warning">
              <TriangleAlert size={15} aria-hidden="true" />
              <div>
                <strong>Server tools and results are untrusted input.</strong>
                <p>
                  A server can hide instructions in a tool description or leak
                  data in a result. Read the full description of every tool
                  before you approve the server. If a description later changes,
                  the tools stay hidden until you approve the server again.
                  Secrets are stored in the system keyring and are never shown
                  again.
                </p>
              </div>
            </div>

            <form
              className="mcp-server-form"
              onSubmit={(event) => {
                event.preventDefault()
                void addServer()
              }}
            >
              <label className="web-access-path">
                <span>Name</span>
                <Input
                  value={name}
                  disabled={busy !== null}
                  autoComplete="off"
                  onChange={(event) => setName(event.target.value)}
                />
              </label>
              <fieldset className="mcp-server-kind">
                <legend>Connection</legend>
                <label>
                  <input
                    type="radio"
                    name="mcp-kind"
                    checked={kind === 'stdio'}
                    onChange={() => setKind('stdio')}
                  />
                  Local program
                </label>
                <label>
                  <input
                    type="radio"
                    name="mcp-kind"
                    checked={kind === 'http'}
                    onChange={() => setKind('http')}
                  />
                  Remote URL
                </label>
              </fieldset>
              {kind === 'stdio' ? (
                <>
                  <label className="web-access-path">
                    <span>Program</span>
                    <Input
                      value={command}
                      disabled={busy !== null}
                      placeholder="npx or a full path"
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => setCommand(event.target.value)}
                    />
                  </label>
                  <label className="web-access-path">
                    <span>Arguments</span>
                    <Input
                      value={args}
                      disabled={busy !== null}
                      placeholder="optional, separated by spaces"
                      autoComplete="off"
                      spellCheck={false}
                      onChange={(event) => setArgs(event.target.value)}
                    />
                  </label>
                </>
              ) : (
                <label className="web-access-path">
                  <span>Server URL</span>
                  <Input
                    value={url}
                    disabled={busy !== null}
                    placeholder="https://example.com/mcp"
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) => setUrl(event.target.value)}
                  />
                </label>
              )}
              <div className="mcp-secret-row">
                <label className="web-access-path">
                  <span>{kind === 'http' ? 'Header name' : 'Variable name'}</span>
                  <Input
                    value={secretName}
                    disabled={busy !== null}
                    placeholder={kind === 'http' ? 'Authorization' : 'API_KEY'}
                    autoComplete="off"
                    spellCheck={false}
                    onChange={(event) => setSecretName(event.target.value)}
                  />
                </label>
                <label className="web-access-path">
                  <span>Secret value</span>
                  <Input
                    type="password"
                    value={secretValue}
                    disabled={busy !== null}
                    autoComplete="off"
                    onChange={(event) => setSecretValue(event.target.value)}
                  />
                </label>
              </div>
              <p className="web-access-hint">
                A local server is a program on this computer. A remote server
                needs https, except for localhost. Leave the secret empty if the
                server does not need one.
              </p>
              <div className="web-access-actions">
                <Button type="submit" size="sm" disabled={busy !== null || !name.trim()}>
                  {busy === 'add' ? (
                    <LoaderCircle className="spin" size={13} aria-hidden="true" />
                  ) : null}
                  Add server
                </Button>
              </div>
            </form>

            {loading ? (
              <div className="web-access-status" role="status">
                <LoaderCircle className="spin" size={14} aria-hidden="true" />
                Loading MCP servers…
              </div>
            ) : null}

            {servers?.length === 0 ? (
              <p className="web-access-hint">No MCP servers are configured.</p>
            ) : null}

            {servers?.map((server) => {
              const tested = tests[server.id]
              const tools = tested?.ok ? tested.tools : server.tools
              return (
                <section
                  key={server.id}
                  className="mcp-server-card"
                  aria-label={server.name}
                >
                  <header className="mcp-server-card-head">
                    <div>
                      <strong>{server.name}</strong>
                      <span>{serverLabel(server)}</span>
                      <code>{transportSummary(server.transport)}</code>
                    </div>
                    <div className="web-access-actions">
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy !== null}
                        onClick={() => void runTest(server.id)}
                      >
                        Test
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy !== null || tools.length === 0}
                        onClick={() => void approve(server.id)}
                      >
                        Approve
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={busy !== null || !server.approved}
                        onClick={() => void toggle(server)}
                      >
                        {server.enabled ? 'Turn off' : 'Turn on'}
                      </Button>
                      <Button
                        type="button"
                        variant="destructive"
                        size="sm"
                        disabled={busy !== null}
                        onClick={() => void remove(server.id)}
                      >
                        Remove
                      </Button>
                    </div>
                  </header>
                  {server.secrets.length > 0 ? (
                    <p className="web-access-hint">
                      Secrets:{' '}
                      {server.secrets
                        .map((secret) =>
                          secret.present ? secret.name : `${secret.name} (missing)`,
                        )
                        .join(', ')}
                    </p>
                  ) : null}
                  {tested && !tested.ok ? (
                    <p className="web-access-error" role="alert">
                      {tested.error}
                    </p>
                  ) : null}
                  {tested?.changes &&
                  (tested.changes.changed.length > 0 ||
                    tested.changes.added.length > 0 ||
                    tested.changes.removed.length > 0) ? (
                    <p className="web-access-notice" role="status">
                      Tools changed since approval
                      {tested.changes.changed.length > 0
                        ? ` · changed: ${tested.changes.changed.join(', ')}`
                        : ''}
                      {tested.changes.added.length > 0
                        ? ` · added: ${tested.changes.added.join(', ')}`
                        : ''}
                      {tested.changes.removed.length > 0
                        ? ` · removed: ${tested.changes.removed.join(', ')}`
                        : ''}
                      . Approve the server again after reading the new
                      descriptions.
                    </p>
                  ) : null}
                  {tools.length > 0 ? (
                    <ul className="mcp-tool-list">
                      {tools.map((tool) => (
                        <li key={tool.name}>
                          <strong>{tool.name}</strong>
                          <p>{tool.description || 'No description.'}</p>
                          <pre className="agent-command">{tool.parameters}</pre>
                        </li>
                      ))}
                    </ul>
                  ) : (
                    <p className="web-access-hint">
                      Test the server to see every tool description.
                    </p>
                  )}
                  {tested?.skipped.length ? (
                    <p className="web-access-hint">
                      Skipped:{' '}
                      {tested.skipped
                        .map((tool) => `${tool.name} (${tool.reason})`)
                        .join('; ')}
                    </p>
                  ) : null}
                </section>
              )
            })}

            {error ? (
              <p className="web-access-error" role="alert">
                {error}
              </p>
            ) : null}
            {notice ? (
              <p className="web-access-notice" role="status">
                {notice}
              </p>
            ) : null}

            <footer className="web-access-footer">
              <span>
                Enabled servers can offer tools on this computer. The setting is
                stored locally.
              </span>
              <div className="web-access-actions">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  onClick={() => onOpenChange(false)}
                >
                  Close
                </Button>
              </div>
            </footer>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}

