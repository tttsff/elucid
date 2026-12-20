import { useEffect, useRef, useState } from 'react'
import { FitAddon } from '@xterm/addon-fit'
import { Terminal, type ITheme } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { CircleAlert, LoaderCircle, X } from 'lucide-react'
import {
  closeTerminal,
  openTerminal,
  resizeTerminal,
  writeTerminal,
} from '../api'
import type { Theme } from '../theme'
import type { TerminalEvent } from '../types'

export type InteractiveTerminalProps = {
  theme: Theme
  onClose: () => void
}

type TerminalStatus = 'starting' | 'running' | 'exited' | 'error'

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The terminal could not be started.'
}

function terminalTheme(theme: Theme): ITheme {
  if (theme === 'light') {
    return {
      background: '#ffffff',
      foreground: '#24292f',
      cursor: '#4f7d00',
      cursorAccent: '#ffffff',
      selectionBackground: 'rgba(79, 125, 0, 0.2)',
      black: '#24292f',
      red: '#cf222e',
      green: '#116329',
      yellow: '#9a6700',
      blue: '#0969da',
      magenta: '#8250df',
      cyan: '#1b7c83',
      white: '#6e7781',
      brightBlack: '#57606a',
      brightRed: '#a40e26',
      brightGreen: '#1a7f37',
      brightYellow: '#7d4e00',
      brightBlue: '#0550ae',
      brightMagenta: '#6639ba',
      brightCyan: '#0e6d78',
      brightWhite: '#ffffff',
    }
  }
  if (theme === 'contrast') {
    return {
      background: '#000000',
      foreground: '#ffffff',
      cursor: '#ffe600',
      cursorAccent: '#000000',
      selectionBackground: 'rgba(255, 230, 0, 0.35)',
      black: '#ffffff',
      red: '#ff6b7a',
      green: '#b8ff8a',
      yellow: '#ffe600',
      blue: '#8fd8ff',
      magenta: '#ffb3ff',
      cyan: '#8fffd7',
      white: '#ffffff',
      brightBlack: '#d0d0d0',
      brightRed: '#ff9aa5',
      brightGreen: '#d4ffb0',
      brightYellow: '#fff27a',
      brightBlue: '#b8e8ff',
      brightMagenta: '#ffd0ff',
      brightCyan: '#b8fff0',
      brightWhite: '#ffffff',
    }
  }
  return {
    background: '#080b10',
    foreground: '#e6edf3',
    cursor: '#c7f56b',
    cursorAccent: '#080b10',
    selectionBackground: 'rgba(199, 245, 107, 0.25)',
    black: '#1b2029',
    red: '#ff7b72',
    green: '#7ee787',
    yellow: '#d29922',
    blue: '#79c0ff',
    magenta: '#d2a8ff',
    cyan: '#56d4dd',
    white: '#c9d1d9',
    brightBlack: '#6e7681',
    brightRed: '#ffa198',
    brightGreen: '#aff5b4',
    brightYellow: '#e3b341',
    brightBlue: '#a5d6ff',
    brightMagenta: '#e2c5ff',
    brightCyan: '#b0f0f5',
    brightWhite: '#ffffff',
  }
}

export function InteractiveTerminal({
  theme,
  onClose,
}: InteractiveTerminalProps) {
  const bodyRef = useRef<HTMLDivElement | null>(null)
  const terminalRef = useRef<Terminal | null>(null)
  const [status, setStatus] = useState<TerminalStatus>('starting')
  const [shell, setShell] = useState<string | null>(null)
  const [cwd, setCwd] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [exit, setExit] = useState<{
    code: number | null
    signal: string | null
  } | null>(null)

  useEffect(() => {
    const container = bodyRef.current
    if (!container) return
    let disposed = false
    let terminalId: string | null = null
    let exited = false
    let pendingInput = ''
    let pendingResize: { cols: number; rows: number } | null = null
    const terminal = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      fontFamily:
        "'Geist Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
      fontSize: 12,
      lineHeight: 1.2,
      scrollback: 5000,
      screenReaderMode: true,
    })
    const fit = new FitAddon()
    terminal.loadAddon(fit)
    terminal.open(container)
    terminalRef.current = terminal
    const textarea = container.querySelector<HTMLTextAreaElement>(
      '.xterm-helper-textarea',
    )
    textarea?.setAttribute('aria-label', 'Terminal input')

    const fitNow = () => {
      if (container.clientWidth === 0 || container.clientHeight === 0) return
      try {
        fit.fit()
      } catch {
        // A hidden or still-laid-out terminal will be fitted again on resize.
      }
    }
    fitNow()
    const observer =
      typeof ResizeObserver === 'undefined'
        ? null
        : new ResizeObserver(fitNow)
    observer?.observe(container)
    window.addEventListener('resize', fitNow)
    const dataDisposable = terminal.onData((data) => {
      if (terminalId) void writeTerminal(terminalId, data).catch(() => {})
      else pendingInput += data
    })
    const resizeDisposable = terminal.onResize(({ cols, rows }) => {
      if (terminalId) void resizeTerminal(terminalId, cols, rows).catch(() => {})
      else pendingResize = { cols, rows }
    })

    void openTerminal(
      { cols: terminal.cols, rows: terminal.rows },
      (event: TerminalEvent) => {
        if (disposed) return
        if (event.type === 'output') {
          terminal.write(event.data)
          return
        }
        exited = true
        setStatus('exited')
        setExit({ code: event.code, signal: event.signal })
        const detail = event.signal
          ? `signal ${event.signal}`
          : `exit code ${event.code ?? 'unknown'}`
        terminal.write(`\r\n[shell exited: ${detail}]\r\n`)
      },
    )
      .then((info) => {
        if (disposed) {
          void closeTerminal(info.id).catch(() => {})
          return
        }
        terminalId = info.id
        if (pendingResize) {
          void resizeTerminal(info.id, pendingResize.cols, pendingResize.rows).catch(
            () => {},
          )
          pendingResize = null
        }
        if (pendingInput) {
          void writeTerminal(info.id, pendingInput).catch(() => {})
          pendingInput = ''
        }
        setShell(info.shell)
        setCwd(info.cwd)
        if (!exited) setStatus('running')
        terminal.focus()
        if (document.fonts?.ready) {
          void document.fonts.ready.then(() => {
            if (!disposed) fitNow()
          })
        }
      })
      .catch((reason: unknown) => {
        if (disposed) return
        setStatus('error')
        setError(errorMessage(reason))
      })

    return () => {
      disposed = true
      observer?.disconnect()
      window.removeEventListener('resize', fitNow)
      dataDisposable.dispose()
      resizeDisposable.dispose()
      if (terminalId) void closeTerminal(terminalId).catch(() => {})
      terminal.dispose()
      terminalRef.current = null
    }
  }, [])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal) return
    terminal.options.theme = terminalTheme(theme)
    terminal.options.minimumContrastRatio = theme === 'contrast' ? 7 : 4.5
  }, [theme])

  const statusText =
    status === 'starting'
      ? 'Starting…'
      : status === 'running'
        ? 'Running'
        : status === 'exited'
          ? 'Exited'
          : 'Failed'

  return (
    <section className="interactive-terminal" aria-label="Interactive terminal">
      <header className="interactive-terminal-head">
        <span className="interactive-terminal-title">Terminal</span>
        {shell ? (
          <code
            className="interactive-terminal-shell"
            title={cwd ? `${shell} in ${cwd}` : shell}
          >
            {shell}
          </code>
        ) : null}
        <span
          className={`interactive-terminal-status is-${status}`}
          role="status"
          aria-live="polite"
        >
          {status === 'starting' ? (
            <LoaderCircle className="spin" size={12} aria-hidden="true" />
          ) : null}
          {statusText}
        </span>
        <button
          type="button"
          className="editor-icon-button"
          aria-label="Close terminal"
          title="Close terminal"
          onClick={onClose}
        >
          <X size={13} aria-hidden="true" />
        </button>
      </header>
      {error ? (
        <div className="editor-error" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{error}</span>
        </div>
      ) : null}
      {exit ? (
        <div className="interactive-terminal-exit" role="status">
          Shell exited with{' '}
          {exit.signal
            ? `signal ${exit.signal}`
            : `code ${exit.code ?? 'unknown'}`}
          . Close and reopen the terminal to start a new shell.
        </div>
      ) : null}
      <div className="interactive-terminal-body" ref={bodyRef} />
    </section>
  )
}
