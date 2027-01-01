import { Dialog } from '@base-ui/react/dialog'
import { X } from 'lucide-react'
import { useEffect, useRef, useState, type KeyboardEvent } from 'react'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { useDialogFocusReturn } from '../focusReturn'
import type { LaunchMode } from '../launch'
import type { RunPlan, RunPlanView } from '../types'
import { RunPlanEditor } from './RunPlanEditor'
import { confirmAction } from '../confirm'
import { getNodeTracing, getPythonTracing, setNodeTracing, setPythonTracing } from '../api'

export type LaunchSettingsDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  mode: LaunchMode
  onModeChange: (mode: LaunchMode) => void
  view: RunPlanView | null
  busy: boolean
  error: string | null
  onSave: (plan: RunPlan) => Promise<RunPlanView>
  program: string
  args: string
  port: string
  onProgramChange: (value: string) => void
  onArgsChange: (value: string) => void
  onPortChange: (value: string) => void
  tracingProjectOpen?: boolean
}

const MODES: LaunchMode[] = ['plan', 'manual']

const CLOSE_DISCARD_MESSAGE =
  'Discard unsaved plan edits and close the Customize launch dialog?'
const TAB_DISCARD_MESSAGE =
  'Discard unsaved plan edits and switch to the Manual command tab?'

function modeLabel(mode: LaunchMode): string {
  return mode === 'plan' ? 'Plan' : 'Manual command'
}

function tabId(mode: LaunchMode): string {
  return `launch-settings-tab-${mode}`
}

function panelId(mode: LaunchMode): string {
  return `launch-settings-panel-${mode}`
}

export function LaunchSettingsDialog({
  open,
  onOpenChange,
  mode,
  onModeChange,
  view,
  busy,
  error,
  onSave,
  program,
  args,
  port,
  onProgramChange,
  onArgsChange,
  onPortChange,
  tracingProjectOpen = false,
}: LaunchSettingsDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [planDirty, setPlanDirty] = useState(false)
  const [trackedOpen, setTrackedOpen] = useState(open)
  const tabRefs = useRef<Partial<Record<LaunchMode, HTMLButtonElement | null>>>({})
  const [nodeTracing, setNodeTracingState] = useState<boolean | null>(null)
  const [pythonTracing, setPythonTracingState] = useState<boolean | null>(null)
  const [tracingError, setTracingError] = useState<string | null>(null)

  useEffect(() => {
    if (!open || !tracingProjectOpen) return
    let cancelled = false
    getNodeTracing()
      .then((enabled) => {
        if (!cancelled) setNodeTracingState(enabled)
      })
      .catch(() => {
        if (!cancelled) setNodeTracingState(null)
      })
    getPythonTracing()
      .then((enabled) => {
        if (!cancelled) setPythonTracingState(enabled)
      })
      .catch(() => {
        if (!cancelled) setPythonTracingState(null)
      })
    return () => {
      cancelled = true
    }
  }, [open, tracingProjectOpen])

  async function changeNodeTracing(enabled: boolean) {
    setTracingError(null)
    try {
      setNodeTracingState(await setNodeTracing(enabled))
    } catch (error) {
      setTracingError(error instanceof Error ? error.message : String(error))
    }
  }

  async function changePythonTracing(enabled: boolean) {
    setTracingError(null)
    try {
      setPythonTracingState(await setPythonTracing(enabled))
    } catch (error) {
      setTracingError(error instanceof Error ? error.message : String(error))
    }
  }

  // Reset dirty tracking whenever the dialog opens or closes so a reopened
  // dialog never carries over the previous draft's state. Adjusting during
  // render avoids the extra effect pass.
  if (trackedOpen !== open) {
    setTrackedOpen(open)
    setPlanDirty(false)
  }

  async function requestOpenChange(nextOpen: boolean) {
    if (
      !nextOpen &&
      planDirty &&
      !(await confirmAction(CLOSE_DISCARD_MESSAGE))
    ) {
      return
    }
    onOpenChange(nextOpen)
  }

  async function selectMode(nextMode: LaunchMode): Promise<boolean> {
    if (nextMode === mode) return true
    if (mode === 'plan' && planDirty) {
      if (!(await confirmAction(TAB_DISCARD_MESSAGE))) return false
      // The tabpanel unmounts the editor, so its draft is already discarded.
      setPlanDirty(false)
    }
    onModeChange(nextMode)
    return true
  }

  function handleTabKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const currentIndex = MODES.indexOf(mode)
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight') {
      nextIndex = (currentIndex + 1) % MODES.length
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (currentIndex - 1 + MODES.length) % MODES.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = MODES.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    const nextMode = MODES[nextIndex] ?? mode
    void selectMode(nextMode).then((changed) => {
      if (changed) tabRefs.current[nextMode]?.focus()
    })
  }

  return (
    <Dialog.Root open={open} onOpenChange={requestOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop launch-settings-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog launch-settings-dialog"
          aria-label="Customize launch"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">Customize launch</Dialog.Title>
              <Dialog.Description className="keymap-description">
                Edit the saved run plan or set the manual command. The main Start
                button stays on the launch card and uses the selected tab.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close customize launch">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="data-scroll">
            {tracingProjectOpen && nodeTracing !== null ? (
              <div className="field launch-tracing-setting">
                <label className="form-label" htmlFor="launch-node-tracing">
                  <input
                    id="launch-node-tracing"
                    type="checkbox"
                    checked={nodeTracing}
                    onChange={(event) => void changeNodeTracing(event.target.checked)}
                  />{' '}
                  Automatic Node.js tracing
                </label>
                <p className="form-hint">
                  Records backend and database steps for Node.js apps in this
                  project without code changes. Applies from the next start.
                </p>
                {tracingError ? <p role="alert">{tracingError}</p> : null}
              </div>
            ) : null}
            {tracingProjectOpen && pythonTracing !== null ? (
              <div className="field launch-tracing-setting">
                <label className="form-label" htmlFor="launch-python-tracing">
                  <input
                    id="launch-python-tracing"
                    type="checkbox"
                    checked={pythonTracing}
                    onChange={(event) => void changePythonTracing(event.target.checked)}
                  />{' '}
                  Automatic Python tracing
                </label>
                <p className="form-hint">
                  Records backend and database steps for Python apps in this
                  project without code changes. Applies from the next start.
                </p>
              </div>
            ) : null}

            <div
              className="code-tabs"
              role="tablist"
              aria-label="Launch settings tabs"
              onKeyDown={handleTabKeyDown}
            >
              {MODES.map((tab) => {
                const selected = mode === tab
                return (
                  <button
                    key={tab}
                    ref={(element) => {
                      tabRefs.current[tab] = element
                    }}
                    type="button"
                    role="tab"
                    id={tabId(tab)}
                    aria-selected={selected}
                    aria-controls={panelId(tab)}
                    tabIndex={selected ? 0 : -1}
                    className={`code-tab${selected ? ' is-active' : ''}`}
                    onClick={() => void selectMode(tab)}
                  >
                    {modeLabel(tab)}
                  </button>
                )
              })}
            </div>

            {mode === 'plan' ? (
              <div
                id={panelId('plan')}
                role="tabpanel"
                aria-labelledby={tabId('plan')}
                tabIndex={0}
                className="launch-settings-panel"
              >
                <RunPlanEditor
                  view={view}
                  busy={busy}
                  error={error}
                  onSave={onSave}
                  onDirtyChange={setPlanDirty}
                />
              </div>
            ) : (
              <div
                id={panelId('manual')}
                role="tabpanel"
                aria-labelledby={tabId('manual')}
                tabIndex={0}
                className="launch-settings-panel"
              >
                <div className="field-row">
                  <div className="field">
                    <label className="form-label" htmlFor="launch-manual-program">
                      Program
                    </label>
                    <Input
                      id="launch-manual-program"
                      className="control-input"
                      value={program}
                      onChange={(event) => onProgramChange(event.target.value)}
                      placeholder="e.g. node"
                      autoComplete="off"
                      autoCapitalize="off"
                      spellCheck={false}
                    />
                  </div>
                  <div className="field">
                    <label className="form-label" htmlFor="launch-manual-port">
                      Port
                    </label>
                    <Input
                      id="launch-manual-port"
                      className="control-input"
                      value={port}
                      onChange={(event) => onPortChange(event.target.value)}
                      placeholder="e.g. 8787"
                      inputMode="numeric"
                      autoComplete="off"
                      spellCheck={false}
                    />
                  </div>
                </div>
                <div className="field field-full">
                  <label className="form-label" htmlFor="launch-manual-args">
                    Arguments
                  </label>
                  <Input
                    id="launch-manual-args"
                    className="control-input"
                    value={args}
                    onChange={(event) => onArgsChange(event.target.value)}
                    placeholder="e.g. server.mjs"
                    autoComplete="off"
                    autoCapitalize="off"
                    spellCheck={false}
                  />
                </div>
                <p className="plan-note">
                  The main Start uses this command while this tab is selected.
                </p>
              </div>
            )}
          </div>

          <footer className="keymap-footer is-end">
            <div className="web-access-actions">
              <Button type="button" size="sm" onClick={() => void requestOpenChange(false)}>
                Done
              </Button>
            </div>
          </footer>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
