import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { RunPlanEditor } from './RunPlanEditor'
import { planFixture, runPlanViewFixture } from '../test/fixtures'
import type { RunPlan, RunPlanView } from '../types'

describe('RunPlanEditor', () => {
  it('accepts an environment variable typed one character at a time', async () => {
    const user = userEvent.setup()
    const plan = planFixture()
    const onSave = vi
      .fn<(next: RunPlan) => Promise<RunPlanView>>()
      .mockResolvedValue(runPlanViewFixture({ saved: plan }))
    render(
      <RunPlanEditor
        view={runPlanViewFixture({ saved: plan, confirmationRequired: false })}
        busy={false}
        error={null}
        onSave={onSave}
      />,
    )
    const env = screen.getByLabelText('Environment (KEY=VALUE per line)', {
      selector: '#node-env-app',
    })
    await user.type(env, '{Enter}DEBUG=app:*')
    expect(env).toHaveValue('PORT=8787\nDEBUG=app:*')
    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0]![0].nodes[0].env).toEqual({
      PORT: '8787',
      DEBUG: 'app:*',
    })
  })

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
      <RunPlanEditor
        view={view}
        busy={false}
        error={null}
        onSave={onSave}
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

  it('appears with the saved plan after a candidate save resolves', async () => {
    const user = userEvent.setup()
    const candidate = planFixture()
    const view = runPlanViewFixture({
      saved: null,
      detected: { fingerprint: 'detected', candidates: [candidate], warnings: [] },
    })
    const savedView = runPlanViewFixture({
      saved: candidate,
      confirmationRequired: true,
    })
    const onSave = vi.fn().mockResolvedValue(savedView)
    const { rerender } = render(
      <RunPlanEditor
        view={view}
        busy={false}
        error={null}
        onSave={onSave}
      />,
    )

    await user.click(screen.getByRole('button', { name: 'Use this plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))

    // The dialog does not remount the editor, so the draft must be refreshed
    // from the saved view returned by onSave.
    rerender(
      <RunPlanEditor
        view={savedView}
        busy={false}
        error={null}
        onSave={onSave}
      />,
    )
    expect(screen.getByLabelText('Plan title')).toHaveValue('fixture plan')
    expect(screen.getByRole('button', { name: 'Save plan' })).toBeDisabled()
  })

  it('shows the changed diff and a Start will confirm this plan status', () => {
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
    render(
      <RunPlanEditor
        view={view}
        busy={false}
        error={null}
        onSave={vi.fn()}
      />,
    )

    expect(
      screen.getByText(/Detection changed since this plan was saved/),
    ).toBeInTheDocument()
    expect(screen.getByText('Node app command')).toBeInTheDocument()
    expect(screen.getByText('saved: npm run start')).toBeInTheDocument()
    expect(screen.getByText('detected: pnpm run start')).toBeInTheDocument()
    expect(
      screen.getByText('Start will confirm this plan'),
    ).toBeInTheDocument()
    expect(
      screen.queryByText('Confirmation required before starting'),
    ).not.toBeInTheDocument()
  })

  it('shows Plan confirmed for an already-confirmed saved plan', () => {
    render(
      <RunPlanEditor
        view={runPlanViewFixture({
          saved: planFixture({ confirmedFingerprint: 'confirmed-fingerprint' }),
          confirmationRequired: false,
        })}
        busy={false}
        error={null}
        onSave={vi.fn()}
      />,
    )
    expect(screen.getByText('Plan confirmed')).toBeInTheDocument()
    expect(
      screen.queryByText('Start will confirm this plan'),
    ).not.toBeInTheDocument()
  })

  it('round-trips quoted arguments with spaces through Save', async () => {
    const user = userEvent.setup()
    const plan = planFixture()
    plan.nodes[0]!.command.args = ['run', '--greeting=hello world']
    const view = runPlanViewFixture({
      saved: plan,
      changed: false,
      confirmationRequired: false,
      diff: [],
    })
    const saved = planFixture({
      confirmedFingerprint: 'confirmed-fingerprint',
      // A distinct updatedAtMs changes the ArgsInput key so the uncontrolled
      // input remounts from the saved plan's formatted arguments.
      updatedAtMs: 3,
    })
    saved.nodes[0]!.command.args = ['run', '--greeting=two words']
    const onSave = vi
      .fn()
      .mockResolvedValue(
        runPlanViewFixture({ saved, confirmationRequired: false }),
      )
    render(
      <RunPlanEditor
        view={view}
        busy={false}
        error={null}
        onSave={onSave}
      />,
    )

    const argsInput = screen.getByLabelText('Arguments')
    expect(argsInput).toHaveValue("run '--greeting=hello world'")
    await user.clear(argsInput)
    // Double quotes parse to the same argv but formatArgs normalizes to
    // single quotes, so the post-save value proves the remount reset.
    await user.type(argsInput, 'run "--greeting=two words"')
    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0]![0].nodes[0].command.args).toEqual([
      'run',
      '--greeting=two words',
    ])
    expect(screen.getByLabelText('Arguments')).toHaveValue(
      "run '--greeting=two words'",
    )
  })

  it('keeps environment, ports and dependencies editable', async () => {
    const user = userEvent.setup()
    const plan = planFixture()
    plan.nodes = [
      {
        ...plan.nodes[0]!,
        id: 'app',
        dependsOn: [],
      },
      {
        ...plan.nodes[0]!,
        id: 'db',
        label: 'Database',
        ports: [{ name: 'db', preferred: 5432, env: 'DB_PORT' }],
        dependsOn: ['app'],
      },
    ]
    const onSave = vi
      .fn()
      .mockResolvedValue(
        runPlanViewFixture({ saved: plan, confirmationRequired: false }),
      )
    render(
      <RunPlanEditor
        view={runPlanViewFixture({
          saved: plan,
          confirmationRequired: false,
        })}
        busy={false}
        error={null}
        onSave={onSave}
      />,
    )

    const appEnv = screen.getByLabelText('Environment (KEY=VALUE per line)', {
      selector: '#node-env-app',
    })
    expect(appEnv).toHaveValue('PORT=8787')
    // A single change event: typing KEY= partially parses to an empty env,
    // and the controlled value would drop the in-progress line.
    fireEvent.change(appEnv, { target: { value: 'PORT=9000' } })
    expect(appEnv).toHaveValue('PORT=9000')
    expect(screen.getByLabelText('Preferred port for http')).toHaveValue(8787)
    await user.clear(screen.getByLabelText('Preferred port for http'))
    await user.type(screen.getByLabelText('Preferred port for http'), '9000')
    expect(screen.getByLabelText('Preferred port for http')).toHaveValue(9000)

    const appDependencyOnDb = screen.getByLabelText('app', {
      selector: 'input[type="checkbox"]',
    })
    expect(appDependencyOnDb).toBeChecked()
    await user.click(appDependencyOnDb)
    expect(appDependencyOnDb).not.toBeChecked()

    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    const savedPlan = onSave.mock.calls[0]![0]
    expect(savedPlan.nodes[0].env).toEqual({ PORT: '9000' })
    expect(savedPlan.nodes[0].ports[0].preferred).toBe(9000)
    expect(savedPlan.nodes[1].dependsOn).toEqual([])
  })

  it('shows a launch error with its log tail', () => {
    render(
      <RunPlanEditor
        view={null}
        busy={false}
        error={
          'process launch failed: node app did not become ready: timed out\nlog tail:\napp-tail-marker'
        }
        onSave={vi.fn()}
      />,
    )
    const alert = screen.getByRole('alert')
    expect(alert).toHaveTextContent('app-tail-marker')
    expect(alert).toHaveTextContent('log tail')
  })

  it('renders no Confirm, Start plan or Stop buttons', () => {
    render(
      <RunPlanEditor
        view={runPlanViewFixture({
          saved: planFixture({ confirmedFingerprint: 'confirmed-fingerprint' }),
          confirmationRequired: false,
        })}
        busy={false}
        error={null}
        onSave={vi.fn()}
      />,
    )
    expect(screen.queryByRole('button', { name: 'Confirm' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Start plan' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Stop' })).toBeNull()
  })

  it('reports unsaved edits through onDirtyChange and clears them after Save', async () => {
    const user = userEvent.setup()
    const view = runPlanViewFixture({
      saved: planFixture(),
      confirmationRequired: true,
    })
    const onDirtyChange = vi.fn()
    const onSave = vi
      .fn()
      .mockResolvedValue(
        runPlanViewFixture({
          saved: planFixture({ title: 'renamed plan' }),
          confirmationRequired: true,
        }),
      )
    render(
      <RunPlanEditor
        view={view}
        busy={false}
        error={null}
        onSave={onSave}
        onDirtyChange={onDirtyChange}
      />,
    )

    expect(onDirtyChange).not.toHaveBeenCalled()

    await user.clear(screen.getByLabelText('Plan title'))
    await user.type(screen.getByLabelText('Plan title'), 'renamed plan')
    expect(onDirtyChange).toHaveBeenLastCalledWith(true)
    expect(
      screen.getByText('Unsaved edits. Save before pressing Start.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Save plan' }))
    await waitFor(() => expect(onSave).toHaveBeenCalledTimes(1))
    expect(onSave.mock.calls[0]![0].title).toBe('renamed plan')
    expect(onDirtyChange).toHaveBeenLastCalledWith(false)
    expect(
      screen.queryByText('Unsaved edits. Save before pressing Start.'),
    ).not.toBeInTheDocument()
    expect(screen.getByLabelText('Plan title')).toHaveValue('renamed plan')
  })

  it('points to the manual command tab when nothing is saved or detected', () => {
    render(
      <RunPlanEditor
        view={runPlanViewFixture({
          saved: null,
          detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        })}
        busy={false}
        error={null}
        onSave={vi.fn()}
      />,
    )
    expect(
      screen.getByText(/No runnable commands detected\. Use the Manual command/),
    ).toBeInTheDocument()
  })
})
