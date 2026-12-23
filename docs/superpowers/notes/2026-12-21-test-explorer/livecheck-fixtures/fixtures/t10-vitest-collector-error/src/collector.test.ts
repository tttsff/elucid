import './definitely-missing-module'
import { expect, it } from 'vitest'

it('never collected', () => {
  expect(true).toBe(true)
})
