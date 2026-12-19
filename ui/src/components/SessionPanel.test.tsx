import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { SessionPanel } from './SessionPanel'
import { sessionFixture } from '../test/fixtures'

describe('SessionPanel', () => {
  it('shows per-node state, ports, readiness, logs and actions', async () => {
    const user = userEvent.setup()
    const onRestart = vi.fn()
    const onStop = vi.fn()
    const onSelectNode = vi.fn()
    const session = sessionFixture({
      nodes: [
        {
          ...sessionFixture().nodes[0],
          error: 'readiness failed',
        },
      ],
      prepLogs: ['prep marker', 'prep done'],
    })
    render(
      <SessionPanel
        session={session}
        logs={['line one', 'line two']}
        logsError={null}
        selectedNodeId="app"
        busy={false}
        error={null}
        onSelectNode={onSelectNode}
        onRestart={onRestart}
        onStop={onStop}
        onToggleValues={vi.fn()}
      />,
    )

    expect(screen.getByRole('button', { name: /App/ })).toHaveTextContent('ready')
    expect(screen.getByText('http:8787')).toBeInTheDocument()
    expect(screen.getByText('pid 4242')).toBeInTheDocument()
    expect(screen.getByText('readiness failed')).toBeInTheDocument()
    expect(screen.getByText('HTTP http/ (10000 ms)')).toBeInTheDocument()
    expect(screen.getByLabelText('Node logs')).toHaveTextContent('line one')
    expect(screen.getByLabelText('Node logs')).toHaveTextContent('line two')
    expect(screen.getAllByText('2 lines')).toHaveLength(2)
    expect(screen.getByLabelText('Preparation logs')).toHaveTextContent('prep marker')

    await user.click(screen.getByRole('button', { name: 'Restart' }))
    expect(onRestart).toHaveBeenCalledWith('app')
    await user.click(screen.getByRole('button', { name: 'Stop' }))
    expect(onStop).toHaveBeenCalled()
  })

  it('shows an empty state without a session and no logs', () => {
    render(
      <SessionPanel
        session={null}
        logs={[]}
        logsError={null}
        selectedNodeId={null}
        busy={false}
        error={null}
        onSelectNode={vi.fn()}
        onRestart={vi.fn()}
        onStop={vi.fn()}
        onToggleValues={vi.fn()}
      />,
    )
    expect(screen.getByText('No session running.')).toBeInTheDocument()
  })
  it('toggles values mode from the session header', async () => {
    const user = userEvent.setup()
    const onToggleValues = vi.fn()
    const session = sessionFixture({ valuesMode: false })
    render(
      <SessionPanel
        session={session}
        logs={[]}
        logsError={null}
        selectedNodeId={null}
        busy={false}
        error={null}
        onSelectNode={vi.fn()}
        onRestart={vi.fn()}
        onStop={vi.fn()}
        onToggleValues={onToggleValues}
      />,
    )
    const toggle = screen.getByRole('button', { name: 'Values off' })
    expect(toggle).toHaveAttribute('aria-pressed', 'false')
    await user.click(toggle)
    expect(onToggleValues).toHaveBeenCalledWith(true)

    const onSession = sessionFixture({ valuesMode: true })
    render(
      <SessionPanel
        session={onSession}
        logs={[]}
        logsError={null}
        selectedNodeId={null}
        busy={false}
        error={null}
        onSelectNode={vi.fn()}
        onRestart={vi.fn()}
        onStop={vi.fn()}
        onToggleValues={vi.fn()}
      />,
    )
    expect(screen.getByRole('button', { name: 'Values on' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

})
