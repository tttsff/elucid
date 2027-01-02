import { fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getOmniModelStatus,
  getOmniRuntimeSettings,
  getOmniRuntimeStatus,
  getSystemHardware,
  prepareOmniModel,
  setOmniQuant,
  applyOmniForVoice,
} from '../api'
import { OmniVoiceModelCard } from './OmniVoiceModelCard'
import type {
  OmniModelStatus,
  OmniRuntimeSettings,
  OmniRuntimeStatus,
  SystemHardware,
  VoiceStatus,
} from '../types'

vi.mock('../api', () => ({
  getOmniModelStatus: vi.fn(),
  getOmniRuntimeStatus: vi.fn(),
  getOmniRuntimeSettings: vi.fn(),
  getSystemHardware: vi.fn(),
  setOmniQuant: vi.fn(),
  prepareOmniModel: vi.fn(),
  applyOmniModelDirectory: vi.fn(),
  setOmniRuntimeSettings: vi.fn(),
  startOmniRuntime: vi.fn(),
  stopOmniRuntime: vi.fn(),
  applyOmniForVoice: vi.fn(),
}))

const quants = [
  {
    id: 'q4-k-m',
    label: 'Q4_K_M',
    file: 'MiniCPM-o-5_5-Uncensored-Q4_K_M.gguf',
    bytes: 22_138_536_896,
    totalBytes: 25_635_700_736,
    note: 'Recommended default for voice and video.',
  },
  {
    id: 'ad-iq3-s',
    label: 'AD IQ3_S',
    file: 'MiniCPM-o-5_5-Uncensored-AD-IQ3_S.gguf',
    bytes: 17_608_688_576,
    totalBytes: 21_105_852_416,
    note: 'Saves about 4.5 GB over Q4_K_M with close quality.',
  },
]

const hardware: SystemHardware = {
  cpu: 'Test CPU',
  cores: 16,
  memoryBytes: 64 * 1024 ** 3,
  gpu: 'Test GPU',
  gpuMemoryBytes: 16 * 1024 ** 3,
  unified: false,
  usableMemoryBytes: 16 * 1024 ** 3,
  diskFreeBytes: 200 * 1024 ** 3,
  recommendedQuant: 'q4-k-m',
  recommendation: 'Q4_K_M (25.6 GB with voice and vision) fits this computer.',
}

const missingModel: OmniModelStatus = {
  state: 'missing',
  bytesDownloaded: 0,
  totalBytes: 25_635_700_736,
  error: null,
  directory: null,
  modelId: 'minicpm-o-5.5',
  name: 'MiniCPM-o 5.5 Uncensored',
  license: 'Apache-2.0',
  source: 'AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF · uncensored · voice, vision and TTS',
  version: 'AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF@fc09d3d9',
  quant: 'q4-k-m',
  sharedBytes: 3_497_163_840,
  quants,
}

const readyModel: OmniModelStatus = {
  ...missingModel,
  state: 'ready',
  bytesDownloaded: 25_635_700_736,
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
    vi.mocked(getSystemHardware).mockResolvedValue(hardware)
    vi.mocked(setOmniQuant).mockResolvedValue({ ...missingModel, quant: 'ad-iq3-s' })
    vi.mocked(prepareOmniModel).mockResolvedValue(readyModel)
    vi.mocked(applyOmniForVoice).mockResolvedValue({} as VoiceStatus)
  })


  it('shows the hardware recommendation and changes the quant', async () => {
    render(<OmniVoiceModelCard />)
    const hardware = await screen.findByLabelText('Computer recommendation')
    expect(hardware).toHaveTextContent('Test CPU')
    expect(hardware).toHaveTextContent('Q4_K_M (25.6 GB with voice and vision) fits this computer.')
    const select = await screen.findByLabelText('Model quant')
    expect(select).toHaveValue('q4-k-m')
    expect(within(select).getByRole('option', { name: /Q4_K_M.*Recommended/ })).toBeInTheDocument()
    fireEvent.change(select, { target: { value: 'ad-iq3-s' } })
    await waitFor(() => expect(setOmniQuant).toHaveBeenCalledWith('ad-iq3-s'))
    await waitFor(() => expect(select).toHaveValue('ad-iq3-s'))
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
