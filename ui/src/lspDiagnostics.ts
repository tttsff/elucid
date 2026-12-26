import type { Diagnostic } from '@codemirror/lint'
import type { Text } from '@codemirror/state'
import type { LspDiagnostic } from './lspClient'

function offsetAt(doc: Text, position: { line: number; character: number }) {
  if (position.line < 0 || position.line >= doc.lines) return null
  const line = doc.line(position.line + 1)
  if (position.character < 0 || position.character > line.length) return null
  return line.from + position.character
}

export function toCodeMirrorDiagnostics(
  doc: Text,
  diagnostics: LspDiagnostic[],
): Diagnostic[] {
  return diagnostics.flatMap((diagnostic) => {
    if (!diagnostic.range) {
      return [
        {
          from: 0,
          to: 0,
          severity: 'error' as const,
          message: diagnostic.message,
          source: 'LSP',
        },
      ]
    }
    const from = offsetAt(doc, diagnostic.range.start)
    const to = offsetAt(doc, diagnostic.range.end)
    if (from === null || to === null || from > to) return []
    const severity =
      diagnostic.severity === 2
        ? 'warning'
        : diagnostic.severity === 3
          ? 'info'
          : diagnostic.severity === 4
            ? 'hint'
            : 'error'
    return [
      {
        from,
        to,
        severity,
        message: diagnostic.message,
        source: 'LSP',
      },
    ]
  })
}
