import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { MockInstance } from 'vitest'
import { openExternal } from '../api'
import type { Theme } from '../theme'
import type {
  TerminalClient,
} from '../terminal/terminalClient'
import type {
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
} from '../types'
import {
  useTerminalWorkspace,
  type TerminalWorkspaceController,
} from '../terminal/workspace'
import {
  TerminalWorkspace,
  type TerminalCommandRequest,
} from './TerminalWorkspace'
import {
  loadDormantTerminals,
  saveDormantTerminals,
} from '../terminal/historyStore'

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
  results: { resultIndex: number; resultCount: number }
  onDidChangeResults: (
    handler: (event: { resultIndex: number; resultCount: number }) => void,
  ) => { dispose: () => void }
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
    results = { resultIndex: -1, resultCount: 0 }
    resultHandlers: Array<
      (event: { resultIndex: number; resultCount: number }) => void
    > = []
    findNext = vi.fn(() => {
      for (const handler of this.resultHandlers) handler(this.results)
    })
    findPrevious = vi.fn(() => {
      for (const handler of this.resultHandlers) handler(this.results)
    })
    clearDecorations = vi.fn()
    onDidChangeResults = (
      handler: (event: { resultIndex: number; resultCount: number }) => void,
    ) => {
      this.resultHandlers.push(handler)
      return { dispose: vi.fn() }
    }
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
let confirmSpy: MockInstance

type FakeOpen = {
  request: TerminalOpenRequest
  onEvent: (event: TerminalEvent) => void
}

let opens: FakeOpen[]
let seq: number
let client: TerminalClient
let reportedShellIntegration: boolean | undefined

function createFakeClient(): TerminalClient {
  return {
    open: vi.fn(
      async (
        request: TerminalOpenRequest,
        onEvent: (event: TerminalEvent) => void,
      ): Promise<TerminalInfo> => {
        opens.push({ request, onEvent })
        return {
          id: `pty-${opens.length}`,
          shell: '/bin/bash',
          cwd: '/repo',
          shellIntegration: reportedShellIntegration,
        }
      },
    ),
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
  }
}

function Harness({
  theme = 'dark',
  commands = null,
  shellIntegration = true,
  onShellIntegrationChange,
  historyPreferences = null,
  projectRoot = undefined,
}: {
  theme?: Theme
  commands?: TerminalCommandRequest | null
  shellIntegration?: boolean
  onShellIntegrationChange?: (value: boolean) => void
  historyPreferences?: {
    rememberWorkspace: boolean
    rememberTerminalHistory: boolean
    keepRawFileCheckpoints: boolean
  } | null
  projectRoot?: string
}) {
  const controller: TerminalWorkspaceController = useTerminalWorkspace({
    client,
    projectRoot: '/repo',
    shellIntegration,
    createId: () => `tab-${(seq += 1)}`,
  })
  return (
    <TerminalWorkspace
      controller={controller}
      theme={theme}
      commands={commands}
      shellIntegration={shellIntegration}
      onShellIntegrationChange={onShellIntegrationChange}
      historyPreferences={historyPreferences}
      projectRoot={projectRoot}
    />
  )
}

function tabStrip(name: string): HTMLElement {
  return screen.getByRole('tab', { name: new RegExp(name) })
}

function panel(id: string): HTMLElement | null {
  return document.getElementById(`terminal-panel-${id}`)
}

function addTerminal(): void {
  fireEvent.click(screen.getByRole('button', { name: 'New terminal' }))
}

async function addTwoTerminals(): Promise<void> {
  addTerminal()
  await screen.findByRole('tab', { name: /Terminal 1/ })
  addTerminal()
  await screen.findByRole('tab', { name: /Terminal 2/ })
  await waitFor(() => expect(xterm.terminals).toHaveLength(2))
}

function emit(index: number, event: TerminalEvent): void {
  act(() => opens[index]?.onEvent(event))
}

beforeEach(() => {
  vi.clearAllMocks()
  xterm.terminals.length = 0
  xterm.fitAddons.length = 0
  xterm.searchAddons.length = 0
  xterm.webLinksAddons.length = 0
  opens = []
  seq = 0
  client = createFakeClient()
  reportedShellIntegration = undefined
  confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false)
})

describe('TerminalWorkspace', () => {
  it('shows an empty state offering a new terminal', async () => {
    render(<Harness />)
    expect(
      await screen.findByRole('button', { name: 'New terminal' }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()
    expect(xterm.terminals).toHaveLength(0)
  })

  it('adds a tab and focuses its xterm while keeping views mounted', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    await waitFor(() => expect(xterm.terminals).toHaveLength(1))
    expect(opens[0]?.request).toEqual({
      cols: 80,
      rows: 24,
      cwd: '/repo',
      shellIntegration: true,
    })
    expect(xterm.terminals).toHaveLength(1)
    expect(xterm.terminals[0]?.focusCalls).toBeGreaterThan(0)

    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 2/ })
    await waitFor(() => expect(xterm.terminals).toHaveLength(2))
    // Both views stay mounted; only the inactive tabpanel is hidden.
    expect(panel('tab-1')).toHaveAttribute('hidden')
    expect(panel('tab-2')).not.toHaveAttribute('hidden')
    expect(xterm.terminals[0]?.disposed).toBe(false)
    expect(xterm.terminals[1]?.focusCalls).toBeGreaterThan(0)

    // Writing to the first tab still reaches its mounted xterm.
    emit(0, { type: 'output', data: 'first\r\n' })
    emit(1, { type: 'output', data: 'second\r\n' })
    expect(xterm.terminals[0]?.writes).toContain('first\r\n')
    expect(xterm.terminals[1]?.writes).toContain('second\r\n')
  })

  it('fits and focuses the newly active view when switching tabs', async () => {
    render(<Harness />)
    await addTwoTerminals()
    const first = xterm.terminals[0] as MockTerminal
    const second = xterm.terminals[1] as MockTerminal
    const firstFit = xterm.fitAddons[0] as MockFitAddon
    const firstFocusBefore = first.focusCalls
    const secondFocusBefore = second.focusCalls
    const firstFitBefore = firstFit.fitCalls

    fireEvent.click(tabStrip('Terminal 1'))
    await waitFor(() =>
      expect(first.focusCalls).toBeGreaterThan(firstFocusBefore),
    )
    expect(firstFit.fitCalls).toBeGreaterThan(firstFitBefore)
    expect(second.focusCalls).toBe(secondFocusBefore)
    expect(second.disposed).toBe(false)
    expect(xterm.terminals).toHaveLength(2)
  })

  it('prompts before closing a live tab and keeps it on cancel', async () => {
    render(<Harness />)
    await addTwoTerminals()
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 2' }))
    await waitFor(() => expect(confirmSpy).toHaveBeenCalled())
    expect(screen.getByRole('tab', { name: /Terminal 2/ })).toBeInTheDocument()
    expect(client.close).not.toHaveBeenCalled()

    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 2' }))
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 2/ })).toBeNull(),
    )
    await waitFor(() => expect(client.close).toHaveBeenCalledWith('pty-2'))
  })

  it('closes an exited tab without a prompt', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    emit(0, { type: 'exit', code: 0, signal: null })
    await screen.findByRole('tab', { name: /exited/i })
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 1' }))
    expect(confirmSpy).not.toHaveBeenCalled()
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 1/ })).toBeNull(),
    )
  })

  it('restores focus to the next tab when the middle active tab closes', async () => {
    render(<Harness />)
    await addTwoTerminals()
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 3/ })
    fireEvent.click(tabStrip('Terminal 2'))
    expect(tabStrip('Terminal 2')).toHaveAttribute('aria-selected', 'true')
    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 2' }))
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 2/ })).toBeNull(),
    )
    await waitFor(() =>
      expect(tabStrip('Terminal 3')).toHaveAttribute('aria-selected', 'true'),
    )
    expect(document.activeElement).toBe(tabStrip('Terminal 3'))
  })

  it('restores focus to the previous tab when the last active tab closes', async () => {
    render(<Harness />)
    await addTwoTerminals()
    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 2' }))
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 2/ })).toBeNull(),
    )
    await waitFor(() =>
      expect(tabStrip('Terminal 1')).toHaveAttribute('aria-selected', 'true'),
    )
    expect(document.activeElement).toBe(tabStrip('Terminal 1'))
  })

  it('does not steal focus on output or exit changes', async () => {
    render(<Harness />)
    await addTwoTerminals()
    tabStrip('Terminal 1').focus()
    expect(document.activeElement).toBe(tabStrip('Terminal 1'))

    emit(1, { type: 'output', data: 'noise' })
    expect(document.activeElement).toBe(tabStrip('Terminal 1'))

    emit(0, { type: 'exit', code: 0, signal: null })
    await screen.findByRole('tab', { name: /Terminal 1 — exited/ })
    expect(document.activeElement).toBe(tabStrip('Terminal 1'))
  })

  it('renames via double-click, commits on Enter and cancels on Escape', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    fireEvent.doubleClick(screen.getByText('Terminal 1'))
    const input = screen.getByLabelText('Terminal name')
    fireEvent.change(input, { target: { value: 'build' } })
    fireEvent.keyDown(input, { key: 'Enter' })
    expect(screen.getByRole('tab', { name: /build/ })).toBeInTheDocument()

    fireEvent.doubleClick(screen.getByText('build'))
    const again = screen.getByLabelText('Terminal name')
    fireEvent.change(again, { target: { value: 'other' } })
    fireEvent.keyDown(again, { key: 'Escape' })
    expect(screen.getByRole('tab', { name: /build/ })).toBeInTheDocument()
    expect(screen.queryByLabelText('Terminal name')).not.toBeInTheDocument()
  })

  it('offers Restart for exited tabs and restarts the same tab', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    emit(0, { type: 'exit', code: 1, signal: null })
    await screen.findByRole('tab', { name: /exited/i })
    fireEvent.click(screen.getByRole('button', { name: 'Terminal 1 options' }))
    const restart = screen.getByRole('menuitem', { name: 'Restart' })
    fireEvent.click(restart)
    await waitFor(() => expect(opens).toHaveLength(2))
    expect(screen.getByRole('tab', { name: /Terminal 1/ })).toBeInTheDocument()
    expect(opens[1]?.request.cwd).toBe('/repo')
    // The same view resets its xterm instead of remounting.
    expect(xterm.terminals).toHaveLength(1)
    expect(xterm.terminals[0]?.resetCalls).toBe(1)
  })

  it('opens the search bar for the active tab and returns focus on Escape', async () => {
    render(<Harness />)
    await addTwoTerminals()
    fireEvent.click(screen.getByRole('button', { name: 'Search terminal' }))
    const query = screen.getByLabelText('Search query')
    fireEvent.change(query, { target: { value: 'foo' } })
    fireEvent.click(screen.getByRole('button', { name: 'Next match' }))
    expect(xterm.searchAddons[1]?.findNext).toHaveBeenCalledWith('foo', {
      caseSensitive: false,
      wholeWord: false,
      regex: false,
    })
    expect(xterm.searchAddons[0]?.findNext).not.toHaveBeenCalled()

    fireEvent.click(screen.getByRole('button', { name: 'Previous match' }))
    expect(xterm.searchAddons[1]?.findPrevious).toHaveBeenCalledWith(
      'foo',
      expect.objectContaining({ caseSensitive: false }),
    )

    fireEvent.click(screen.getByRole('button', { name: 'Match case' }))
    fireEvent.click(screen.getByRole('button', { name: 'Next match' }))
    expect(xterm.searchAddons[1]?.findNext).toHaveBeenLastCalledWith('foo', {
      caseSensitive: true,
      wholeWord: false,
      regex: false,
    })

    // Closing the search bar clears the active terminal's decorations.
    const activeTextarea = panel('tab-2')?.querySelector(
      '.xterm-helper-textarea',
    )
    fireEvent.keyDown(query, { key: 'Escape' })
    expect(screen.queryByLabelText('Search query')).toBeNull()
    expect(xterm.searchAddons[1]?.clearDecorations).toHaveBeenCalled()
    expect(xterm.searchAddons[0]?.clearDecorations).not.toHaveBeenCalled()
    expect(document.activeElement).toBe(activeTextarea)
  })

  it('announces search results in the polite live region', async () => {
    render(<Harness />)
    await addTwoTerminals()
    fireEvent.click(screen.getByRole('button', { name: 'Search terminal' }))
    const query = screen.getByLabelText('Search query')
    fireEvent.change(query, { target: { value: 'foo' } })
    const live = document.querySelector('.terminal-live')

    xterm.searchAddons[1].results = { resultIndex: 0, resultCount: 3 }
    fireEvent.click(screen.getByRole('button', { name: 'Next match' }))
    expect(live?.textContent).toContain('3 results')

    xterm.searchAddons[1].results = { resultIndex: -1, resultCount: 1 }
    fireEvent.click(screen.getByRole('button', { name: 'Previous match' }))
    expect(live?.textContent).toContain('1 result')

    xterm.searchAddons[1].results = { resultIndex: -1, resultCount: 0 }
    fireEvent.click(screen.getByRole('button', { name: 'Next match' }))
    expect(live?.textContent).toContain('No results')
  })

  it('resets the search bar when the last tab closes', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    fireEvent.click(screen.getByRole('button', { name: 'Search terminal' }))
    await screen.findByLabelText('Search query')

    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 1' }))
    await waitFor(() => expect(screen.queryByRole('tab')).toBeNull())

    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 2/ })
    expect(screen.queryByLabelText('Search query')).toBeNull()
  })

  it('labels tab and settings menus by their trigger buttons', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })

    fireEvent.click(screen.getByRole('button', { name: 'Terminal 1 options' }))
    const tabMenu = screen.getByRole('menu', { name: 'Terminal 1 options' })
    expect(tabMenu).toHaveAttribute(
      'aria-labelledby',
      'terminal-tab-menu-button-tab-1',
    )

    fireEvent.click(screen.getByRole('button', { name: 'Terminal settings' }))
    const settingsMenu = screen.getByRole('menu', { name: 'Terminal settings' })
    expect(settingsMenu).toHaveAttribute(
      'aria-labelledby',
      'terminal-settings-button',
    )
  })

  it('repositions tab action strips when the tablist scrolls', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })

    const tablist = screen.getByRole('tablist', { name: 'Terminals' })
    const actions = document.getElementById('terminal-tab-actions-tab-1')
    // jsdom reports offsetLeft/offsetWidth as 0, so the unscrolled strip
    // sits at 0 + 0 - 42 (the reserved actions width).
    expect(actions).toHaveStyle({ left: '-42px' })

    fireEvent.scroll(tablist, { target: { scrollLeft: 120 } })
    await waitFor(() =>
      expect(actions).toHaveStyle({ left: '-162px' }),
    )
  })

  it('offers Close others in the tab menu and prompts while shells are live', async () => {
    render(<Harness />)
    await addTwoTerminals()
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 3/ })

    fireEvent.click(screen.getByRole('button', { name: 'Terminal 2 options' }))
    const closeOthers = screen.getByRole('menuitem', { name: 'Close others' })

    // Cancel keeps every tab; the kept tab stays and nothing closes.
    fireEvent.click(closeOthers)
    await waitFor(() => expect(confirmSpy).toHaveBeenCalledTimes(1))
    expect(screen.getByRole('tab', { name: /Terminal 1/ })).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: /Terminal 2/ })).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: /Terminal 3/ })).toBeInTheDocument()
    expect(client.close).not.toHaveBeenCalled()

    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Terminal 2 options' }))
    fireEvent.click(
      screen.getByRole('menuitem', { name: 'Close others' }),
    )
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 1/ })).toBeNull(),
    )
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 3/ })).toBeNull(),
    )
    expect(
      screen.getByRole('tab', { name: /Terminal 2/ }),
    ).toBeInTheDocument()
    expect(tabStrip('Terminal 2')).toHaveAttribute('aria-selected', 'true')
    await waitFor(() => {
      expect(client.close).toHaveBeenCalledWith('pty-1')
      expect(client.close).toHaveBeenCalledWith('pty-3')
    })
    expect(client.close).toHaveBeenCalledTimes(2)
  })

  it('closes other tabs without a prompt when none are live', async () => {
    render(<Harness />)
    await addTwoTerminals()
    emit(1, { type: 'exit', code: 0, signal: null })
    await screen.findByRole('tab', { name: /Terminal 2 — exited/ })

    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Terminal 1 options' }))
    fireEvent.click(
      screen.getByRole('menuitem', { name: 'Close others' }),
    )
    expect(confirmSpy).not.toHaveBeenCalled()
    await waitFor(() =>
      expect(screen.queryByRole('tab', { name: /Terminal 2/ })).toBeNull(),
    )
    expect(
      screen.getByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()
  })

  it('exposes terminal settings in the empty state with zero tabs', async () => {
    const onChange = vi.fn()
    render(<Harness onShellIntegrationChange={onChange} />)
    expect(await screen.findByText('No terminals are open.')).toBeInTheDocument()
    expect(screen.queryByRole('tablist')).not.toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Terminal settings' }))
    const checkbox = screen.getByRole('menuitemcheckbox', {
      name: 'Automatic shell integration',
    })
    expect(checkbox).toHaveAttribute('aria-checked', 'true')
    fireEvent.click(checkbox)
    expect(onChange).toHaveBeenCalledWith(false)
    expect(screen.getByText('No terminals are open.')).toBeInTheDocument()
  })

  it('opens safe URLs only through the external opener', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    const webLinks = xterm.webLinksAddons[0] as MockWebLinksAddon

    const safe = { preventDefault: vi.fn() }
    webLinks.handler(safe, 'https://example.com')
    expect(safe.preventDefault).toHaveBeenCalled()
    expect(mockOpenExternal).toHaveBeenCalledWith('https://example.com')

    const unsafe = { preventDefault: vi.fn() }
    webLinks.handler(unsafe, 'file:///etc/passwd')
    expect(unsafe.preventDefault).not.toHaveBeenCalled()
    expect(mockOpenExternal).toHaveBeenCalledTimes(1)
  })

  it('exposes tablist/tabpanel semantics with Arrow/Home/End navigation', async () => {
    render(<Harness />)
    await addTwoTerminals()
    const first = tabStrip('Terminal 1')
    const second = tabStrip('Terminal 2')
    expect(first.getAttribute('aria-selected')).toBe('false')
    expect(second.getAttribute('aria-selected')).toBe('true')
    expect(second.getAttribute('aria-controls')).toBe('terminal-panel-tab-2')
    expect(panel('tab-2')?.getAttribute('role')).toBe('tabpanel')
    expect(panel('tab-2')?.getAttribute('aria-labelledby')).toBe(
      'terminal-tab-tab-2',
    )

    second.focus()
    fireEvent.keyDown(second, { key: 'ArrowLeft' })
    expect(document.activeElement).toBe(first)
    fireEvent.keyDown(first, { key: 'End' })
    expect(document.activeElement).toBe(second)
    fireEvent.keyDown(second, { key: 'Home' })
    expect(document.activeElement).toBe(first)
    fireEvent.keyDown(first, { key: 'Enter' })
    await waitFor(() =>
      expect(first.getAttribute('aria-selected')).toBe('true'),
    )
  })

  it('routes shell-integration OSC updates through the controller', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    const term = xterm.terminals[0] as MockTerminal
    act(() => term.oscHandlers.get(0)?.('deploy'))
    expect(screen.getByRole('tab', { name: /deploy/ })).toBeInTheDocument()
    act(() => term.oscHandlers.get(7)?.('file://host/tmp/deploy'))
    expect(
      tabStrip('deploy').getAttribute('title'),
    ).toBe('/bin/bash in /tmp/deploy')
    act(() => term.oscHandlers.get(133)?.('C'))
    expect(screen.getByRole('tab', { name: /deploy/ })).toHaveAccessibleName(
      /running/,
    )
    act(() => term.oscHandlers.get(133)?.('A'))
    expect(screen.getByRole('tab', { name: /deploy/ })).toHaveAccessibleName(
      /idle/,
    )

    // A manual rename remains authoritative over later OSC titles.
    fireEvent.doubleClick(screen.getByText('deploy'))
    fireEvent.change(screen.getByLabelText('Terminal name'), {
      target: { value: 'release' },
    })
    fireEvent.keyDown(screen.getByLabelText('Terminal name'), {
      key: 'Enter',
    })
    act(() => term.oscHandlers.get(0)?.('another'))
    expect(screen.getByRole('tab', { name: /release/ })).toBeInTheDocument()
  })

  it('handles command requests for new and search without repeating', async () => {
    const { rerender } = render(<Harness commands={null} />)
    rerender(<Harness commands={{ id: 'new', token: 1 }} />)
    await screen.findByRole('tab', { name: /Terminal 1/ })
    rerender(<Harness commands={{ id: 'new', token: 1 }} />)
    expect(opens).toHaveLength(1)

    rerender(<Harness commands={{ id: 'search', token: 1 }} />)
    expect(
      await screen.findByLabelText('Search query'),
    ).toBeInTheDocument()

    rerender(<Harness commands={{ id: 'new', token: 2 }} />)
    await screen.findByRole('tab', { name: /Terminal 2/ })
    expect(opens).toHaveLength(2)
  })

  it('offers an automatic shell integration checkbox in the terminal menu', async () => {
    const onChange = vi.fn()
    render(<Harness onShellIntegrationChange={onChange} />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    fireEvent.click(screen.getByRole('button', { name: 'Terminal settings' }))
    const checkbox = screen.getByRole('menuitemcheckbox', {
      name: 'Automatic shell integration',
    })
    expect(checkbox).toHaveAttribute('aria-checked', 'true')
    fireEvent.click(checkbox)
    expect(onChange).toHaveBeenCalledWith(false)
  })

  it('shows an accessible note when the engine reports no integration', async () => {
    reportedShellIntegration = false
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    fireEvent.click(screen.getByRole('button', { name: 'Terminal settings' }))
    expect(screen.getByRole('note')).toHaveTextContent(
      'Shell integration unavailable',
    )
  })

  it('keeps the note hidden while integration is active', async () => {
    reportedShellIntegration = true
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    fireEvent.click(screen.getByRole('button', { name: 'Terminal settings' }))
    expect(screen.queryByRole('note')).toBeNull()
  })

  it('announces add and close in a live region', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    const live = document.querySelector('.terminal-live')
    expect(live?.textContent).toContain('Terminal 1 added')
    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 1' }))
    await waitFor(() =>
      expect(live?.textContent).toContain('Terminal 1 closed'),
    )
  })

  it('focuses the New terminal button when the last tab closes', async () => {
    render(<Harness />)
    addTerminal()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    confirmSpy.mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Close Terminal 1' }))
    await waitFor(() =>
      expect(screen.queryByRole('tab')).toBeNull(),
    )
    const newTerminal = screen.getByRole('button', { name: 'New terminal' })
    await waitFor(() => expect(document.activeElement).toBe(newTerminal))
  })

  it('shows saved dormant terminal history and starts a fresh shell from it', async () => {
    window.localStorage.clear()
    saveDormantTerminals('/repo', [
      {
        id: 'old-tab',
        title: 'Terminal 1',
        cwd: '/repo',
        history: { data: 'old output line', savedAtMs: Date.now() },
      },
    ])
    render(
      <Harness
        projectRoot="/repo"
        historyPreferences={{
          rememberWorkspace: true,
          rememberTerminalHistory: true,
          keepRawFileCheckpoints: false,
        }}
      />,
    )
    const history = await screen.findByRole('region', {
      name: 'Previous terminal history',
    })
    expect(within(history).getByText(/old output line/)).toBeInTheDocument()
    expect(within(history).getByRole('region', { name: /Dormant terminal/ })).toBeInTheDocument()

    fireEvent.click(within(history).getByRole('button', { name: 'Start shell' }))
    await waitFor(() =>
      expect(screen.queryByRole('region', { name: 'Previous terminal history' })).toBeNull(),
    )
    expect(loadDormantTerminals('/repo')).toEqual([])
    window.localStorage.clear()
  })

})
