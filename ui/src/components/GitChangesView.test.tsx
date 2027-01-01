import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  gitApplyHunk,
  gitCommit,
  gitDiff,
  gitStage,
  gitStatus,
  gitTrustGrant,
  gitTrustPreview,
  gitTrustRevoke,
  gitUnstage,
  gitWriteGrant,
  gitWriteState,
} from '../api'
import type { GitWriteState } from '../types'
import { GitChangesView } from './GitChangesView'
import { parseGitStatus } from './gitChanges'

vi.mock('../api', () => ({
  gitApplyHunk: vi.fn(),
  gitCommit: vi.fn(),
  gitDiff: vi.fn(),
  gitStage: vi.fn(),
  gitStatus: vi.fn(),
  gitTrustGrant: vi.fn(),
  gitTrustPreview: vi.fn(),
  gitTrustRevoke: vi.fn(),
  gitUnstage: vi.fn(),
  gitWriteGrant: vi.fn(),
  gitWriteState: vi.fn(),
}))

const mockGitStatus = vi.mocked(gitStatus)
const mockGitDiff = vi.mocked(gitDiff)
const mockPreview = vi.mocked(gitTrustPreview)
const mockGrant = vi.mocked(gitTrustGrant)
const mockRevoke = vi.mocked(gitTrustRevoke)
const mockWriteState = vi.mocked(gitWriteState)
const mockWriteGrant = vi.mocked(gitWriteGrant)
const mockStage = vi.mocked(gitStage)
const mockUnstage = vi.mocked(gitUnstage)
const mockApplyHunk = vi.mocked(gitApplyHunk)
const mockCommit = vi.mocked(gitCommit)

const WRITE_OFF: GitWriteState = {
  allowed: false,
  token: '',
  branch: null,
  staged: [],
  conflicts: 0,
  operation: null,
  identity: { name: null, email: null },
  skippedHooks: [],
  signingSkipped: false,
}

function writeState(overrides: Partial<GitWriteState> = {}): GitWriteState {
  return {
    ...WRITE_OFF,
    allowed: true,
    token: 'token-1',
    branch: 'feature/ui',
    identity: { name: 'Ada', email: 'ada@example.com' },
    ...overrides,
  }
}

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
  mockWriteState.mockResolvedValue(WRITE_OFF)
  mockWriteGrant.mockResolvedValue(undefined)
  mockStage.mockResolvedValue(undefined)
  mockUnstage.mockResolvedValue(undefined)
  mockApplyHunk.mockResolvedValue(undefined)
  mockCommit.mockResolvedValue({ oid: 'abcdef1234567', branch: 'feature/ui' })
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
    const changes = screen.getByRole('list', { name: 'Changes' })
    const staged = screen.getByRole('list', { name: 'Staged changes' })
    const conflicts = screen.getByRole('list', { name: 'Conflicts' })
    expect(within(changes).getAllByRole('button')).toHaveLength(2)
    expect(within(staged).getAllByRole('button')).toHaveLength(2)
    expect(within(conflicts).getAllByRole('button')).toHaveLength(1)

    await user.click(within(changes).getByRole('button', { name: /web\/src\/App\.tsx/ }))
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

  it('turns staging on only after the user allows it', async () => {
    const user = userEvent.setup()
    mockWriteState
      .mockResolvedValueOnce(WRITE_OFF)
      .mockResolvedValue(writeState())
    render(<GitChangesView active />)
    expect(
      await screen.findByText('Staging and commits are off for this project'),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /^Stage / })).toBeNull()
    await user.click(
      screen.getByRole('button', { name: 'Allow staging and commits' }),
    )
    await waitFor(() => expect(mockWriteGrant).toHaveBeenCalledTimes(1))
    expect(
      await screen.findByRole('button', { name: 'Stage web/src/App.tsx' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Unstage docs/new.md' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Stage conflict.txt' }),
    ).toBeNull()
  })

  it('stages files and hunks, and shows the staged diff', async () => {
    const user = userEvent.setup()
    mockWriteState.mockResolvedValue(writeState())
    render(<GitChangesView active />)
    await user.click(
      await screen.findByRole('button', { name: 'Stage all' }),
    )
    await waitFor(() =>
      expect(mockStage).toHaveBeenCalledWith('token-1', [
        'web/src/App.tsx',
        'scratch/notes.txt',
      ]),
    )
    await user.click(
      within(screen.getByRole('list', { name: 'Changes' })).getByTitle(
        'web/src/App.tsx',
      ),
    )
    await user.click(
      await screen.findByRole('button', {
        name: 'Stage hunk 1 of web/src/App.tsx',
      }),
    )
    await waitFor(() =>
      expect(mockApplyHunk).toHaveBeenCalledWith(
        'token-1',
        'web/src/App.tsx',
        '@@ -1,2 +1,2 @@\n-const a = 1\n+const a = 2\n const b = 3\n',
        false,
      ),
    )
    await user.click(screen.getByTitle('docs/new.md'))
    await waitFor(() =>
      expect(mockGitDiff).toHaveBeenCalledWith('docs/new.md', true),
    )
    // The staged diff is read again after the hunk was staged.
    await waitFor(() =>
      expect(
        mockGitDiff.mock.calls.filter(
          ([path, cached]) => path === 'web/src/App.tsx' && !cached,
        ).length,
      ).toBeGreaterThan(1),
    )
    await user.click(screen.getByRole('button', { name: 'Unstage all' }))
    await waitFor(() =>
      expect(mockUnstage).toHaveBeenCalledWith('token-1', [
        'docs/new.md',
        'src/renamed.ts',
      ]),
    )
  })

  it('commits staged changes and reports skipped hooks', async () => {
    const user = userEvent.setup()
    const onCommitted = vi.fn()
    mockWriteState.mockResolvedValue(
      writeState({
        staged: [{ path: 'docs/new.md', originalPath: null, status: 'A' }],
        skippedHooks: ['pre-commit', 'commit-msg'],
        signingSkipped: true,
      }),
    )
    render(<GitChangesView active onCommitted={onCommitted} />)
    const commit = await screen.findByRole('button', { name: 'Commit 1 staged' })
    expect(commit).toBeDisabled()
    expect(
      screen.getByText(/Not run: your pre-commit, commit-msg hooks/),
    ).toBeInTheDocument()
    expect(screen.getByText(/are not signed/)).toBeInTheDocument()
    await user.type(screen.getByLabelText('Commit message'), 'Add docs')
    await user.click(commit)
    await waitFor(() =>
      expect(mockCommit).toHaveBeenCalledWith('token-1', 'Add docs', {
        name: 'Ada',
        email: 'ada@example.com',
      }),
    )
    expect(
      await screen.findByText('Committed abcdef1 on feature/ui.'),
    ).toBeInTheDocument()
    expect(onCommitted).toHaveBeenCalledTimes(1)
    expect(screen.getByLabelText('Commit message')).toHaveValue('')
  })

  it('asks for a missing identity and blocks commits during a merge', async () => {
    const user = userEvent.setup()
    mockWriteState.mockResolvedValue(
      writeState({
        staged: [{ path: 'docs/new.md', originalPath: null, status: 'A' }],
        identity: { name: null, email: null },
        operation: 'merge',
      }),
    )
    const { unmount } = render(<GitChangesView active />)
    await user.type(await screen.findByLabelText('Commit message'), 'Add docs')
    expect(screen.getByRole('button', { name: 'Commit 1 staged' })).toBeDisabled()
    expect(screen.getByRole('alert')).toHaveTextContent('A merge is in progress')
    unmount()

    mockWriteState.mockResolvedValue(
      writeState({
        staged: [{ path: 'docs/new.md', originalPath: null, status: 'A' }],
        identity: { name: null, email: null },
      }),
    )
    render(<GitChangesView active />)
    await user.type(await screen.findByLabelText('Commit message'), 'Add docs')
    expect(screen.getByRole('button', { name: 'Commit 1 staged' })).toBeDisabled()
    await user.type(screen.getByLabelText('Your name'), 'Eva')
    await user.type(screen.getByLabelText('Your email'), 'eva@example.com')
    await user.click(screen.getByRole('button', { name: 'Commit 1 staged' }))
    await waitFor(() =>
      expect(mockCommit).toHaveBeenCalledWith('token-1', 'Add docs', {
        name: 'Eva',
        email: 'eva@example.com',
      }),
    )
  })

  it('keeps the message and reloads when the index changed outside', async () => {
    const user = userEvent.setup()
    mockWriteState.mockResolvedValue(
      writeState({
        staged: [{ path: 'docs/new.md', originalPath: null, status: 'A' }],
      }),
    )
    mockCommit.mockRejectedValueOnce(
      'workspace failed: The staged changes or branch changed outside this view, so nothing was done. Review the refreshed list and try again.',
    )
    render(<GitChangesView active />)
    await user.type(await screen.findByLabelText('Commit message'), 'Add docs')
    await user.click(screen.getByRole('button', { name: 'Commit 1 staged' }))
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'The staged changes or branch changed outside this view, so nothing was done.',
    )
    expect(screen.getByLabelText('Commit message')).toHaveValue('Add docs')
    await waitFor(() => expect(mockWriteState.mock.calls.length).toBeGreaterThan(1))
  })
})

describe('parseGitDiffHunks', () => {
  it('splits hunks and marks whole-file diffs', async () => {
    const { parseGitDiffHunks } = await import('./gitDiffHunks')
    const parsed = parseGitDiffHunks(
      'diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n@@ -9 +9 @@\n-c\n+d\n',
    )
    expect(parsed.hunks.map((hunk) => hunk.text)).toEqual([
      '@@ -1 +1 @@\n-a\n+b\n',
      '@@ -9 +9 @@\n-c\n+d\n',
    ])
    expect(parsed.wholeFileOnly).toBeNull()
    expect(
      parseGitDiffHunks('diff --git a/i.png b/i.png\nBinary files a/i.png and b/i.png differ\n')
        .wholeFileOnly,
    ).toMatch(/Binary/)
    expect(
      parseGitDiffHunks('diff --git a/n b/n\nnew file mode 100644\n@@ -0,0 +1 @@\n+x\n')
        .wholeFileOnly,
    ).toMatch(/whole/)
  })
})
