import { Dialog } from '@base-ui/react/dialog'
import { Check, Contrast, Moon, Palette, Sun, X } from 'lucide-react'
import { themeLabel, type Theme } from '../theme'
import { useDialogFocusReturn } from '../focusReturn'

export type DesignDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  theme: Theme
  onCycleTheme: () => void
}

const tokens = [
  ['Background', 'var(--background)'],
  ['Panel', 'var(--panel)'],
  ['Foreground', 'var(--foreground)'],
  ['Muted text', 'var(--muted-foreground)'],
  ['Signal', 'var(--signal)'],
  ['Primary', 'var(--primary)'],
  ['Danger', 'var(--destructive)'],
]

export function DesignDialog({
  open,
  onOpenChange,
  theme,
  onCycleTheme,
}: DesignDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog design-dialog"
          aria-label="Design and components"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Palette size={16} aria-hidden="true" /> Design &amp; components
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                The shared tokens and state vocabulary every Elucid sheet uses. Light, dark and
                high-contrast are generated from the same tokens. All controls keep a visible
                focus ring and reduced-motion support.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close design and components">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="data-scroll">
            <section className="data-card">
              <div className="ai-section-head">
                <h3>Theme</h3>
                <button type="button" className="ai-small-button" onClick={onCycleTheme}>
                  {theme === 'dark' ? (
                    <Moon size={13} aria-hidden="true" />
                  ) : theme === 'light' ? (
                    <Sun size={13} aria-hidden="true" />
                  ) : (
                    <Contrast size={13} aria-hidden="true" />
                  )}
                  Cycle theme ({themeLabel(theme)})
                </button>
              </div>
              <div className="design-swatches">
                {tokens.map(([label, value]) => (
                  <div key={label} className="design-swatch">
                    <span className="design-swatch-chip" style={{ background: value }} />
                    <span>{label}</span>
                  </div>
                ))}
              </div>
            </section>
            <section className="data-card">
              <h3>Typography &amp; spacing</h3>
              <p className="design-type-sans">Geist Variable · interface and prose</p>
              <p className="design-type-mono">Geist Mono Variable · code, tokens, IDs</p>
              <p className="ai-muted">
                Tokens: 4/8/12/16/22px spacing, 7/9/13/16px radii, hairline borders at low
                alpha, signal accent reserved for focus/selection and AI consent cues.
              </p>
            </section>
            <section className="data-card">
              <h3>Buttons</h3>
              <div className="ai-row">
                <button type="button" className="ai-primary-button">
                  Primary action
                </button>
                <button type="button" className="ai-small-button">
                  Secondary
                </button>
                <button type="button" className="ai-small-button is-danger">
                  Destructive
                </button>
                <button type="button" className="search-trigger">
                  Toolbar trigger
                </button>
              </div>
            </section>
            <section className="data-card">
              <h3>Fields &amp; status</h3>
              <label className="ai-field">
                <span>Input label</span>
                <input placeholder="Placeholder value" />
              </label>
              <label className="ai-check">
                <input type="checkbox" defaultChecked /> Checkbox label
              </label>
              <div className="ai-row design-status-row">
                <span className="ai-generated-badge">AI-generated</span>
                <span className="status-mode">NAVIGATE</span>
                <span className="status-mode is-insert">INSERT</span>
                <span className="ai-success">
                  <Check size={12} aria-hidden="true" /> Success state
                </span>
                <span className="ai-warning">Remote consent required</span>
              </div>
            </section>
            <section className="data-card">
              <h3>Surfaces</h3>
              <p className="ai-muted">
                Dialogs use a dimmed backdrop, a focus-trapped popup, a title, a description, a
                close control and a visible close path. Empty states explain what to do next;
                loading uses a named busy state; errors state the cause and a recovery action.
              </p>
              <div className="design-surface-samples">
                <div className="design-sheet-sample">Sheet</div>
                <div className="design-panel-sample">Pane</div>
                <div className="design-code-sample">{'fn load_orders() -> Result<()>'}</div>
              </div>
            </section>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
