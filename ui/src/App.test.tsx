import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import {
  getIndexReport,
  getIndexStatus,
  getStory,
  listActions,
  openExternal,
  openProject,
  readSource,
  startManual,
  stopSession,
} from './api'
import type { IndexStatus } from './types'

vi.mock('./api', () => ({
  cancelIndex: vi.fn(),
  deleteIndex: vi.fn(),
  getFileOutline: vi.fn(),
  getIndexReport: vi.fn(),
  getIndexStatus: vi.fn(),
  getStory: vi.fn(),
  getStructureOverview: vi.fn(),
  getSymbolContext: vi.fn(),
  listActions: vi.fn(),
  openExternal: vi.fn(),
  openProject: vi.fn(),
  readSource: vi.fn(),
  rebuildIndex: vi.fn(),
  setIncludeExcluded: vi.fn(),
  startManual: vi.fn(),
  stopSession: vi.fn(),
}))

const mockOpenProject = vi.mocked(openProject)
const mockGetIndexStatus = vi.mocked(getIndexStatus)
const mockGetIndexReport = vi.mocked(getIndexReport)
const mockListActions = vi.mocked(listActions)
const mockGetStory = vi.mocked(getStory)
const mockOpenExternal = vi.mocked(openExternal)
const mockReadSource = vi.mocked(readSource)
const mockStartManual = vi.mocked(startManual)
const mockStopSession = vi.mocked(stopSession)

const status: IndexStatus = {
  root: '/repo',
  state: 'ready',
  stage: null,
  completed: 2,
  total: 2,
  files: 2,
  ucmNodes: 18,
  ucmEdges: 11,
  indexedAtMs: 1_700_000_000_000,
  startedAtMs: 1_699_999_999_000,
  finishedAtMs: 1_700_000_000_000,
  error: null,
  watcherError: null,
  includeExcluded: false,
}

beforeEach(() => {
  vi.clearAllMocks()
  mockOpenProject.mockResolvedValue({
    root: '/repo',
    files: 0,
    ucmNodes: 0,
    ucmEdges: 0,
  })
  mockGetIndexStatus.mockResolvedValue(status)
  mockListActions.mockResolvedValue([])
  mockGetStory.mockResolvedValue(null)
  mockOpenExternal.mockResolvedValue(undefined)
  mockReadSource.mockResolvedValue({ path: 'web/src/App.tsx', content: '' })
  mockStartManual.mockRejectedValue(new Error('not used'))
  mockStopSession.mockResolvedValue(undefined)
})

describe('App index integration', () => {
  it('polls index status, updates the project summary and renders the index trigger', async () => {
    const user = userEvent.setup()
    render(<App />)

    expect(screen.getByText('0.1')).toBeInTheDocument()
    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))

    await waitFor(() => {
      expect(mockOpenProject).toHaveBeenCalledWith('/repo')
    })
    await waitFor(() => {
      expect(mockGetIndexStatus).toHaveBeenCalled()
    })
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByText('2 files')).toBeInTheDocument()
    expect(screen.getByText('18 UCM nodes')).toBeInTheDocument()
    expect(mockGetIndexReport).not.toHaveBeenCalled()
  })
  it('ignores a status from another project and keeps polling', async () => {
    mockGetIndexStatus
      .mockResolvedValueOnce({
        ...status,
        root: '/other',
        files: 99,
        ucmNodes: 99,
        ucmEdges: 99,
      })
      .mockResolvedValue(status)
    const user = userEvent.setup()
    render(<App />)

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))

    await waitFor(
      () => {
        expect(mockGetIndexStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
      },
      { timeout: 2000 },
    )
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByText('2 files')).toBeInTheDocument()
  })

})
