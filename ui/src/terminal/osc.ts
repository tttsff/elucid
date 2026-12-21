import { openExternal } from '../api'

/**
 * Shell-integration prompt markers recognised by `parseOsc133State`,
 * following the OSC 133 conventions (A prompt start, B prompt end,
 * C command start, D command end).
 */
export type Osc133State =
  | 'prompt-start'
  | 'prompt-end'
  | 'command-start'
  | 'command-end'

/**
 * Parses an OSC 7 payload (`file://host/path`) into a local directory path.
 * Only `file:` URIs are accepted; the percent-encoded path is decoded.
 * Anything else (other schemes, relative or malformed values) yields null.
 */
export function parseOsc7Cwd(data: string): string | null {
  let url: URL
  try {
    url = new URL(data)
  } catch {
    return null
  }
  if (url.protocol !== 'file:') return null
  const path = url.pathname
  if (!path) return null
  try {
    return decodeURIComponent(path)
  } catch {
    // A malformed percent escape keeps the raw path rather than throwing.
    return path
  }
}

/**
 * Maps an OSC 133 payload (`A`, `B`, `C`, `D` or `D;<exit>`) to the prompt
 * state it marks; unknown payloads yield null.
 */
export function parseOsc133State(data: string): Osc133State | null {
  switch (data.split(';')[0]) {
    case 'A':
      return 'prompt-start'
    case 'B':
      return 'prompt-end'
    case 'C':
      return 'command-start'
    case 'D':
      return 'command-end'
    default:
      return null
  }
}

/**
 * Returns the exit code of an OSC 133 `D;<code>` payload, or null for other
 * markers and missing or non-numeric codes.
 */
export function parseOsc133Exit(data: string): number | null {
  const parts = data.split(';')
  if (parts[0] !== 'D') return null
  const code = Number.parseInt(parts[1] ?? '', 10)
  if (!Number.isFinite(code)) return null
  return code
}

/**
 * Opens a terminal URL only through the safe external opener (never
 * `window.open`) and only for `http:`/`https:`. The event default is
 * prevented just before the opener is called, so unsafe or relative values
 * return false without any side effect.
 */
export function openTerminalUrl(
  uri: string,
  event: { preventDefault(): void },
  opener: (url: string) => Promise<void> = openExternal,
): boolean {
  let url: URL
  try {
    url = new URL(uri)
  } catch {
    return false
  }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') return false
  event.preventDefault()
  void opener(uri).catch(() => {})
  return true
}
