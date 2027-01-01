import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveMcpServer,
  getMcpServers,
  saveMcpServer,
  setMcpServerEnabled,
  testMcpServer,
} from '../api'
import type { McpServerView, McpTestResult } from '../types'
import { McpServersDialog } from './McpServersDialog'

vi.mock('../api', () => ({
  approveMcpServer: vi.fn(),
  getMcpServers: vi.fn(),
  removeMcpServer: vi.fn(),
  saveMcpServer: vi.fn(),
  setMcpServerEnabled: vi.fn(),
  testMcpServer: vi.fn(),
}))

const mockGet = vi.mocked(getMcpServers)
const mockSave = vi.mocked(saveMcpServer)
const mockTest = vi.mocked(testMcpServer)
const mockApprove = vi.mocked(approveMcpServer)
const mockEnable = vi.mocked(setMcpServerEnabled)

const saved: McpServerView = {
  id: 'srv1',
  name: 'Docs',
  enabled: false,
  transport: { type: 'http', url: 'https://learn.microsoft.com/api/mcp' },
  secrets: [],
  approved: false,
  needsReview: false,
  tools: [],
}

const tested: McpTestResult = {
  ok: true,
  error: null,
  tools: [
    {
      name: 'microsoft_docs_search',
      description: 'Search Microsoft documentation.',
      parameters: '{"type":"object"}',
      digest: 'abc',
    },
  ],
  skipped: [],
  changes: null,
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGet.mockResolvedValue([])
})

describe('McpServersDialog', () => {
  it('starts with no servers and adds a remote server', async () => {
    const user = userEvent.setup()
    mockSave.mockResolvedValue(saved)
    render(<McpServersDialog open onOpenChange={() => undefined} />)

    const dialog = await screen.findByRole('dialog', { name: 'Agent MCP servers' })
    expect(await within(dialog).findByText('No MCP servers are configured.')).toBeInTheDocument()

    await user.type(within(dialog).getByLabelText('Name'), 'Docs')
    await user.click(within(dialog).getByRole('radio', { name: 'Remote URL' }))
    await user.type(
      within(dialog).getByLabelText('Server URL'),
      'https://learn.microsoft.com/api/mcp',
    )
    await user.click(within(dialog).getByRole('button', { name: 'Add server' }))

    await waitFor(() =>
      expect(mockSave).toHaveBeenCalledWith({
        name: 'Docs',
        transport: { type: 'http', url: 'https://learn.microsoft.com/api/mcp' },
        secrets: [],
      }),
    )
    expect(await within(dialog).findByText('Docs')).toBeInTheDocument()
  })

  it('shows the full tool description after a test and approves the server', async () => {
    const user = userEvent.setup()
    mockGet.mockResolvedValue([saved])
    mockTest.mockResolvedValue(tested)
    mockApprove.mockResolvedValue({ ...saved, approved: true, tools: tested.tools })
    mockEnable.mockResolvedValue({
      ...saved,
      approved: true,
      enabled: true,
      tools: tested.tools,
    })
    render(<McpServersDialog open onOpenChange={() => undefined} />)

    const dialog = await screen.findByRole('dialog', { name: 'Agent MCP servers' })
    expect(await within(dialog).findByText('Needs review')).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: 'Test' }))
    expect(
      await within(dialog).findByText('Search Microsoft documentation.'),
    ).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: 'Approve' }))
    await waitFor(() => expect(mockApprove).toHaveBeenCalledWith('srv1'))
    await user.click(within(dialog).getByRole('button', { name: 'Turn on' }))
    await waitFor(() => expect(mockEnable).toHaveBeenCalledWith('srv1', true))
  })
})
