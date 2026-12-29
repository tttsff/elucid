import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  applyTinyAsrForVoice,
  getTinyAsrStatus,
  openExternal,
  prepareTinyAsrModel,
} from '../api'
import { TinyAsrModelCard } from './TinyAsrModelCard'
import type { TinyAsrStatus, VoiceStatus } from '../types'

vi.mock('../api', () => ({
  getTinyAsrStatus: vi.fn(),
  prepareTinyAsrModel: vi.fn(),
  applyTinyAsrForVoice: vi.fn(),
  openExternal: vi.fn().mockResolvedValue(undefined),
}))

const missing: TinyAsrStatus = {
  state: 'missing',
  bytesDownloaded: 0,
  totalBytes: 78_000_000,
  error: null,
  directory: '/data/models/tinyasr',
  modelId: 'tinyasr',
  name: 'TinyASR',
  license: 'Apache-2.0',
  source: 'TelegramMessenger/TinyASR · INT4 Zipformer speech-to-text',
  version: 'TelegramMessenger/TinyASR@0b8ad96c',
  pageUrl: 'https://huggingface.co/TelegramMessenger/TinyASR',
  installedPacks: [],
  packs: [
    { id: 'nl-sv-no-da-is-af', languages: ['nl', 'sv', 'no', 'da', 'is', 'af'], bytes: 38_278_216, installed: false, default: true },
    { id: 'en-ru-uk', languages: ['en', 'ru', 'uk'], bytes: 33_400_935, installed: false, default: true },
    { id: 'fr-de', languages: ['fr', 'de'], bytes: 32_270_000, installed: false, default: false },
  ],
  active: false,
}

const ready: TinyAsrStatus = {
  ...missing,
  state: 'ready',
  bytesDownloaded: 78_000_000,
  installedPacks: ['nl-sv-no-da-is-af', 'en-ru-uk'],
  packs: missing.packs.map((pack) => ({ ...pack, installed: pack.default })),
}

const voiceStatus = {
  settings: {},
  sttConfigured: true,
  sttLocal: true,
} as unknown as VoiceStatus

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(getTinyAsrStatus).mockResolvedValue(missing)
  vi.mocked(openExternal).mockResolvedValue(undefined)
})

describe('TinyAsrModelCard', () => {
  it('downloads the default language packs and enables local speech input', async () => {
    vi.mocked(prepareTinyAsrModel).mockResolvedValue(ready)
    vi.mocked(applyTinyAsrForVoice).mockResolvedValue(voiceStatus)
    const onApplied = vi.fn()
    render(<TinyAsrModelCard onApplied={onApplied} />)

    expect(await screen.findByText('Not downloaded')).toBeInTheDocument()
    const use = screen.getByRole('button', { name: /Use TinyASR for speech input/i })
    expect(use).toBeDisabled()

    fireEvent.click(screen.getByRole('button', { name: /Download TinyASR/i }))
    await waitFor(() => expect(prepareTinyAsrModel).toHaveBeenCalledWith())
    expect(await screen.findByText('Ready')).toBeInTheDocument()

    const readyUse = screen.getByRole('button', { name: /Use TinyASR for speech input/i })
    expect(readyUse).toBeEnabled()
    fireEvent.click(readyUse)
    await waitFor(() => expect(applyTinyAsrForVoice).toHaveBeenCalledTimes(1))
    expect(onApplied).toHaveBeenCalledWith(voiceStatus)
  })

  it('downloads an extra language pack and opens the model page', async () => {
    vi.mocked(getTinyAsrStatus).mockResolvedValue(ready)
    vi.mocked(prepareTinyAsrModel).mockResolvedValue({
      ...ready,
      installedPacks: [...ready.installedPacks, 'fr-de'],
      packs: ready.packs.map((pack) => (pack.id === 'fr-de' ? { ...pack, installed: true } : pack)),
    })
    render(<TinyAsrModelCard />)

    await screen.findByText('Ready')
    fireEvent.change(screen.getByLabelText('Language packs'), { target: { value: 'fr-de' } })
    fireEvent.click(screen.getByRole('button', { name: /Add pack/i }))
    await waitFor(() => expect(prepareTinyAsrModel).toHaveBeenCalledWith('fr-de'))

    fireEvent.click(screen.getByRole('button', { name: /Model page/i }))
    await waitFor(() =>
      expect(openExternal).toHaveBeenCalledWith('https://huggingface.co/TelegramMessenger/TinyASR'),
    )
  })
})
