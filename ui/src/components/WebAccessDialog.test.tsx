import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getWebStatus, setWebSettings } from '../api'
import type { WebStatus } from '../types'
import { WebAccessDialog } from './WebAccessDialog'

const openDialog = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: openDialog,
}))

vi.mock('../api', () => ({
  getWebStatus: vi.fn(),
  setWebSettings: vi.fn(),
}))

const mockGetWebStatus = vi.mocked(getWebStatus)
const mockSetWebSettings = vi.mocked(setWebSettings)

const readyStatus: WebStatus = {
  enabled: false,
  searchEnabled: false,
  obscuraPath: null,
  resolvedPath: '/usr/bin/obscura',
  version: 'obscura 0.2.9',
  available: true,
  error: null,
  searchProvider: 'Keenable via Obscura MCP',
}

beforeEach(() => {
  vi.clearAllMocks()
  openDialog.mockResolvedValue(null)
  mockGetWebStatus.mockResolvedValue(readyStatus)
})

describe('WebAccessDialog', () => {
  it('loads the current status and saves enabled search and a trimmed binary path', async () => {
    const user = userEvent.setup()
    const onStatusChange = vi.fn()
    const saved = {
      ...readyStatus,
      enabled: true,
      searchEnabled: true,
      obscuraPath: '/opt/obscura',
    }
    mockSetWebSettings.mockResolvedValue(saved)
    render(
      <WebAccessDialog
        open
        onOpenChange={() => undefined}
        onStatusChange={onStatusChange}
      />,
    )

    const dialog = await screen.findByRole('dialog', {
      name: 'Agent web access',
    })
    await waitFor(() =>
      expect(within(dialog).getByText(/Obscura ready/)).toBeInTheDocument(),
    )
    const allow = within(dialog).getByRole('checkbox', {
      name: /Allow agent web access/,
    })
    const search = within(dialog).getByRole('checkbox', {
      name: /Allow web search/,
    })
    expect(allow).not.toBeChecked()
    expect(search).toBeDisabled()
    expect(within(dialog).getByText('/usr/bin/obscura')).toBeInTheDocument()

    await user.click(allow)
    expect(search).toBeEnabled()
    await user.click(search)
    await user.type(
      within(dialog).getByLabelText('Obscura binary'),
      '  /opt/obscura  ',
    )
    await user.click(within(dialog).getByRole('button', { name: 'Save' }))

    await waitFor(() =>
      expect(mockSetWebSettings).toHaveBeenCalledWith({
        enabled: true,
        searchEnabled: true,
        obscuraPath: '/opt/obscura',
      }),
    )
    expect(onStatusChange).toHaveBeenCalledWith(saved)
    expect(
      await within(dialog).findByText('Web access settings saved.'),
    ).toBeInTheDocument()
    expect(
      within(dialog).getByRole('button', { name: 'Close agent web access' }),
    ).toBeInTheDocument()
  })

  it('chooses a binary with the native file dialog and clears search when web is disabled', async () => {
    const user = userEvent.setup()
    openDialog.mockResolvedValue('/home/elam/.local/bin/obscura')
    render(<WebAccessDialog open onOpenChange={() => undefined} />)

    const dialog = await screen.findByRole('dialog', {
      name: 'Agent web access',
    })
    await waitFor(() =>
      expect(within(dialog).getByText(/Obscura ready/)).toBeInTheDocument(),
    )
    const allow = within(dialog).getByRole('checkbox', {
      name: /Allow agent web access/,
    })
    const search = within(dialog).getByRole('checkbox', {
      name: /Allow web search/,
    })
    await user.click(allow)
    await user.click(search)
    expect(search).toBeChecked()
    await user.click(allow)
    expect(search).toBeDisabled()
    expect(search).not.toBeChecked()

    await user.click(
      within(dialog).getByRole('button', { name: /Choose…/ }),
    )
    await waitFor(() =>
      expect(openDialog).toHaveBeenCalledWith({
        multiple: false,
        directory: false,
        title: 'Choose the Obscura binary',
      }),
    )
    await waitFor(() =>
      expect(
        within(dialog).getByLabelText('Obscura binary'),
      ).toHaveValue('/home/elam/.local/bin/obscura'),
    )
  })

  it('explains when no binary is available', async () => {
    mockGetWebStatus.mockResolvedValue({
      ...readyStatus,
      available: false,
      version: null,
      resolvedPath: null,
      error: 'Obscura was not found.',
    })
    render(<WebAccessDialog open onOpenChange={() => undefined} />)
    const dialog = await screen.findByRole('dialog', {
      name: 'Agent web access',
    })
    expect(await within(dialog).findByText(/Obscura was not found/)).toBeInTheDocument()
  })
})
