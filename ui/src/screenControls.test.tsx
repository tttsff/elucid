import { render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { collectScreenControls } from './screenControls'

describe('collectScreenControls', () => {
  it('collects visible labeled controls and activates them', async () => {
    const clicked = vi.fn()
    render(
      <div>
        <button type="button" onClick={clicked}>
          Open invoice
        </button>
        <button type="button" disabled>
          Disabled action
        </button>
        <div hidden>
          <button type="button">Hidden action</button>
        </div>
        <label htmlFor="project-path">Project path</label>
        <input id="project-path" />
        <input type="checkbox" aria-label="Include values" />
        <details>
          <summary>Raw evidence</summary>
          <button type="button">Inside closed details</button>
        </details>
        <div role="dialog" aria-label="Settings">
          <button type="button">Reset to Standard</button>
        </div>
      </div>,
    )

    const controls = collectScreenControls()
    const labels = controls.map((command) => command.label)
    expect(labels).toContain('Button: Open invoice')
    expect(labels).toContain('Field: Project path')
    expect(labels).toContain('Toggle: Include values')
    expect(labels).toContain('Disclosure: Raw evidence')
    expect(labels).toContain('Button: Reset to Standard')
    expect(labels).not.toContain('Button: Disabled action')
    expect(labels).not.toContain('Button: Hidden action')
    expect(labels).not.toContain('Button: Inside closed details')

    controls.find((command) => command.label === 'Button: Open invoice')?.run()
    await waitFor(() => expect(clicked).toHaveBeenCalledTimes(1))

    const checkbox = screen.getByRole('checkbox', {
      name: 'Include values',
    }) as HTMLInputElement
    controls.find((command) => command.label === 'Toggle: Include values')?.run()
    await waitFor(() => expect(checkbox.checked).toBe(true))

    const field = screen.getByLabelText('Project path')
    controls.find((command) => command.label === 'Field: Project path')?.run()
    await waitFor(() => expect(field).toHaveFocus())
  })
})
