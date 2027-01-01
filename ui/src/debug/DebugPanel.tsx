import { useEffect, useState, useSyncExternalStore } from 'react'
import {
  debugControl,
  debugSessionActive,
  expandVariable,
  getDebugState,
  installAdapter,
  selectFrame,
  startDebug,
  subscribeDebug,
  toggleDebugBreakpoint,
} from './store'
import type { DebugFrame, DebugVariable } from './types'

export function DebugPanel({
  filePath,
  unsaved,
  onOpenLocation,
}: {
  filePath: string | null
  unsaved: boolean
  onOpenLocation: (path: string, line: number, column: number) => void
}) {
  const debug = useSyncExternalStore(subscribeDebug, getDebugState, getDebugState)
  const status = debug.snapshot?.status ?? 'idle'
  const stopped = status === 'stopped'
  const running = status === 'running' || status === 'starting'
  const adapter = debug.adapter
  const missing = adapter !== null && !adapter.installed

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (!debugSessionActive()) return
      if (event.key === 'F5' && event.shiftKey) {
        event.preventDefault()
        void debugControl('stop')
      } else if (event.key === 'F5') {
        event.preventDefault()
        void debugControl('continue')
      } else if (event.key === 'F6') {
        event.preventDefault()
        void debugControl('pause')
      } else if (event.key === 'F10') {
        event.preventDefault()
        void debugControl('over')
      } else if (event.key === 'F11' && event.shiftKey) {
        event.preventDefault()
        void debugControl('out')
      } else if (event.key === 'F11') {
        event.preventDefault()
        void debugControl('into')
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])

  return (
    <section className="debug-panel" aria-label="Debug">
      <div className="debug-toolbar">
        <strong>Debug</strong>
        <span>{statusLabel(status, debug.snapshot?.label)}</span>
        <button
          type="button"
          disabled={!filePath || debug.busy || running || stopped}
          onClick={() => {
            if (filePath) void startDebug({ kind: 'file', path: filePath })
          }}
        >
          Debug file
        </button>
        <button type="button" disabled={!stopped} onClick={() => void debugControl('continue')}>
          Continue
        </button>
        <button type="button" disabled={!running} onClick={() => void debugControl('pause')}>
          Pause
        </button>
        <button type="button" disabled={!stopped} onClick={() => void debugControl('over')}>
          Step over
        </button>
        <button type="button" disabled={!stopped} onClick={() => void debugControl('into')}>
          Step into
        </button>
        <button type="button" disabled={!stopped} onClick={() => void debugControl('out')}>
          Step out
        </button>
        <button
          type="button"
          disabled={!running && !stopped}
          onClick={() => void debugControl('stop')}
        >
          Stop
        </button>
      </div>
      {unsaved ? (
        <p className="debug-note">Unsaved changes are not included. Save the file before debugging.</p>
      ) : null}
      {debug.error ? (
        <p className="debug-error" role="alert">
          {debug.error}
        </p>
      ) : null}
      {debug.snapshot?.message ? <p className="debug-note">{debug.snapshot.message}</p> : null}
      {missing && adapter ? (
        <div className="debug-install">
          <p>
            {adapter.name} {adapter.version} is not installed. The download is{' '}
            {formatBytes(adapter.bytes)} from {adapter.source}. Elucid checks the
            published checksum before installing it.
          </p>
          <button type="button" disabled={debug.busy} onClick={() => void installAdapter()}>
            Install debugger
          </button>
        </div>
      ) : null}
      {adapter?.problem && adapter.installed ? (
        <p className="debug-note">{adapter.problem}</p>
      ) : null}
      <div className="debug-columns">
        <section aria-label="Call stack">
          <h4>Call stack</h4>
          {debug.frames.length === 0 ? (
            <p className="index-muted">Not paused.</p>
          ) : (
            <div className="debug-list">
              {debug.frames.map((frame) => (
                <FrameRow
                  key={frame.id}
                  frame={frame}
                  selected={frame.id === debug.selectedFrame}
                  projectRoot={debug.projectRoot}
                  onSelect={() => {
                    void selectFrame(frame.id)
                    const path = relative(frame, debug.projectRoot)
                    if (path) onOpenLocation(path, frame.line, frame.column)
                  }}
                />
              ))}
            </div>
          )}
        </section>
        <section aria-label="Variables">
          <h4>Variables</h4>
          {debug.scopes.length === 0 ? (
            <p className="index-muted">Variables appear when the program is paused.</p>
          ) : (
            debug.scopes.map((scope) => (
              <div key={scope.reference} className="debug-scope">
                <h5>{scope.name}</h5>
                <VariableList
                  values={debug.variables[scope.reference] ?? []}
                  loaded={debug.variables}
                />
              </div>
            ))
          )}
        </section>
        <section aria-label="Breakpoints">
          <h4>Breakpoints</h4>
          {debug.breakpoints.length === 0 ? (
            <p className="index-muted">Click the gutter or press F9.</p>
          ) : (
            <div className="debug-list">
              {debug.breakpoints.map((breakpoint) => (
                <div key={`${breakpoint.path}:${breakpoint.line}`} className="debug-row">
                  <button
                    type="button"
                    aria-label={`Open breakpoint at ${breakpoint.path}:${breakpoint.line}`}
                    onClick={() => onOpenLocation(breakpoint.path, breakpoint.line, 1)}
                  >
                    {breakpoint.path}:{breakpoint.line}
                  </button>
                  <button
                    type="button"
                    aria-label={`Remove breakpoint at ${breakpoint.path}:${breakpoint.line}`}
                    onClick={() => toggleDebugBreakpoint(breakpoint.path, breakpoint.line)}
                  >
                    Remove
                  </button>
                </div>
              ))}
            </div>
          )}
        </section>
      </div>
      <section aria-label="Debug output">
        <h4>Output</h4>
        <pre className="debug-output">{debug.output || 'No output yet.'}</pre>
      </section>
    </section>
  )
}

function FrameRow({
  frame,
  selected,
  projectRoot,
  onSelect,
}: {
  frame: DebugFrame
  selected: boolean
  projectRoot: string
  onSelect: () => void
}) {
  const path = relative(frame, projectRoot)
  return (
    <div className={`debug-row${selected ? ' is-selected' : ''}`}>
      <button type="button" aria-label={`Show frame ${frame.name}`} onClick={onSelect}>
        {frame.name}
        {path ? ` ${path}:${frame.line}` : ''}
      </button>
    </div>
  )
}

function VariableList({
  values,
  loaded,
}: {
  values: DebugVariable[]
  loaded: Record<string, DebugVariable[]>
}) {
  return (
    <div className="debug-list">
      {values.map((variable, index) => (
        <VariableRow
          key={`${variable.name}:${index}`}
          variable={variable}
          loaded={loaded}
        />
      ))}
    </div>
  )
}

function VariableRow({
  variable,
  loaded,
}: {
  variable: DebugVariable
  loaded: Record<string, DebugVariable[]>
}) {
  const [open, setOpen] = useState(false)
  return (
    <div className="debug-variable">
      <div className="debug-row">
        {variable.reference ? (
          <button
            type="button"
            aria-label={`${open ? 'Collapse' : 'Expand'} ${variable.name}`}
            onClick={() => {
              const next = !open
              setOpen(next)
              if (next && variable.reference) void expandVariable(variable.reference)
            }}
          >
            {variable.name}
          </button>
        ) : (
          <span>{variable.name}</span>
        )}
        <span className="debug-variable-value">{variable.value}</span>
      </div>
      {open && variable.reference && loaded[variable.reference] ? (
        <VariableList values={loaded[variable.reference]} loaded={loaded} />
      ) : null}
    </div>
  )
}

function relative(frame: DebugFrame, projectRoot: string): string | null {
  if (!frame.path) return null
  const root = projectRoot.replace(/\/$/, '')
  if (frame.path.startsWith(`${root}/`)) return frame.path.slice(root.length + 1)
  return frame.path
}

function statusLabel(status: string, label?: string): string {
  if (status === 'idle') return 'Idle'
  return label ? `${status} · ${label}` : status
}

function formatBytes(bytes: number): string {
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}
