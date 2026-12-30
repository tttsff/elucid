import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { selectLaunch } from '../launch'
import { planFixture, runPlanViewFixture } from '../test/fixtures'
import type { LaunchChoice } from '../launch'
import type { ProjectSummary } from '../types'
import { StartForm, type StartFormProps } from './StartForm'

const summary: ProjectSummary = {
  root: '/repo',
  files: 2,
  ucmNodes: 18,
  ucmEdges: 12,
}

function planLaunch(
  overrides: {
    saved?: ReturnType<typeof planFixture> | null
    detected?: ReturnType<typeof planFixture>[]
    changed?: boolean
    preferDetected?: boolean
  } = {},
): LaunchChoice {
  return selectLaunch({
    view: runPlanViewFixture({
      saved: 'saved' in overrides ? overrides.saved ?? null : planFixture(),
      detected: {
        fingerprint: 'detected',
        candidates: overrides.detected ?? (overrides.preferDetected ? [planFixture()] : []),
        warnings: [],
      },
      changed: overrides.changed ?? false,
    }),
    mode: 'plan',
    preferDetected: overrides.preferDetected ?? false,
    program: '',
    args: '',
    port: '',
  })
}

function manualLaunch(program = 'node', args = 'server.mjs', port = '8787'): LaunchChoice {
  return selectLaunch({
    view: runPlanViewFixture({
      saved: null,
      detected: { fingerprint: 'detected', candidates: [], warnings: [] },
    }),
    mode: 'manual',
    preferDetected: false,
    program,
    args,
    port,
  })
}

function renderForm(overrides: Partial<StartFormProps> = {}) {
  const props: StartFormProps = {
    projectPath: '/repo',
    summary,
    launch: planLaunch(),
    launchLoading: false,
    sessionActive: false,
    busy: false,
    busyAction: null,
    error: null,
    onProjectPathChange: vi.fn(),
    onChooseProjectFolder: vi.fn(),
    onOpenProject: vi.fn(),
    onStart: vi.fn(),
    onStop: vi.fn(),
    onCustomize: vi.fn(),
    onSetUpLaunch: vi.fn(),
    onUseDetected: vi.fn(),
    onUseSaved: vi.fn(),
    onCollapse: vi.fn(),
    ...overrides,
  }
  const view = render(<StartForm {...props} />)
  function rerenderWith(next: Partial<StartFormProps>) {
    view.rerender(<StartForm {...props} {...next} />)
  }
  return { ...props, ...view, rerenderWith }
}

describe('StartForm launcher', () => {
  it('shows the project path input and Choose project without manual fields', () => {
    renderForm()
    expect(screen.getByLabelText('Project path')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Choose project' })).toBeInTheDocument()
    expect(screen.queryByLabelText('Program')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Arguments')).not.toBeInTheDocument()
    expect(screen.queryByLabelText('Port')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Start project' })).not.toBeInTheDocument()
  })

  it('renders exactly one primary Start control before a session', () => {
    renderForm()
    const starts = screen.getAllByRole('button', { name: /^Start/ })
    expect(starts).toHaveLength(1)
    expect(starts[0]).toHaveAccessibleName('Start')
    expect(screen.queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument()
  })

  it('summarizes a saved plan with source, title, command, port and Customize launch', () => {
    renderForm({ launch: planLaunch({ saved: planFixture(), detected: [] }) })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Saved plan')).toBeInTheDocument()
    expect(within(card).getByText('fixture plan')).toBeInTheDocument()
    expect(within(card).getByText('npm run start')).toBeInTheDocument()
    expect(within(card).getByText('Port 8787')).toBeInTheDocument()
    expect(within(card).getByRole('button', { name: 'Customize launch' })).toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Use detected launch' })).not.toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Use saved launch' })).not.toBeInTheDocument()
  })

  it('summarizes a detected plan and offers Use saved launch when a saved plan exists', async () => {
    const props = renderForm({
      launch: planLaunch({
        saved: planFixture({ title: 'saved plan' }),
        detected: [planFixture({ title: 'detected plan' })],
        preferDetected: true,
        changed: true,
      }),
    })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Detected plan')).toBeInTheDocument()
    expect(within(card).getByText('detected plan')).toBeInTheDocument()
    expect(within(card).getByText('npm run start')).toBeInTheDocument()
    expect(within(card).getByRole('button', { name: 'Use saved launch' })).toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Use detected launch' })).not.toBeInTheDocument()
    await userEvent.click(within(card).getByRole('button', { name: 'Use saved launch' }))
    expect(props.onUseSaved).toHaveBeenCalledTimes(1)
  })

  it('shows the saved command plus Use detected launch when detection changed', async () => {
    const props = renderForm({
      launch: planLaunch({
        saved: planFixture({ title: 'saved plan' }),
        detected: [planFixture({ title: 'detected plan' })],
        changed: true,
      }),
    })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Saved plan')).toBeInTheDocument()
    expect(within(card).getByText('saved plan')).toBeInTheDocument()
    expect(within(card).queryByText('detected plan')).not.toBeInTheDocument()
    await userEvent.click(within(card).getByRole('button', { name: 'Use detected launch' }))
    expect(props.onUseDetected).toHaveBeenCalledTimes(1)
  })

  it('shows the no-plan state with Set up launch', () => {
    renderForm({ launch: planLaunch({ saved: null, detected: [] }) })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('No runnable commands detected.')).toBeInTheDocument()
    expect(within(card).getByRole('button', { name: 'Set up launch' })).toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Customize launch' })).not.toBeInTheDocument()
  })

  it('summarizes a manual command with its formatted command', () => {
    renderForm({ launch: manualLaunch() })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Manual command')).toBeInTheDocument()
    expect(within(card).getByText('node server.mjs')).toBeInTheDocument()
    expect(within(card).getByText('Port 8787')).toBeInTheDocument()
    expect(within(card).getByRole('button', { name: 'Customize launch' })).toBeInTheDocument()
    expect(within(card).queryByRole('button', { name: 'Set up launch' })).not.toBeInTheDocument()
  })

  it('says no manual command is set when the manual program is empty', () => {
    renderForm({ launch: manualLaunch('') })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('No manual command is set.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled()
  })

  it('shows Detecting launch without launch actions while detection is loading', () => {
    renderForm({ launchLoading: true })
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByRole('status')).toHaveTextContent('Detecting launch…')
    expect(within(card).queryAllByRole('button')).toHaveLength(0)
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled()
  })

  it('hides the launch card until a project is open', () => {
    renderForm({ summary: null })
    expect(screen.queryByRole('region', { name: 'Launch' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled()
  })

  it('disables Start and shows Starting… while a start is busy', () => {
    renderForm({ busy: true, busyAction: 'start' })
    expect(screen.getByRole('button', { name: 'Starting…' })).toBeDisabled()
  })

  it('replaces Start with Stop only when a session is active', () => {
    renderForm({ sessionActive: true })
    expect(screen.queryByRole('button', { name: 'Start' })).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Stop' })).toBeEnabled()
  })

  it('leaves the launch summary to the session panel while a session is active', () => {
    renderForm({ sessionActive: true })
    expect(
      screen.queryByRole('region', { name: 'Launch' }),
    ).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Stop' })).toBeEnabled()
  })

  it('keeps Stop disabled while stopping when the App reports overlapping session work', () => {
    renderForm({
      sessionActive: true,
      busy: true,
      busyAction: 'stop',
      stopDisabled: true,
    })
    expect(screen.getByRole('button', { name: 'Stopping…' })).toBeDisabled()
  })

  it('keeps Stop available while stopping unless stopDisabled is set', () => {
    renderForm({ sessionActive: true, busy: true, busyAction: 'stop' })
    expect(screen.getByRole('button', { name: 'Stopping…' })).toBeEnabled()
  })

  it('shows the launch error in an alert', () => {
    renderForm({ error: 'start refused' })
    expect(screen.getByRole('alert')).toHaveTextContent('start refused')
  })

  it('submits an empty typed path to the folder chooser', async () => {
    const user = userEvent.setup()
    const props = renderForm({ projectPath: '  ', summary: null })
    await user.type(screen.getByLabelText('Project path'), '{Enter}')
    expect(props.onChooseProjectFolder).toHaveBeenCalledTimes(1)
    expect(props.onOpenProject).not.toHaveBeenCalled()
  })

  it('opens a changed typed path on submit and ignores the current path', async () => {
    const user = userEvent.setup()
    const props = renderForm()
    props.rerenderWith({ projectPath: '/other' })
    await user.type(screen.getByLabelText('Project path'), '{Enter}')
    expect(props.onOpenProject).toHaveBeenCalledTimes(1)
    expect(props.onChooseProjectFolder).not.toHaveBeenCalled()

    props.rerenderWith({ projectPath: '/repo' })
    await user.type(screen.getByLabelText('Project path'), '{Enter}')
    expect(props.onOpenProject).toHaveBeenCalledTimes(1)
    expect(props.onChooseProjectFolder).not.toHaveBeenCalled()
  })

  it('keeps the collapse control', () => {
    renderForm()
    expect(screen.getByRole('button', { name: 'Hide Local Control' })).toBeInTheDocument()
  })
})
