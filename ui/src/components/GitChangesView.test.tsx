import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  gitDiff,
  gitStatus,
  gitTrustGrant,
  gitTrustPreview,
  gitTrustRevoke,
} from '../api'
import { GitChangesView } from './GitChangesView'
import { parseGitStatus } from './gitChanges'

vi.mock('../api', () => ({
  gitDiff: vi.fn(),
  gitStatus: vi.fn(),
  gitTrustGrant: vi.fn(),
  gitTrustPreview: vi.fn(),
  gitTrustRevoke: vi.fn(),
}))

const mockGitStatus = vi.mocked(gitStatus)
const mockGitDiff = vi.mocked(gitDiff)
const mockPreview = vi.mocked(gitTrustPreview)
const mockGrant = vi.mocked(gitTrustGrant)
const mockRevoke = vi.mocked(gitTrustRevoke)

const STATUS_OUTPUT = [
  '# branch.oid 1111111',
  '# branch.head feature/ui',
  '1 .M N... 100644 100644 100644 aaa bbb web/src/App.tsx',
  '1 A. N... 000000 100644 100644 000 ccc docs/new.md',
  '2 R. N... 100644 100644 100644 ddd eee R100 src/renamed.ts',
  'src/original.ts',
  '? scratch/notes.txt',
  'u UU N... 100644 100644 100644 100644 fff ggg hhh conflict.txt',
  '',
].join('\0')

function statusOutput(stdout: string, code = 0, stderr = '') {
  return { stdout, stderr, code }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGitStatus.mockResolvedValue(statusOutput(STATUS_OUTPUT))
  mockGitDiff.mockResolvedValue(
    statusOutput(
      [
        'diff --git a/web/src/App.tsx b/web/src/App.tsx',
        '--- a/web/src/App.tsx',
        '+++ b/web/src/App.tsx',
        '@@ -1,2 +1,2 @@',
        '-const a = 1',
        '+const a = 2',
        ' const b = 3',
        '',
      ].join('\n'),
    ),
  )
  mockPreview.mockResolvedValue({
    projectRoot: '/repo',
    executable: '/usr/bin/git',
    argvDigest: 'digest',
  })
  mockGrant.mockResolvedValue({
    projectRoot: '/repo',
    executable: '/usr/bin/git',
    argvDigest: 'digest',
    grantedAtMs: 1,
  })
  mockRevoke.mockResolvedValue(true)
})

describe('parseGitStatus', () => {
  it('parses branch, modified, added, renamed, untracked and unmerged entries', () => {
    const summary = parseGitStatus(STATUS_OUTPUT)
    expect(summary.branch).toBe('feature/ui')
    expect(summary.changes).toEqual([
      {
        path: 'web/src/App.tsx',
        index: '.',
        worktree: 'M',
        kind: 'modified',
      },
      { path: 'docs/new.md', index: 'A', worktree: '.', kind: 'added' },
      {
        path: 'src/renamed.ts',
        originalPath: 'src/original.ts',
        index: 'R',
        worktree: '.',
        kind: 'renamed',
      },
      { path: 'scratch/notes.txt', index: '?', worktree: '?', kind: 'untracked' },
      { path: 'conflict.txt', index: 'U', worktree: 'U', kind: 'unmerged' },
    ])
  })
})

describe('GitChangesView', () => {
  it('lists changed files and shows a selected diff', async () => {
    const user = userEvent.setup()
    render(<GitChangesView active />)
    expect(await screen.findByText('feature/ui')).toBeInTheDocument()
    expect(screen.getByText('5 changed')).toBeInTheDocument()
    const list = screen.getByRole('list', { name: 'Changed files' })
    expect(within(list).getAllByRole('button')).toHaveLength(5)

    await user.click(within(list).getByRole('button', { name: /web\/src\/App\.tsx/ }))
    expect(await screen.findByRole('region', { name: /Diff for web\/src\/App\.tsx/ })).toBeInTheDocument()
    expect(mockGitDiff).toHaveBeenCalledWith('web/src/App.tsx', false)
    expect(await screen.findByText(/const a = 2/)).toBeInTheDocument()
    expect(screen.getByText(/const a = 1/).className).toContain('is-del')
    expect(screen.getByText(/const a = 2/).className).toContain('is-add')
  })

  it('asks for read-only trust first and reloads after granting', async () => {
    const user = userEvent.setup()
    mockGitStatus
      .mockRejectedValueOnce(new Error('Git trust error: Git is not trusted for this project'))
      .mockResolvedValue(statusOutput(STATUS_OUTPUT))
    render(<GitChangesView active />)
    expect(
      await screen.findByText('Read-only Git is off for this project'),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Allow read-only Git' }),
    )
    await waitFor(() => expect(mockGrant).toHaveBeenCalledTimes(1))
    expect(mockPreview).toHaveBeenCalledTimes(1)
    expect(await screen.findByText('feature/ui')).toBeInTheDocument()
    expect(screen.getByText('5 changed')).toBeInTheDocument()
  })

  it('shows an error with retry for other failures and no changes state', async () => {
    const user = userEvent.setup()
    mockGitStatus
      .mockRejectedValueOnce(new Error('git executable missing'))
      .mockResolvedValueOnce(statusOutput('# branch.head main\0'))
    render(<GitChangesView active />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'git executable missing',
    )
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(
      await screen.findByText('No local changes in this repository.'),
    ).toBeInTheDocument()
  })

  it('explains when the project is inside a larger Git repository', async () => {
    mockGitStatus.mockRejectedValueOnce(
      new Error('workspace failed: Git top-level mismatch'),
    )
    render(<GitChangesView active />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'This project folder sits inside a larger Git repository. Open the repository root to see its changes.',
    )
  })

  it('revokes access and pauses loading while inactive', async () => {
    const user = userEvent.setup()
    const { rerender } = render(<GitChangesView active={false} />)
    expect(mockGitStatus).not.toHaveBeenCalled()
    rerender(<GitChangesView active />)
    expect(await screen.findByText('5 changed')).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: /Revoke Git access/ }),
    )
    await waitFor(() => expect(mockRevoke).toHaveBeenCalledTimes(1))
    expect(
      await screen.findByText('Read-only Git is off for this project'),
    ).toBeInTheDocument()
  })
})
