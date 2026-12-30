import { useEffect, useRef } from 'react'
import { FitAddon } from '@xterm/addon-fit'
import { SearchAddon } from '@xterm/addon-search'
import { SerializeAddon } from '@xterm/addon-serialize'
import { WebLinksAddon } from '@xterm/addon-web-links'
import { Terminal, type ITheme } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { LoaderCircle } from 'lucide-react'
import type { Theme } from '../theme'
import {
  openTerminalUrl,
  parseOsc7Cwd,
  parseOsc133State,
} from '../terminal/osc'
import { terminalScrollback } from '../terminal/title'
import { stripTerminalAnsi, TERMINAL_HISTORY_IDLE_MS } from '../terminal/history'
import type {
  TerminalPromptState,
  TerminalTab,
  TerminalWorkspaceController,
} from '../terminal/workspace'

export type TerminalSearchOptions = {
  caseSensitive: boolean
  wholeWord: boolean
  regex: boolean
}

/** Handle the workspace uses to drive the active tab's search addon. */
export type TerminalSearchHandle = {
  searchNext(query: string, options: TerminalSearchOptions): void
  searchPrevious(query: string, options: TerminalSearchOptions): void
  clearSearch(): void
}

export type TerminalViewProps = {
  tab: TerminalTab
  controller: TerminalWorkspaceController
  theme: Theme
  active: boolean
  scrollback?: number
  onSearchReady?: (handle: TerminalSearchHandle) => void
  onSearchResults?: (resultCount: number) => void
  onSnapshot?: (data: string) => void
}

// The single authoritative xterm theme mapping for terminal views.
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

function promptStateFor(state: ReturnType<typeof parseOsc133State>): TerminalPromptState | null {
  switch (state) {
    case 'command-start':
      return 'running'
    case 'prompt-start':
    case 'prompt-end':
    case 'command-end':
      return 'idle'
    default:
      return null
  }
}

/**
 * One xterm per tab view. The view never owns PTY lifetime: it attaches to
 * the controller for events, forwards input/resize, and its cleanup
 * disposes only the xterm instance, never `closeTab`.
 */
export function TerminalView({
  tab,
  controller,
  theme,
  active,
  scrollback,
  onSearchReady,
  onSearchResults,
  onSnapshot,
}: TerminalViewProps) {
  const containerRef = useRef<HTMLDivElement | null>(null)
  const terminalRef = useRef<Terminal | null>(null)
  const fitRef = useRef<() => void>(() => {})
  const controllerRef = useRef(controller)
  const onSearchReadyRef = useRef(onSearchReady)
  const onSearchResultsRef = useRef(onSearchResults)
  const onSnapshotRef = useRef(onSnapshot)
  const serializeRef = useRef<SerializeAddon | null>(null)
  useEffect(() => {
    controllerRef.current = controller
    onSearchReadyRef.current = onSearchReady
    onSearchResultsRef.current = onSearchResults
    onSnapshotRef.current = onSnapshot
  })

  useEffect(() => {
    const container = containerRef.current
    if (!container) return
    let disposed = false
    const terminal = new Terminal({
      cursorBlink: true,
      cursorStyle: 'bar',
      fontFamily:
        "'Geist Mono', ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
      fontSize: 12,
      lineHeight: 1.2,
      scrollback: terminalScrollback(scrollback),
      screenReaderMode: true,
      theme: terminalTheme(theme),
    })
    terminalRef.current = terminal
    const fit = new FitAddon()
    const search = new SearchAddon()
    terminal.loadAddon(fit)
    terminal.loadAddon(search)
    if (onSnapshotRef.current || onSnapshot) {
      const serialize = new SerializeAddon()
      serializeRef.current = serialize
      terminal.loadAddon(serialize)
    }
    terminal.loadAddon(
      new WebLinksAddon((event, uri) => {
        openTerminalUrl(uri, event)
      }),
    )
    terminal.open(container)
    const textarea = container.querySelector<HTMLTextAreaElement>(
      '.xterm-helper-textarea',
    )
    textarea?.setAttribute('aria-label', 'Terminal input')

    const fitNow = () => {
      if (disposed) return
      if (container.clientWidth === 0 || container.clientHeight === 0) return
      try {
        fit.fit()
      } catch {
        // A hidden or still-laid-out terminal is fitted again on resize.
      }
    }
    fitRef.current = fitNow
    fitNow()
    const observer =
      typeof ResizeObserver === 'undefined'
        ? null
        : new ResizeObserver(fitNow)
    observer?.observe(container)

    const dataDisposable = terminal.onData((data) => {
      controllerRef.current.write(tab.id, data)
    })
    const resizeDisposable = terminal.onResize(({ cols, rows }) => {
      controllerRef.current.resize(tab.id, cols, rows)
    })
    // Surface the addon's find result (match/no match) for the polite
    // live status instead of discarding it.
    const resultsDisposable = search.onDidChangeResults(({ resultCount }) => {
      onSearchResultsRef.current?.(resultCount)
    })

    terminal.parser.registerOscHandler(0, (data) => {
      controllerRef.current.setTitle(tab.id, data)
      return true
    })
    terminal.parser.registerOscHandler(2, (data) => {
      controllerRef.current.setTitle(tab.id, data)
      return true
    })
    terminal.parser.registerOscHandler(7, (data) => {
      const cwd = parseOsc7Cwd(data)
      if (cwd !== null) controllerRef.current.setCwd(tab.id, cwd)
      return true
    })
    terminal.parser.registerOscHandler(133, (data) => {
      const state = promptStateFor(parseOsc133State(data))
      if (state !== null) controllerRef.current.setPromptState(tab.id, state)
      return true
    })

    onSearchReadyRef.current?.({
      searchNext: (query, options) => search.findNext(query, options),
      searchPrevious: (query, options) => search.findPrevious(query, options),
      clearSearch: () => search.clearDecorations(),
    })

    if (document.fonts?.ready) {
      void document.fonts.ready.then(() => {
        if (!disposed) fitNow()
      })
    }

    return () => {
      disposed = true
      observer?.disconnect()
      dataDisposable.dispose()
      resizeDisposable.dispose()
      resultsDisposable.dispose()
      const serialize = serializeRef.current
      if (serialize && onSnapshotRef.current) {
        try {
          const snapshot = stripTerminalAnsi(serialize.serialize())
          if (snapshot.trim().length > 0) onSnapshotRef.current(snapshot)
        } catch {
          // A disposed terminal cannot be serialized; keep the last idle snapshot.
        }
      }
      serializeRef.current = null
      terminal.dispose()
      terminalRef.current = null
    }
    // The xterm lives for the whole view (tab) lifetime; the theme and
    // active effects below adjust it in place.
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mount once per tab view
  }, [tab.id])

  // Subscribe to the controller for this tab's events; attaching flushes
  // any early output buffered before the view mounted.
  useEffect(() => {
    let snapshotTimer: ReturnType<typeof setTimeout> | undefined
    const scheduleSnapshot = () => {
      const serialize = serializeRef.current
      if (!serialize || !onSnapshotRef.current) return
      if (snapshotTimer !== undefined) clearTimeout(snapshotTimer)
      snapshotTimer = setTimeout(() => {
        snapshotTimer = undefined
        try {
          const snapshot = stripTerminalAnsi(serialize.serialize())
          if (snapshot.trim().length > 0) onSnapshotRef.current?.(snapshot)
        } catch {
          // Ignore serialization races during disposal.
        }
      }, TERMINAL_HISTORY_IDLE_MS)
    }
    const detach = controllerRef.current.attach(tab.id, (event) => {
      const terminal = terminalRef.current
      if (!terminal) return
      if (event.type === 'output') {
        terminal.write(event.data)
        scheduleSnapshot()
        return
      }
      terminal.write(
        `\r\n[shell exited: ${
          event.signal
            ? `signal ${event.signal}`
            : `exit code ${event.code ?? 'unknown'}`
        }]\r\n`,
      )
      scheduleSnapshot()
    })
    return () => {
      if (snapshotTimer !== undefined) clearTimeout(snapshotTimer)
      detach()
    }
  }, [tab.id])

  // A restart bumps `generation` on the same tab identity: reset the xterm
  // buffer in place instead of closing the tab or recreating the view.
  const generationRef = useRef(tab.generation)
  useEffect(() => {
    if (generationRef.current === tab.generation) return
    generationRef.current = tab.generation
    terminalRef.current?.reset()
  }, [tab.generation])

  useEffect(() => {
    if (!active) return
    fitRef.current()
    terminalRef.current?.focus()
  }, [active])

  useEffect(() => {
    const terminal = terminalRef.current
    if (!terminal) return
    terminal.options.theme = terminalTheme(theme)
    terminal.options.minimumContrastRatio = theme === 'contrast' ? 7 : 4.5
    fitRef.current()
  }, [theme])

  const statusText =
    tab.status === 'starting'
      ? 'Starting…'
      : tab.status === 'exited'
        ? 'Exited'
        : tab.status === 'failed'
          ? 'Failed'
          : null

  return (
    <div className="terminal-view">
      <div className="terminal-view-body" ref={containerRef} />
      {statusText ? (
        <div
          className={`terminal-view-status is-${tab.status}`}
          role="status"
        >
          {tab.status === 'starting' ? (
            <LoaderCircle className="spin" size={12} aria-hidden="true" />
          ) : null}
          <span>{statusText}</span>
          {tab.status === 'failed' && tab.error ? (
            <span>{tab.error}</span>
          ) : null}
        </div>
      ) : null}
    </div>
  )
}
