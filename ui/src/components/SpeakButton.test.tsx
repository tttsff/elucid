import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { speakText } from '../api'
import type { VoiceStatus } from '../types'
import { SpeakButton } from './SpeakButton'
import { stopActiveSpeech } from '../voice'

vi.mock('../api', () => ({
  speakText: vi.fn(),
}))

const mockSpeakText = vi.mocked(speakText)

type MockAudioInstance = {
  src: string
  onended: (() => void) | null
  onerror: (() => void) | null
  play: ReturnType<typeof vi.fn>
  pause: ReturnType<typeof vi.fn>
}

const audioInstances: MockAudioInstance[] = []

class MockAudio implements MockAudioInstance {
  src: string
  onended: (() => void) | null = null
  onerror: (() => void) | null = null
  play = vi.fn(async () => undefined)
  pause = vi.fn()
  constructor(src = '') {
    this.src = src
    audioInstances.push(this)
  }
}

function voiceStatus(overrides: Partial<VoiceStatus> = {}): VoiceStatus {
  return {
    settings: {
      sttBaseUrl: '',
      sttModel: '',
      sttLanguageMode: 'none',
      sttLanguage: '',
      ttsBaseUrl: 'http://127.0.0.1:8099/v1',
      ttsModel: '',
      ttsVoice: '',
      ttsFormat: 'wav',
      inputBackend: 'auto',
      inputDevice: null,
    },
    inputBackends: [{ id: 'auto', label: 'Automatic (system default)' }],
    sttConfigured: false,
    sttLocal: false,
    sttHasKey: false,
    ttsConfigured: true,
    ttsLocal: true,
    ttsHasKey: false,
    recording: false,
    maxSeconds: 60,
    ...overrides,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  audioInstances.length = 0
  mockSpeakText.mockResolvedValue({ dataBase64: 'UklGRg==', mime: 'audio/wav' })
  vi.stubGlobal('Audio', MockAudio)
  URL.createObjectURL = vi.fn(() => 'blob:voice')
  URL.revokeObjectURL = vi.fn()
  window.confirm = vi.fn(() => true)
})

describe('SpeakButton', () => {
  it('speaks only the readable prose and stops the audio on a second click', async () => {
    const user = userEvent.setup()
    render(
      <SpeakButton
        text={'Hello **world**\n```js\nconst value = 1\n```'}
        voiceStatus={voiceStatus()}
        onOpenSettings={() => undefined}
      />,
    )
    const button = screen.getByRole('button', { name: 'Read the reply aloud' })
    await user.click(button)

    await waitFor(() =>
      expect(mockSpeakText).toHaveBeenCalledWith({
        text: 'Hello world',
        consentRemote: false,
      }),
    )
    expect(
      await screen.findByRole('button', { name: 'Stop reading the reply' }),
    ).toBeInTheDocument()
    expect(audioInstances[0]?.play).toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Stop reading the reply' }))
    expect(audioInstances[0]?.pause).toHaveBeenCalled()
    expect(
      screen.getByRole('button', { name: 'Read the reply aloud' }),
    ).toBeInTheDocument()
  })

  it('asks for consent before using a remote TTS endpoint', async () => {
    const user = userEvent.setup()
    vi.mocked(window.confirm).mockReturnValueOnce(false)
    render(
      <SpeakButton
        text="Remote reply"
        voiceStatus={voiceStatus({ ttsLocal: false })}
        onOpenSettings={() => undefined}
      />,
    )
    const button = screen.getByRole('button', { name: 'Read the reply aloud' })
    await user.click(button)
    expect(window.confirm).toHaveBeenCalled()
    expect(mockSpeakText).not.toHaveBeenCalled()

    vi.mocked(window.confirm).mockReturnValueOnce(true)
    await user.click(button)
    await waitFor(() =>
      expect(mockSpeakText).toHaveBeenCalledWith({
        text: 'Remote reply',
        consentRemote: true,
      }),
    )
  })

  it('opens voice settings when TTS is not configured and stops through the shared event', async () => {
    const user = userEvent.setup()
    const onOpenSettings = vi.fn()
    const view = render(
      <SpeakButton
        text="Configure me"
        voiceStatus={voiceStatus({ ttsConfigured: false })}
        onOpenSettings={onOpenSettings}
      />,
    )
    await user.click(
      screen.getByRole('button', {
        name: 'Configure voice to read the reply aloud',
      }),
    )
    expect(onOpenSettings).toHaveBeenCalled()
    expect(mockSpeakText).not.toHaveBeenCalled()

    view.rerender(
      <SpeakButton
        text="Configure me"
        voiceStatus={voiceStatus()}
        onOpenSettings={onOpenSettings}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Read the reply aloud' }))
    await screen.findByRole('button', { name: 'Stop reading the reply' })
    stopActiveSpeech()
    expect(
      await screen.findByRole('button', { name: 'Read the reply aloud' }),
    ).toBeInTheDocument()
    expect(URL.revokeObjectURL).toHaveBeenCalled()
  })
})
