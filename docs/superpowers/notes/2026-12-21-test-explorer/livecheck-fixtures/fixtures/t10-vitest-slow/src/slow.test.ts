import { expect, it } from 'vitest'

it('T10_LONGRUN slow cancellation probe', async () => {
  await new Promise((resolve) => setTimeout(resolve, 8_000))
  expect(true).toBe(true)
})
