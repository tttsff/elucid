import { describe, expect, it, vi } from 'vitest'
import { DocumentWriteLocks } from './documentOperations'

describe('DocumentWriteLocks', () => {
  it('owns locks by token and rejects overlapping writers', () => {
    const locks = new DocumentWriteLocks()
    const first = locks.acquire('a.ts', 'save')
    expect(() => locks.acquire('a.ts', 'format')).toThrow(/write-locked/)
    expect(locks.effectiveWritable('a.ts', true)).toBe(false)
    expect(locks.release('wrong-token')).toBe(false)
    expect(locks.release(first.token)).toBe(true)
    expect(locks.effectiveWritable('a.ts', true)).toBe(true)
  })

  it('emits lock loss and preserves the reason', () => {
    const locks = new DocumentWriteLocks()
    const listener = vi.fn()
    locks.subscribe(listener)
    const lock = locks.acquire('a.ts', 'rename')
    expect(locks.reason('a.ts')).toBe('rename')
    expect(locks.lose('a.ts')).toBe(true)
    expect(locks.release(lock.token)).toBe(false)
    expect(listener).toHaveBeenCalledWith({
      type: 'lost',
      path: 'a.ts',
      reason: 'rename',
    })
  })
})
