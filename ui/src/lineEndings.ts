export type LineEnding = '\n' | '\r\n' | '\r'

/** Detect a file's line ending from its first terminator; default to LF. */
export function detectLineEnding(content: string): LineEnding {
  const match = /\r\n|\n|\r/.exec(content)
  if (match?.[0] === '\r\n') return '\r\n'
  if (match?.[0] === '\r') return '\r'
  return '\n'
}

/** The editor works in LF so CodeMirror never rewrites EOLs on open. */
export function toLf(content: string): string {
  return content.replace(/\r\n?/g, '\n')
}

/** Restore the file's original line ending only when writing it back. */
export function fromLf(content: string, lineEnding: LineEnding): string {
  return lineEnding === '\n' ? content : content.replace(/\n/g, lineEnding)
}
