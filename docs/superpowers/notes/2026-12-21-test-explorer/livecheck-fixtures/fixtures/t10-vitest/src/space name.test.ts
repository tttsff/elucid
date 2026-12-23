import { expect, it } from 'vitest'

it('handles $HOME and ; safely', () => {
  expect(1 + 1).toBe(2)
})

it('renders <b>not HTML</b> and $(touch T10_SHELL_PROBE) literally', () => {
  expect(2 + 2).toBe(4)
})
