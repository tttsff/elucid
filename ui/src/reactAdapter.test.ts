import { describe, expect, it } from 'vitest'
import script from '../../agents/browser/react.js?raw'

type ReactAdapter = {
  id: string
  uiStep(target: unknown): Record<string, string> | null
}

type RecorderWindow = {
  __ENGINE_RECORDER__?: unknown
  __ENGINE_RECORDER_ADAPTERS__?: ReactAdapter[]
}


function reactAdapter(): ReactAdapter {
  const window: RecorderWindow = {}
  new Function('window', script)(window)
  const adapter = window.__ENGINE_RECORDER_ADAPTERS__?.find(
    (candidate) => candidate.id === 'react',
  )
  if (!adapter) throw new Error('React adapter did not install')
  return adapter
}

function handler(name: string | null) {
  if (!name) return undefined
  const fn = function () {}
  Object.defineProperty(fn, 'name', { value: name })
  return fn
}

function target(componentName: string | null, handlerName: string | null) {
  const element: Record<string, unknown> = {}
  element.__reactFiber$test = {
    type: componentName ? { name: componentName } : null,
    return: null,
    memoizedProps: {},
  }
  element.__reactProps$test = {
    onClick: handler(handlerName),
  }
  return element
}

describe('React browser adapter', () => {
  it('captures usable component and handler names', () => {
    const adapter = reactAdapter()
    expect(adapter.uiStep(target('App', 'loadOrders'))).toEqual({
      'react.component': 'App',
      'react.stack': 'App',
      'react.handler': 'loadOrders',
    })
  })

  it('does not expose one-character minified component or handler names', () => {
    const adapter = reactAdapter()
    expect(adapter.uiStep(target('e', 'r'))).toBeNull()
  })

  it('ignores a minified handler while retaining a usable component', () => {
    const adapter = reactAdapter()
    expect(adapter.uiStep(target('App', 'r'))).toEqual({
      'react.component': 'App',
      'react.stack': 'App',
    })
  })

  it('ignores a minified component while retaining a usable handler', () => {
    const adapter = reactAdapter()
    expect(adapter.uiStep(target('e', 'loadOrders'))).toEqual({
      'react.handler': 'loadOrders',
    })
  })
})
