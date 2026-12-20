import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  clearApiHistory,
  getApiHistory,
  getApiTrustedOrigins,
  revokeApiOrigin,
} from '../api'
import type { ApiHistoryEntry, ApiOriginGrant } from '../types'
import { ApiHistoryPanel } from './ApiHistoryPanel'

vi.mock('../api', () => ({
  clearApiHistory: vi.fn(),
  getApiHistory: vi.fn(),
  getApiTrustedOrigins: vi.fn(),
  revokeApiOrigin: vi.fn(),
}))

const mockedHistory = vi.mocked(getApiHistory)
const mockedOrigins = vi.mocked(getApiTrustedOrigins)
const mockedClear = vi.mocked(clearApiHistory)
const mockedRevoke = vi.mocked(revokeApiOrigin)

const entry: ApiHistoryEntry = {
  id: 'history-1',
  title: 'Ping',
  method: 'GET',
  url: 'http://127.0.0.1:8080/hello?token=%5Bredacted%5D',
  status: 200,
  statusText: 'OK',
  success: true,
  durationMs: 12,
  responseBytes: 11,
  error: null,
  timestampMs: 1_760_000_000_000,
}

const origin: ApiOriginGrant = {
  origin: 'http://127.0.0.1:8080',
  classes: ['loopback'],
  approvedAtMs: 1_760_000_000_000,
}

beforeEach(() => {
  vi.clearAllMocks()
  window.confirm = vi.fn(() => true)
  mockedHistory.mockResolvedValue([entry])
  mockedOrigins.mockResolvedValue([origin])
  mockedClear.mockResolvedValue([])
  mockedRevoke.mockResolvedValue([])
})

describe('ApiHistoryPanel', () => {
  it('shows redacted history and trusted origins and can revoke and clear them', async () => {
    const user = userEvent.setup()
    const onError = vi.fn()
    render(<ApiHistoryPanel onError={onError} />)

    expect(await screen.findByText(entry.url)).toBeInTheDocument()
    expect(screen.getByText('200 OK')).toBeInTheDocument()
    expect(screen.getByText(origin.origin)).toBeInTheDocument()
    expect(screen.getByText(/loopback/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: `Revoke trust for ${origin.origin}` }))
    await waitFor(() => expect(mockedRevoke).toHaveBeenCalledWith(origin.origin))
    expect(await screen.findByText(/No API origins are trusted yet/)).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Clear history' }))
    await waitFor(() => expect(mockedClear).toHaveBeenCalled())
    expect(await screen.findByText(/No API requests have been recorded/)).toBeInTheDocument()
    expect(onError).not.toHaveBeenCalledWith(expect.any(String))
  })
})
