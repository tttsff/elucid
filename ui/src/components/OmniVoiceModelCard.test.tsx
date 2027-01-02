import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOmniModelStatus,
  getOmniRuntimeSettings,
  getOmniRuntimeStatus,
  prepareOmniModel,
  applyOmniForVoice,
} from '../api'
import { OmniVoiceModelCard } from './OmniVoiceModelCard'
import type {
  OmniModelStatus,
  OmniRuntimeSettings,
  OmniRuntimeStatus,
  VoiceStatus,
} from '../types'

vi.mock('../api', () => ({
  getOmniModelStatus: vi.fn(),
  getOmniRuntimeStatus: vi.fn(),
  getOmniRuntimeSettings: vi.fn(),
  prepareOmniModel: vi.fn(),
  applyOmniModelDirectory: vi.fn(),
  setOmniRuntimeSettings: vi.fn(),
  startOmniRuntime: vi.fn(),
  stopOmniRuntime: vi.fn(),
  applyOmniForVoice: vi.fn(),
}))

const missingModel: OmniModelStatus = {
  state: 'missing',
  bytesDownloaded: 0,
  totalBytes: 24_663_248_616,
  error: null,
  directory: null,
  modelId: 'minicpm-o-5.5',
  name: 'MiniCPM-o 5.5',
  license: 'Apache-2.0',
  source: 'openbmb/MiniCPM-o-5_5-gguf · Q4_K_M + vision/audio/TTS',
  version: 'openbmb/MiniCPM-o-5_5-gguf@409762fc',
}

const readyModel: OmniModelStatus = {
  ...missingModel,
  state: 'ready',
  bytesDownloaded: 24_663_248_616,
  directory: '/home/elam/models/minicpm-o-5-5',
}

const settings: OmniRuntimeSettings = {
  binaryPath: '/opt/llama-omni-server',
  bridgePort: 8088,
  omniPort: 19095,
  threads: 8,
  contextSize: 16384,
  gpuLayers: 99,
}

function runtime(state: OmniRuntimeStatus['state'], model: OmniModelStatus): OmniRuntimeStatus {
  return {
    state,
    ready: state === 'ready',
    endpoint: 'http://127.0.0.1:8088/v1',
    error: null,
    binaryPath: settings.binaryPath,
    bridgePort: settings.bridgePort,
    omniPort: settings.omniPort,
    model,
  }
}

describe('OmniVoiceModelCard', () => {
  beforeEach(() => {
    vi.mocked(getOmniModelStatus).mockResolvedValue(missingModel)
    vi.mocked(getOmniRuntimeStatus).mockResolvedValue(runtime('stopped', missingModel))
    vi.mocked(getOmniRuntimeSettings).mockResolvedValue(settings)
    vi.mocked(prepareOmniModel).mockResolvedValue(readyModel)
    vi.mocked(applyOmniForVoice).mockResolvedValue({} as VoiceStatus)
  })

  it('offers the model download when the weights are missing', async () => {
    render(<OmniVoiceModelCard />)
    const button = await screen.findByRole('button', { name: /Download model/ })
    fireEvent.click(button)
    await waitFor(() => expect(prepareOmniModel).toHaveBeenCalledTimes(1))
    expect(await screen.findByText('Ready')).toBeInTheDocument()
  })


  it('shows a checking state instead of offering a download while status loads', async () => {
    let resolveStatus: (value: OmniModelStatus) => void = () => {}
    vi.mocked(getOmniModelStatus).mockReturnValue(
      new Promise<OmniModelStatus>((resolve) => {
        resolveStatus = resolve
      }),
    )
    render(<OmniVoiceModelCard />)
    expect(screen.getByText('Checking…')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Download model/ })).not.toBeInTheDocument()
    resolveStatus(readyModel)
    expect(await screen.findByText('Ready')).toBeInTheDocument()
    expect(screen.queryByText('Not downloaded')).not.toBeInTheDocument()
  })

  it('shows a failed status request without offering a download', async () => {
    vi.mocked(getOmniModelStatus).mockRejectedValue(new Error('status unavailable'))
    render(<OmniVoiceModelCard />)
    expect(await screen.findByRole('alert')).toHaveTextContent('status unavailable')
    expect(screen.getByText('Unavailable')).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /Download model/ })).not.toBeInTheDocument()
  })

  it('applies the local omni provider when the engine is ready', async () => {
    vi.mocked(getOmniModelStatus).mockResolvedValue(readyModel)
    vi.mocked(getOmniRuntimeStatus).mockResolvedValue(runtime('ready', readyModel))
    const onApplied = vi.fn()
    render(<OmniVoiceModelCard onApplied={onApplied} />)
    const apply = await screen.findByRole('button', { name: /Use for voice/ })
    await waitFor(() => expect(apply).toBeEnabled())
    fireEvent.click(apply)
    await waitFor(() => expect(applyOmniForVoice).toHaveBeenCalledTimes(1))
    expect(onApplied).toHaveBeenCalledTimes(1)
  })
})
