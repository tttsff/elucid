import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { VoiceMode } from './VoiceMode'
import {
  approveAgentTool,
  createAgentSession,
  explainWithAi,
  getVoiceRecordingLevel,
  sendAgentMessage,
  speakText,
  startVoiceRecording,
  stopVoiceRecording,
} from '../api'
import type { AiProvider, VoiceStatus } from '../types'

const { provider, status } = vi.hoisted(() => {
  const provider: AiProvider = {
  id: 'local', name: 'Local', kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8080/v1',
  model: 'qwen', timeoutMs: 1000, contextTokens: 1000, isDefault: true,
  local: true, hasKey: false, keyPersisted: false,
}

const status = {
  settings: {}, inputBackends: [], sttConfigured: true, sttLocal: true,
  sttHasKey: false, ttsConfigured: true, ttsLocal: true, ttsHasKey: false,
  recording: false, maxSeconds: 60,
} as unknown as VoiceStatus
  return { provider, status }
})

vi.mock('../api', () => ({
  getAiProviders: vi.fn().mockResolvedValue([provider]),
  getVoiceStatus: vi.fn().mockResolvedValue(status),
  listAiModels: vi.fn().mockResolvedValue(['qwen']),
  saveAiProvider: vi.fn().mockResolvedValue(provider),
  startVoiceRecording: vi.fn().mockResolvedValue({}),
  stopVoiceRecording: vi.fn().mockResolvedValue({ text: 'delete this file' }),
  getVoiceRecordingLevel: vi.fn().mockResolvedValue({
    recording: true, rms: 0.001, peak: 0.002, elapsedMs: 0, device: 'mock',
  }),
  speakText: vi.fn().mockResolvedValue({ dataBase64: 'AAAA', mime: 'audio/wav' }),
  explainWithAi: vi.fn().mockResolvedValue(undefined),
  cancelAi: vi.fn().mockResolvedValue(undefined),
  cancelAgent: vi.fn().mockResolvedValue(undefined),
  cancelVoiceRecording: vi.fn().mockResolvedValue(undefined),
  createAgentSession: vi.fn().mockResolvedValue({
    id: 'session-1', projectRoot: '/project', title: 'Voice', mode: 'build',
    providerId: null, model: null, createdAtMs: 0, updatedAtMs: 0,
  }),
  sendAgentMessage: vi.fn(),
  approveAgentTool: vi.fn().mockResolvedValue(undefined),
  setVoiceSettings: vi.fn().mockResolvedValue(status),
  captureScreen: vi.fn().mockResolvedValue({ dataUrl: 'data:image/png;base64,AAAA', width: 640, height: 400, source: 'grim' }),
  getOmniModelStatus: vi.fn().mockResolvedValue({
    state: 'missing', bytesDownloaded: 0, totalBytes: 25000000000, error: null, directory: null,
    modelId: 'minicpm-o-5.5', name: 'MiniCPM-o 5.5', license: 'Apache-2.0', source: 'openbmb/MiniCPM-o-5_5-gguf', version: 'openbmb/MiniCPM-o-5_5-gguf@409762fc',
  }),
  getOmniRuntimeStatus: vi.fn().mockResolvedValue({
    state: 'stopped', ready: false, endpoint: 'http://127.0.0.1:8088/v1', error: null,
    binaryPath: '', bridgePort: 8088, omniPort: 19095,
    model: { state: 'missing', bytesDownloaded: 0, totalBytes: 25000000000, error: null, directory: null, modelId: 'minicpm-o-5.5', name: 'MiniCPM-o 5.5', license: 'Apache-2.0', source: 'openbmb/MiniCPM-o-5_5-gguf', version: 'v' },
  }),
  getOmniRuntimeSettings: vi.fn().mockResolvedValue({ binaryPath: '', bridgePort: 8088, omniPort: 19095, threads: 8, contextSize: 16384, gpuLayers: 99 }),
  setOmniRuntimeSettings: vi.fn(),
  prepareOmniModel: vi.fn(),
  applyOmniModelDirectory: vi.fn(),
  startOmniRuntime: vi.fn(),
  stopOmniRuntime: vi.fn(),
  applyOmniForVoice: vi.fn(),
  getTinyAsrStatus: vi.fn().mockResolvedValue({
    state: 'missing', bytesDownloaded: 0, totalBytes: 78000000, error: null, directory: null,
    modelId: 'tinyasr', name: 'TinyASR', license: 'Apache-2.0',
    source: 'TelegramMessenger/TinyASR · INT4 Zipformer speech-to-text',
    version: 'TelegramMessenger/TinyASR@0b8ad96c',
    pageUrl: 'https://huggingface.co/TelegramMessenger/TinyASR',
    installedPacks: [], packs: [], active: false,
  }),
  prepareTinyAsrModel: vi.fn(),
  applyTinyAsrForVoice: vi.fn(),
  openExternal: vi.fn().mockResolvedValue(undefined),
}))

vi.mock('../noca/api', () => ({
  tauriNocaApi: { undo: vi.fn().mockResolvedValue(null) },
}))

class MockAudio {
  src: string
  onended: (() => void) | null = null
  onerror: (() => void) | null = null
  play = vi.fn(async () => {
    window.setTimeout(() => this.onended?.(), 0)
  })
  pause = vi.fn()
  constructor(src = '') {
    this.src = src
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  vi.stubGlobal('Audio', MockAudio)
  Object.defineProperty(URL, 'createObjectURL', {
    value: vi.fn(() => 'blob:mock'),
    configurable: true,
  })
  Object.defineProperty(URL, 'revokeObjectURL', { value: vi.fn(), configurable: true })
  vi.mocked(getVoiceRecordingLevel).mockResolvedValue({
    recording: true, rms: 0.001, peak: 0.002, elapsedMs: 0, device: 'mock',
  })
  vi.mocked(startVoiceRecording).mockResolvedValue({} as never)
  vi.mocked(stopVoiceRecording).mockResolvedValue({
    text: 'delete this file', durationMs: 1200, device: 'mock', endpointLocal: true, droppedFrames: 0,
  })
  vi.mocked(speakText).mockResolvedValue({ dataBase64: 'AAAA', mime: 'audio/wav' })
  vi.mocked(explainWithAi).mockResolvedValue(undefined)
  vi.mocked(createAgentSession).mockResolvedValue({
    id: 'session-1', projectRoot: '/project', title: 'Voice', mode: 'build',
    providerId: null, model: null, createdAtMs: 0, updatedAtMs: 0,
  })
  vi.mocked(approveAgentTool).mockResolvedValue(undefined)
  vi.mocked(sendAgentMessage).mockResolvedValue(undefined)
})

describe('VoiceMode', () => {
  it('renders only the compact topbar and starts hands-free listening', async () => {
    render(<VoiceMode compact onExit={() => undefined} onSetup={() => undefined} />)
    expect(await screen.findByRole('button', { name: 'Pause listening' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Exit voice mode' })).toBeInTheDocument()
    expect(screen.queryByLabelText('Transcript or type a command')).not.toBeInTheDocument()
    expect(screen.queryByText('Voice setup')).not.toBeInTheDocument()
    await waitFor(() => expect(startVoiceRecording).toHaveBeenCalled())
  })

  it('listens continuously, answers without a wake word and speaks the reply', async () => {
    const levels = [
      { recording: true, rms: 0.25, peak: 0.5, elapsedMs: 100, device: 'mock' },
      { recording: true, rms: 0.25, peak: 0.5, elapsedMs: 200, device: 'mock' },
      { recording: true, rms: 0.25, peak: 0.5, elapsedMs: 300, device: 'mock' },
      { recording: true, rms: 0.25, peak: 0.5, elapsedMs: 400, device: 'mock' },
      { recording: true, rms: 0.25, peak: 0.5, elapsedMs: 500, device: 'mock' },
      { recording: true, rms: 0.001, peak: 0.002, elapsedMs: 700, device: 'mock' },
      { recording: true, rms: 0.001, peak: 0.002, elapsedMs: 1900, device: 'mock' },
    ]
    vi.mocked(getVoiceRecordingLevel).mockImplementation(async () => {
      const next = levels.shift()
      return next ?? { recording: true, rms: 0.001, peak: 0.002, elapsedMs: 6000, device: 'mock' }
    })
    vi.mocked(stopVoiceRecording).mockResolvedValue({
      text: 'Vad är klockan?', durationMs: 1300, device: 'mock', endpointLocal: true, droppedFrames: 0,
    })
    vi.mocked(sendAgentMessage).mockImplementation(async (_request, onEvent) => {
      onEvent({ type: 'delta', text: 'Klockan är ' })
      onEvent({
        type: 'message',
        message: {
          id: 'm1', sessionId: 'session-1', role: 'assistant',
          content: 'Klockan är tolv.', metadata: null, createdAtMs: 0,
        },
      })
      onEvent({ type: 'done', sessionId: 'session-1' })
    })
    render(<VoiceMode compact onExit={() => undefined} />)
    await waitFor(
      () => expect(sendAgentMessage).toHaveBeenCalledWith(
        expect.objectContaining({ prompt: 'Vad är klockan?', sessionId: 'session-1' }),
        expect.any(Function),
      ),
      { timeout: 4000 },
    )
    await waitFor(
      () => expect(speakText).toHaveBeenCalledWith(
        expect.objectContaining({ text: 'Klockan är tolv.' }),
      ),
      { timeout: 4000 },
    )
    // Listening resumes automatically after the reply has been spoken.
    await waitFor(() => expect(vi.mocked(startVoiceRecording).mock.calls.length).toBeGreaterThanOrEqual(2), {
      timeout: 4000,
    })
  })

  it('asks for approval before a tool action and continues after approving', async () => {
    let captured: ((event: import('../types').AgentStreamEvent) => void) | null = null
    vi.mocked(sendAgentMessage).mockImplementation(async (_request, onEvent) => {
      captured = onEvent
      onEvent({
        type: 'approval_requested', callId: 'call-1', tool: 'run_command',
        summary: 'Run rm tmp.txt', details: { kind: 'runCommand', program: 'rm', args: ['tmp.txt'], cwd: '/project' }, diff: null,
      })
    })
    vi.mocked(approveAgentTool).mockImplementation(async () => {
      captured?.({
        type: 'message',
        message: {
          id: 'm2', sessionId: 'session-1', role: 'assistant',
          content: 'Deleted tmp.txt.', metadata: null, createdAtMs: 0,
        },
      })
      captured?.({ type: 'done', sessionId: 'session-1' })
    })
    render(<VoiceMode onExit={() => undefined} />)
    expect(await screen.findByText('Local · local model · qwen')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Transcript or type a command'), {
      target: { value: 'delete this file' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(await screen.findByText(/Approve this action/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Approve' }))
    await waitFor(() => expect(approveAgentTool).toHaveBeenCalledWith('call-1', 'approve'))
    expect(await screen.findByText('Deleted tmp.txt.')).toBeInTheDocument()
  })

  it('accepts a spoken yes to approve a pending tool action', async () => {
    let captured: ((event: import('../types').AgentStreamEvent) => void) | null = null
    const speech = [
      100, 200, 300, 400, 500, 700, 1900,
      2100, 2200, 2300, 2400, 2500, 2700, 3900,
    ]
    const bin = (elapsedMs: number) => ({
      recording: true,
      rms: elapsedMs % 1000 === 700 || elapsedMs % 1000 === 900 ? 0.001 : 0.25,
      peak: 0.5,
      elapsedMs,
      device: 'mock',
    })
    vi.mocked(getVoiceRecordingLevel).mockImplementation(async () => {
      const next = speech.shift()
      return next === undefined
        ? { recording: true, rms: 0.001, peak: 0.002, elapsedMs: 9000, device: 'mock' }
        : bin(next)
    })
    vi.mocked(stopVoiceRecording)
      .mockResolvedValueOnce({
        text: 'open livescore.com', durationMs: 500, device: 'mock', endpointLocal: true, droppedFrames: 0,
      })
      .mockResolvedValueOnce({
        text: 'yes', durationMs: 400, device: 'mock', endpointLocal: true, droppedFrames: 0,
      })
    vi.mocked(sendAgentMessage).mockImplementation(async (_request, onEvent) => {
      captured = onEvent
      onEvent({
        type: 'approval_requested', callId: 'call-9', tool: 'open_url',
        summary: 'Open https://livescore.com in the browser',
        details: { kind: 'openUrl', url: 'https://livescore.com/' }, diff: null,
      })
    })
    vi.mocked(approveAgentTool).mockImplementation(async () => {
      captured?.({
        type: 'message',
        message: {
          id: 'm3', sessionId: 'session-1', role: 'assistant',
          content: 'Opened livescore.com.', metadata: null, createdAtMs: 0,
        },
      })
      captured?.({ type: 'done', sessionId: 'session-1' })
    })
    render(<VoiceMode compact onExit={() => undefined} />)
    await waitFor(() => expect(approveAgentTool).toHaveBeenCalledWith('call-9', 'approve'), {
      timeout: 5000,
    })
    await waitFor(
      () => expect(speakText).toHaveBeenCalledWith(
        expect.objectContaining({ text: 'Opened livescore.com.' }),
      ),
      { timeout: 4000 },
    )
  })
})
