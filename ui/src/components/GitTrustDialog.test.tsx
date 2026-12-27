import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { GitTrustDialog } from './GitTrustDialog'
import { gitTrustGrant, gitTrustPreview, gitTrustRevoke } from '../api'

vi.mock('../api', () => ({
  gitTrustPreview: vi.fn(),
  gitTrustGrant: vi.fn(),
  gitTrustRevoke: vi.fn(),
}))

const preview = {
  projectRoot: '/repo',
  executable: '/usr/bin/git',
  argvDigest: 'git-readonly-v1',
}

describe('GitTrustDialog', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(gitTrustPreview).mockResolvedValue(preview)
    vi.mocked(gitTrustGrant).mockResolvedValue({ ...preview, grantedAtMs: 1 })
    vi.mocked(gitTrustRevoke).mockResolvedValue(true)
  })

  it('grants and revokes explicitly without auto status', async () => {
    const onChanged = vi.fn()
    const onClose = vi.fn()
    render(<GitTrustDialog open onClose={onClose} onChanged={onChanged} />)
    expect(await screen.findByText('/usr/bin/git')).toBeInTheDocument()
    expect(gitTrustPreview).toHaveBeenCalledTimes(1)
    fireEvent.click(screen.getByRole('button', { name: 'Grant read-only access' }))
    await waitFor(() => expect(gitTrustGrant).toHaveBeenCalledWith(preview))
    expect(onChanged).toHaveBeenCalled()
    expect(onClose).toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Revoke' }))
    await waitFor(() => expect(gitTrustRevoke).toHaveBeenCalled())
  })
})
