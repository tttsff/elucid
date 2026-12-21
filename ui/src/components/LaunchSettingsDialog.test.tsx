import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { planFixture, runPlanViewFixture } from '../test/fixtures'
import type { RunPlanView } from '../types'
import {
  LaunchSettingsDialog,
  type LaunchSettingsDialogProps,
} from './LaunchSettingsDialog'

function savedView(): RunPlanView {
  return runPlanViewFixture({
    saved: planFixture(),
    detected: { fingerprint: 'detected', candidates: [], warnings: [] },
    confirmationRequired: false,
  })
}

function renderDialog(overrides: Partial<LaunchSettingsDialogProps> = {}) {
  const props: LaunchSettingsDialogProps = {
    open: true,
    onOpenChange: vi.fn(),
    mode: 'plan',
    onModeChange: vi.fn(),
    view: savedView(),
    busy: false,
    error: null,
    onSave: vi.fn().mockResolvedValue(savedView()),
    program: 'node',
    args: 'server.mjs',
    port: '8787',
    onProgramChange: vi.fn(),
    onArgsChange: vi.fn(),
    onPortChange: vi.fn(),
    ...overrides,
  }
  const view = render(<LaunchSettingsDialog {...props} />)
  return { ...props, ...view }
}

async function openDialog() {
  const props = renderDialog()
  const dialog = await screen.findByRole('dialog', { name: 'Customize launch' })
  return { ...props, dialog }
}

async function makePlanDirty(user: ReturnType<typeof userEvent.setup>) {
  const title = within(screen.getByRole('tabpanel', { name: 'Plan' })).getByLabelText(
    'Plan title',
  )
  await user.clear(title)
  await user.type(title, 'Edited plan')
  expect(within(screen.getByRole('tabpanel', { name: 'Plan' })).getByRole('button', {
    name: 'Save plan',
  })).toBeEnabled()
  return title
}

beforeEach(() => {
  vi.spyOn(window, 'confirm').mockReturnValue(true)
})

afterEach(() => {
  vi.restoreAllMocks()
})

describe('LaunchSettingsDialog', () => {
  it('shows the plan editor and no launch action buttons when opened with a plan view', async () => {
    const { dialog } = await openDialog()

    expect(
      within(dialog).getByRole('tab', { name: 'Plan' }),
    ).toHaveAttribute('aria-selected', 'true')
    expect(
      within(dialog).getByRole('tab', { name: 'Manual command' }),
    ).toHaveAttribute('aria-selected', 'false')

    const planPanel = within(screen.getByRole('tabpanel', { name: 'Plan' }))
    expect(planPanel.getByLabelText('Plan title')).toHaveValue('fixture plan')
    expect(planPanel.getByRole('button', { name: 'Save plan' })).toBeInTheDocument()

    // The primary Start stays outside the dialog: no launch action lives here.
    for (const name of [/^Start/, /^Confirm/, /^Stop/]) {
      expect(within(dialog).queryByRole('button', { name })).toBeNull()
    }
    expect(within(dialog).getByRole('button', { name: 'Done' })).toBeInTheDocument()
  })

  it('shows controlled manual fields and reports the mode when the Manual command tab is selected', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })

    await user.click(screen.getByRole('tab', { name: 'Manual command' }))
    expect(props.onModeChange).toHaveBeenCalledWith('manual')

    // The parent owns the mode, so mirror the state change it would apply.
    props.rerender(<LaunchSettingsDialog {...props} mode="manual" />)
    expect(screen.queryByRole('tabpanel', { name: 'Plan' })).toBeNull()
    const manualPanel = within(screen.getByRole('tabpanel', { name: 'Manual command' }))
    expect(manualPanel.getByLabelText('Program')).toHaveValue('node')
    expect(manualPanel.getByLabelText('Arguments')).toHaveValue('server.mjs')
    expect(manualPanel.getByLabelText('Port')).toHaveValue('8787')

    await user.type(manualPanel.getByLabelText('Program'), 's')
    expect(props.onProgramChange).toHaveBeenCalledWith('nodes')
    await user.type(manualPanel.getByLabelText('Arguments'), 'x')
    expect(props.onArgsChange).toHaveBeenCalledWith('server.mjsx')
    await user.type(manualPanel.getByLabelText('Port'), '1')
    expect(props.onPortChange).toHaveBeenCalledWith('87871')

    expect(manualPanel.getByText(/Start uses this command/i)).toBeInTheDocument()
  })

  it('keeps the dialog open when closing a dirty plan is declined', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })
    const title = await makePlanDirty(user)
    vi.mocked(window.confirm).mockReturnValueOnce(false)

    await user.click(screen.getByRole('button', { name: 'Done' }))

    expect(window.confirm).toHaveBeenCalledTimes(1)
    expect(props.onOpenChange).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Customize launch' })).toBeInTheDocument()
    expect(
      within(screen.getByRole('tabpanel', { name: 'Plan' })).getByLabelText('Plan title'),
    ).toHaveValue('Edited plan')
    expect(title).toBeInTheDocument()
  })

  it('closes a dirty plan after the discard confirm is accepted', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })
    await makePlanDirty(user)
    vi.mocked(window.confirm).mockReturnValueOnce(true)

    await user.click(screen.getByRole('button', { name: 'Done' }))

    expect(window.confirm).toHaveBeenCalledTimes(1)
    expect(props.onOpenChange).toHaveBeenCalledWith(false)
  })

  it('closes without confirming when the plan has no dirty edits', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })

    await user.click(screen.getByRole('button', { name: 'Done' }))

    expect(window.confirm).not.toHaveBeenCalled()
    expect(props.onOpenChange).toHaveBeenCalledWith(false)
  })

  it('confirms before discarding dirty plan edits when switching to Manual command', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })
    await makePlanDirty(user)

    vi.mocked(window.confirm).mockReturnValueOnce(false)
    await user.click(screen.getByRole('tab', { name: 'Manual command' }))
    expect(window.confirm).toHaveBeenCalledTimes(1)
    expect(props.onModeChange).not.toHaveBeenCalled()
    expect(
      within(screen.getByRole('tabpanel', { name: 'Plan' })).getByLabelText('Plan title'),
    ).toHaveValue('Edited plan')

    vi.mocked(window.confirm).mockReturnValueOnce(true)
    await user.click(screen.getByRole('tab', { name: 'Manual command' }))
    expect(window.confirm).toHaveBeenCalledTimes(2)
    expect(props.onModeChange).toHaveBeenCalledWith('manual')

    // The discarded draft no longer guards closing.
    await user.click(screen.getByRole('button', { name: 'Done' }))
    expect(window.confirm).toHaveBeenCalledTimes(2)
    expect(props.onOpenChange).toHaveBeenCalledWith(false)
  })

  it('guards the dialog close control with the same discard confirm', async () => {
    const user = userEvent.setup()
    const props = renderDialog()
    await screen.findByRole('dialog', { name: 'Customize launch' })
    await makePlanDirty(user)
    vi.mocked(window.confirm).mockReturnValueOnce(false)

    await user.click(screen.getByRole('button', { name: 'Close customize launch' }))

    expect(window.confirm).toHaveBeenCalledTimes(1)
    expect(props.onOpenChange).not.toHaveBeenCalled()
    expect(screen.getByRole('dialog', { name: 'Customize launch' })).toBeInTheDocument()

    vi.mocked(window.confirm).mockReturnValueOnce(true)
    await user.click(screen.getByRole('button', { name: 'Close customize launch' }))
    expect(window.confirm).toHaveBeenCalledTimes(2)
    expect(props.onOpenChange).toHaveBeenCalledWith(false)
  })
})
