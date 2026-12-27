import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ResumeCard } from './ResumeCard'
import {
  workspacePreferences,
  workspaceSetPreferences,
  workspaceSnapshotForgetGlobal,
  workspaceSnapshotList,
} from '../api'

vi.mock('../api', () => ({
  workspacePreferences: vi.fn(),
  workspaceSetPreferences: vi.fn(),
  workspaceSnapshotForgetGlobal: vi.fn(),
  workspaceSnapshotList: vi.fn(),
}))

const candidate = {
  id: 'snapshot-1',
  projectRoot: '/repo',
  savedAtMs: 1,
  tabCount: 2,
  hasHistory: true,
}

describe('ResumeCard', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(workspaceSnapshotList).mockResolvedValue([candidate])
    vi.mocked(workspacePreferences).mockResolvedValue({
      rememberWorkspace: true,
      rememberTerminalHistory: false,
      keepRawFileCheckpoints: false,
    })
    vi.mocked(workspaceSnapshotForgetGlobal).mockResolvedValue(true)
    vi.mocked(workspaceSetPreferences).mockResolvedValue({ snapshots: 0, history: 0 })
  })

  it('resumes explicitly and forgets without opening a project automatically', async () => {
    const onResume = vi.fn().mockResolvedValue(undefined)
    render(<ResumeCard onResume={onResume} />)
    expect(await screen.findByText('/repo')).toBeInTheDocument()
    expect(onResume).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Resume' }))
    await waitFor(() => expect(onResume).toHaveBeenCalledWith(candidate))
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(true)
    fireEvent.click(screen.getByRole('button', { name: 'Forget' }))
    await waitFor(() => expect(workspaceSnapshotForgetGlobal).toHaveBeenCalledWith('snapshot-1'))
    confirm.mockRestore()
  })

  it('turns Remember workspace off and hides the card', async () => {
    render(<ResumeCard onResume={vi.fn()} />)
    const checkbox = await screen.findByRole('checkbox', { name: 'Remember workspace' })
    fireEvent.click(checkbox)
    await waitFor(() =>
      expect(workspaceSetPreferences).toHaveBeenCalledWith(
        expect.objectContaining({ rememberWorkspace: false }),
      ),
    )
    await waitFor(() => expect(screen.queryByText('/repo')).not.toBeInTheDocument())
  })
})
