import { render, screen } from '@testing-library/react'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import App from './App'

vi.mock('./api', () => ({
  confirmRunPlan: vi.fn(),
  getCapabilities: vi.fn().mockResolvedValue(null),
  getIndexStatus: vi.fn().mockResolvedValue(null),
  getRunPlan: vi.fn().mockResolvedValue(null),
  getSessionLogs: vi.fn().mockResolvedValue([]),
  getSessionStatus: vi.fn().mockResolvedValue(null),
  getStartupStatus: vi.fn().mockResolvedValue({ error: null }),
  getStory: vi.fn().mockResolvedValue(null),
  listActions: vi.fn().mockResolvedValue([]),
  openExternal: vi.fn(),
  setValuesMode: vi.fn(),
  openProject: vi.fn(),
  readSource: vi.fn(),
  restartSessionNode: vi.fn(),
  runTerminalCommand: vi.fn(),
  saveRunPlan: vi.fn(),
  startManual: vi.fn(),
  startPlan: vi.fn(),
  stopSession: vi.fn(),
}))

describe('full App accessibility', () => {
  it('has no axe violations on the first-run shell', async () => {
    const { container } = render(<App />)
    expect(await screen.findByText('Open a project to begin')).toBeInTheDocument()
    const results = await axe.run(container, {
      rules: {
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
  })
})
