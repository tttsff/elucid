import { describe, expect, it } from 'vitest'
import { classifyVoiceCommand, defaultProvider, providerLabel, wakeWordMatches } from './runtime'
import type { AiProvider } from '../types'

const provider: AiProvider = {
  id: 'local', name: 'Local', kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8080/v1',
  model: 'qwen', timeoutMs: 1000, contextTokens: 1000, isDefault: true,
  local: true, hasKey: false, keyPersisted: false,
}

describe('voice runtime', () => {
  it('matches wake words and classifies risky commands', () => {
    expect(wakeWordMatches('Hey Elucid, open my calendar', 'elucid')).toBe(true)
    expect(wakeWordMatches('open my calendar', 'elucid')).toBe(false)
    expect(classifyVoiceCommand('delete this file')).toBe('approval')
    expect(classifyVoiceCommand('read this file')).toBe('readonly')
    expect(classifyVoiceCommand('open file:///etc/passwd')).toBe('blocked')
  })

  it('labels local and paid providers and picks the default', () => {
    expect(providerLabel(provider)).toContain('local model')
    expect(defaultProvider([provider])).toBe(provider)
  })
})
