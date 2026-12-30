import { act, render } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { openExternal } from '../api'
import type { Theme } from '../theme'
import type {
  TerminalPromptState,
  TerminalTab,
  TerminalWorkspaceController,
} from '../terminal/workspace'
import {
  TerminalView,
  type TerminalSearchHandle,
} from './TerminalView'

const xterm = vi.hoisted(() => ({
  terminals: [] as MockTerminal[],
  fitAddons: [] as MockFitAddon[],
  searchAddons: [] as MockSearchAddon[],
  webLinksAddons: [] as MockWebLinksAddon[],
}))

type MockTerminal = {
  cols: number
  rows: number
  options: Record<string, unknown>
  addons: unknown[]
  dataHandlers: Array<(data: string) => void>
  resizeHandlers: Array<(size: { cols: number; rows: number }) => void>
  oscHandlers: Map<number, (data: string) => boolean>
  writes: string[]
  focusCalls: number
  resetCalls: number
  disposed: boolean
  loadAddon: (addon: unknown) => void
  open: (container: HTMLElement) => void
  onData: (handler: (data: string) => void) => { dispose: () => void }
  onResize: (
    handler: (size: { cols: number; rows: number }) => void,
  ) => { dispose: () => void }
  write: (data: string) => void
  reset: () => void
  focus: () => void
  dispose: () => void
  parser: {
    registerOscHandler: (
      id: number,
      handler: (data: string) => boolean,
    ) => { dispose: () => void }
  }
}

type MockFitAddon = { fitCalls: number; fit: () => void }
type MockSearchAddon = {
  findNext: ReturnType<typeof vi.fn>
  findPrevious: ReturnType<typeof vi.fn>
  clearDecorations: ReturnType<typeof vi.fn>
  onDidChangeResults: ReturnType<typeof vi.fn>
}
type MockWebLinksAddon = {
  handler: (event: { preventDefault: () => void }, uri: string) => void
}

vi.mock('@xterm/xterm', () => {
  class MockTerminal {
    cols = 80
    rows = 24
    options: Record<string, unknown> = {}
    addons: unknown[] = []
    dataHandlers: Array<(data: string) => void> = []
    resizeHandlers: Array<(size: { cols: number; rows: number }) => void> = []
    oscHandlers = new Map<number, (data: string) => boolean>()
    writes: string[] = []
    focusCalls = 0
    resetCalls = 0
    disposed = false

    constructor(options: Record<string, unknown> = {}) {
      this.options = { ...options }
      xterm.terminals.push(this as unknown as MockTerminal)
    }

    loadAddon(addon: unknown) {
      this.addons.push(addon)
    }

    open(container: HTMLElement) {
      const textarea = document.createElement('textarea')
      textarea.className = 'xterm-helper-textarea'
      container.appendChild(textarea)
      Object.defineProperty(container, 'clientWidth', {
        configurable: true,
        get: () => 800,
      })
      Object.defineProperty(container, 'clientHeight', {
        configurable: true,
        get: () => 600,
      })
    }

    onData(handler: (data: string) => void) {
      this.dataHandlers.push(handler)
      return { dispose: vi.fn() }
    }

    onResize(handler: (size: { cols: number; rows: number }) => void) {
      this.resizeHandlers.push(handler)
      return { dispose: vi.fn() }
    }

    write(data: string) {
      this.writes.push(data)
    }

    reset() {
      this.resetCalls += 1
    }

    focus() {
      this.focusCalls += 1
    }

    dispose() {
      this.disposed = true
    }

    parser = {
      registerOscHandler: (
        id: number,
        handler: (data: string) => boolean,
      ): { dispose: () => void } => {
        this.oscHandlers.set(id, handler)
        return { dispose: vi.fn() }
      },
    }
  }

  return { Terminal: MockTerminal }
})

vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fitCalls = 0
    constructor() {
      xterm.fitAddons.push(this as unknown as MockFitAddon)
    }
    fit() {
      this.fitCalls += 1
    }
  },
}))

vi.mock('@xterm/addon-search', () => ({
  SearchAddon: class {
    findNext = vi.fn()
    findPrevious = vi.fn()
    clearDecorations = vi.fn()
    onDidChangeResults = vi.fn(() => ({ dispose: vi.fn() }))
    constructor() {
      xterm.searchAddons.push(this as unknown as MockSearchAddon)
    }
  },
}))


vi.mock('@xterm/addon-serialize', () => ({
  SerializeAddon: class {
    serialize() {
      return 'snapshot-from-serialize'
    }
  },
}))

vi.mock('@xterm/addon-web-links', () => ({
  WebLinksAddon: class {
    handler: (event: { preventDefault: () => void }, uri: string) => void
    constructor(
      handler: (event: { preventDefault: () => void }, uri: string) => void,
    ) {
      this.handler = handler
      xterm.webLinksAddons.push(this as unknown as MockWebLinksAddon)
    }
  },
}))

vi.mock('../api', () => ({
  openExternal: vi.fn(async () => {}),
}))

const mockOpenExternal = vi.mocked(openExternal)

function fakeController(): TerminalWorkspaceController {
  return {
    tabs: [],
    activeId: null,
    activeTab: null,
    addTab: vi.fn(async () => {}),
    closeTab: vi.fn(async () => {}),
    restartTab: vi.fn(async () => {}),
    activateTab: vi.fn(),
    renameTab: vi.fn(),
    write: vi.fn(),
    resize: vi.fn(),
    setTitle: vi.fn(),
    setCwd: vi.fn(),
    setPromptState: vi.fn(),
    attach: vi.fn(() => vi.fn()),
    liveCount: 0,
    closeAll: vi.fn(async () => {}),
  }
}

function tab(overrides: Partial<TerminalTab> = {}): TerminalTab {
  return {
    id: 'tab-1',
    ptyId: 'pty-1',
    generation: 0,
    title: 'Terminal 1',
    customTitle: null,
    shell: '/bin/bash',
    cwd: '/repo',
    shellIntegration: true,
    status: 'running',
    exit: null,
    error: null,
    promptState: 'unknown',
    ...overrides,
  }
}

function renderView(
  controller: TerminalWorkspaceController,
  options: {
    initialTab?: TerminalTab
    theme?: Theme
    active?: boolean
    onSearchReady?: (handle: TerminalSearchHandle) => void
  } = {},
) {
  let currentTab = options.initialTab ?? tab()
  let currentTheme = options.theme ?? 'dark'
  let currentActive = options.active ?? true
  const onSearchReady = options.onSearchReady ?? vi.fn()
  const renderTree = () => (
    <TerminalView
      tab={currentTab}
      controller={controller}
      theme={currentTheme}
      active={currentActive}
      onSearchReady={onSearchReady}
    />
  )
  const view = render(renderTree())
  const rerenderTab = (
    next: Partial<TerminalTab>,
    overrides: { active?: boolean; theme?: Theme } = {},
  ) => {
    currentTab = { ...currentTab, ...next }
    if ('active' in overrides) currentActive = overrides.active ?? true
    if ('theme' in overrides) currentTheme = overrides.theme ?? 'dark'
    view.rerender(renderTree())
  }
  return { ...view, rerenderTab }
}

function terminal(index = 0): MockTerminal {
  return xterm.terminals[index] as MockTerminal
}

function listenerFor(controller: TerminalWorkspaceController) {
  const calls = (controller.attach as ReturnType<typeof vi.fn>).mock.calls
  return calls[0]?.[1] as (event: {
    type: string
    data?: string
    code?: number | null
    signal?: string | null
  }) => void
}

beforeEach(() => {
  vi.clearAllMocks()
  xterm.terminals.length = 0
  xterm.fitAddons.length = 0
  xterm.searchAddons.length = 0
  xterm.webLinksAddons.length = 0
})

describe('TerminalView', () => {
  it('creates one accessible xterm per view and attaches to the controller', () => {
    const controller = fakeController()
    renderView(controller)
    expect(xterm.terminals).toHaveLength(1)
    const term = terminal()
    expect(term.options.screenReaderMode).toBe(true)
    expect(term.addons).toHaveLength(3)
    expect(
      xterm.fitAddons.every((addon) => term.addons.includes(addon)),
    ).toBe(true)
    expect(
      xterm.searchAddons.every((addon) => term.addons.includes(addon)),
    ).toBe(true)
    expect(
      xterm.webLinksAddons.every((addon) => term.addons.includes(addon)),
    ).toBe(true)
    expect(controller.attach).toHaveBeenCalledWith('tab-1', expect.any(Function))
    const textarea = document.querySelector('.xterm-helper-textarea')
    expect(textarea?.getAttribute('aria-label')).toBe('Terminal input')
  })

  it('writes buffered output and reports exit through the attached listener', () => {
    const controller = fakeController()
    renderView(controller)
    const term = terminal()
    const listener = listenerFor(controller)
    act(() => listener({ type: 'output', data: 'hello\r\n' }))
    expect(term.writes).toContain('hello\r\n')
    act(() => listener({ type: 'exit', code: 0, signal: null }))
    expect(term.writes.some((data) => data.includes('shell exited'))).toBe(true)
  })

  it('flushes a serialized snapshot on unmount when capture is enabled', () => {
    const controller = fakeController()
    const onSnapshot = vi.fn()
    const view = render(
      <TerminalView
        tab={tab()}
        controller={controller}
        theme="dark"
        active
        onSnapshot={onSnapshot}
      />,
    )
    view.unmount()
    expect(onSnapshot).toHaveBeenCalledWith('snapshot-from-serialize')
  })

  it('routes input and resize to the controller', () => {
    const controller = fakeController()
    renderView(controller)
    const term = terminal()
    act(() => term.dataHandlers[0]?.('ls\r'))
    expect(controller.write).toHaveBeenCalledWith('tab-1', 'ls\r')
    act(() => term.resizeHandlers[0]?.({ cols: 100, rows: 30 }))
    expect(controller.resize).toHaveBeenCalledWith('tab-1', 100, 30)
  })

  it('resets the xterm on restart without creating a second one', () => {
    const controller = fakeController()
    const { rerenderTab } = renderView(controller)
    rerenderTab({ generation: 1, status: 'starting', ptyId: null })
    expect(xterm.terminals).toHaveLength(1)
    expect(terminal().resetCalls).toBe(1)
    expect(terminal().disposed).toBe(false)
  })

  it('disposes only the xterm on unmount, never closing the tab', () => {
    const controller = fakeController()
    const { unmount } = renderView(controller)
    const detach = (controller.attach as ReturnType<typeof vi.fn>).mock
      .results[0]?.value as () => void
    unmount()
    expect(terminal().disposed).toBe(true)
    expect(detach).toHaveBeenCalledTimes(1)
    expect(controller.closeTab).not.toHaveBeenCalled()
    expect(controller.closeAll).not.toHaveBeenCalled()
  })

  it('fits and focuses only when the view becomes active', () => {
    const controller = fakeController()
    const { rerenderTab } = renderView(controller, { active: false })
    const term = terminal()
    const fit = xterm.fitAddons[0] as MockFitAddon
    expect(term.focusCalls).toBe(0)
    rerenderTab({}, { active: true })
    expect(fit.fitCalls).toBeGreaterThan(0)
    expect(term.focusCalls).toBeGreaterThan(0)
  })

  it('refits on theme change without recreating the xterm', () => {
    const controller = fakeController()
    const view = render(
      <TerminalView
        tab={tab()}
        controller={controller}
        theme="dark"
        active
        onSearchReady={vi.fn()}
      />,
    )
    const term = terminal()
    const fit = xterm.fitAddons[0] as MockFitAddon
    const fitBefore = fit.fitCalls
    view.rerender(
      <TerminalView
        tab={tab()}
        controller={controller}
        theme="light"
        active
        onSearchReady={vi.fn()}
      />,
    )
    expect(xterm.terminals).toHaveLength(1)
    expect((term.options.theme as Record<string, unknown>).background).toBe(
      '#ffffff',
    )
    expect(term.options.minimumContrastRatio).toBe(4.5)
    expect(fit.fitCalls).toBeGreaterThan(fitBefore)
  })

  it('registers OSC 0/2/7/133 handlers that update the controller', () => {
    const controller = fakeController()
    renderView(controller)
    const term = terminal()
    expect([...term.oscHandlers.keys()].sort((a, b) => a - b)).toEqual([
      0, 2, 7, 133,
    ])
    act(() => term.oscHandlers.get(0)?.('deploy'))
    expect(controller.setTitle).toHaveBeenCalledWith('tab-1', 'deploy')
    act(() => term.oscHandlers.get(2)?.('build'))
    expect(controller.setTitle).toHaveBeenCalledWith('tab-1', 'build')
    act(() => term.oscHandlers.get(7)?.('file://host/tmp/x'))
    expect(controller.setCwd).toHaveBeenCalledWith('tab-1', '/tmp/x')
    act(() => term.oscHandlers.get(7)?.('http://host/x'))
    expect(controller.setCwd).toHaveBeenCalledTimes(1)
    const states: TerminalPromptState[] = []
    act(() => term.oscHandlers.get(133)?.('C'))
    states.push('running')
    expect(controller.setPromptState).toHaveBeenCalledWith('tab-1', 'running')
    act(() => term.oscHandlers.get(133)?.('A'))
    expect(controller.setPromptState).toHaveBeenLastCalledWith('tab-1', 'idle')
    act(() => term.oscHandlers.get(133)?.('B'))
    expect(controller.setPromptState).toHaveBeenLastCalledWith('tab-1', 'idle')
    act(() => term.oscHandlers.get(133)?.('D;1'))
    expect(controller.setPromptState).toHaveBeenLastCalledWith('tab-1', 'idle')
    act(() => term.oscHandlers.get(133)?.('E'))
    expect(controller.setPromptState).toHaveBeenCalledTimes(4)
  })

  it('exposes a search handle bound to the search addon', () => {
    const controller = fakeController()
    const onSearchReady = vi.fn()
    renderView(controller, { onSearchReady })
    expect(onSearchReady).toHaveBeenCalledTimes(1)
    const handle = onSearchReady.mock.calls[0]?.[0] as TerminalSearchHandle
    const search = xterm.searchAddons[0] as MockSearchAddon
    const options = { caseSensitive: true, wholeWord: false, regex: true }
    handle.searchNext('foo', options)
    expect(search.findNext).toHaveBeenCalledWith('foo', options)
    handle.searchPrevious('foo', options)
    expect(search.findPrevious).toHaveBeenCalledWith('foo', options)
    handle.clearSearch()
    expect(search.clearDecorations).toHaveBeenCalled()
  })

  it('opens only safe links through the external opener', () => {
    const controller = fakeController()
    renderView(controller)
    const webLinks = xterm.webLinksAddons[0] as MockWebLinksAddon
    const safeEvent = { preventDefault: vi.fn() }
    webLinks.handler(safeEvent, 'https://example.com')
    expect(safeEvent.preventDefault).toHaveBeenCalled()
    expect(mockOpenExternal).toHaveBeenCalledWith('https://example.com')

    const unsafeEvent = { preventDefault: vi.fn() }
    webLinks.handler(unsafeEvent, 'file:///etc/passwd')
    expect(unsafeEvent.preventDefault).not.toHaveBeenCalled()
    expect(mockOpenExternal).toHaveBeenCalledTimes(1)
  })

  it('shows a status overlay and error without removing the terminal', () => {
    const controller = fakeController()
    const { rerenderTab } = renderView(controller)
    rerenderTab({ status: 'exited', exit: { code: 1, signal: null } })
    expect(screen_status('Exited')).toBe(true)
    rerenderTab({ status: 'failed', error: 'no shell available' })
    expect(screen_status('no shell available')).toBe(true)
    expect(xterm.terminals).toHaveLength(1)
    expect(terminal().disposed).toBe(false)
  })
})

function screen_status(text: string): boolean {
  const overlay = document.querySelector('.terminal-view-status')
  return (overlay?.textContent ?? '').includes(text)
}
