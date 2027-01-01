import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getStoryExport, rotateStoryExportKey, setStoryExport } from '../api'
import { StoryExportDialog } from './StoryExportDialog'

vi.mock('../api', () => ({
  getStoryExport: vi.fn(),
  setStoryExport: vi.fn(),
  rotateStoryExportKey: vi.fn(),
}))

const getStoryExportMock = vi.mocked(getStoryExport)
const setStoryExportMock = vi.mocked(setStoryExport)
const rotateStoryExportKeyMock = vi.mocked(rotateStoryExportKey)

const off = {
  enabled: false,
  listening: false,
  url: null,
  key: null,
  keyPersisted: false,
  projectRoot: '/work/shop',
  dataDir: '/data',
  config: null,
}

const on = {
  ...off,
  enabled: true,
  listening: true,
  url: 'http://127.0.0.1:9/mcp',
  key: 'project-key',
  keyPersisted: true,
  config: '{"mcpServers":{}}',
}

beforeEach(() => {
  getStoryExportMock.mockReset()
  setStoryExportMock.mockReset()
  rotateStoryExportKeyMock.mockReset()
  getStoryExportMock.mockResolvedValue(off)
})

describe('StoryExportDialog', () => {
  it('starts with access off and does not show a key', async () => {
    render(<StoryExportDialog open onOpenChange={() => {}} />)
    const toggle = await screen.findByLabelText(
      'Allow other agents to read Stories in this project',
    )
    expect(toggle).not.toBeChecked()
    expect(screen.queryByLabelText('Project key')).not.toBeInTheDocument()
    expect(screen.getByText(/Captured request/)).toBeInTheDocument()
  })

  it('shows the key and configuration after access is turned on', async () => {
    const user = userEvent.setup()
    setStoryExportMock.mockResolvedValue(on)
    render(<StoryExportDialog open onOpenChange={() => {}} />)
    const toggle = await screen.findByLabelText(
      'Allow other agents to read Stories in this project',
    )
    await user.click(toggle)
    expect(setStoryExportMock).toHaveBeenCalledWith(true)
    expect(await screen.findByLabelText('Project key')).toHaveValue('project-key')
    expect(screen.getByLabelText('Cursor or Claude Code configuration')).toHaveValue(
      '{"mcpServers":{}}',
    )
  })

  it('replaces the project key', async () => {
    const user = userEvent.setup()
    getStoryExportMock.mockResolvedValue(on)
    rotateStoryExportKeyMock.mockResolvedValue({ ...on, key: 'next-key' })
    render(<StoryExportDialog open onOpenChange={() => {}} />)
    await screen.findByLabelText('Project key')
    await user.click(screen.getByRole('button', { name: 'Replace key' }))
    expect(rotateStoryExportKeyMock).toHaveBeenCalled()
    expect(await screen.findByLabelText('Project key')).toHaveValue('next-key')
  })
})
