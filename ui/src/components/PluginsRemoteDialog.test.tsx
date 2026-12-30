import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { open as openFileDialog } from '@tauri-apps/plugin-dialog'
import { pluginAdminApi, tauriPluginApi } from '../plugins/api'
import { tauriRemoteApi } from '../remote/api'
import { PluginsRemoteDialog } from './PluginsRemoteDialog'
import type { PluginRegistration } from '../plugins/types'

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn() }))

vi.mock('../plugins/api', () => ({
  tauriPluginApi: {
    list: vi.fn(),
    can: vi.fn(),
    execute: vi.fn(),
  },
  pluginAdminApi: {
    registerFromPath: vi.fn(),
    trust: vi.fn(),
    enable: vi.fn(),
    disable: vi.fn(),
    revoke: vi.fn(),
  },
}))

vi.mock('../remote/api', () => ({
  tauriRemoteApi: {
    pinHost: vi.fn(),
    revokeHost: vi.fn(),
    status: vi.fn(),
    connect: vi.fn(),
    list: vi.fn(),
  },
}))

const mockList = vi.mocked(tauriPluginApi.list)
const mockExecute = vi.mocked(tauriPluginApi.execute)
const mockAdmin = vi.mocked(pluginAdminApi)
const mockRemote = vi.mocked(tauriRemoteApi)
const mockOpenDialog = vi.mocked(openFileDialog)

function disabledPlugin(
  overrides: Partial<PluginRegistration> = {},
): PluginRegistration {
  return {
    manifest: {
      schemaVersion: 1,
      id: 'example.hello',
      version: '1.0.0',
      entry: 'src/main.js',
      capabilities: ['commands', 'customViews'],
      commands: [
        { id: 'hello', title: 'Hello from plugin', program: '/bin/sh', args: ['-c', 'true'] },
      ],
    },
    state: 'disabled',
    granted: [],
    root: '/plugins/example',
    ...overrides,
  }
}

function setup(plugins: PluginRegistration[] = [disabledPlugin()]) {
  const onCatalogChanged = vi.fn()
  mockList.mockResolvedValue(plugins)
  mockRemote.list.mockResolvedValue([
    { host: 'build.example.test', paired: true },
  ])
  render(
    <PluginsRemoteDialog
      open
      onOpenChange={vi.fn()}
      onCatalogChanged={onCatalogChanged}
    />,
  )
  return { onCatalogChanged }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockAdmin.registerFromPath.mockResolvedValue(undefined)
  mockAdmin.trust.mockResolvedValue(undefined)
  mockAdmin.enable.mockResolvedValue(undefined)
  mockAdmin.disable.mockResolvedValue(undefined)
  mockAdmin.revoke.mockResolvedValue(undefined)
  mockRemote.pinHost.mockResolvedValue(undefined)
  mockRemote.revokeHost.mockResolvedValue(undefined)
  mockRemote.status.mockResolvedValue(true)
  mockRemote.connect.mockResolvedValue(undefined)
  mockExecute.mockResolvedValue({
    exitCode: 0,
    stdout: 'hello-from-plugin',
    stderr: '',
  })
})

describe('PluginsRemoteDialog', () => {
  it('trusts with the selected capabilities, then enables, disables and revokes', async () => {
    const user = userEvent.setup()
    const onCatalogChanged = vi.fn()
    mockRemote.list.mockResolvedValue([])
    mockList
      .mockResolvedValueOnce([disabledPlugin()])
      .mockResolvedValueOnce([
        disabledPlugin({ state: 'trusted', granted: ['commands'] }),
      ])
      .mockResolvedValueOnce([
        disabledPlugin({ state: 'enabled', granted: ['commands'] }),
      ])
      .mockResolvedValueOnce([
        disabledPlugin({ state: 'trusted', granted: ['commands'] }),
      ])
      .mockResolvedValueOnce([disabledPlugin()])
    render(
      <PluginsRemoteDialog
        open
        onOpenChange={vi.fn()}
        onCatalogChanged={onCatalogChanged}
      />,
    )
    const card = await screen.findByRole('article', {
      name: 'Plugin example.hello',
    })
    expect(within(card).getByText('Not trusted')).toBeInTheDocument()
    expect(
      within(card).getByRole('checkbox', { name: 'Commands' }),
    ).toBeChecked()
    expect(
      within(card).getByRole('checkbox', { name: 'Custom views' }),
    ).toBeChecked()

    await user.click(within(card).getByRole('checkbox', { name: 'Custom views' }))
    await user.click(within(card).getByRole('button', { name: 'Trust selected' }))
    await waitFor(() =>
      expect(mockAdmin.trust).toHaveBeenCalledWith('example.hello', ['commands']),
    )
    expect(onCatalogChanged).toHaveBeenCalled()

    await user.click(await within(card).findByRole('button', { name: 'Enable' }))
    await waitFor(() => expect(mockAdmin.enable).toHaveBeenCalledWith('example.hello'))

    await user.click(
      await within(card).findByRole('button', { name: 'Disable' }),
    )
    await waitFor(() => expect(mockAdmin.disable).toHaveBeenCalledWith('example.hello'))

    await user.click(await within(card).findByRole('button', { name: 'Revoke' }))
    await waitFor(() => expect(mockAdmin.revoke).toHaveBeenCalledWith('example.hello'))
  })

  it('runs an enabled plugin command and shows its output', async () => {
    const user = userEvent.setup()
    setup([disabledPlugin({ state: 'enabled', granted: ['commands'] })])
    const card = await screen.findByRole('article', { name: 'Plugin example.hello' })
    await user.click(within(card).getByRole('button', { name: 'Run' }))
    await waitFor(() =>
      expect(mockExecute).toHaveBeenCalledWith('example.hello', 'hello', {}),
    )
    expect(await within(card).findByText('hello-from-plugin')).toBeInTheDocument()
    expect(within(card).getByText('exit 0')).toBeInTheDocument()
  })

  it('adds a plugin from a plugin.json file picker', async () => {
    const user = userEvent.setup()
    mockOpenDialog.mockResolvedValue('/plugins/example/plugin.json')
    setup()
    await user.click(await screen.findByRole('button', { name: /Add plugin\.json/ }))
    await waitFor(() =>
      expect(mockAdmin.registerFromPath).toHaveBeenCalledWith(
        '/plugins/example/plugin.json',
      ),
    )
  })

  it('pins, checks, connects and revokes remote hosts', async () => {
    const user = userEvent.setup()
    setup()
    const list = await screen.findByRole('list', { name: 'Pinned remote hosts' })
    expect(within(list).getByText('build.example.test')).toBeInTheDocument()
    expect(within(list).getByText('Paired')).toBeInTheDocument()
    await user.click(within(list).getByRole('button', { name: 'Check' }))
    await waitFor(() =>
      expect(mockRemote.status).toHaveBeenCalledWith('build.example.test'),
    )
    await user.click(within(list).getByRole('button', { name: 'Connect' }))
    await waitFor(() =>
      expect(mockRemote.connect).toHaveBeenCalledWith('build.example.test'),
    )
    await user.click(within(list).getByRole('button', { name: 'Revoke' }))
    await waitFor(() =>
      expect(mockRemote.revokeHost).toHaveBeenCalledWith('build.example.test'),
    )

    const form = screen.getByRole('form', { name: 'Pin remote host key' })
    await user.type(within(form).getByLabelText('Host'), 'new.example.test')
    await user.clear(within(form).getByLabelText('Algorithm'))
    await user.type(within(form).getByLabelText('Algorithm'), 'ssh-ed25519')
    await user.type(within(form).getByLabelText('Host key'), 'AAAAC3Nza')
    await user.click(within(form).getByRole('button', { name: 'Pin host key' }))
    await waitFor(() =>
      expect(mockRemote.pinHost).toHaveBeenCalledWith(
        'new.example.test',
        'ssh-ed25519',
        'AAAAC3Nza',
      ),
    )
  })

  it('shows a daemon error with the catalog unavailable', async () => {
    mockList.mockRejectedValue(new Error('session daemon is not configured'))
    mockRemote.list.mockRejectedValue(new Error('session daemon is not configured'))
    render(<PluginsRemoteDialog open onOpenChange={vi.fn()} />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'session daemon is not configured',
    )
  })
})
