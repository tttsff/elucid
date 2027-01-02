import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  downloadLocalModel,
  getLocalModelsStatus,
  setLocalModelBinaryPath,
  stopLocalModel,
  applyLocalModel,
  type LocalModelsStatus,
} from '../api'
import { LocalModelsCard } from './LocalModelsCard'

vi.mock('../api', () => ({
  getLocalModelsStatus: vi.fn(),
  downloadLocalModel: vi.fn(),
  applyLocalModel: vi.fn(),
  stopLocalModel: vi.fn(),
  setLocalModelBinaryPath: vi.fn(),
}))

const mockStatus = vi.mocked(getLocalModelsStatus)
const mockDownload = vi.mocked(downloadLocalModel)
const mockUse = vi.mocked(applyLocalModel)
const mockStop = vi.mocked(stopLocalModel)
const mockSetBinary = vi.mocked(setLocalModelBinaryPath)

function makeStatus(
  overrides: {
    downloaded?: boolean
    state?: 'missing' | 'downloading' | 'verifying' | 'ready' | 'failed'
    serverState?: 'stopped' | 'starting' | 'ready' | 'failed'
  } = {},
): LocalModelsStatus {
  const downloaded = overrides.downloaded ?? false
  const state = overrides.state ?? (downloaded ? 'ready' : 'missing')
  const serverState = overrides.serverState ?? 'stopped'
  return {
    hardware: {
      cpu: 'Test CPU',
      cores: 16,
      memoryBytes: 64 * 1024 ** 3,
      gpu: 'Test GPU',
      gpuMemoryBytes: 32 * 1024 ** 3,
      unified: false,
      usableMemoryBytes: 32 * 1024 ** 3,
      diskFreeBytes: 300 * 1024 ** 3,
      recommendedQuant: 'q4-k-m',
      recommendation: 'MiniCPM-o fits',
    },
    recommendation: {
      modelId: 'test-model',
      modelName: 'Test Uncensored 12B',
      quantId: 'q4-k-m',
      quantLabel: 'Q4_K_M',
      totalBytes: 8 * 1024 ** 3,
      reason: 'Q4_K_M (8.0 GB) fits this computer.',
      downloaded,
    },
    models: [
      {
        id: 'test-model',
        name: 'Test Uncensored 12B',
        description: 'A test uncensored model.',
        source: 'Example/Test-Uncensored-GGUF · heretic',
        license: 'Apache-2.0',
        params: '12B',
        contextTokens: 32768,
        vision: true,
        visionBytes: 175115328,
        quants: [
          {
            id: 'q4-k-m',
            label: 'Q4_K_M',
            note: 'Recommended balance of quality and size.',
            totalBytes: 8 * 1024 ** 3,
            downloaded,
            recommended: true,
            fitMemory: true,
            fitDisk: true,
            state,
            bytesDownloaded: downloaded ? 8 * 1024 ** 3 : 0,
            error: null,
          },
        ],
      },
    ],
    server: {
      state: serverState,
      modelId: serverState === 'stopped' ? null : 'test-model',
      modelName: serverState === 'stopped' ? null : 'Test Uncensored 12B',
      quantId: serverState === 'stopped' ? null : 'q4-k-m',
      port: serverState === 'stopped' ? null : 19096,
      endpoint: serverState === 'stopped' ? null : 'http://127.0.0.1:19096/v1',
      error: null,
      binaryPath: '/usr/bin/llama-server',
      logPath: '/tmp/llama-server.log',
    },
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockStatus.mockResolvedValue(makeStatus())
  mockDownload.mockResolvedValue(makeStatus({ downloaded: true }))
  mockUse.mockResolvedValue(makeStatus({ downloaded: true, serverState: 'starting' }))
  mockStop.mockResolvedValue(makeStatus({ downloaded: true }))
  mockSetBinary.mockResolvedValue(makeStatus())
})

describe('LocalModelsCard', () => {
  it('shows the hardware recommendation and downloads then uses it', async () => {
    const user = userEvent.setup()
    const onApplied = vi.fn()
    render(<LocalModelsCard onApplied={onApplied} />)
    const recommendation = await screen.findByLabelText(
      'Local model recommendation',
    )
    expect(recommendation).toHaveTextContent('Test CPU')
    expect(recommendation).toHaveTextContent(
      'Q4_K_M (8.0 GB) fits this computer.',
    )
    await user.click(
      screen.getByRole('button', { name: 'Download & use recommended' }),
    )
    await waitFor(() =>
      expect(mockDownload).toHaveBeenCalledWith('test-model', 'q4-k-m'),
    )
    await waitFor(() =>
      expect(mockUse).toHaveBeenCalledWith('test-model', 'q4-k-m'),
    )
    await waitFor(() => expect(onApplied).toHaveBeenCalled())
  })

  it('saves a custom llama-server binary path', async () => {
    const user = userEvent.setup()
    render(<LocalModelsCard />)
    const input = await screen.findByLabelText('llama-server binary')
    await waitFor(() => expect(input).toHaveValue('/usr/bin/llama-server'))
    await user.clear(input)
    await user.type(input, '/opt/llama.cpp/llama-server')
    await user.click(screen.getByRole('button', { name: 'Save path' }))
    await waitFor(() =>
      expect(mockSetBinary).toHaveBeenCalledWith('/opt/llama.cpp/llama-server'),
    )
  })

  it('uses a downloaded model and stops the running server', async () => {
    const user = userEvent.setup()
    mockStatus.mockResolvedValue(makeStatus({ downloaded: true }))
    mockUse.mockResolvedValue(
      makeStatus({ downloaded: true, serverState: 'ready' }),
    )
    render(<LocalModelsCard />)
    const card = await screen.findByRole('article', {
      name: 'Local model Test Uncensored 12B',
    })
    await user.click(within(card).getByRole('button', { name: 'Use locally' }))
    await waitFor(() =>
      expect(mockUse).toHaveBeenCalledWith('test-model', 'q4-k-m'),
    )
    const stop = await screen.findByRole('button', { name: 'Stop local model' })
    await user.click(stop)
    await waitFor(() => expect(mockStop).toHaveBeenCalled())
  })

  it('shows the vision projector on multimodal local models', async () => {
    render(<LocalModelsCard />)
    const card = await screen.findByLabelText(
      'Local model Test Uncensored 12B',
    )
    expect(within(card).getByText('Vision · 167 MB')).toBeInTheDocument()
  })
})
