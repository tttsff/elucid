import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getVoiceDevices, getVoiceStatus, setVoiceSettings } from '../api'
import type { VoiceStatus } from '../types'
import { VoiceSettingsDialog } from './VoiceSettingsDialog'

vi.mock('../api', () => ({
  getVoiceStatus: vi.fn(),
  setVoiceSettings: vi.fn(),
  getVoiceDevices: vi.fn(),
}))

const mockGetVoiceStatus = vi.mocked(getVoiceStatus)
const mockSetVoiceSettings = vi.mocked(setVoiceSettings)
const mockGetVoiceDevices = vi.mocked(getVoiceDevices)

const unconfigured: VoiceStatus = {
  settings: {
    sttBaseUrl: '',
    sttModel: '',
    sttLanguageMode: 'none',
    sttLanguage: '',
    ttsBaseUrl: '',
    ttsModel: '',
    ttsVoice: '',
    ttsFormat: 'wav',
    inputBackend: 'auto',
    inputDevice: null,
    includeScreen: false,
  },
  inputBackends: [
    { id: 'auto', label: 'Automatic (system default)' },
    { id: 'pulseaudio', label: 'PulseAudio' },
  ],
  sttConfigured: false,
  sttLocal: false,
  sttHasKey: false,
  ttsConfigured: false,
  ttsLocal: false,
  ttsHasKey: false,
  recording: false,
  maxSeconds: 60,
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGetVoiceStatus.mockResolvedValue(unconfigured)
  mockGetVoiceDevices.mockResolvedValue([
    { name: 'default_input', default: true, sampleRate: 48000, channels: 2 },
    { name: 'USB microphone', default: false, sampleRate: 44100, channels: 1 },
  ])
})

describe('VoiceSettingsDialog', () => {
  it('loads devices and saves both speech endpoints', async () => {
    const user = userEvent.setup()
    const onStatusChange = vi.fn()
    const saved: VoiceStatus = {
      ...unconfigured,
      settings: {
        sttBaseUrl: 'http://127.0.0.1:8099/v1',
        sttModel: 'asr',
        sttLanguageMode: 'language',
        sttLanguage: 'sv',
        ttsBaseUrl: 'http://127.0.0.1:8099/v1',
        ttsModel: 'tts',
        ttsVoice: 'voice-a',
        ttsFormat: 'mp3',
        inputBackend: 'auto',
        inputDevice: 'USB microphone',
        includeScreen: false,
      },
      sttConfigured: true,
      sttLocal: true,
      ttsConfigured: true,
      ttsLocal: true,
    }
    mockSetVoiceSettings.mockResolvedValue(saved)
    render(
      <VoiceSettingsDialog
        open
        onOpenChange={() => undefined}
        onStatusChange={onStatusChange}
      />,
    )

    const dialog = await screen.findByRole('dialog', {
      name: 'Voice for agents',
    })
    await waitFor(() =>
      expect(within(dialog).getByLabelText('STT base URL')).toBeInTheDocument(),
    )
    await user.type(
      within(dialog).getByLabelText('STT base URL'),
      'http://127.0.0.1:8099/v1',
    )
    expect(
      await within(dialog).findByText(
        /Local endpoint — audio stays on this machine/,
      ),
    ).toBeInTheDocument()
    await user.type(within(dialog).getByLabelText('STT model'), 'asr')
    await user.selectOptions(
      within(dialog).getByLabelText('Language hint mode'),
      'language',
    )
    await user.type(within(dialog).getByLabelText('Language'), 'sv')
    const ttsUrl = within(dialog)
      .getAllByLabelText('TTS base URL')
      .at(0)
    if (!ttsUrl) throw new Error('missing TTS base URL')
    await user.type(ttsUrl, 'http://127.0.0.1:8099/v1')
    await user.type(within(dialog).getByLabelText('TTS model'), 'tts')
    await user.type(within(dialog).getByLabelText('TTS voice'), 'voice-a')
    await user.selectOptions(within(dialog).getByLabelText('Audio format'), 'mp3')
    await user.selectOptions(
      within(dialog).getByLabelText('Input device'),
      'USB microphone',
    )
    await user.click(within(dialog).getByRole('button', { name: 'Save' }))

    await waitFor(() =>
      expect(mockSetVoiceSettings).toHaveBeenCalledWith(saved.settings),
    )
    expect(onStatusChange).toHaveBeenCalledWith(saved)
    expect(
      await within(dialog).findByText('Voice settings saved.'),
    ).toBeInTheDocument()
  })

  it('reloads devices for the selected backend and saves that backend', async () => {
    const user = userEvent.setup()
    mockGetVoiceDevices.mockImplementation(async (backend?: string) =>
      backend === 'pulseaudio'
        ? [
            {
              name: 'Monitor of engine_voice_live',
              default: false,
              sampleRate: 48000,
              channels: 2,
            },
          ]
        : [
            {
              name: 'default_input',
              default: true,
              sampleRate: 48000,
              channels: 2,
            },
          ],
    )
    mockSetVoiceSettings.mockImplementation(async (settings) => ({
      ...unconfigured,
      settings,
      sttConfigured: false,
      ttsConfigured: false,
    }))
    render(<VoiceSettingsDialog open onOpenChange={() => undefined} />)
    const dialog = await screen.findByRole('dialog', {
      name: 'Voice for agents',
    })
    await waitFor(() => expect(mockGetVoiceDevices).toHaveBeenCalledWith('auto'))
    await user.selectOptions(
      within(dialog).getByLabelText('Input backend'),
      'pulseaudio',
    )
    await waitFor(() =>
      expect(mockGetVoiceDevices).toHaveBeenCalledWith('pulseaudio'),
    )
    expect(within(dialog).getByLabelText('Input device')).toHaveValue('')
    await waitFor(() =>
      expect(
        within(dialog).getByRole('option', {
          name: /Monitor of engine_voice_live/,
        }),
      ).toBeInTheDocument(),
    )
    await user.selectOptions(
      within(dialog).getByLabelText('Input device'),
      'Monitor of engine_voice_live',
    )
    await user.click(within(dialog).getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(mockSetVoiceSettings).toHaveBeenCalledWith(
        expect.objectContaining({
          inputBackend: 'pulseaudio',
          inputDevice: 'Monitor of engine_voice_live',
        }),
      ),
    )
  })

  it('warns about remote endpoints and shows missing API keys', async () => {
    mockGetVoiceStatus.mockResolvedValue({
      ...unconfigured,
      settings: {
        ...unconfigured.settings,
        sttBaseUrl: 'https://speech.example.com/v1',
        ttsBaseUrl: 'https://speech.example.com/v1',
      },
      sttConfigured: true,
      sttLocal: false,
      ttsConfigured: true,
      ttsLocal: false,
    })
    render(<VoiceSettingsDialog open onOpenChange={() => undefined} />)

    const dialog = await screen.findByRole('dialog', {
      name: 'Voice for agents',
    })
    expect(
      await within(dialog).findAllByText(/Remote endpoint — explicit consent/),
    ).toHaveLength(2)
    expect(within(dialog).getAllByText(/API key: not set/)).toHaveLength(2)
    expect(
      within(dialog).getByText(/Remote speech endpoints are a data path/),
    ).toBeInTheDocument()
  })

  it('reports a device listing failure without hiding the default option', async () => {
    mockGetVoiceDevices.mockRejectedValue('audio host unreachable')
    render(<VoiceSettingsDialog open onOpenChange={() => undefined} />)

    const dialog = await screen.findByRole('dialog', {
      name: 'Voice for agents',
    })
    expect(
      await within(dialog).findByText(
        'Input devices could not be listed: audio host unreachable',
      ),
    ).toBeInTheDocument()
    expect(within(dialog).getByLabelText('Input device')).toHaveValue('')
  })
})
