import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getProjectConfig, openExternal, runProjectAction } from '../api'
import { ProjectActionsBar } from './ProjectActionsBar'

vi.mock('../api', () => ({
  getProjectConfig: vi.fn(),
  runProjectAction: vi.fn(),
  openExternal: vi.fn().mockResolvedValue(undefined),
}))

const mockConfig = vi.mocked(getProjectConfig)
const mockRun = vi.mocked(runProjectAction)
const mockOpen = vi.mocked(openExternal)

beforeEach(() => {
  vi.clearAllMocks()
  mockConfig.mockResolvedValue({
    path: '/repo/elucid.json',
    exists: true,
    error: null,
    defaultPermissionMode: 'auto_accept_edits',
    actions: [
      {
        id: 'dev',
        name: 'Dev server',
        command: 'npm run dev',
        icon: 'play',
        previewUrl: 'http://localhost:5173',
      },
    ],
  })
  mockRun.mockResolvedValue({
    actionId: 'dev',
    name: 'Dev server',
    success: true,
    exitCode: 0,
    timedOut: false,
    stdout: 'action-ok\n',
    stderr: '',
    stdoutTruncated: false,
    stderrTruncated: false,
    durationMs: 12,
    previewUrl: 'http://localhost:5173',
  })
})

describe('ProjectActionsBar', () => {
  it('lists actions and shows output with a preview link', async () => {
    const user = userEvent.setup()
    render(<ProjectActionsBar projectRoot="/repo" />)
    const button = await screen.findByRole('button', { name: 'Run Dev server' })
    await user.click(button)
    await waitFor(() => expect(mockRun).toHaveBeenCalledWith('dev'))
    const result = await screen.findByRole('status', {
      name: 'Result of Dev server',
    })
    expect(result).toHaveTextContent('action-ok')
    expect(result).toHaveTextContent('Exit 0')
    await user.click(screen.getByRole('button', { name: 'Open preview' }))
    await waitFor(() =>
      expect(mockOpen).toHaveBeenCalledWith('http://localhost:5173'),
    )
  })

  it('shows a config error from elucid.json', async () => {
    mockConfig.mockResolvedValue({
      path: '/repo/elucid.json',
      exists: true,
      error: 'invalid elucid.json: expected value',
      actions: [],
      defaultPermissionMode: null,
    })
    render(<ProjectActionsBar projectRoot="/repo" />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'invalid elucid.json',
    )
  })

  it('renders nothing when the project has no config', async () => {
    mockConfig.mockResolvedValue({
      path: '/repo/elucid.json',
      exists: false,
      error: null,
      actions: [],
      defaultPermissionMode: null,
    })
    const { container } = render(<ProjectActionsBar projectRoot="/repo" />)
    await waitFor(() => expect(mockConfig).toHaveBeenCalled())
    expect(container).toBeEmptyDOMElement()
  })
})
