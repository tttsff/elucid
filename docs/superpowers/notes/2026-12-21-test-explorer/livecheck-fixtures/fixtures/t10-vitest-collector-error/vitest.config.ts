import { defineConfig } from 'vitest/config'

export default defineConfig({
  test: {
    include: ['src/collector.test.ts'],
  },
})
