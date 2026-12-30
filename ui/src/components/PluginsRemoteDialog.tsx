import { Dialog } from '@base-ui/react/dialog'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import {
  Blocks,
  CircleAlert,
  Plug,
  RefreshCw,
  ShieldCheck,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { useDialogFocusReturn } from '../focusReturn'
import {
  pluginAdminApi,
  tauriPluginApi,
  type PluginCommandResult,
} from '../plugins/api'
import type { PluginCapability, PluginRegistration } from '../plugins/types'
import { tauriRemoteApi, type RemoteHostView } from '../remote/api'

export type PluginsRemoteDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  onCatalogChanged?: () => void
}

const CAPABILITIES: PluginCapability[] = [
  'commands',
  'keybindings',
  'status',
  'commandLenses',
  'customViews',
  'terminalHooks',
  'testEditorExtensions',
]

const CAPABILITY_LABELS: Record<PluginCapability, string> = {
  commands: 'Commands',
  keybindings: 'Keybindings',
  status: 'Status',
  commandLenses: 'Command lenses',
  customViews: 'Custom views',
  terminalHooks: 'Terminal hooks',
  testEditorExtensions: 'Test and editor extensions',
}

const STATE_LABELS: Record<PluginRegistration['state'], string> = {
  disabled: 'Not trusted',
  trusted: 'Trusted',
  enabled: 'Enabled',
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The session daemon reported an unexpected error.'
}

function declaredCapabilities(registration: PluginRegistration): PluginCapability[] {
  const declared = registration.manifest.capabilities as string[]
  return CAPABILITIES.filter((capability) => declared.includes(capability))
}

function TrustGrants({
  capabilities,
  granted,
  selected,
  onToggle,
}: {
  capabilities: PluginCapability[]
  granted: PluginCapability[]
  selected: PluginCapability[]
  onToggle: (capability: PluginCapability, checked: boolean) => void
}) {
  return (
    <fieldset className="plugin-grants">
      <legend>Grant capabilities when trusting</legend>
      {capabilities.map((capability) => (
        <label key={capability}>
          <input
            type="checkbox"
            checked={selected.includes(capability)}
            onChange={(event) => onToggle(capability, event.target.checked)}
          />
          {CAPABILITY_LABELS[capability]}
        </label>
      ))}
      {granted.length > 0 ? (
        <p className="plugin-meta">
          Currently granted: {granted.map((cap) => CAPABILITY_LABELS[cap]).join(', ')}
        </p>
      ) : null}
    </fieldset>
  )
}

export function PluginsRemoteDialog({
  open,
  onOpenChange,
  onCatalogChanged,
}: PluginsRemoteDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [plugins, setPlugins] = useState<PluginRegistration[]>([])
  const [hosts, setHosts] = useState<RemoteHostView[]>([])
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  const [grants, setGrants] = useState<Record<string, PluginCapability[]>>({})
  const [outputs, setOutputs] = useState<Record<string, PluginCommandResult>>({})
  const [hostStatus, setHostStatus] = useState<Record<string, string>>({})
  const [pinHost, setPinHost] = useState('')
  const [pinAlgorithm, setPinAlgorithm] = useState('ssh-ed25519')
  const [pinKey, setPinKey] = useState('')

  const refresh = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      const [nextPlugins, nextHosts] = await Promise.all([
        tauriPluginApi.list(),
        tauriRemoteApi.list(),
      ])
      setPlugins(nextPlugins)
      setHosts(nextHosts)
      setGrants((current) => {
        const next: Record<string, PluginCapability[]> = {}
        for (const registration of nextPlugins) {
          const id = registration.manifest.id
          next[id] =
            current[id] ?? declaredCapabilities(registration)
        }
        return next
      })
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (!open) return
    setNotice(null)
    setOutputs({})
    setHostStatus({})
    void refresh()
  }, [open, refresh])

  async function mutate(label: string, action: () => Promise<void>) {
    if (busy !== null) return
    setBusy(label)
    setError(null)
    setNotice(null)
    try {
      await action()
      await refresh()
      onCatalogChanged?.()
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setBusy(null)
    }
  }

  async function addPluginFromFile() {
    if (busy !== null) return
    let path: string | string[] | null = null
    try {
      path = await openFileDialog({
        multiple: false,
        directory: false,
        filters: [{ name: 'Plugin manifest', extensions: ['json'] }],
      })
    } catch (cause) {
      setError(errorMessage(cause))
      return
    }
    const selected = Array.isArray(path) ? path[0] : path
    if (!selected) return
    await mutate('register', async () => {
      await pluginAdminApi.registerFromPath(selected)
      setNotice('Plugin registered in the local catalog. Trust it before enabling.')
    })
  }

  async function runCommand(
    registration: PluginRegistration,
    commandId: string,
  ) {
    if (busy !== null) return
    const key = `${registration.manifest.id}.${commandId}`
    setBusy(key)
    setError(null)
    try {
      const result = (await tauriPluginApi.execute(
        registration.manifest.id,
        commandId,
        {},
      )) as PluginCommandResult
      setOutputs((current) => ({ ...current, [key]: result }))
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setBusy(null)
    }
  }

  async function pinRemoteHost() {
    const host = pinHost.trim()
    const algorithm = pinAlgorithm.trim()
    const key = pinKey.trim()
    if (!host || !algorithm || !key) {
      setError('Host, algorithm and host key are required to pin a remote host.')
      return
    }
    await mutate('pin', async () => {
      await tauriRemoteApi.pinHost(host, algorithm, key)
      setPinHost('')
      setPinKey('')
      setNotice(`Pinned host key for ${host}.`)
    })
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="index-dialog-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog plugins-dialog"
          aria-label="Plugins and remote hosts"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Plug size={16} aria-hidden="true" /> Plugins &amp; remote hosts
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Local plugin catalog and SSH host pins live in the session daemon.
                Nothing runs until you trust and enable it, and Git-less local
                state is stored only in the Elucid data directory.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close plugins and remote hosts"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="data-scroll plugins-scroll">
            {error ? (
              <p className="ai-warning" role="alert">
                <CircleAlert size={14} aria-hidden="true" /> {error}
              </p>
            ) : null}
            {notice ? (
              <p className="ai-success" role="status">
                {notice}
              </p>
            ) : null}

            <section className="data-card" aria-label="Plugins">
              <div className="plugins-section-head">
                <div>
                  <h3>Plugins</h3>
                  <p className="plugin-meta">
                    Manifests are JSON files next to their entry module. A plugin can
                    only use the capabilities you grant it.
                  </p>
                </div>
                <div className="plugins-head-actions">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={busy !== null}
                    onClick={() => void addPluginFromFile()}
                  >
                    <Blocks size={13} aria-hidden="true" />
                    Add plugin.json…
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Refresh plugins and hosts"
                    title="Refresh"
                    disabled={loading}
                    onClick={() => void refresh()}
                  >
                    <RefreshCw size={13} aria-hidden="true" />
                  </Button>
                </div>
              </div>

              {loading && plugins.length === 0 ? (
                <p className="plugin-meta" role="status">
                  Reading the plugin catalog…
                </p>
              ) : plugins.length === 0 && !error ? (
                <p className="plugin-empty" role="status">
                  No plugins are registered. Add a <code>plugin.json</code> manifest to
                  get started.
                </p>
              ) : null}

              <div className="plugin-list">
                {plugins.map((registration) => {
                  const manifest = registration.manifest
                  const id = manifest.id
                  const capabilities = declaredCapabilities(registration)
                  const selected = grants[id] ?? capabilities
                  const pluginBusy = busy !== null
                  const canRunCommands =
                    registration.state === 'enabled' &&
                    registration.granted.includes('commands')
                  return (
                    <article
                      key={id}
                      className="plugin-card"
                      aria-label={`Plugin ${id}`}
                    >
                      <header className="plugin-head">
                        <div className="plugin-identity">
                          <h4>{id}</h4>
                          <span className="plugin-version">v{manifest.version}</span>
                        </div>
                        <span
                          className={`plugin-state is-${registration.state}`}
                        >
                          {STATE_LABELS[registration.state]}
                        </span>
                      </header>
                      <p className="plugin-meta">
                        Entry <code>{manifest.entry}</code>
                        {registration.root ? (
                          <>
                            {' '}· root <code title={registration.root}>
                              {registration.root}
                            </code>
                          </>
                        ) : null}
                      </p>

                      {capabilities.length > 0 ? (
                        <ul
                          className="plugin-caps"
                          aria-label="Declared capabilities"
                        >
                          {capabilities.map((capability) => (
                            <li
                              key={capability}
                              className={
                                registration.granted.includes(capability)
                                  ? 'is-granted'
                                  : ''
                              }
                            >
                              {CAPABILITY_LABELS[capability]}
                            </li>
                          ))}
                        </ul>
                      ) : (
                        <p className="plugin-meta">
                          This manifest declares no capabilities.
                        </p>
                      )}

                      {registration.state === 'disabled' &&
                      capabilities.length > 0 ? (
                        <TrustGrants
                          capabilities={capabilities}
                          granted={registration.granted}
                          selected={selected}
                          onToggle={(capability, checked) =>
                            setGrants((current) => {
                              const currentSelection = current[id] ?? capabilities
                              const next = checked
                                ? [...new Set([...currentSelection, capability])]
                                : currentSelection.filter((item) => item !== capability)
                              return { ...current, [id]: next }
                            })
                          }
                        />
                      ) : null}

                      {manifest.commands.length > 0 ? (
                        <ul className="plugin-commands" aria-label="Plugin commands">
                          {manifest.commands.map((command) => {
                            const outputKey = `${id}.${command.id}`
                            const output = outputs[outputKey]
                            return (
                              <li key={command.id}>
                                <div className="plugin-command-row">
                                  <span className="plugin-command-title">
                                    {command.title}
                                  </span>
                                  <code>{command.id}</code>
                                  {command.program ? (
                                    <code className="plugin-command-program">
                                      {command.program}
                                    </code>
                                  ) : null}
                                  <Button
                                    type="button"
                                    variant="outline"
                                    size="sm"
                                    disabled={!canRunCommands || pluginBusy}
                                    title={
                                      canRunCommands
                                        ? undefined
                                        : 'Enable the plugin and grant Commands to run it'
                                    }
                                    onClick={() =>
                                      void runCommand(registration, command.id)
                                    }
                                  >
                                    {busy === outputKey ? 'Running…' : 'Run'}
                                  </Button>
                                </div>
                                {output ? (
                                  <div className="plugin-output" role="status">
                                    <span className="plugin-output-exit">
                                      exit {output.exitCode ?? 'none'}
                                    </span>
                                    {output.stdout ? (
                                      <pre>{output.stdout}</pre>
                                    ) : null}
                                    {output.stderr ? (
                                      <pre className="is-error">{output.stderr}</pre>
                                    ) : null}
                                  </div>
                                ) : null}
                              </li>
                            )
                          })}
                        </ul>
                      ) : null}

                      <div className="plugin-actions">
                        {registration.state === 'disabled' ? (
                          <Button
                            type="button"
                            size="sm"
                            disabled={pluginBusy}
                            onClick={() =>
                              void mutate(`trust:${id}`, async () => {
                                await pluginAdminApi.trust(id, selected)
                                setNotice(`Trusted ${id} with ${selected.length} capabilities.`)
                              })
                            }
                          >
                            <ShieldCheck size={13} aria-hidden="true" />
                            Trust selected
                          </Button>
                        ) : null}
                        {registration.state === 'trusted' ? (
                          <Button
                            type="button"
                            size="sm"
                            disabled={pluginBusy}
                            onClick={() =>
                              void mutate(`enable:${id}`, async () => {
                                await pluginAdminApi.enable(id)
                                setNotice(`Enabled ${id}.`)
                              })
                            }
                          >
                            Enable
                          </Button>
                        ) : null}
                        {registration.state === 'enabled' ? (
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            disabled={pluginBusy}
                            onClick={() =>
                              void mutate(`disable:${id}`, async () => {
                                await pluginAdminApi.disable(id)
                                setNotice(`Disabled ${id}; its grants were cleared.`)
                              })
                            }
                          >
                            Disable
                          </Button>
                        ) : null}
                        {registration.state !== 'disabled' ? (
                          <Button
                            type="button"
                            variant="ghost"
                            size="sm"
                            disabled={pluginBusy}
                            onClick={() =>
                              void mutate(`revoke:${id}`, async () => {
                                await pluginAdminApi.revoke(id)
                                setNotice(`Revoked ${id}.`)
                              })
                            }
                          >
                            Revoke
                          </Button>
                        ) : null}
                      </div>
                    </article>
                  )
                })}
              </div>
            </section>

            <section className="data-card" aria-label="Remote hosts">
              <div className="plugins-section-head">
                <div>
                  <h3>Remote hosts (SSH)</h3>
                  <p className="plugin-meta">
                    Pairing pins a host key and uses the system <code>ssh</code> client
                    with strict host-key checking. Elucid never stores SSH credentials.
                  </p>
                </div>
              </div>

              {hosts.length === 0 ? (
                <p className="plugin-empty" role="status">
                  No remote hosts are pinned.
                </p>
              ) : (
                <ul className="remote-host-list" aria-label="Pinned remote hosts">
                  {hosts.map((item) => (
                    <li key={item.host} className="remote-host-row">
                      <span className="remote-host-name" title={item.host}>
                        {item.host}
                      </span>
                      <span
                        className={`remote-host-status${
                          item.paired ? ' is-paired' : ''
                        }`}
                      >
                        {item.paired ? 'Paired' : 'Revoked'}
                      </span>
                      {hostStatus[item.host] ? (
                        <span className="remote-host-note" role="status">
                          {hostStatus[item.host]}
                        </span>
                      ) : null}
                      <div className="remote-host-actions">
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          disabled={busy !== null}
                          onClick={() =>
                            void (async () => {
                              try {
                                const paired = await tauriRemoteApi.status(item.host)
                                setHostStatus((current) => ({
                                  ...current,
                                  [item.host]: paired ? 'Paired' : 'Not paired',
                                }))
                              } catch (cause) {
                                setError(errorMessage(cause))
                              }
                            })()
                          }
                        >
                          Check
                        </Button>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={busy !== null || !item.paired}
                          onClick={() =>
                            void mutate(`connect:${item.host}`, async () => {
                              await tauriRemoteApi.connect(item.host)
                              setNotice(`Connected to ${item.host}.`)
                            })
                          }
                        >
                          Connect
                        </Button>
                        <Button
                          type="button"
                          variant="ghost"
                          size="sm"
                          disabled={busy !== null || !item.paired}
                          onClick={() =>
                            void mutate(`revoke-host:${item.host}`, async () => {
                              await tauriRemoteApi.revokeHost(item.host)
                              setNotice(`Revoked ${item.host}.`)
                            })
                          }
                        >
                          Revoke
                        </Button>
                      </div>
                    </li>
                  ))}
                </ul>
              )}

              <form
                className="remote-pin-form"
                aria-label="Pin remote host key"
                onSubmit={(event) => {
                  event.preventDefault()
                  void pinRemoteHost()
                }}
              >
                <label className="ai-field">
                  <span>Host</span>
                  <input
                    type="text"
                    value={pinHost}
                    onChange={(event) => setPinHost(event.target.value)}
                    placeholder="build.example.com"
                    autoComplete="off"
                    spellCheck={false}
                  />
                </label>
                <label className="ai-field">
                  <span>Algorithm</span>
                  <input
                    type="text"
                    value={pinAlgorithm}
                    onChange={(event) => setPinAlgorithm(event.target.value)}
                    placeholder="ssh-ed25519"
                    autoComplete="off"
                    spellCheck={false}
                  />
                </label>
                <label className="ai-field remote-pin-key">
                  <span>Host key</span>
                  <input
                    type="text"
                    value={pinKey}
                    onChange={(event) => setPinKey(event.target.value)}
                    placeholder="AAAA… (from ssh-keyscan)"
                    autoComplete="off"
                    spellCheck={false}
                  />
                </label>
                <Button
                  type="submit"
                  size="sm"
                  disabled={busy !== null || loading}
                >
                  Pin host key
                </Button>
              </form>
            </section>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
