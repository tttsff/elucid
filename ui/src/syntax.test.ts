// @vitest-environment node
import { describe, expect, it } from 'vitest'
import { highlightCode, shikiLanguageFor } from './syntax'
import type { SourceRef } from './types'

const reference: SourceRef = {
  path: 'src/app.ts',
  startLine: 1,
  startColumn: 1,
  endLine: null,
  endColumn: null,
  symbol: null,
  language: 'typescript',
  resolution: 'direct',
  resolvedBy: 'scanner',
  fileHash: null,
}

describe('shikiLanguageFor', () => {
  it('maps Engine languages and special-cases JSX/TSX files', () => {
    expect(shikiLanguageFor(reference)).toBe('typescript')
    expect(
      shikiLanguageFor({ ...reference, language: 'javascript', path: 'src/App.jsx' }),
    ).toBe('jsx')
    expect(
      shikiLanguageFor({ ...reference, language: 'javascript', path: 'src/app.js' }),
    ).toBe('javascript')
    expect(
      shikiLanguageFor({ ...reference, language: null, path: 'src/main.rs' }),
    ).toBe('rust')
    expect(
      shikiLanguageFor({ ...reference, language: 'cobol', path: 'src/main.cob' }),
    ).toBeNull()
  })
})

describe('highlightCode', () => {
  it('tokenizes supported source and preserves the exact code text', async () => {
    const code = 'export const answer: number = 42\nconsole.log(answer)\n'
    const lines = await highlightCode(code, 'tsx', 'dark')

    expect(lines).not.toBeNull()
    expect(lines?.map((line) => line.map((token) => token.text).join('')).join('\n')).toBe(code)
    expect(lines?.[0]?.some((token) => token.text === 'export' && token.color)).toBe(true)
  })

  it('supports dark, light and high-contrast token themes', async () => {
    for (const theme of ['dark', 'light', 'contrast'] as const) {
      const lines = await highlightCode('const answer = 42', 'typescript', theme)
      expect(lines?.[0]?.some((token) => token.text === 'const' && token.color)).toBe(true)
    }
  })

  it('returns null for unsupported languages or unknown themes', async () => {
    await expect(highlightCode('x', 'cobol', 'dark')).resolves.toBeNull()
    await expect(highlightCode('x', 'typescript', 'night' as never)).resolves.toBeNull()
  })
})
