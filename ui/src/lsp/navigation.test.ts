import { describe, expect, it } from 'vitest'
import { normalizeNavigationLocations } from './navigation'

describe('normalizeNavigationLocations', () => {
  it('normalizes Location and LocationLink responses', () => {
    expect(
      normalizeNavigationLocations([
        { uri: 'file:///repo/a.ts', range: { start: { line: 1, character: 2 } } },
        {
          targetUri: 'file:///repo/b.ts',
          targetSelectionRange: { start: { line: 3, character: 4 } },
        },
        { invalid: true },
      ]),
    ).toEqual([
      { uri: 'file:///repo/a.ts', line: 1, character: 2 },
      { uri: 'file:///repo/b.ts', line: 3, character: 4 },
    ])
  })
})
