import { Dialog } from '@base-ui/react/dialog'
import { X } from 'lucide-react'
import { useDialogFocusReturn } from '../focusReturn'
import type { SessionInfo } from '../types'
import { PreviewPane } from './PreviewPane'

export type PreviewFocusDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  session: SessionInfo | null
  opening: boolean
  disabled: boolean
  error: string | null
  onOpen: (url: string) => void
}

export function PreviewFocusDialog({
  open,
  onOpenChange,
  session,
  opening,
  disabled,
  error,
  onOpen,
}: PreviewFocusDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop preview-focus-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette preview-focus-dialog"
          aria-label="Expanded preview"
        >
          <header className="preview-focus-head">
            <div>
              <p className="pane-kicker">Loopback</p>
              <Dialog.Title className="preview-focus-title">Expanded preview</Dialog.Title>
              <Dialog.Description className="sr-only">
                The embedded application preview, enlarged inside Elucid.
              </Dialog.Description>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close expanded preview"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="preview-focus-body">
            <PreviewPane
              session={session}
              opening={opening}
              disabled={disabled}
              error={error}
              onOpen={onOpen}
              expanded
              showHeader={false}
            />
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
