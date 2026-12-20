import '@testing-library/jest-dom/vitest'
import { cleanup } from '@testing-library/react'
import { afterEach } from 'vitest'

afterEach(() => {
  cleanup()
})

// CodeMirror measures text with Range geometry, which jsdom does not implement.
if (
  typeof Range !== 'undefined' &&
  typeof Range.prototype.getClientRects !== 'function'
) {
  Object.defineProperty(Range.prototype, 'getClientRects', {
    configurable: true,
    value: () =>
      Object.assign([], {
        item: () => null,
      }) as unknown as DOMRectList,
  })
}
