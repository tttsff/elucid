import { Dialog } from '@base-ui/react/dialog'
import { RotateCcw, X } from 'lucide-react'
import type { EditorSettings } from '../editorSettings'
import { useDialogFocusReturn } from '../focusReturn'

export function EditorSettingsDialog({
  open,
  onOpenChange,
  settings,
  onChange,
  onReset,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  settings: EditorSettings
  onChange: (settings: EditorSettings) => void
  onReset: () => void
}) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const toggle = (key: keyof EditorSettings) =>
    onChange({ ...settings, [key]: !settings[key] })
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette editor-settings-dialog"
          aria-label="Editor settings"
        >
          <header className="keymap-head">
            <Dialog.Title>Editor settings</Dialog.Title>
            <Dialog.Close className="palette-close" aria-label="Close editor settings">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="editor-settings-list">
            <label>
              <input
                type="checkbox"
                checked={settings.completion}
                onChange={() => toggle('completion')}
              />
              Enable LSP completion (Ctrl-Space)
            </label>
            <label>
              <input
                type="checkbox"
                checked={settings.inlineCompletion}
                onChange={() => toggle('inlineCompletion')}
              />
              Inline code suggestions from a local model (Tab accepts)
            </label>
            <p className="editor-settings-note">
              Suggestions use a local model server such as Ollama, llama.cpp or
              LM Studio added in Models &amp; AI. Code is only sent to a server
              on this computer, and never from files that may hold secrets,
              such as .env.
            </p>
            <label>
              <input
                type="checkbox"
                checked={settings.formatOnSave}
                onChange={() => toggle('formatOnSave')}
              />
              Format with LSP before saving
            </label>
            <label>
              <input
                type="checkbox"
                checked={settings.autoSave}
                onChange={() => toggle('autoSave')}
              />
              Auto-save dirty files
            </label>
          </div>
          <footer className="keymap-footer">
            <p>Settings are stored locally in this browser profile.</p>
            <button type="button" className="ai-small-button" onClick={onReset}>
              <RotateCcw size={13} aria-hidden="true" /> Reset to defaults
            </button>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
