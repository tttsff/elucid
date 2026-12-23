import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { KeymapDialog } from './KeymapDialog'
import { STANDARD_KEYMAP } from '../keymap'

describe('KeymapDialog', () => {
  it('shows bindings, starts a rebind and resets', async () => {
    const onStartCapture = vi.fn()
    const onCancelCapture = vi.fn()
    const onReset = vi.fn()
    render(
      <KeymapDialog
        open
        onOpenChange={() => undefined}
        keymap={STANDARD_KEYMAP}
        capturingId={null}
        onStartCapture={onStartCapture}
        onCancelCapture={onCancelCapture}
        onReset={onReset}
      />,
    )
    expect(screen.getByText('Open command palette')).toBeInTheDocument()
    expect(screen.getAllByText('Mod+Shift+P').length).toBeGreaterThan(0)
    expect(screen.getAllByText(/leader/i).length).toBeGreaterThan(0)
    const user = userEvent.setup()
    const rebindButtons = screen.getAllByRole('button', { name: 'Rebind' })
    await user.click(rebindButtons[0])
    expect(onStartCapture).toHaveBeenCalledWith('palette.open')
    await user.click(screen.getByRole('button', { name: /Reset to Standard/ }))
    expect(onReset).toHaveBeenCalled()
  })

  it('lists the editor test commands', () => {
    render(
      <KeymapDialog
        open
        onOpenChange={() => undefined}
        keymap={STANDARD_KEYMAP}
        capturingId={null}
        onStartCapture={() => undefined}
        onCancelCapture={() => undefined}
        onReset={() => undefined}
      />,
    )
    for (const label of [
      'Show Tests',
      'Run all tests',
      'Run tests in the active file',
      'Rerun failed tests',
      'Stop test runs and watches',
      'Run test at cursor',
    ]) {
      expect(screen.getByText(label)).toBeInTheDocument()
    }
  })

  it('shows the capture prompt and cancel path', async () => {
    const onCancelCapture = vi.fn()
    render(
      <KeymapDialog
        open
        onOpenChange={() => undefined}
        keymap={STANDARD_KEYMAP}
        capturingId="search.open"
        onStartCapture={() => undefined}
        onCancelCapture={onCancelCapture}
        onReset={() => undefined}
      />,
    )
    expect(screen.getByRole('status')).toHaveTextContent(/Press the new chord/)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onCancelCapture).toHaveBeenCalled()
  })
})
