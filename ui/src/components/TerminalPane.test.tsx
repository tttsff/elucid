import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { TerminalPane } from './TerminalPane'
import { sessionFixture } from '../test/fixtures'

describe('TerminalPane', () => {
  it('labels the terminal session command runner as Commands', () => {
    render(
      <TerminalPane
        session={sessionFixture()}
        busy={false}
        error={null}
        result={{
          actionId: 'action-terminal',
          exitCode: 0,
          output: ['ok'],
          durationMs: 1,
          status: 'completed',
          error: null,
        }}
        onRun={vi.fn()}
      />,
    )
    expect(
      screen.getByRole('region', { name: 'Commands' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('heading', { name: 'Commands' }),
    ).toBeInTheDocument()
    expect(screen.getByLabelText('Commands output')).toBeInTheDocument()
  })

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
          error: null,
        }}
        onRun={onRun}
      />,
    )
    expect(screen.getByText(/Exit 0/)).toBeInTheDocument()
    expect(screen.getByText('terminal-ok')).toBeInTheDocument()
    expect(screen.getByText(/action-terminal/)).toBeInTheDocument()
  })

  it('preserves quoted arguments with spaces', async () => {
    const user = userEvent.setup()
    const onRun = vi.fn()
    render(
      <TerminalPane
        session={sessionFixture()}
        busy={false}
        error={null}
        result={null}
        onRun={onRun}
      />,
    )
    await user.type(screen.getByLabelText('Program'), 'node')
    await user.type(screen.getByLabelText('Arguments'), `--message="hello world"`)
    await user.click(screen.getByRole('button', { name: 'Run command' }))
    expect(onRun).toHaveBeenCalledWith({
      program: 'node',
      args: ['--message=hello world'],
    })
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
    expect(screen.getByText('Start a session to use Commands.')).toBeInTheDocument()
    expect(screen.getByText('terminal failed')).toBeInTheDocument()
  })

  it('offers Stop while a command is running and shows failure reasons', async () => {
    const user = userEvent.setup()
    const onStop = vi.fn()
    const { rerender } = render(
      <TerminalPane
        session={sessionFixture()}
        busy
        error={null}
        result={null}
        onRun={vi.fn()}
        onStop={onStop}
      />,
    )
    expect(screen.getByRole('button', { name: 'Running…' })).toBeDisabled()
    await user.click(screen.getByRole('button', { name: 'Stop session' }))
    expect(onStop).toHaveBeenCalledTimes(1)

    rerender(
      <TerminalPane
        session={sessionFixture()}
        busy={false}
        error={null}
        result={{
          actionId: 'action-terminal',
          exitCode: null,
          output: ['partial output'],
          durationMs: 5,
          status: 'failed',
          error: 'terminal command timed out after 600 seconds',
        }}
        onRun={vi.fn()}
        onStop={onStop}
      />,
    )
    expect(screen.getByRole('alert')).toHaveTextContent('timed out')
  })
})
