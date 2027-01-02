import { Dialog } from '@base-ui/react/dialog'
import {
  CircleAlert,
  MessageSquareText,
  RefreshCw,
  ShieldCheck,
  Smartphone,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { Button } from '@/components/ui/button'
import { useDialogFocusReturn } from '../focusReturn'
import {
  tauriMessagingApi,
  type MessagingPlatformView,
  type MessagingStatusView,
} from '../messaging/api'

export type MessagingDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
}

type PlatformDraft = {
  enabled: boolean
  settings: Record<string, string>
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The messaging gateway reported an unexpected error.'
}

function draftFromView(view: MessagingPlatformView): PlatformDraft {
  const settings: Record<string, string> = {}
  for (const field of view.fields) {
    settings[field.key] = field.secret ? '' : (view.settings[field.key] ?? '')
  }
  return { enabled: view.enabled, settings }
}

function draftsFromStatus(
  status: MessagingStatusView,
): Record<string, PlatformDraft> {
  const drafts: Record<string, PlatformDraft> = {}
  for (const platform of status.platforms) {
    drafts[platform.id] = draftFromView(platform)
  }
  return drafts
}

function stateLabel(platform: MessagingPlatformView): string {
  if (!platform.enabled) return 'Disabled'
  if (platform.state === 'connected') return 'Connected'
  if (platform.state === 'starting') return 'Starting'
  if (platform.state === 'error') return 'Error'
  return platform.running ? 'Running' : 'Stopped'
}

export function MessagingDialog({
  open,
  onOpenChange,
}: MessagingDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [status, setStatus] = useState<MessagingStatusView | null>(null)
  const [drafts, setDrafts] = useState<Record<string, PlatformDraft>>({})
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)

  const refresh = useCallback(async () => {
    setLoading(true)
    setError(null)
    try {
      const next = await tauriMessagingApi.status()
      setStatus(next)
      setDrafts(draftsFromStatus(next))
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    if (!open) return
    setNotice(null)
    void refresh()
  }, [open, refresh])

  useEffect(() => {
    if (!open) return
    const timer = window.setInterval(() => {
      void tauriMessagingApi
        .status()
        .then((next) => {
          setStatus(next)
          setDrafts((current) => {
            const merged: Record<string, PlatformDraft> = {}
            for (const platform of next.platforms) {
              merged[platform.id] =
                current[platform.id] ?? draftFromView(platform)
            }
            return merged
          })
        })
        .catch(() => undefined)
    }, 3000)
    return () => window.clearInterval(timer)
  }, [open])

  async function mutate(
    label: string,
    action: () => Promise<MessagingStatusView>,
    success?: string,
  ) {
    if (busy !== null) return
    setBusy(label)
    setError(null)
    setNotice(null)
    try {
      const next = await action()
      setStatus(next)
      setDrafts((current) => {
        const merged = draftsFromStatus(next)
        // Keep unsaved edits in other cards, but refresh the card we just saved.
        return { ...current, ...merged }
      })
      if (success) setNotice(success)
    } catch (cause) {
      setError(errorMessage(cause))
    } finally {
      setBusy(null)
    }
  }

  function updateDraft(
    platformId: string,
    update: (draft: PlatformDraft) => PlatformDraft,
  ) {
    setDrafts((current) => ({
      ...current,
      [platformId]: update(
        current[platformId] ?? { enabled: false, settings: {} },
      ),
    }))
  }

  const gatewayBusy = busy !== null
  const pending = status?.pairing.pending ?? []
  const allowed = status?.pairing.allowed ?? []

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="index-dialog-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog plugins-dialog messaging-dialog"
          aria-label="Phone and messaging"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Smartphone size={16} aria-hidden="true" /> Phone &amp; messaging
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Work fully from your phone through Telegram, Discord, Slack,
                Matrix, ntfy and other chat apps. Messages run in real Elucid
                agent sessions with your tools, projects and approval flow.
                Elucid must stay open while the gateway runs.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close phone and messaging"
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

            <section className="data-card" aria-label="Messaging gateway">
              <div className="plugins-section-head">
                <div>
                  <h3>Messaging gateway</h3>
                  <p className="plugin-meta">
                    One gateway process connects the selected platforms. Only
                    paired users can reach the agent; new chats ask for a
                    pairing code you approve here.
                  </p>
                </div>
                <div className="plugins-head-actions">
                  <Button
                    type="button"
                    variant={status?.enabled ? 'outline' : 'default'}
                    size="sm"
                    disabled={gatewayBusy || !status}
                    onClick={() =>
                      void mutate(
                        'gateway',
                        () =>
                          tauriMessagingApi.setEnabled(!(status?.enabled ?? false)),
                        status?.enabled
                          ? 'Messaging gateway stopped.'
                          : 'Messaging gateway started.',
                      )
                    }
                  >
                    <MessageSquareText size={13} aria-hidden="true" />
                    {status?.enabled ? 'Stop gateway' : 'Start gateway'}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon-sm"
                    aria-label="Refresh messaging status"
                    title="Refresh"
                    disabled={loading}
                    onClick={() => void refresh()}
                  >
                    <RefreshCw size={13} aria-hidden="true" />
                  </Button>
                </div>
              </div>
              <p className="plugin-meta" role="status">
                Gateway:{' '}
                {status?.running
                  ? 'running'
                  : status?.enabled
                    ? 'starting'
                    : 'stopped'}
                {' · '}
                {pending.length} pending pairing
                {pending.length === 1 ? '' : 's'}
              </p>
            </section>

            {pending.length > 0 ? (
              <section className="data-card" aria-label="Pending pairings">
                <div className="plugins-section-head">
                  <div>
                    <h3>Pending pairings</h3>
                    <p className="plugin-meta">
                      Approve a code only if you started this chat on your own
                      phone. Codes expire after one hour.
                    </p>
                  </div>
                </div>
                <div className="messaging-pairing-list">
                  {pending.map((request) => (
                    <div
                      key={`${request.platform}:${request.userId}:${request.code}`}
                      className="messaging-pairing-row"
                    >
                      <div>
                        <strong>{request.platformLabel}</strong>{' '}
                        <span>
                          {request.userName} ({request.userId})
                        </span>
                        <div className="plugin-meta">
                          Code <code>{request.code}</code>
                        </div>
                      </div>
                      <div className="plugins-head-actions">
                        <Button
                          type="button"
                          size="sm"
                          disabled={gatewayBusy}
                          onClick={() =>
                            void mutate(
                              `approve-${request.code}`,
                              () =>
                                tauriMessagingApi.decidePairing(
                                  request.code,
                                  true,
                                ),
                              `Paired ${request.userName}.`,
                            )
                          }
                        >
                          Approve {request.userName}
                        </Button>
                        <Button
                          type="button"
                          variant="outline"
                          size="sm"
                          disabled={gatewayBusy}
                          onClick={() =>
                            void mutate(
                              `deny-${request.code}`,
                              () =>
                                tauriMessagingApi.decidePairing(
                                  request.code,
                                  false,
                                ),
                              'Pairing declined.',
                            )
                          }
                        >
                          Decline
                        </Button>
                      </div>
                    </div>
                  ))}
                </div>
              </section>
            ) : null}

            {allowed.length > 0 ? (
              <section className="data-card" aria-label="Paired users">
                <div className="plugins-section-head">
                  <div>
                    <h3>Paired users</h3>
                    <p className="plugin-meta">
                      Revoking removes stored pairing access immediately.
                    </p>
                  </div>
                </div>
                <div className="messaging-pairing-list">
                  {allowed.map((user) => (
                    <div
                      key={`${user.platform}:${user.userId}`}
                      className="messaging-pairing-row"
                    >
                      <div>
                        <ShieldCheck size={13} aria-hidden="true" />{' '}
                        <strong>{user.platformLabel}</strong>{' '}
                        <span>
                          {user.userName} ({user.userId})
                        </span>
                      </div>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={gatewayBusy}
                        onClick={() =>
                          void mutate(
                            `revoke-${user.platform}-${user.userId}`,
                            () =>
                              tauriMessagingApi.revokeUser(
                                user.platform,
                                user.userId,
                              ),
                            `Revoked ${user.userName}.`,
                          )
                        }
                      >
                        Revoke {user.userName}
                      </Button>
                    </div>
                  ))}
                </div>
              </section>
            ) : null}

            {status?.platforms.map((platform) => {
              const draft = drafts[platform.id] ?? draftFromView(platform)
              return (
                <article
                  key={platform.id}
                  className="plugin-card messaging-card"
                  aria-label={`Platform ${platform.label}`}
                >
                  <header className="plugin-head">
                    <div className="plugin-identity">
                      <h4>{platform.label}</h4>
                    </div>
                    <div className="plugins-head-actions">
                      <span
                        className={`plugin-state ${
                          platform.state === 'connected'
                            ? 'is-enabled'
                            : platform.state === 'error'
                              ? 'is-disabled'
                              : platform.configured
                                ? 'is-trusted'
                                : 'is-disabled'
                        }`}
                      >
                        {stateLabel(platform)}
                      </span>
                    </div>
                  </header>
                  <p className="plugin-meta">{platform.description}</p>
                  {platform.setupUrl ? (
                    <p className="plugin-meta">
                      Setup:{' '}
                      <a
                        href={platform.setupUrl}
                        target="_blank"
                        rel="noreferrer"
                      >
                        {platform.setupUrl}
                      </a>
                    </p>
                  ) : null}
                  {platform.lastError ? (
                    <p className="ai-warning" role="status">
                      {platform.lastError}
                    </p>
                  ) : platform.detail ? (
                    <p className="plugin-meta">{platform.detail}</p>
                  ) : null}
                  {platform.trustedInbound ? (
                    <p className="plugin-meta">
                      This platform authenticates the channel itself; keep its
                      token or topic secret.
                    </p>
                  ) : null}
                  <label className="messaging-enable">
                    <input
                      type="checkbox"
                      checked={draft.enabled}
                      onChange={(event) =>
                        updateDraft(platform.id, (current) => ({
                          ...current,
                          enabled: event.target.checked,
                        }))
                      }
                    />
                    Enable {platform.label}
                  </label>
                  <div className="messaging-fields">
                    {platform.fields.map((field) => {
                      const inputId = `messaging-${platform.id}-${field.key}`
                      const secretSaved = platform.secretsSaved[field.key]
                      return (
                        <label key={field.key} htmlFor={inputId}>
                          <span className="messaging-field-label">
                            {field.label}
                            {field.required ? ' *' : ''}
                          </span>
                          <input
                            id={inputId}
                            type={field.secret ? 'password' : 'text'}
                            autoComplete="off"
                            value={draft.settings[field.key] ?? ''}
                            placeholder={
                              field.secret && secretSaved
                                ? 'Saved — leave blank to keep'
                                : field.placeholder
                            }
                            onChange={(event) =>
                              updateDraft(platform.id, (current) => ({
                                ...current,
                                settings: {
                                  ...current.settings,
                                  [field.key]: event.target.value,
                                },
                              }))
                            }
                          />
                          {field.help ? (
                            <span className="plugin-meta">{field.help}</span>
                          ) : null}
                        </label>
                      )
                    })}
                  </div>
                  <div className="plugin-actions">
                    <Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={gatewayBusy}
                      onClick={() =>
                        void mutate(
                          `save-${platform.id}`,
                          () =>
                            tauriMessagingApi.savePlatform(platform.id, {
                              enabled: draft.enabled,
                              settings: draft.settings,
                            }),
                          `${platform.label} settings saved.`,
                        )
                      }
                    >
                      Save {platform.label}
                    </Button>
                  </div>
                </article>
              )
            })}

            {status && status.logs.length > 0 ? (
              <section className="data-card" aria-label="Gateway log">
                <div className="plugins-section-head">
                  <div>
                    <h3>Gateway log</h3>
                    <p className="plugin-meta">
                      Recent connection and command activity. Message contents
                      are never logged.
                    </p>
                  </div>
                </div>
                <ul className="messaging-log" role="log">
                  {status.logs
                    .slice(-20)
                    .reverse()
                    .map((entry, index) => (
                      <li
                        key={`${entry.atMs}-${index}`}
                        className={entry.level === 'error' ? 'is-error' : ''}
                      >
                        <code>{entry.platform}</code>{' '}
                        <span>{entry.message}</span>
                      </li>
                    ))}
                </ul>
              </section>
            ) : null}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
