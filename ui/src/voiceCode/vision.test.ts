import { describe, expect, it } from 'vitest'
import type { AiProvider } from '../types'
import { isVisionProvider, previewCropRect } from './vision'

function provider(name: string, model: string): AiProvider {
  return {
    id: 'p', name, kind: 'open_ai_compatible', baseUrl: 'http://127.0.0.1:8088/v1',
    model, timeoutMs: 1, contextTokens: 1, isDefault: false, local: true, hasKey: false, keyPersisted: false,
  }
}

describe('Voice Code vision helpers', () => {
  it('recognizes the local MiniCPM-o model and other vision models', () => {
    expect(isVisionProvider(provider('Local MiniCPM-o 5.5', 'minicpm-o-5.5'))).toBe(true)
    expect(isVisionProvider(provider('OpenAI', 'gpt-4o-mini'))).toBe(true)
    expect(isVisionProvider(provider('Anthropic', 'claude-sonnet-4-5'))).toBe(true)
    expect(isVisionProvider(provider('DeepSeek', 'deepseek-chat'))).toBe(false)
    expect(isVisionProvider(null)).toBe(false)
  })

  it('crops a downscaled monitor screenshot to the preview iframe', () => {
    const crop = previewCropRect(
      { left: 400, top: 110, width: 1000, height: 700 },
      { x: 20, y: 20 },
      { x: 0, y: 0 },
      { width: 2880, height: 1800 },
      2,
      { width: 1280, height: 800 },
    )
    expect(crop).toEqual({ x: 364, y: 107, width: 889, height: 622 })
  })

  it('clamps frames that hang outside the screenshot', () => {
    const crop = previewCropRect(
      { left: 1430, top: 900, width: 200, height: 200 },
      { x: 20, y: 20 },
      { x: 0, y: 0 },
      { width: 2880, height: 1800 },
      2,
      { width: 1440, height: 900 },
    )
    expect(crop).toBeNull()
  })
})
