import { Dialog } from '@base-ui/react/dialog'
import { Command, CornerDownLeft, Search, X } from 'lucide-react'
import { useMemo, useState } from 'react'
import { useDialogFocusReturn } from '../focusReturn'
import type { Keymap } from '../keymap'
import { isImeKey } from '../imeComposition'

export type AppCommand = {
  id: string
  label: string
  detail?: string
  shortcut: string
  run: () => void
  disabled?: boolean
}

export type CommandPaletteProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  commands: AppCommand[]
  keymap: Keymap
}

export function CommandPalette({
  open,
  onOpenChange,
  commands,
  keymap,
}: CommandPaletteProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const filtered = useMemo(() => {
    const needle = query.trim().toLowerCase()
    return commands.filter((command) => {
      if (command.disabled) return false
      if (!needle) return true
      return (
        command.label.toLowerCase().includes(needle) ||
        command.id.toLowerCase().includes(needle) ||
        (command.detail?.toLowerCase().includes(needle) ?? false)
      )
    })
  }, [commands, query])
  const active = Math.min(activeIndex, Math.max(0, filtered.length - 1))

  function run(command: AppCommand) {
    onOpenChange(false)
    command.run()
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="palette-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette"
          aria-label="Command palette"
        >
          <div className="palette-input-row">
            <Command size={15} aria-hidden="true" />
            <input
              autoFocus
              value={query}
              onChange={(event) => {
                setQuery(event.target.value)
                setActiveIndex(0)
              }}
              onKeyDown={(event) => {
                if (isImeKey(event)) return
                if (event.key === 'ArrowDown') {
                  event.preventDefault()
                  setActiveIndex((current) => Math.min(current + 1, filtered.length - 1))
                } else if (event.key === 'ArrowUp') {
                  event.preventDefault()
                  setActiveIndex((current) => Math.max(current - 1, 0))
                } else if (event.key === 'Enter') {
                  event.preventDefault()
                  const command = filtered[active]
                  if (command) run(command)
                } else if (event.key === 'Escape') {
                  onOpenChange(false)
                }
              }}
              placeholder="Type a command…"
              aria-label="Command search"
              aria-controls="palette-command-list"
              aria-activedescendant={filtered[active] ? `palette-${filtered[active].id}` : undefined}
            />
            <kbd aria-hidden="true">Esc</kbd>
            <Dialog.Close className="palette-close" aria-label="Close command palette">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </div>
          <ul className="palette-list" id="palette-command-list" role="listbox" aria-label="Commands">
            {filtered.length === 0 ? (
              <li className="palette-empty">No command matches.</li>
            ) : (
              filtered.map((command, index) => (
                <li key={command.id} role="presentation">
                  <button
                    type="button"
                    id={`palette-${command.id}`}
                    role="option"
                    aria-selected={index === active}
                    tabIndex={-1}
                    className={`palette-row${index === active ? ' is-active' : ''}`}
                    onMouseEnter={() => setActiveIndex(index)}
                    onClick={() => run(command)}
                  >
                    <span className="palette-command">
                      <span>{command.label}</span>
                      {command.detail ? (
                        <span className="palette-detail">{command.detail}</span>
                      ) : null}
                    </span>
                    {(keymap[command.id] ?? command.shortcut) ? (
                      <kbd>{keymap[command.id] ?? command.shortcut}</kbd>
                    ) : null}
                  </button>
                </li>
              ))
            )}
          </ul>
          <footer className="palette-footer">
            <span>
              <CornerDownLeft size={11} aria-hidden="true" /> run
            </span>
            <span>↑↓ move</span>
            <span className="palette-provider">
              <Search size={11} aria-hidden="true" /> {filtered.length} commands
            </span>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
