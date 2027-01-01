import type { DebugBreakpoint } from './types'

const PREFIX = 'elucid.debug.breakpoints.v1:'

export function breakpointStorageKey(projectRoot: string): string {
  return `${PREFIX}${projectRoot}`
}

export function loadBreakpoints(projectRoot: string): DebugBreakpoint[] {
  if (!projectRoot) return []
  try {
    const raw = localStorage.getItem(breakpointStorageKey(projectRoot))
    if (!raw) return []
    const parsed = JSON.parse(raw) as unknown
    if (!Array.isArray(parsed)) return []
    return parsed.flatMap((item) => {
      if (!item || typeof item !== 'object') return []
      const path = (item as { path?: unknown }).path
      const line = (item as { line?: unknown }).line
      if (typeof path !== 'string' || typeof line !== 'number' || line < 1) {
        return []
      }
      return [{ path, line: Math.floor(line) }]
    })
  } catch {
    return []
  }
}

export function saveBreakpoints(
  projectRoot: string,
  breakpoints: DebugBreakpoint[],
): void {
  if (!projectRoot) return
  try {
    localStorage.setItem(
      breakpointStorageKey(projectRoot),
      JSON.stringify(breakpoints),
    )
  } catch {
    // Breakpoints still apply for this session when storage fails.
  }
}

export function toggleBreakpoint(
  breakpoints: DebugBreakpoint[],
  path: string,
  line: number,
): DebugBreakpoint[] {
  const exists = breakpoints.some(
    (breakpoint) => breakpoint.path === path && breakpoint.line === line,
  )
  if (exists) {
    return breakpoints.filter(
      (breakpoint) => !(breakpoint.path === path && breakpoint.line === line),
    )
  }
  return [...breakpoints, { path, line }]
}

export function fileIsDebuggable(path: string): boolean {
  return /\.(js|mjs|cjs|ts|mts|cts)$/i.test(path)
}
