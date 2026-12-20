import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { RunPlanScreen } from './RunPlanScreen'
import { planFixture, runPlanViewFixture, sessionFixture } from '../test/fixtures'

describe('RunPlanScreen', () => {
  it('shows detected candidates with evidence and saves the selected candidate', async () => {
    const user = userEvent.setup()
    const candidate = planFixture()
    const view = runPlanViewFixture({
      saved: null,
      detected: { fingerprint: 'detected', candidates: [candidate], warnings: [] },
    })
    const onSave = vi
      .fn()
      .mockResolvedValue(
        runPlanViewFixture({ saved: candidate, confirmationRequired: true }),
      )
    render(
      <RunPlanScreen
        view={view}
        session={null}
        busy={false}
        error={null}
        onSave={onSave}
        onConfirm={vi.fn()}
        onStart={vi.fn()}
        onStop={vi.fn()}
      />,
    )

    expect(screen.getByText('fixture plan')).toBeInTheDocument()
    expect(screen.getByText('package.json:4')).toBeInTheDocument()
    expect(screen.getByText('script start')).toBeInTheDocument()
    expect(screen.getByText(/npm run start/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Use this plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0].title).toBe('fixture plan')
  })

  it('shows the changed diff, renews confirmation and gates Start until saved and confirmed', async () => {
    const user = userEvent.setup()
    const view = runPlanViewFixture({
      saved: planFixture({
        confirmedFingerprint: 'confirmed-fingerprint',
        updatedAtMs: 2,
      }),
      changed: true,
      confirmationRequired: true,
      diff: [
        {
          field: 'Node app command',
          saved: 'npm run start',
          detected: 'pnpm run start',
        },
      ],
    })
    const unconfirmed = runPlanViewFixture({
      saved: planFixture({ confirmedFingerprint: null, updatedAtMs: 3 }),
      changed: true,
      confirmationRequired: true,
    })
    const confirmed = runPlanViewFixture({
      saved: planFixture({
        confirmedFingerprint: 'confirmed-fingerprint',
        updatedAtMs: 4,
      }),
      changed: false,
      confirmationRequired: false,
    })
    const onSave = vi.fn().mockResolvedValue(unconfirmed)
    const onConfirm = vi.fn().mockResolvedValue(confirmed)
    const onStart = vi.fn().mockResolvedValue(undefined)
    render(
      <RunPlanScreen
        view={view}
        session={null}
        busy={false}
        error={null}
        onSave={onSave}
        onConfirm={onConfirm}
        onStart={onStart}
        onStop={vi.fn()}
      />,
    )

    expect(screen.getByText(/Detection changed since this plan was saved/)).toBeInTheDocument()
    expect(screen.getByText('Node app command')).toBeInTheDocument()
    expect(screen.getByText('saved: npm run start')).toBeInTheDocument()
    expect(screen.getByText('detected: pnpm run start')).toBeInTheDocument()
    expect(screen.getByText('Confirmation required before starting')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeDisabled()
    expect(screen.getAllByText('package.json:4').length).toBeGreaterThan(0)

    await user.click(screen.getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(1))
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeEnabled()

    const program = screen.getByLabelText('Program')
    await user.clear(program)
    await user.type(program, 'pnpm')
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeDisabled()
    expect(screen.getByText(/Unsaved edits/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0][0].nodes[0].command.program).toBe('pnpm')
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeDisabled()
    expect(screen.getByText('Confirmation required before starting')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Confirm' }))
    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(2))
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeEnabled()

    await user.click(screen.getByRole('button', { name: 'Start plan' }))
    await waitFor(() => expect(onStart).toHaveBeenCalledTimes(1))
  })

  it('round-trips quoted arguments with spaces in the plan editor', async () => {
    const user = userEvent.setup()
    const plan = planFixture()
    plan.nodes[0]!.command.args = ['run', '--greeting=hello world']
    const view = runPlanViewFixture({
      saved: plan,
      changed: false,
      confirmationRequired: false,
      diff: [],
    })
    const onSave = vi
      .fn()
      .mockResolvedValue(runPlanViewFixture({ saved: plan, confirmationRequired: false }))
    render(
      <RunPlanScreen
        view={view}
        session={null}
        busy={false}
        error={null}
        onSave={onSave}
        onConfirm={vi.fn()}
        onStart={vi.fn()}
        onStop={vi.fn()}
      />,
    )

    const argsInput = screen.getByLabelText('Arguments')
    expect(argsInput).toHaveValue("run '--greeting=hello world'")
    await user.clear(argsInput)
    await user.type(argsInput, "run '--greeting=two words'")
    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0]![0].nodes[0].command.args).toEqual([
      'run',
      '--greeting=two words',
    ])
  })

  it('shows a launch error with its log tail', () => {
    render(
      <RunPlanScreen
        view={null}
        session={null}
        busy={false}
        error={'process launch failed: node app did not become ready: timed out\nlog tail:\napp-tail-marker'}
        onSave={vi.fn()}
        onConfirm={vi.fn()}
        onStart={vi.fn()}
        onStop={vi.fn()}
      />,
    )
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('app-tail-marker')
    expect(alert).toHaveTextContent('log tail')
  })

  it('keeps Start disabled while a session is active and exposes editable ports, env and dependencies', () => {
    render(
      <RunPlanScreen
        view={runPlanViewFixture({
          saved: planFixture({ confirmedFingerprint: 'confirmed-fingerprint' }),
          confirmationRequired: false,
        })}
        session={sessionFixture()}
        busy={false}
        error={null}
        onSave={vi.fn()}
        onConfirm={vi.fn()}
        onStart={vi.fn()}
        onStop={vi.fn()}
      />,
    )
    expect(screen.getByRole('button', { name: 'Start plan' })).toBeDisabled()
    expect(screen.getByLabelText('Environment (KEY=VALUE per line)')).toHaveValue('PORT=8787')
    expect(screen.getByLabelText('Preferred port for http')).toHaveValue(8787)
    expect(screen.getByText('Depends on')).toBeInTheDocument()
  })
})
