import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getLanguageServers,
  setLanguageServer,
  startEditorLsp,
  setEditorLspTrust,
} from '../api'
import type { LanguageServerStatus } from '../types'
import { LanguageServersPanel } from './LanguageServersPanel'

vi.mock('../api', () => ({
  getLanguageServers: vi.fn(),
  setLanguageServer: vi.fn(),
  startEditorLsp: vi.fn(),
  setEditorLspTrust: vi.fn(),
  stopEditorLsp: vi.fn(),
  subscribeEditorLsp: vi.fn().mockResolvedValue(undefined),
}))

const mockGetLanguageServers = vi.mocked(getLanguageServers)
const mockSetLanguageServer = vi.mocked(setLanguageServer)
const mockStartEditorLsp = vi.mocked(startEditorLsp)
const mockSetEditorLspTrust = vi.mocked(setEditorLspTrust)

const capabilities = {
  structure: true,
  symbols: true,
  references: true,
  calls: true,
  types: true,
  docs: true,
}

function server(overrides: Partial<LanguageServerStatus> = {}): LanguageServerStatus {
  return {
    id: 'typescript',
    name: 'TypeScript language server',
    languages: ['typescript', 'tsx', 'javascript'],
    enabled: true,
    defaultCommand: 'typescript-language-server --stdio',
    configuredCommand: null,
    effectiveCommand: 'typescript-language-server --stdio',
    executable: '/usr/local/bin/typescript-language-server',
    state: 'ready',
    reason: null,
    capabilities,
    ...overrides,
  }
}

function deferred<T>() {
  let resolve: (value: T) => void = () => {}
  const promise = new Promise<T>((next) => {
    resolve = next
  })
  return { promise, resolve }
}

const sectionName = 'Language servers'

beforeEach(() => {
  vi.clearAllMocks()
  mockGetLanguageServers.mockResolvedValue([])
  mockSetLanguageServer.mockResolvedValue([])
  mockStartEditorLsp.mockResolvedValue(undefined)
  mockSetEditorLspTrust.mockResolvedValue(undefined)
})

describe('LanguageServersPanel', () => {
  it('renders detection, disabled, missing and ready states with their details', async () => {
    mockGetLanguageServers.mockResolvedValue([
      server({
        id: 'typescript',
        name: 'TypeScript language server',
        configuredCommand: 'custom-lsp --stdio',
        effectiveCommand: 'custom-lsp --stdio',
        executable: '/opt/custom-lsp',
        state: 'ready',
      }),
      server({
        id: 'python',
        name: 'Python language server',
        languages: ['python'],
        enabled: false,
        defaultCommand: 'pyright-langserver --stdio',
        effectiveCommand: 'pyright-langserver --stdio',
        executable: null,
        state: 'disabled',
        reason: 'language server command not found',
        capabilities: null,
      }),
      server({
        id: 'rust',
        name: 'Rust language server',
        languages: ['rust'],
        defaultCommand: 'rust-analyzer',
        effectiveCommand: 'rust-analyzer',
        executable: null,
        state: 'missing',
        reason: 'language server command not found: rust-analyzer',
        capabilities: null,
      }),
      server({
        id: 'go',
        name: 'Go language server',
        languages: ['go'],
        defaultCommand: 'gopls',
        effectiveCommand: 'gopls',
        executable: '/usr/bin/gopls',
        state: 'idle',
        capabilities: null,
      }),
    ])
    render(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    const typescript = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    expect(within(typescript).getByText('Ready')).toBeInTheDocument()
    expect(
      within(typescript).getByRole('checkbox', {
        name: 'Enable TypeScript language server',
      }),
    ).toBeChecked()
    expect(
      within(typescript).getByLabelText('Command for TypeScript language server'),
    ).toHaveValue('custom-lsp --stdio')
    expect(within(typescript).getByText('/opt/custom-lsp')).toBeInTheDocument()

    const python = within(section).getByRole('group', {
      name: 'Python language server settings',
    })
    expect(within(python).getByText('Disabled')).toBeInTheDocument()
    expect(
      within(python).getByRole('checkbox', {
        name: 'Enable Python language server',
      }),
    ).not.toBeChecked()
    expect(
      within(python).getByLabelText('Command for Python language server'),
    ).toHaveValue('')
    expect(
      within(python).getByLabelText('Command for Python language server'),
    ).toHaveAttribute('placeholder', 'pyright-langserver --stdio')
    expect(within(python).getByText('language server command not found')).toBeInTheDocument()

    const rust = within(section).getByRole('group', {
      name: 'Rust language server settings',
    })
    expect(within(rust).getByText('Missing')).toBeInTheDocument()
    expect(
      within(rust).getByText('language server command not found: rust-analyzer'),
    ).toBeInTheDocument()
    expect(within(rust).getByText('Not detected')).toBeInTheDocument()

    const go = within(section).getByRole('group', {
      name: 'Go language server settings',
    })
    expect(within(go).getByText('Idle')).toBeInTheDocument()
    expect(within(go).getByText('/usr/bin/gopls')).toBeInTheDocument()
    expect(mockGetLanguageServers).toHaveBeenCalledTimes(1)
  })

  it('applies the checkbox and custom command, then sends null when the command is cleared', async () => {
    const initial = server({
      enabled: false,
      state: 'disabled',
      executable: null,
      reason: null,
      capabilities: null,
    })
    const enabledWithCommand = server({
      enabled: true,
      state: 'idle',
      configuredCommand: 'custom-lsp --stdio',
      effectiveCommand: 'custom-lsp --stdio',
      executable: '/opt/custom-lsp',
      capabilities: null,
    })
    const enabledWithDefault = server({
      enabled: true,
      state: 'idle',
      configuredCommand: null,
      effectiveCommand: 'typescript-language-server --stdio',
      capabilities: null,
    })
    mockGetLanguageServers
      .mockResolvedValueOnce([initial])
      .mockResolvedValueOnce([enabledWithCommand])
      .mockResolvedValueOnce([enabledWithDefault])
    mockSetLanguageServer
      .mockResolvedValueOnce([enabledWithCommand])
      .mockResolvedValueOnce([enabledWithDefault])
    const user = userEvent.setup()
    render(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    const row = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    await user.click(
      within(row).getByRole('checkbox', {
        name: 'Enable TypeScript language server',
      }),
    )
    await user.type(
      within(row).getByLabelText('Command for TypeScript language server'),
      'custom-lsp --stdio',
    )
    await user.click(
      within(row).getByRole('button', {
        name: 'Apply TypeScript language server',
      }),
    )
    await waitFor(() => {
      expect(mockSetLanguageServer).toHaveBeenCalledWith({
        id: 'typescript',
        enabled: true,
        command: 'custom-lsp --stdio',
      })
    })
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(2))
    const updatedRow = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    const updatedInput = within(updatedRow).getByLabelText(
      'Command for TypeScript language server',
    )
    await waitFor(() => expect(updatedInput).toHaveValue('custom-lsp --stdio'))
    await user.clear(updatedInput)
    await user.click(
      within(updatedRow).getByRole('button', {
        name: 'Apply TypeScript language server',
      }),
    )
    await waitFor(() => {
      expect(mockSetLanguageServer).toHaveBeenLastCalledWith({
        id: 'typescript',
        enabled: true,
        command: null,
      })
    })
  })

  it('keeps an explicit apply error when a later index refresh succeeds', async () => {
    const initial = server({
      enabled: false,
      state: 'disabled',
      configuredCommand: null,
      executable: null,
      capabilities: null,
    })
    mockGetLanguageServers
      .mockResolvedValueOnce([initial])
      .mockResolvedValueOnce([server({ state: 'ready' })])
    mockSetLanguageServer.mockRejectedValueOnce('permission denied')
    const { rerender } = render(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    const row = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    const user = userEvent.setup()
    await user.click(
      within(row).getByRole('button', {
        name: 'Apply TypeScript language server',
      }),
    )
    await waitFor(() => expect(mockSetLanguageServer).toHaveBeenCalledTimes(1))
    expect(await within(section).findByRole('alert')).toHaveTextContent('permission denied')

    rerender(<LanguageServersPanel active revision="index-2" />)
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(2))
    expect(await within(section).findByText('Ready')).toBeInTheDocument()
    expect(within(section).getByRole('alert')).toHaveTextContent('permission denied')
  })

  it('shows a load error and retries it', async () => {
    mockGetLanguageServers
      .mockRejectedValueOnce('status offline')
      .mockResolvedValueOnce([server({ state: 'ready' })])
    const user = userEvent.setup()
    render(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    expect(await within(section).findByRole('alert')).toHaveTextContent('status offline')
    await user.click(
      within(section).getByRole('button', { name: 'Retry language servers' }),
    )
    expect(await within(section).findByText('Ready')).toBeInTheDocument()
    expect(mockGetLanguageServers).toHaveBeenCalledTimes(2)
  })

  it('refreshes on revision changes and ignores a stale response', async () => {
    const first = deferred<LanguageServerStatus[]>()
    mockGetLanguageServers
      .mockImplementationOnce(() => first.promise)
      .mockResolvedValueOnce([server({ state: 'ready' })])
    const { rerender } = render(<LanguageServersPanel active revision="index-1" />)
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(1))
    rerender(<LanguageServersPanel active revision="index-2" />)
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(2))
    const section = await screen.findByRole('region', { name: sectionName })
    expect(await within(section).findByText('Ready')).toBeInTheDocument()
    first.resolve([server({ state: 'disabled', enabled: false, capabilities: null })])
    await Promise.resolve()
    expect(within(section).queryByText('Disabled')).toBeNull()
    expect(within(section).getByText('Ready')).toBeInTheDocument()
  })

  it('fetches only when the panel is active and exposes keyboard-operable names', async () => {
    const initial = server({
      enabled: false,
      state: 'disabled',
      configuredCommand: null,
      effectiveCommand: 'typescript-language-server --stdio',
      executable: null,
      capabilities: null,
    })
    const enabledWithCommand = server({
      enabled: true,
      state: 'idle',
      configuredCommand: 'custom-lsp --stdio',
      effectiveCommand: 'custom-lsp --stdio',
      executable: '/opt/custom-lsp',
      capabilities: null,
    })
    mockGetLanguageServers
      .mockResolvedValueOnce([initial])
      .mockResolvedValueOnce([enabledWithCommand])
    mockSetLanguageServer.mockResolvedValueOnce([enabledWithCommand])
    const user = userEvent.setup()
    const { rerender } = render(<LanguageServersPanel active={false} revision="index-1" />)
    expect(mockGetLanguageServers).not.toHaveBeenCalled()
    rerender(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    const row = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    const checkbox = within(row).getByRole('checkbox', {
      name: 'Enable TypeScript language server',
    })
    const input = within(row).getByLabelText(
      'Command for TypeScript language server',
    )
    expect(
      within(row).getByRole('button', {
        name: 'Apply TypeScript language server',
      }),
    ).toBeInTheDocument()
    checkbox.focus()
    await user.keyboard(' ')
    input.focus()
    await user.type(input, 'custom-lsp --stdio')
    await user.keyboard('{Enter}')
    await waitFor(() => {
      expect(mockSetLanguageServer).toHaveBeenCalledWith({
        id: 'typescript',
        enabled: true,
        command: 'custom-lsp --stdio',
      })
    })
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(2))
  })

  it('keeps focus on the Apply control across a successful update', async () => {
    const initial = server({
      enabled: false,
      state: 'disabled',
      configuredCommand: null,
      executable: null,
      capabilities: null,
    })
    const enabled = server({
      enabled: true,
      state: 'idle',
      configuredCommand: null,
      capabilities: null,
    })
    mockGetLanguageServers
      .mockResolvedValueOnce([initial])
      .mockResolvedValueOnce([enabled])
    mockSetLanguageServer.mockResolvedValueOnce([enabled])
    const user = userEvent.setup()
    render(<LanguageServersPanel active revision="index-1" />)
    const section = await screen.findByRole('region', { name: sectionName })
    const row = await within(section).findByRole('group', {
      name: 'TypeScript language server settings',
    })
    const apply = within(row).getByRole('button', {
      name: 'Apply TypeScript language server',
    })
    apply.focus()
    await user.click(apply)
    await waitFor(() => expect(mockSetLanguageServer).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(mockGetLanguageServers).toHaveBeenCalledTimes(2))
    expect(document.activeElement).toBe(apply)
  })

  it('asks for project trust before starting and focuses Not now', async () => {
    mockGetLanguageServers.mockResolvedValue([server()])
    mockStartEditorLsp.mockRejectedValueOnce('approval required for language server typescript')
    render(
      <LanguageServersPanel
        active
        revision="index-1"
        projectRoot="/repo"
      />,
    )
    const start = await screen.findByRole('button', {
      name: 'Start editor for TypeScript language server',
    })
    await userEvent.click(start)
    const dialog = await screen.findByRole('dialog')
    expect(dialog).toHaveTextContent('/repo')
    expect(screen.getByRole('button', { name: 'Not now' })).toHaveFocus()
    await userEvent.click(
      screen.getByRole('button', { name: 'Allow in this project' }),
    )
    await waitFor(() =>
      expect(mockSetEditorLspTrust).toHaveBeenCalledWith(
        'typescript',
        'granted',
      ),
    )
  })
})
