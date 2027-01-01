import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { DEFAULT_EDITOR_SETTINGS } from '../editorSettings'
import { EditorSettingsDialog } from './EditorSettingsDialog'

describe('EditorSettingsDialog', () => {
  it('changes and resets settings', async () => {
    const onChange = vi.fn()
    const onReset = vi.fn()
    render(
      <EditorSettingsDialog
        open
        onOpenChange={vi.fn()}
        settings={DEFAULT_EDITOR_SETTINGS}
        onChange={onChange}
        onReset={onReset}
      />,
    )
    await userEvent.click(screen.getByLabelText(/Enable LSP completion/))
    expect(onChange).toHaveBeenCalledWith({
      ...DEFAULT_EDITOR_SETTINGS,
      completion: false,
    })
    await userEvent.click(screen.getByRole('button', { name: /Reset to defaults/ }))
    expect(onReset).toHaveBeenCalled()
  })

  it('keeps local inline suggestions off until they are switched on', async () => {
    const onChange = vi.fn()
    render(
      <EditorSettingsDialog
        open
        onOpenChange={vi.fn()}
        settings={DEFAULT_EDITOR_SETTINGS}
        onChange={onChange}
        onReset={vi.fn()}
      />,
    )
    const toggle = screen.getByLabelText(/Inline code suggestions from a local model/)
    expect(toggle).not.toBeChecked()
    await userEvent.click(toggle)
    expect(onChange).toHaveBeenCalledWith({
      ...DEFAULT_EDITOR_SETTINGS,
      inlineCompletion: true,
    })
  })
})
