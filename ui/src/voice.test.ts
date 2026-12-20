import { describe, expect, it } from 'vitest'
import { speakableText } from './voice'

describe('speakableText', () => {
  it('keeps prose and drops code, link targets and markdown decorations', () => {
    expect(
      speakableText(
        '# Plan\n\n- Check [docs](https://example.com/docs)\n\n`inline` text\n\n```ts\nconst value = 1\n```\n\n**Done**.',
      ),
    ).toBe('Plan Check docs inline text Done.')
  })

  it('returns an empty string for code-only replies', () => {
    expect(speakableText('```\nconst value = 1\n```')).toBe('')
  })
})
