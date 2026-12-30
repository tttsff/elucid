import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  applyOmniForVoice,
  applyTinyAsrForVoice,
  getAiProviders,
  getOmniModelStatus,
  getOmniRuntimeStatus,
  getSearchStatus,
  getTinyAsrStatus,
  prepareSearchModel,
  saveAiProvider,
  setAiKey,
  startOmniRuntime,
} from '../api'
import { ModelsDialog } from './ModelsDialog'
import type { SearchStatus, TinyAsrStatus, VoiceStatus } from '../types'

vi.mock('../api', () => ({
  getAiProviders: vi.fn(),
  saveAiProvider: vi.fn(),
  deleteAiProvider: vi.fn(),
  setDefaultAiProvider: vi.fn(),
  setAiKey: vi.fn(),
  clearAiKey: vi.fn(),
  testAiProvider: vi.fn(),
  getSearchStatus: vi.fn(),
  prepareSearchModel: vi.fn(),
  getOmniModelStatus: vi.fn(),
  prepareOmniModel: vi.fn(),
  applyOmniModelDirectory: vi.fn(),
  getOmniRuntimeSettings: vi.fn().mockResolvedValue({
    binaryPath: '', bridgePort: 8088, omniPort: 19095, threads: 8, contextSize: 65536, gpuLayers: 99,
  }),
  setOmniRuntimeSettings: vi.fn(),
  getOmniRuntimeStatus: vi.fn(),
  startOmniRuntime: vi.fn(),
  stopOmniRuntime: vi.fn(),
  applyOmniForVoice: vi.fn(),
  getTinyAsrStatus: vi.fn(),
  prepareTinyAsrModel: vi.fn(),
  getFastVoiceStatus: vi.fn().mockResolvedValue({
    state: 'missing', bytesDownloaded: 0, totalBytes: 153_000_000, error: null, name: 'Piper',
    languages: ['sv', 'en'], license: 'MIT', pageUrl: '', builtIn: false, active: false,
  }),
  prepareFastVoice: vi.fn().mockResolvedValue({ state: 'ready' }),
  applyFastVoice: vi.fn().mockResolvedValue({ settings: {} }),
  speakText: vi.fn(),
  applyTinyAsrForVoice: vi.fn(),
  openExternal: vi.fn().mockResolvedValue(undefined),
}))

const searchStatus = {
  projectRoot: null,
  indexed: false,
  indexing: false,
  revision: null,
  chunks: 0,
  embeddedChunks: 0,
  model: {
    state: 'missing',
    bytesDownloaded: 0,
    totalBytes: 314_220_000,
    error: null,
    directory: null,
    model: {
      id: 'embeddinggemma-2',
      version: 'onnx-community/embeddinggemma-2-ONNX@daa72c51',
      dimension: 768,
      promptVersion: 'v1',
      maxTokens: 2048,
      source: 'onnx-community/embeddinggemma-2-ONNX',
      license: 'Gemma Terms of Use',
    },
  },
  modelLoaded: false,
  embedding: { running: false, pending: false, error: null, embedded: 0, total: 0 },
  message: null,
} as unknown as SearchStatus

const readyOmni = {
  state: 'ready' as const,
  bytesDownloaded: 24_663_248_616,
  totalBytes: 24_663_248_616,
  error: null,
  directory: '/data/models/minicpm-o-5-5',
  modelId: 'minicpm-o-5.5',
  name: 'MiniCPM-o 5.5',
  license: 'Apache-2.0',
  source: 'openbmb/MiniCPM-o-5_5-gguf · Q4_K_M + vision/audio/TTS',
  version: 'openbmb/MiniCPM-o-5_5-gguf@409762fc',
}

const tinyReady: TinyAsrStatus = {
  state: 'ready',
  bytesDownloaded: 78_000_000,
  totalBytes: 78_000_000,
  error: null,
  directory: '/data/models/tinyasr',
  modelId: 'tinyasr',
  name: 'TinyASR',
  license: 'Apache-2.0',
  source: 'TelegramMessenger/TinyASR',
  version: 'TelegramMessenger/TinyASR@0b8ad96c',
  pageUrl: 'https://huggingface.co/TelegramMessenger/TinyASR',
  installedPacks: ['nl-sv-no-da-is-af', 'en-ru-uk'],
  packs: [],
  active: false,
}

const voiceStatus = { settings: {}, sttConfigured: true, sttLocal: true } as unknown as VoiceStatus

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(getAiProviders).mockResolvedValue([])
  vi.mocked(getSearchStatus).mockResolvedValue(searchStatus)
  vi.mocked(getOmniModelStatus).mockResolvedValue(readyOmni)
  vi.mocked(getOmniRuntimeStatus).mockResolvedValue({
    state: 'stopped',
    ready: false,
    endpoint: 'http://127.0.0.1:8088/v1',
    error: null,
    binaryPath: '/opt/llama-omni-server',
    bridgePort: 8088,
    omniPort: 19095,
    model: readyOmni,
  })
  vi.mocked(startOmniRuntime).mockResolvedValue({
    state: 'ready',
    ready: true,
    endpoint: 'http://127.0.0.1:8088/v1',
    error: null,
    binaryPath: '/opt/llama-omni-server',
    bridgePort: 8088,
    omniPort: 19095,
    model: readyOmni,
  })
  vi.mocked(applyOmniForVoice).mockResolvedValue(voiceStatus)
  vi.mocked(getTinyAsrStatus).mockResolvedValue(tinyReady)
  vi.mocked(applyTinyAsrForVoice).mockResolvedValue(voiceStatus)
})

describe('ModelsDialog', () => {
  it('lists download links and models and sets up local voice in one click', async () => {
    const onStartVoice = vi.fn()
    render(<ModelsDialog open onOpenChange={() => undefined} onStartVoice={onStartVoice} />)

    expect(screen.getByRole('dialog', { name: /Models & AI/ })).toBeInTheDocument()
    expect(await screen.findByText('EmbeddingGemma 2')).toBeInTheDocument()
    expect(screen.getByText('MiniCPM-o 5.5')).toBeInTheDocument()
    expect(screen.getByText('TinyASR')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: /Set up local voice/i }))
    await waitFor(() => expect(applyOmniForVoice).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(applyTinyAsrForVoice).toHaveBeenCalledTimes(1))
    expect(startOmniRuntime).toHaveBeenCalled()
    expect(await screen.findByText('Local voice is ready.')).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Start voice mode' }))
    expect(onStartVoice).toHaveBeenCalled()
  })

  it('downloads the code-search model and adds a paid API provider with a key', async () => {
    vi.mocked(prepareSearchModel).mockResolvedValue({
      ...searchStatus,
      model: { ...searchStatus.model, state: 'ready', bytesDownloaded: searchStatus.model.totalBytes },
    })
    const savedProvider = {
      id: 'prov-1',
      name: 'Anthropic',
      kind: 'anthropic' as const,
      baseUrl: 'https://api.anthropic.com',
      model: 'claude-sonnet-4-5',
      timeoutMs: 120000,
      contextTokens: 200000,
      isDefault: false,
      local: false,
      hasKey: false,
      keyPersisted: false,
    }
    vi.mocked(saveAiProvider).mockResolvedValue(savedProvider)
    vi.mocked(setAiKey).mockResolvedValue({ present: true, persisted: true })
    render(<ModelsDialog open onOpenChange={() => undefined} />)

    const searchCard = await screen.findByLabelText('EmbeddingGemma 2 code search model')
    const download = await within(searchCard).findByRole('button', { name: /Download model/i })
    fireEvent.click(download)
    await waitFor(() => expect(prepareSearchModel).toHaveBeenCalledTimes(1))

    fireEvent.click(screen.getByRole('button', { name: 'Anthropic (Claude)' }))
    expect(screen.getByLabelText('Base URL')).toHaveValue('https://api.anthropic.com')
    fireEvent.click(screen.getByRole('button', { name: 'Save provider' }))
    await waitFor(() =>
      expect(saveAiProvider).toHaveBeenCalledWith(
        expect.objectContaining({
          kind: 'anthropic',
          baseUrl: 'https://api.anthropic.com',
          model: 'claude-sonnet-4-5',
        }),
      ),
    )
    await screen.findByText('Anthropic is saved.')
    fireEvent.change(screen.getByLabelText('API key'), { target: { value: 'sk-test-key' } })
    fireEvent.click(screen.getByRole('button', { name: 'Save key' }))
    await waitFor(() => expect(setAiKey).toHaveBeenCalledWith('prov-1', 'sk-test-key'))
  })
})
