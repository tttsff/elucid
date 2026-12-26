import { Dialog } from '@base-ui/react/dialog'
import { Keyboard, RotateCcw, X } from 'lucide-react'
import {
  COMMAND_LABELS,
  LEADER,
  keymapConflicts,
  type Keymap,
} from '../keymap'
import { useDialogFocusReturn } from '../focusReturn'

export type KeymapDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  keymap: Keymap
  capturingId: string | null
  onStartCapture: (id: string) => void
  onCancelCapture: () => void
  onReset: () => void
}

const order = [
  'palette.open',
  'search.open',
  'search.mode.hybrid',
  'search.mode.literal',
  'search.mode.regex',
  'ai.open',
  'ai.explain.action',
  'ai.explain.step',
  'help.open',
  'theme.cycle',
  'values.toggle',
  'session.start',
  'project.open',
  'session.stop',
  'preview.open',
  'project.focus',
  'index.open',
  'data.open',
  'view.code',
  'view.structure',
  'view.preview',
  'view.terminal',
  'terminal.toggle',
  'terminal.new',
  'terminal.search',
  'test.show',
  'test.runAll',
  'test.runFile',
  'test.rerunFailed',
  'test.stop',
  'test.runAtCursor',
  'view.zen',
  'view.preview.expand',
  'view.collapse.control',
  'view.collapse.story',
  'view.collapse.code',
  'lsp.completion',
  'lsp.nextDiagnostic',
  'lsp.symbols',
  'editor.goToLine',
  'editor.definition',
  'editor.references',
  'editor.multiCursor',
  'editor.multiCursorAlternative',
]

export function KeymapDialog({
  open,
  onOpenChange,
  keymap,
  capturingId,
  onStartCapture,
  onCancelCapture,
  onReset,
}: KeymapDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const conflicts = keymapConflicts(keymap)
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette keymap-dialog"
          aria-label="Keyboard shortcuts"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Keyboard size={16} aria-hidden="true" /> Keyboard shortcuts
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Navigate mode uses the leader <kbd>{LEADER}</kbd> followed by a key. Insert mode
                is active while typing in a field; global shortcuts are paused there. Press a
                rebind button and then the new chord.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close keyboard shortcuts">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          {conflicts.length > 0 ? (
            <div className="keymap-conflict" role="alert">
              {conflicts.map((conflict) => (
                <p key={conflict.binding}>
                  Conflict: <kbd>{conflict.binding}</kbd> is used by{' '}
                  {conflict.commands
                    .map((id) => COMMAND_LABELS[id] ?? id)
                    .join(' and ')}
                  .
                </p>
              ))}
            </div>
          ) : null}
          <div className="keymap-scroll">
            <ul className="keymap-list">
              {order.map((id) => (
                <li key={id}>
                  <span className="keymap-label">{COMMAND_LABELS[id]}</span>
                  {capturingId === id ? (
                    <span className="keymap-capturing" role="status">
                      Press the new chord…{' '}
                      <button type="button" className="ai-inline-button" onClick={onCancelCapture}>
                        Cancel
                      </button>
                    </span>
                  ) : (
                    <>
                      <kbd className="keymap-binding">{keymap[id] ?? 'unbound'}</kbd>
                      <button
                        type="button"
                        className="ai-inline-button"
                        onClick={() => onStartCapture(id)}
                      >
                        Rebind
                      </button>
                    </>
                  )}
                </li>
              ))}
            </ul>
          </div>
          <footer className="keymap-footer">
            <p>
              Standard preset: <kbd>{LEADER}</kbd> leader chords, <kbd>Mod+K</kbd> search,{' '}
              <kbd>Mod+Shift+P</kbd> palette, <kbd>?</kbd> help. Remaps are stored locally.
            </p>
            <button type="button" className="ai-small-button" onClick={onReset}>
              <RotateCcw size={13} aria-hidden="true" /> Reset to Standard
            </button>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
