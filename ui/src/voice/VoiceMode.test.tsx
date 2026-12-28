import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { VoiceMode } from './VoiceMode'
import { explainWithAi } from '../api'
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
  speakText: vi.fn().mockResolvedValue({}),
  explainWithAi: vi.fn().mockResolvedValue(undefined),
  cancelAi: vi.fn().mockResolvedValue(undefined),
  cancelVoiceRecording: vi.fn().mockResolvedValue(undefined),
}))

vi.mock('../noca/api', () => ({
  tauriNocaApi: { undo: vi.fn().mockResolvedValue(null) },
}))

describe('VoiceMode', () => {
  it('renders only the compact topbar in active voice mode', async () => {
    render(<VoiceMode compact onExit={() => undefined} onSetup={() => undefined} />)
    expect(await screen.findByRole('button', { name: 'Start voice recording' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Exit voice mode' })).toBeInTheDocument()
    expect(screen.queryByLabelText('Transcript or type a command')).not.toBeInTheDocument()
    expect(screen.queryByText('Voice setup')).not.toBeInTheDocument()
  })

  it('loads providers and asks for approval before a risky command', async () => {
    render(<VoiceMode onExit={() => undefined} />)
    expect(await screen.findByText('Local · local model · qwen')).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Transcript or type a command'), {
      target: { value: 'delete this file' },
    })
    fireEvent.click(screen.getByRole('button', { name: 'Send' }))
    expect(await screen.findByText(/Approve this action/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Approve' }))
    await waitFor(() => expect(explainWithAi).toHaveBeenCalled())
  })
})
