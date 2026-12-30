import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { applyFastVoice, getFastVoiceStatus, prepareFastVoice } from '../api'
import type { FastVoiceStatus } from '../types'
import { FastVoiceCard } from './FastVoiceCard'

vi.mock('../api', () => ({
  applyFastVoice: vi.fn(),
  getFastVoiceStatus: vi.fn(),
  openExternal: vi.fn(),
  prepareFastVoice: vi.fn(),
  speakText: vi.fn(),
}))

const missing: FastVoiceStatus = {
  state: 'missing', bytesDownloaded: 0, totalBytes: 153_000_000, error: null, name: 'Piper',
  languages: ['sv', 'en'], license: 'MIT', pageUrl: 'https://github.com/rhasspy/piper',
  builtIn: false, active: false,
}

beforeEach(() => {
  vi.resetAllMocks()
  vi.mocked(getFastVoiceStatus).mockResolvedValue(missing)
})

describe('FastVoiceCard', () => {
  it('downloads the voice and uses it', async () => {
    const applied = vi.fn()
    vi.mocked(prepareFastVoice).mockResolvedValue({ ...missing, state: 'ready' })
    vi.mocked(applyFastVoice).mockResolvedValue({ settings: {} } as never)
    render(<FastVoiceCard onApplied={applied} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Download the fast voice' }))
    await waitFor(() => expect(applied).toHaveBeenCalled())
    expect(applyFastVoice).toHaveBeenCalledWith(true)
  })

  it('says what went wrong and offers nothing it cannot do', async () => {
    vi.mocked(getFastVoiceStatus).mockResolvedValue({ ...missing, state: 'unsupported' })
    const { unmount } = render(<FastVoiceCard />)
    expect(await screen.findByText('Not for this computer')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Download/ })).not.toBeInTheDocument()
    unmount()
    vi.mocked(getFastVoiceStatus).mockResolvedValue({ ...missing, state: 'failed', error: 'no network' })
    render(<FastVoiceCard />)
    expect(await screen.findByRole('alert')).toHaveTextContent('no network')
  })
})
