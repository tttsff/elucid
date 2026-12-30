import { describe, expect, it, vi } from 'vitest'
import { pollDelay, unlessSame } from './polling'

describe('polling', () => {
  it('keeps the old object when nothing changed', () => {
    const before = [{ id: 'a', steps: [1, 2] }]
    expect(unlessSame([{ id: 'a', steps: [1, 2] }])(before)).toBe(before)
    const after = [{ id: 'a', steps: [1, 2, 3] }]
    expect(unlessSame(after)(before)).toBe(after)
    expect(unlessSame<string | null>(null)('x')).toBeNull()
  })

  it('looks less often when nobody can see it', () => {
    expect(pollDelay(false)).toBe(500)
    expect(pollDelay(true)).toBeGreaterThan(2_000)
    const hidden = vi.spyOn(document, 'hidden', 'get').mockReturnValue(true)
    expect(pollDelay(false)).toBeGreaterThan(2_000)
    hidden.mockRestore()
  })
})
