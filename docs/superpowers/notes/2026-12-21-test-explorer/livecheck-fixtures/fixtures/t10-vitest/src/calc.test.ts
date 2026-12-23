import { describe, expect, it } from 'vitest'
import { add, subtract } from './calc'

describe('calculator', () => {
  describe('addition', () => {
    it('adds two numbers', () => {
      expect(add(2, 3)).toBe(5)
    })
  })

  it('subtracts two numbers', () => {
    expect(subtract(5, 3)).toBe(2)
  })

  it('fails on purpose', () => {
    expect(add(2, 2)).toBe(5)
  })

  it.skip('is skipped for later', () => {
    expect(true).toBe(true)
  })
})
