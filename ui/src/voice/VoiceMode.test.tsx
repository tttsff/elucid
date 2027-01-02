import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveAgentTool,
  getAiProviders,
  getOmniRuntimeStatus,
  getVoiceStatus,
  setVoiceSettings,
  listSchedules,
  removeSchedule,
  prepareVoiceIdModel,
  runTypedCommand,
  sendVoiceMessage,
  startVoiceLive,
  stopVoiceLive,
} from '../api'
import type { AgentStreamEvent, AiProvider, VoiceLiveEvent, VoiceStatus } from '../types'
import { VoiceMode } from './VoiceMode'

const { provider, status } = vi.hoisted(() => ({
  provider: {
    id: 'local', name: 'Local', kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8080/v1',
    model: 'qwen', timeoutMs: 1000, contextTokens: 1000, isDefault: true,
    local: true, hasKey: false, keyPersisted: false,
  } as AiProvider,
  status: {
    settings: { sttEngine: 'tinyasr' }, inputBackends: [], sttConfigured: true, sttLocal: true,
    sttHasKey: false, ttsConfigured: true, ttsLocal: true, ttsHasKey: false,
    recording: false, maxSeconds: 60,
  } as unknown as VoiceStatus,
}))

vi.mock('../api', () => ({
  getAiProviders: vi.fn(),
  getVoiceStatus: vi.fn(),
  getVoiceIdStatus: vi.fn().mockResolvedValue({
    model: 'missing', bytesDownloaded: 0, totalBytes: 26_535_549, error: null,
    modelId: 'onnx-community/wespeaker-voxceleb-resnet34-LM', license: 'CC-BY-4.0',
    pageUrl: 'https://huggingface.co/onnx-community/wespeaker-voxceleb-resnet34-LM',
    enrolled: false, enabled: false, samples: 0, required: 3, threshold: 0.45,
  }),
  prepareVoiceIdModel: vi.fn(),
  startVoiceIdEnrollment: vi.fn().mockResolvedValue(undefined),
  finishVoiceIdEnrollment: vi.fn(),
  cancelVoiceIdEnrollment: vi.fn().mockResolvedValue(undefined),
  resetVoiceId: vi.fn(),
  setVoiceIdEnabled: vi.fn(),
  listSchedules: vi.fn().mockResolvedValue([]),
  listRoutines: vi.fn().mockResolvedValue([]),
  addRoutine: vi.fn(),
  removeRoutine: vi.fn().mockResolvedValue(true),
  getComputerCapabilities: vi.fn().mockResolvedValue({
    shell: true, localFiles: true, input: true, inputBackend: 'uinput', clipboard: true, windowControl: true, screenText: true, camera: true, cameraDevice: 'Test Cam', desktopSummary: 'shell, keyboard & mouse, windows, clipboard, screen OCR',
  }),
  removeSchedule: vi.fn().mockResolvedValue(true),
  backgroundRead: vi.fn(),
  onScheduleFired: vi.fn().mockResolvedValue(() => undefined),
  getOmniRuntimeStatus: vi.fn(),
  startOmniRuntime: vi.fn(),
  setVoiceSettings: vi.fn().mockResolvedValue(status),
  listAiModels: vi.fn().mockResolvedValue(['qwen']),
  saveAiProvider: vi.fn().mockResolvedValue(provider),
  startVoiceLive: vi.fn(),
  stopVoiceLive: vi.fn().mockResolvedValue(undefined),
  setVoicePhase: vi.fn().mockResolvedValue(undefined),
  muteVoiceLive: vi.fn().mockResolvedValue(undefined),
  sayVoiceLive: vi.fn().mockResolvedValue(undefined),
  hushVoiceLive: vi.fn().mockResolvedValue(undefined),
  runTypedCommand: vi.fn(),
  createVoiceSession: vi.fn().mockResolvedValue({ id: 'session-1' }),
  sendVoiceMessage: vi.fn(),
  cancelAgent: vi.fn().mockResolvedValue(undefined),
  approveAgentTool: vi.fn().mockResolvedValue(undefined),
  captureScreen: vi.fn(),
  startCameraLive: vi.fn().mockResolvedValue(undefined),
  stopCameraLive: vi.fn().mockResolvedValue(undefined),
  captureCamera: vi.fn().mockResolvedValue({ dataUrl: 'data:image/jpeg;base64,AA==', device: '/dev/video0', deviceName: 'Test Cam', bytes: 2, capturedAtMs: Date.now() }),
}))
vi.mock('../components/OmniVoiceModelCard', () => ({ OmniVoiceModelCard: () => <p>MiniCPM card</p> }))
vi.mock('../components/TinyAsrModelCard', () => ({ TinyAsrModelCard: () => <p>TinyASR card</p> }))
vi.mock('../components/FastVoiceCard', () => ({ FastVoiceCard: () => <p>Fast voice card</p> }))
vi.mock('./voiceWindow', () => ({ setVoiceWindowHeight: vi.fn().mockResolvedValue(undefined) }))

let hear: (event: VoiceLiveEvent) => void = () => undefined

beforeEach(() => {
  vi.clearAllMocks()
  sessionStorage.clear()
  localStorage.clear()
  vi.mocked(getAiProviders).mockResolvedValue([provider])
  vi.mocked(getVoiceStatus).mockResolvedValue(status)
  vi.mocked(startVoiceLive).mockImplementation(async (_consent, onEvent) => {
    hear = onEvent
    onEvent({ type: 'ready', device: 'mic', streaming: true })
  })
  vi.mocked(sendVoiceMessage).mockResolvedValue(undefined)
  vi.mocked(runTypedCommand).mockImplementation(async (text) => ({
    rest: text, done: [], failed: null, control: null,
  }))
})

describe('VoiceMode', () => {
  it('shows one bar, listens at once and shows words as they are said', async () => {
    const { unmount } = render(<VoiceMode compact onExit={() => undefined} onSetup={() => undefined} />)
    expect(await screen.findByRole('button', { name: 'Pause listening' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Exit voice mode' })).toBeInTheDocument()
    expect(screen.queryByText('Voice setup')).not.toBeInTheDocument()
    await waitFor(() => expect(startVoiceLive).toHaveBeenCalledOnce())
    act(() => hear({ type: 'partial', text: 'Open the cal' }))
    expect(screen.getByText('Open the cal')).toBeInTheDocument()
    unmount()
    expect(stopVoiceLive).toHaveBeenCalled()
  })

  it('listens without any AI model', async () => {
    vi.mocked(getAiProviders).mockResolvedValue([])
    const onSetup = vi.fn()
    render(<VoiceMode compact onExit={() => undefined} onSetup={onSetup} />)
    await waitFor(() => expect(startVoiceLive).toHaveBeenCalled())
    act(() =>
      hear({
        type: 'heard', text: 'Who are you?', language: 'en', rest: 'Who are you?', done: [],
        failed: null, control: null, phase: 'idle', pauseMs: 288, recognizedMs: 20,
      }),
    )
    expect(await screen.findByRole('alert')).toHaveTextContent('Connect an AI model')
    fireEvent.click(screen.getByRole('button', { name: 'Connect a model' }))
    expect(onSetup).toHaveBeenCalled()
  })

  it('leads to the setup when speech is missing', async () => {
    vi.mocked(getVoiceStatus).mockResolvedValue({ ...status, sttConfigured: false })
    const onSetup = vi.fn()
    render(<VoiceMode compact onExit={() => undefined} onSetup={onSetup} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Set up speech' }))
    expect(onSetup).toHaveBeenCalled()
    expect(startVoiceLive).not.toHaveBeenCalled()
  })

  it('hears commands while the local model is still loading', async () => {
    vi.mocked(getAiProviders).mockResolvedValue([{ ...provider, name: 'Local MiniCPM-o 5.5' }])
    vi.mocked(getOmniRuntimeStatus).mockResolvedValue({
      state: 'starting', ready: false, model: { state: 'ready' },
    } as never)
    render(<VoiceMode compact onExit={() => undefined} />)
    await waitFor(() => expect(startVoiceLive).toHaveBeenCalled())
    act(() =>
      hear({
        type: 'heard', text: 'Volume up', language: 'en', rest: '', done: ['Volume 50 %'],
        failed: null, control: null, phase: 'idle', pauseMs: 224, recognizedMs: 20,
      }),
    )
    expect(screen.getByText(/Volume 50 %/)).toBeInTheDocument()
  })

  it('asks in the bar and takes a click', async () => {
    let say: (event: AgentStreamEvent) => void = () => undefined
    vi.mocked(sendVoiceMessage).mockImplementation((_request, onEvent) => {
      say = onEvent
      return new Promise(() => undefined)
    })
    render(<VoiceMode compact onExit={() => undefined} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Type instead' }))
    const input = screen.getByRole('textbox', { name: 'Type a command' })
    fireEvent.change(input, { target: { value: 'list my files' } })
    fireEvent.submit(input)
    await waitFor(() => expect(sendVoiceMessage).toHaveBeenCalled())
    act(() =>
      say({
        type: 'approval_requested', callId: 'call-1', tool: 'run_command', summary: 'Run ls -la',
        details: { kind: 'runCommand', program: 'ls', args: ['-la'], cwd: '/' }, diff: null,
      }),
    )
    expect(screen.getByRole('alertdialog')).toHaveTextContent('Run ls -la')
    fireEvent.click(screen.getByRole('button', { name: 'Approve' }))
    await waitFor(() => expect(approveAgentTool).toHaveBeenCalledWith('call-1', 'approve'))
  })

  it('carries consent from the setup page to the bar', async () => {
    const setup = render(<VoiceMode onExit={() => undefined} />)
    fireEvent.click(await screen.findByRole('checkbox', { name: /Allow remote speech/ }))
    setup.unmount()
    render(<VoiceMode compact onExit={() => undefined} />)
    await waitFor(() => expect(startVoiceLive).toHaveBeenCalledWith(true, expect.any(Function)))
  })

  it('answers a typed question on the setup page', async () => {
    vi.mocked(sendVoiceMessage).mockImplementation(async (_request, onEvent) => {
      onEvent({ type: 'delta', text: '391.' })
      onEvent({
        type: 'message',
        message: { id: 'm', sessionId: 'session-1', role: 'assistant', content: '391.', metadata: null, createdAtMs: 0 },
      })
      onEvent({ type: 'done', sessionId: 'session-1' })
    })
    render(<VoiceMode onExit={() => undefined} onStart={() => undefined} />)
    expect((await screen.findAllByText('Local · local model · qwen')).length).toBeGreaterThan(0)
    fireEvent.change(screen.getByLabelText('Transcript or type a command'), {
      target: { value: 'What is 17 times 23?' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(await screen.findByText('391.')).toBeInTheDocument()
  })

  it('waits for the wake word in the bar and shows its label', async () => {
    vi.mocked(startVoiceLive).mockImplementation(async (_consent, onEvent) => {
      hear = onEvent
      onEvent({
        type: 'ready', device: 'mic', streaming: true, wakeWord: 'elucid', wakeMinutes: 5, voiceId: false,
      })
    })
    render(<VoiceMode compact onExit={() => undefined} />)
    expect(await screen.findByText('Listening')).toBeInTheDocument()
    act(() => hear({ type: 'wake', dormant: true }))
    expect(await screen.findByText('Say “elucid”')).toBeInTheDocument()
    expect(screen.getByText('Waiting for “elucid”')).toBeInTheDocument()
    act(() => hear({ type: 'wake', dormant: false }))
    expect(await screen.findByText('Listening')).toBeInTheDocument()
  })

  it('saves the wake word and shows scheduled commands in setup', async () => {
    vi.mocked(getVoiceStatus).mockResolvedValue({
      ...status,
      settings: { ...status.settings, wakeWord: 'elucid', wakeMinutes: 5 },
    })
    vi.mocked(listSchedules).mockResolvedValue([
      {
        id: 's1', phrase: 'every weekday at 9, open the calendar', command: 'open the calendar',
        language: 'en', repeat: 'weekdays', weekday: null, hour: 9, minute: 0, delayMinutes: null,
        nextAtMs: Date.now() + 3_600_000, createdAtMs: Date.now(),
      },
    ])
    render(<VoiceMode onExit={() => undefined} />)
    const wait = await screen.findByRole('checkbox', { name: 'Wait for my wake word' })
    expect(wait).toBeChecked()
    fireEvent.click(wait)
    await waitFor(() => expect(setVoiceSettings).toHaveBeenCalledWith(
      expect.objectContaining({ wakeWord: '' }),
    ))
    expect(await screen.findByText('Weekdays at 09:00')).toBeInTheDocument()
    expect(screen.getByText('open the calendar')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Remove schedule: open the calendar' }))
    await waitFor(() => expect(removeSchedule).toHaveBeenCalledWith('s1'))
  })

  it('offers the voice model download and explains Voice ID', async () => {
    vi.mocked(prepareVoiceIdModel).mockResolvedValue({
      model: 'ready', bytesDownloaded: 26_535_549, totalBytes: 26_535_549, error: null,
      modelId: 'onnx-community/wespeaker-voxceleb-resnet34-LM', license: 'CC-BY-4.0',
      pageUrl: 'https://huggingface.co/onnx-community/wespeaker-voxceleb-resnet34-LM',
      enrolled: false, enabled: false, samples: 0, required: 3, threshold: 0.45,
    })
    render(<VoiceMode onExit={() => undefined} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Download voice model' }))
    await waitFor(() => expect(prepareVoiceIdModel).toHaveBeenCalledOnce())
    expect(await screen.findByText(/Sentence 1 of 3/)).toBeInTheDocument()
  })
})
