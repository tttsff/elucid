import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  closeTerminal,
  openTerminal,
  resizeTerminal,
  writeTerminal,
} from '../api'
import type { TerminalEvent } from '../types'
import { InteractiveTerminal } from './InteractiveTerminal'

const xterm = vi.hoisted(() => ({ terminals: [] as unknown[] }))

vi.mock('@xterm/xterm', () => {
  class MockTerminal {
    cols = 80
    rows = 24
    options: Record<string, unknown> = {}
    dataHandlers: Array<(data: string) => void> = []
    resizeHandlers: Array<(size: { cols: number; rows: number }) => void> = []
    writes: string[] = []
    disposed = false

    constructor() {
      xterm.terminals.push(this)
    }

    loadAddon() {}

    open() {}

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

    focus() {}

    dispose() {
      this.disposed = true
    }
  }

  return { Terminal: MockTerminal }
})

vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit() {}
  },
}))

vi.mock('../api', () => ({
  openTerminal: vi.fn(),
  writeTerminal: vi.fn(),
  resizeTerminal: vi.fn(),
  closeTerminal: vi.fn(),
}))

const mockOpenTerminal = vi.mocked(openTerminal)
const mockWriteTerminal = vi.mocked(writeTerminal)
const mockResizeTerminal = vi.mocked(resizeTerminal)
const mockCloseTerminal = vi.mocked(closeTerminal)

type MockTerminal = {
  cols: number
  rows: number
  options: Record<string, unknown>
  dataHandlers: Array<(data: string) => void>
  resizeHandlers: Array<(size: { cols: number; rows: number }) => void>
  writes: string[]
  disposed: boolean
  focus: () => void
}

function terminal(): MockTerminal {
  return xterm.terminals.at(-1) as MockTerminal
}

beforeEach(() => {
  vi.clearAllMocks()
  xterm.terminals.length = 0
  mockOpenTerminal.mockImplementation(async (_request, onEvent) => {
    lastEvent = onEvent
    return { id: 'term-1', shell: '/bin/bash', cwd: '/repo' }
  })
  mockWriteTerminal.mockResolvedValue(undefined)
  mockResizeTerminal.mockResolvedValue(undefined)
  mockCloseTerminal.mockResolvedValue(undefined)
})

let lastEvent: ((event: TerminalEvent) => void) | null = null

async function renderTerminal(theme: 'dark' | 'light' | 'contrast' = 'dark') {
  const onClose = vi.fn()
  const view = render(<InteractiveTerminal theme={theme} onClose={onClose} />)
  await screen.findByText('Running')
  return { ...view, onClose }
}

describe('InteractiveTerminal', () => {
  it('opens a PTY, passes input and resize events and writes output', async () => {
    await renderTerminal()
    expect(mockOpenTerminal).toHaveBeenCalledWith(
      { cols: 80, rows: 24 },
      expect.any(Function),
    )
    const term = terminal()

    act(() => term.dataHandlers[0]?.('ls\r'))
    expect(mockWriteTerminal).toHaveBeenCalledWith('term-1', 'ls\r')

    act(() => term.resizeHandlers[0]?.({ cols: 100, rows: 30 }))
    expect(mockResizeTerminal).toHaveBeenCalledWith('term-1', 100, 30)

    act(() => lastEvent?.({ type: 'output', data: 'hello\r\n' }))
    expect(term.writes).toContain('hello\r\n')
  })

  it('queues input and the latest resize until the PTY has opened', async () => {
    let resolveOpen:
      | ((info: { id: string; shell: string; cwd: string }) => void)
      | undefined
    mockOpenTerminal.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveOpen = resolve
        }),
    )
    render(<InteractiveTerminal theme="dark" onClose={() => {}} />)
    const term = terminal()
    act(() => {
      term.dataHandlers[0]?.('echo queued')
      term.resizeHandlers[0]?.({ cols: 100, rows: 30 })
      term.resizeHandlers[0]?.({ cols: 120, rows: 40 })
    })
    expect(mockWriteTerminal).not.toHaveBeenCalled()
    expect(mockResizeTerminal).not.toHaveBeenCalled()

    act(() => resolveOpen?.({ id: 'term-queued', shell: '/bin/bash', cwd: '/repo' }))
    expect(await screen.findByText('Running')).toBeInTheDocument()
    await waitFor(() =>
      expect(mockResizeTerminal).toHaveBeenCalledWith('term-queued', 120, 40),
    )
    await waitFor(() =>
      expect(mockWriteTerminal).toHaveBeenCalledWith('term-queued', 'echo queued'),
    )
    expect(mockResizeTerminal).toHaveBeenCalledTimes(1)
  })

  it('shows the exit state and releases the terminal on unmount', async () => {
    const { unmount, onClose } = await renderTerminal()
    act(() => lastEvent?.({ type: 'exit', code: 0, signal: null }))
    expect(await screen.findByText('Exited')).toBeInTheDocument()
    expect(
      screen.getByText(/Shell exited with code 0\./),
    ).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Close terminal' }))
    expect(onClose).toHaveBeenCalled()

    unmount()
    await waitFor(() => expect(mockCloseTerminal).toHaveBeenCalledWith('term-1'))
    expect(terminal().disposed).toBe(true)
  })

  it('updates the terminal theme without restarting the shell', async () => {
    const { rerender } = await renderTerminal('dark')
    const term = terminal()
    rerender(<InteractiveTerminal theme="contrast" onClose={() => {}} />)
    await waitFor(() =>
      expect(term.options.minimumContrastRatio).toBe(7),
    )
    expect(mockOpenTerminal).toHaveBeenCalledTimes(1)
  })

  it('shows an error when the PTY cannot be opened', async () => {
    mockOpenTerminal.mockRejectedValueOnce(new Error('no shell available'))
    render(<InteractiveTerminal theme="dark" onClose={() => {}} />)
    expect(await screen.findByText('no shell available')).toBeInTheDocument()
    expect(screen.getByText('Failed')).toBeInTheDocument()
  })
})
