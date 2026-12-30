import { render, screen } from '@testing-library/react'
import axe from 'axe-core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { Theme } from '../theme'
import type { TerminalClient } from '../terminal/terminalClient'
import type {
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
} from '../types'
import { useTerminalWorkspace } from '../terminal/workspace'
import { TerminalWorkspace } from './TerminalWorkspace'

const xterm = vi.hoisted(() => ({
  terminals: [] as unknown[],
}))

vi.mock('@xterm/xterm', () => {
  class MockTerminal {
    options: Record<string, unknown> = {}
    addons: unknown[] = []
    oscHandlers = new Map<number, (data: string) => boolean>()

    constructor(options: Record<string, unknown> = {}) {
      this.options = { ...options }
      xterm.terminals.push(this)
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
    onData() {
      return { dispose: vi.fn() }
    }
    onResize() {
      return { dispose: vi.fn() }
    }
    write() {}
    reset() {}
    focus() {}
    dispose() {}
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
    fit() {}
  },
}))

vi.mock('@xterm/addon-search', () => ({
  SearchAddon: class {
    findNext = vi.fn()
    findPrevious = vi.fn()
    clearDecorations = vi.fn()
    onDidChangeResults = vi.fn(() => ({ dispose: vi.fn() }))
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
    constructor(_handler: unknown) {}
  },
}))

vi.mock('../api', () => ({
  openExternal: vi.fn(async () => {}),
}))

// Same helper/pattern as src/a11y.test.tsx.
async function expectNoViolations() {
  const results = await axe.run(document.body, {
    rules: {
      // jsdom has no layout/paint engine, so colour contrast cannot be computed here.
      'color-contrast': { enabled: false },
      region: { enabled: false },
    },
  })
  const messages = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
        .slice(0, 2)
        .map((node) => node.html)
        .join(' | ')}`,
  )
  expect(messages, messages.join('\n')).toEqual([])
}

let openShouldFail = false

function createFakeClient(): TerminalClient {
  return {
    open: vi.fn(
      async (
        request: TerminalOpenRequest,
        _onEvent: (event: TerminalEvent) => void,
      ): Promise<TerminalInfo> => {
        void request
        if (openShouldFail) throw new Error('no shell available')
        return {
          id: 'pty-1',
          shell: '/bin/bash',
          cwd: '/repo',
          shellIntegration: true,
        }
      },
    ),
    write: vi.fn(async () => {}),
    resize: vi.fn(async () => {}),
    close: vi.fn(async () => {}),
  }
}

function Harness({ theme = 'dark' }: { theme?: Theme }) {
  const controller = useTerminalWorkspace({
    client: createFakeClient(),
    projectRoot: '/repo',
    shellIntegration: true,
    createId: () => `tab-${xterm.terminals.length}`,
  })
  return <TerminalWorkspace controller={controller} theme={theme} />
}

beforeEach(() => {
  vi.clearAllMocks()
  xterm.terminals.length = 0
  openShouldFail = false
})

describe('TerminalWorkspace accessibility', () => {
  it('finds no axe violations in the empty state', async () => {
    render(<Harness />)
    await screen.findByText('No terminals are open.')
    await expectNoViolations()
  })

  it('finds no axe violations with terminal tabs and controls', async () => {
    render(<Harness />)
    await screen.findByRole('button', { name: 'New terminal' })
    screen.getByRole('button', { name: 'New terminal' }).click()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    await expectNoViolations()
  })

  it('finds no axe violations with the search bar open', async () => {
    render(<Harness />)
    screen.getByRole('button', { name: 'New terminal' }).click()
    await screen.findByRole('tab', { name: /Terminal 1/ })
    screen.getByRole('button', { name: 'Search terminal' }).click()
    await screen.findByLabelText('Search query')
    await expectNoViolations()
  })

  it('finds no axe violations in the failed terminal error state', async () => {
    openShouldFail = true
    render(<Harness />)
    screen.getByRole('button', { name: 'New terminal' }).click()
    await screen.findByRole('tab', { name: /failed/i })
    await screen.findByText('no shell available')
    await expectNoViolations()
  })
})
