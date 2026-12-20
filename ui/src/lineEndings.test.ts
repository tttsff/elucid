import { describe, expect, it } from 'vitest'
import { detectLineEnding, fromLf, toLf } from './lineEndings'

describe('lineEndings', () => {
  it('detects LF, CRLF and lone CR terminators', () => {
    expect(detectLineEnding('a\nb')).toBe('\n')
    expect(detectLineEnding('a\r\nb')).toBe('\r\n')
    expect(detectLineEnding('a\rb')).toBe('\r')
    expect(detectLineEnding('single line')).toBe('\n')
  })

  it('round-trips line endings through the LF editor buffer', () => {
    for (const lineEnding of ['\n', '\r\n', '\r'] as const) {
      const original = `one${lineEnding}two${lineEnding}`
      expect(toLf(original)).toBe('one\ntwo\n')
      expect(fromLf(toLf(original), lineEnding)).toBe(original)
    }
  })
})
