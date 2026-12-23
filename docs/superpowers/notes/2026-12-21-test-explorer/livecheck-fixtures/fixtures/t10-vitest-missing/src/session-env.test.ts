import { expect, it } from 'vitest'

it('does not inherit preview session environment', () => {
  expect(process.env.ENGINE_SESSION_ID).toBeUndefined()
  expect(process.env.ENGINE_OTLP_ENDPOINT).toBeUndefined()
  expect(process.env.ENGINE_OTLP_TOKEN).toBeUndefined()
  expect(process.env.ENGINE_OTLP_GRPC_ENDPOINT).toBeUndefined()
})
