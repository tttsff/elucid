import { Text } from '@codemirror/state'
import { describe, expect, it } from 'vitest'
import { toCodeMirrorDiagnostics } from './lspDiagnostics'

describe('toCodeMirrorDiagnostics', () => {
  it('maps UTF-16 LSP ranges and skips invalid ranges', () => {
    const doc = Text.of(['a😀b'])
    const diagnostics = toCodeMirrorDiagnostics(doc, [
      {
        uri: 'file:///repo/a.ts',
        message: 'emoji',
        severity: 2,
        range: {
          start: { line: 0, character: 1 },
          end: { line: 0, character: 3 },
        },
      },
      {
        uri: 'file:///repo/a.ts',
        message: 'outside',
        severity: 1,
        range: {
          start: { line: 4, character: 0 },
          end: { line: 4, character: 1 },
        },
      },
    ])
    expect(diagnostics).toEqual([
      expect.objectContaining({
        from: 1,
        to: 3,
        severity: 'warning',
        message: 'emoji',
      }),
    ])
  })
})
