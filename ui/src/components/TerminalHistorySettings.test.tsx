import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { TerminalHistorySettings } from './TerminalHistorySettings'
import { workspaceSetPreferences } from '../api'

vi.mock('../api', () => ({
  workspacePreferences: vi.fn(),
  workspaceSetPreferences: vi.fn(),
}))

describe('TerminalHistorySettings', () => {
  beforeEach(() => vi.clearAllMocks())

  it('requires confirmation when disabling and reports purged history', async () => {
    vi.mocked(workspaceSetPreferences).mockResolvedValue({ snapshots: 0, history: 2, checkpoints: undefined })
    const onChange = vi.fn()
    render(
      <TerminalHistorySettings
        preferences={{ rememberWorkspace: true, rememberTerminalHistory: true, keepRawFileCheckpoints: false }}
        onChange={onChange}
      />,
    )
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false)
    fireEvent.click(screen.getByRole('checkbox', { name: /Remember terminal history/ }))
    expect(workspaceSetPreferences).not.toHaveBeenCalled()
    confirm.mockReturnValue(true)
    fireEvent.click(screen.getByRole('checkbox', { name: /Remember terminal history/ }))
    await waitFor(() => expect(workspaceSetPreferences).toHaveBeenCalled())
    expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ rememberTerminalHistory: false }), 2)
    confirm.mockRestore()
  })
})
