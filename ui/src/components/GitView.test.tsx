import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { GitView } from './GitView'
import { gitDiff, gitStatus } from '../api'
import { gitLane } from '../agent/gitLane'

vi.mock('../api', () => ({
  gitStatus: vi.fn(),
  gitDiff: vi.fn(),
}))

const output = { stdout: 'status', stderr: '', code: 0 }

describe('GitView and git lane', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(gitStatus).mockResolvedValue(output)
    vi.mocked(gitDiff).mockResolvedValue(output)
  })

  it('does not call Git while paused and refreshes explicitly', async () => {
    const { rerender } = render(<GitView path="src/a.txt" paused />)
    expect(gitStatus).not.toHaveBeenCalled()
    rerender(<GitView path="src/a.txt" paused={false} />)
    fireEvent.click(screen.getByRole('button', { name: 'Refresh Git' }))
    await waitFor(() => expect(gitStatus).toHaveBeenCalled())
    expect(gitDiff).toHaveBeenCalledWith('src/a.txt', false)
  })

  it('composes gutter items and opens diff through the lane', () => {
    const view = {
      path: 'src/a.txt',
      documentVersion: 1,
      savedHash: 'hash',
      output,
      suppressed: false,
      reason: null,
    }
    expect(gitLane.getDecorations([view])).toEqual([view])
    const listener = vi.fn()
    window.addEventListener('elucid:open-git-diff', listener)
    gitLane.onClick?.(view, {})
    expect(listener).toHaveBeenCalled()
    window.removeEventListener('elucid:open-git-diff', listener)
  })
})
