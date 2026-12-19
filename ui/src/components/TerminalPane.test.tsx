import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { TerminalPane } from './TerminalPane'
import { sessionFixture } from '../test/fixtures'

describe('TerminalPane', () => {
  it('runs a program with structured arguments and shows the result', async () => {
    const user = userEvent.setup()
    const onRun = vi.fn()
    const { rerender } = render(
      <TerminalPane
        session={sessionFixture()}
        busy={false}
        error={null}
        result={null}
        onRun={onRun}
      />,
    )
    await user.type(screen.getByLabelText('Program'), 'node')
    await user.type(screen.getByLabelText('Arguments'), '--version extra')
    await user.click(screen.getByRole('button', { name: 'Run command' }))
    expect(onRun).toHaveBeenCalledWith({ program: 'node', args: ['--version', 'extra'] })

    rerender(
      <TerminalPane
        session={sessionFixture()}
        busy={false}
        error={null}
        result={{
          actionId: 'action-terminal',
          exitCode: 0,
          output: ['terminal-ok'],
          durationMs: 12,
          status: 'completed',
        }}
        onRun={onRun}
      />,
    )
    expect(screen.getByText(/Exit 0/)).toBeInTheDocument()
    expect(screen.getByText('terminal-ok')).toBeInTheDocument()
    expect(screen.getByText(/action-terminal/)).toBeInTheDocument()
  })

  it('is disabled without a running session and renders errors', () => {
    render(
      <TerminalPane
        session={null}
        busy={false}
        error="terminal failed"
        result={null}
        onRun={vi.fn()}
      />,
    )
    expect(screen.getByRole('button', { name: 'Run command' })).toBeDisabled()
    expect(screen.getByText('Start a session to use the terminal.')).toBeInTheDocument()
    expect(screen.getByText('terminal failed')).toBeInTheDocument()
  })
})
