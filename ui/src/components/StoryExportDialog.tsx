import { Dialog } from '@base-ui/react/dialog'
import { X } from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  getStoryExport,
  rotateStoryExportKey,
  setStoryExport,
  type StoryExportStatus,
} from '../api'
import { useDialogFocusReturn } from '../focusReturn'
import { Button } from '@/components/ui/button'

export type StoryExportDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
}

export function StoryExportDialog({ open, onOpenChange }: StoryExportDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [status, setStatus] = useState<StoryExportStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [copied, setCopied] = useState<string | null>(null)

  useEffect(() => {
    if (!open) return
    let cancelled = false
    setError(null)
    setCopied(null)
    getStoryExport()
      .then((next) => {
        if (!cancelled) setStatus(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason))
      })
    return () => {
      cancelled = true
    }
  }, [open])

  async function changeEnabled(enabled: boolean) {
    setBusy(true)
    setError(null)
    try {
      setStatus(await setStoryExport(enabled))
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setBusy(false)
    }
  }

  async function rotateKey() {
    setBusy(true)
    setError(null)
    try {
      setStatus(await rotateStoryExportKey())
    } catch (reason: unknown) {
      setError(reason instanceof Error ? reason.message : String(reason))
    } finally {
      setBusy(false)
    }
  }

  async function copy(label: string, value: string) {
    try {
      await navigator.clipboard.writeText(value)
      setCopied(label)
    } catch {
      setError('Could not copy to the clipboard.')
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog story-export-dialog"
          aria-label="Stories for other agents"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">Stories for other agents</Dialog.Title>
              <Dialog.Description className="keymap-description">
                Let Claude Code, Cursor, or another local agent read this project&apos;s
                recorded Stories. Access is off until you turn it on.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close stories for other agents">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="data-scroll">
            <label className="form-label" htmlFor="story-export-enabled">
              <input
                id="story-export-enabled"
                type="checkbox"
                checked={status?.enabled === true}
                disabled={busy || status === null}
                onChange={(event) => void changeEnabled(event.target.checked)}
              />{' '}
              Allow other agents to read Stories in this project
            </label>
            <p className="form-hint">
              The other agent can list Stories, read a Story, and read the active run
              log. Secrets, personal data and SQL values are masked. Captured request
              and response values are not sent. Elucid must stay open, and the
              connection stays on this computer.
            </p>

            {status?.enabled && status.listening && status.key && status.config ? (
              <div className="story-export-details">
                <p className="form-hint">
                  {status.keyPersisted
                    ? 'The project key is stored in the system keychain.'
                    : 'The system keychain was not available, so this key lasts until Elucid quits.'}
                </p>
                <label className="form-label" htmlFor="story-export-key">
                  Project key
                </label>
                <div className="story-export-row">
                  <input id="story-export-key" readOnly value={status.key} />
                  <Button type="button" onClick={() => void copy('key', status.key ?? '')}>
                    Copy key
                  </Button>
                </div>
                <label className="form-label" htmlFor="story-export-config">
                  Cursor or Claude Code configuration
                </label>
                <textarea id="story-export-config" readOnly rows={12} value={status.config} />
                <div className="story-export-row">
                  <Button
                    type="button"
                    onClick={() => void copy('config', status.config ?? '')}
                  >
                    Copy configuration
                  </Button>
                  <Button type="button" disabled={busy} onClick={() => void rotateKey()}>
                    Replace key
                  </Button>
                </div>
                <p className="form-hint">
                  From a terminal, with the same key in ELUCID_STORY_KEY:{' '}
                  <code>elucid stories list --project</code> the project folder.
                </p>
              </div>
            ) : null}

            {status?.enabled && !status.listening ? (
              <p role="alert">Story access is on, but the local listener is not running.</p>
            ) : null}
            {copied ? <p role="status">Copied {copied}.</p> : null}
            {error ? <p role="alert">{error}</p> : null}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
