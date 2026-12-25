import { Dialog } from '@base-ui/react/dialog'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import {
  CheckCircle2,
  FileCode2,
  Globe2,
  LoaderCircle,
  TriangleAlert,
  X,
} from 'lucide-react'
import { useCallback, useEffect, useState } from 'react'
import { getWebStatus, setWebSettings } from '../api'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import type { WebStatus } from '../types'

export type WebAccessDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  onStatusChange?: (status: WebStatus) => void
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The web access settings could not be updated.'
}

export function WebAccessDialog({
  open,
  onOpenChange,
  onStatusChange,
}: WebAccessDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [status, setStatus] = useState<WebStatus | null>(null)
  const [enabled, setEnabled] = useState(false)
  const [searchEnabled, setSearchEnabled] = useState(false)
  const [path, setPath] = useState('')
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const applyStatus = useCallback(
    (next: WebStatus) => {
      setStatus(next)
      setEnabled(next.enabled)
      setSearchEnabled(next.searchEnabled)
      setPath(next.obscuraPath ?? '')
      onStatusChange?.(next)
    },
    [onStatusChange],
  )

  useEffect(() => {
    if (!open) return
    let cancelled = false
    void getWebStatus()
      .then((next) => {
        if (!cancelled) applyStatus(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [applyStatus, open])

  async function chooseBinary() {
    try {
      const selection = await openFileDialog({
        multiple: false,
        directory: false,
        title: 'Choose the Obscura binary',
      })
      if (typeof selection === 'string' && selection.length > 0) {
        setPath(selection)
        setNotice(null)
      }
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }

  async function save() {
    if (saving) return
    setSaving(true)
    setError(null)
    setNotice(null)
    try {
      const next = await setWebSettings({
        enabled,
        searchEnabled,
        obscuraPath: path.trim() ? path.trim() : null,
      })
      applyStatus(next)
      setNotice(next.available ? 'Web access settings saved.' : 'Saved, but Obscura is not ready yet.')
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setSaving(false)
    }
  }

  const ready = status?.available === true
  const loading = status === null && error === null

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog web-access-dialog"
          aria-label="Agent web access"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Globe2 size={16} aria-hidden="true" /> Agent web access
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Let the agent read public web pages and search with a separate local
                Obscura browser. Web access is off by default.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close agent web access"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <form
            className="web-access-body"
            onSubmit={(event) => {
              event.preventDefault()
              void save()
            }}
          >
            <div className="web-access-warning">
              <TriangleAlert size={15} aria-hidden="true" />
              <div>
                <strong>Web content is untrusted input.</strong>
                <p>
                  Page text, search snippets and scripts can contain prompt injection.
                  Reading and searching run automatically once enabled; clicking,
                  filling, selecting and key presses always wait for your approval.
                  Private network addresses and file URLs remain blocked. Skills,
                  memory and recalled sessions may also be sent to a remote model
                  under the existing per-message consent.
                </p>
              </div>
            </div>

            <label className="web-access-toggle">
              <input
                type="checkbox"
                checked={enabled}
                disabled={loading || saving}
                onChange={(event) => {
                  setEnabled(event.target.checked)
                  if (!event.target.checked) setSearchEnabled(false)
                }}
              />
              <span>
                <strong>Allow agent web access</strong>
                <span>
                  Exposes web_open, web_snapshot and web_action to the agent. The agent
                  can read pages without asking, but every page action needs approval.
                </span>
              </span>
            </label>

            <label className="web-access-toggle">
              <input
                type="checkbox"
                checked={searchEnabled}
                disabled={loading || saving || !enabled}
                onChange={(event) => setSearchEnabled(event.target.checked)}
              />
              <span>
                <strong>Allow web search</strong>
                <span>
                  Uses Obscura&apos;s Keenable search provider. The exact query leaves
                  this machine. Never search for credentials or private project data.
                </span>
              </span>
            </label>

            <div className="web-access-path">
              <div className="web-access-path-head">
                <label htmlFor="web-obscura-path">Obscura binary</label>
                <span className="web-access-provider">
                  Search provider: {status?.searchProvider ?? 'Keenable via Obscura MCP'}
                </span>
              </div>
              <div className="web-access-path-row">
                <Input
                  id="web-obscura-path"
                  value={path}
                  disabled={loading || saving}
                  placeholder="obscura (find on PATH) or an absolute path"
                  autoComplete="off"
                  spellCheck={false}
                  onChange={(event) => {
                    setPath(event.target.value)
                    setNotice(null)
                  }}
                />
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={loading || saving}
                  onClick={() => void chooseBinary()}
                >
                  <FileCode2 size={13} aria-hidden="true" />
                  Choose…
                </Button>
              </div>
              <p className="web-access-hint">
                Leave empty to use <code>ENGINE_OBSCURA_BIN</code>,{' '}
                <code>OBSCURA_BIN</code> or <code>obscura</code> on PATH. Elucid runs
                Obscura&apos;s MCP server with an isolated temporary profile and without
                private-network or file access.
              </p>
            </div>

            {loading ? (
              <div className="web-access-status" role="status">
                <LoaderCircle className="spin" size={14} aria-hidden="true" />
                Checking the Obscura binary…
              </div>
            ) : status ? (
              <div
                className={`web-access-status${ready ? ' is-ready' : ' is-missing'}`}
                role="status"
              >
                {ready ? (
                  <CheckCircle2 size={14} aria-hidden="true" />
                ) : (
                  <TriangleAlert size={14} aria-hidden="true" />
                )}
                <span>
                  {ready
                    ? `Obscura ready · ${status.version ?? 'version unknown'}`
                    : status.error ?? 'Obscura was not found.'}
                  {status.resolvedPath ? (
                    <code title={status.resolvedPath}>{status.resolvedPath}</code>
                  ) : null}
                </span>
              </div>
            ) : null}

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
                Enabled means the agent may use these tools on this project. The
                setting is stored locally.
              </span>
              <div className="web-access-actions">
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={saving}
                  onClick={() => onOpenChange(false)}
                >
                  Cancel
                </Button>
                <Button type="submit" size="sm" disabled={loading || saving}>
                  {saving ? (
                    <LoaderCircle className="spin" size={13} aria-hidden="true" />
                  ) : null}
                  Save
                </Button>
              </div>
            </footer>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
