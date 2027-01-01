import { describe, expect, it } from 'vitest'
import {
  fileIsDebuggable,
  loadBreakpoints,
  saveBreakpoints,
  toggleBreakpoint,
} from './breakpoints'

describe('debug breakpoints', () => {
  it('toggles a line and keeps only the path and line', () => {
    const added = toggleBreakpoint([], 'src/app.ts', 4)
    expect(added).toEqual([{ path: 'src/app.ts', line: 4 }])
    expect(toggleBreakpoint(added, 'src/app.ts', 4)).toEqual([])
  })

  it('stores breakpoints per project and ignores bad records', () => {
    saveBreakpoints('/project', [{ path: 'src/app.ts', line: 2 }])
    localStorage.setItem(
      'elucid.debug.breakpoints.v1:/other',
      JSON.stringify([{ path: 'x.ts', line: 1 }, { path: 1 }, null]),
    )
    expect(loadBreakpoints('/project')).toEqual([{ path: 'src/app.ts', line: 2 }])
    expect(loadBreakpoints('/other')).toEqual([{ path: 'x.ts', line: 1 }])
  })

  it('debugs JavaScript and TypeScript files only', () => {
    expect(fileIsDebuggable('src/app.ts')).toBe(true)
    expect(fileIsDebuggable('src/app.mjs')).toBe(true)
    expect(fileIsDebuggable('src/main.rs')).toBe(false)
  })
})
