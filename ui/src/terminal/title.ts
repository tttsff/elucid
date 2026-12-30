export const TERMINAL_TITLE_MAX_CODE_UNITS = 120
export const TERMINAL_SCROLLBACK_DEFAULT = 5000
export const TERMINAL_SCROLLBACK_MIN = 100
export const TERMINAL_SCROLLBACK_MAX = 50_000

const CONTROL_CHARACTERS = new RegExp(
  '[' +
    String.fromCharCode(0x00) +
    '-' +
    String.fromCharCode(0x1f) +
    String.fromCharCode(0x7f) +
    ']',
  'g',
)

export function sanitizeTerminalTitle(value: string, fallback: string): string {
  const cleaned = value
    .replace(CONTROL_CHARACTERS, '')
    .replace(/\s+/g, ' '
    )
    .trim()
  const units = Array.from(cleaned)
  const title = units.length > TERMINAL_TITLE_MAX_CODE_UNITS
    ? units.slice(0, TERMINAL_TITLE_MAX_CODE_UNITS).join('')
    : cleaned
  return title || fallback
}

function basename(value: string): string {
  const normalized = value.replace(/\\/g, '/').replace(/\/+$/, '')
  return normalized.split('/').filter(Boolean).pop() ?? normalized
}

export function deriveTerminalTitle(input: {
  customTitle?: string | null
  oscTitle?: string | null
  cwd?: string
  shell?: string
  terminalNumber: number
}): string {
  const fallback = `Terminal ${input.terminalNumber}`
  if (input.customTitle != null) {
    return sanitizeTerminalTitle(input.customTitle, fallback)
  }
  if (input.oscTitle) {
    return sanitizeTerminalTitle(input.oscTitle, fallback)
  }
  if (input.cwd) {
    return sanitizeTerminalTitle(basename(input.cwd), fallback)
  }
  if (input.shell) {
    return sanitizeTerminalTitle(basename(input.shell), fallback)
  }
  return fallback
}

export function terminalScrollback(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    return TERMINAL_SCROLLBACK_DEFAULT
  }
  return Math.min(
    TERMINAL_SCROLLBACK_MAX,
    Math.max(TERMINAL_SCROLLBACK_MIN, Math.floor(value)),
  )
}
