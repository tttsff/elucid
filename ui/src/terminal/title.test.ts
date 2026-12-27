import { describe, expect, it } from 'vitest'
import {
  deriveTerminalTitle,
  sanitizeTerminalTitle,
  terminalScrollback,
} from './title'

describe('terminal titles and scrollback', () => {
  it('honors manual, OSC, cwd, shell and fallback precedence', () => {
    expect(
      deriveTerminalTitle({
        customTitle: 'Manual',
        oscTitle: 'OSC',
        cwd: '/work/project',
        shell: '/bin/bash',
        terminalNumber: 2,
      }),
    ).toBe('Manual')
    expect(
      deriveTerminalTitle({ oscTitle: 'OSC', cwd: '/work/project', shell: '/bin/bash', terminalNumber: 2 }),
    ).toBe('OSC')
    expect(deriveTerminalTitle({ cwd: '/work/project', shell: '/bin/bash', terminalNumber: 2 })).toBe('project')
    expect(deriveTerminalTitle({ shell: '/bin/bash', terminalNumber: 2 })).toBe('bash')
    expect(deriveTerminalTitle({ terminalNumber: 2 })).toBe('Terminal 2')
  })

  it('sanitizes controls and clamps scrollback', () => {
    expect(sanitizeTerminalTitle('  bad\u0000 title\n', 'Terminal 1')).toBe('bad title')
    expect(sanitizeTerminalTitle('x'.repeat(200), 'Terminal 1')).toHaveLength(120)
    expect(terminalScrollback(50)).toBe(100)
    expect(terminalScrollback(50_001)).toBe(50_000)
    expect(terminalScrollback(Number.NaN)).toBe(5000)
    expect(terminalScrollback(1234.9)).toBe(1234)
  })
})
