import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { renderMermaid } from './client'

class FakeWorker {
  static instances: FakeWorker[] = []
  onmessage: ((event: MessageEvent) => void) | null = null
  onerror: (() => void) | null = null
  posted: { source: string; palette: Record<string, unknown> }[] = []
  terminated = false

  constructor() {
    FakeWorker.instances.push(this)
  }

  postMessage(message: { source: string; palette: Record<string, unknown> }) {
    this.posted.push(message)
  }

  terminate() {
    this.terminated = true
  }

  reply(result: unknown) {
    this.onmessage?.(new MessageEvent('message', { data: result }))
  }
}

const ok = { ok: true, svg: '<svg/>', width: 10, height: 10, label: 'x' }

describe('renderMermaid', () => {
  beforeEach(() => {
    FakeWorker.instances = []
    vi.stubGlobal('Worker', FakeWorker)
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.useRealTimers()
    document.documentElement.removeAttribute('data-theme')
  })

  it('draws one diagram at a time and stops the worker when idle', async () => {
    const signal = new AbortController().signal
    const first = renderMermaid('a', signal)
    const second = renderMermaid('b', signal)
    await vi.waitFor(() => expect(FakeWorker.instances).toHaveLength(1))
    const worker = FakeWorker.instances[0]
    expect(worker.posted.map((m) => m.source)).toEqual(['a'])
    worker.reply(ok)
    await expect(first).resolves.toEqual(ok)
    await vi.waitFor(() => expect(worker.posted.map((m) => m.source)).toEqual(['a', 'b']))
    worker.reply({ ok: false, message: 'bad' })
    await expect(second).resolves.toEqual({ ok: false, message: 'bad' })
    expect(worker.terminated).toBe(true)
  })

  it('skips diagrams whose preview went away before their turn', async () => {
    const controller = new AbortController()
    const first = renderMermaid('a', new AbortController().signal)
    const second = renderMermaid('b', controller.signal)
    await vi.waitFor(() => expect(FakeWorker.instances).toHaveLength(1))
    controller.abort()
    FakeWorker.instances[0].reply(ok)
    await first
    await expect(second).resolves.toBeNull()
    expect(FakeWorker.instances[0].posted).toHaveLength(1)
  })

  it('stops a diagram that takes too long', async () => {
    vi.useFakeTimers()
    const result = renderMermaid('slow', new AbortController().signal)
    await vi.advanceTimersByTimeAsync(10_000)
    await expect(result).resolves.toEqual({
      ok: false,
      message: 'The diagram took too long to draw.',
    })
    expect(FakeWorker.instances[0].terminated).toBe(true)
  })

  it('reports a worker that fails to start', async () => {
    const result = renderMermaid('a', new AbortController().signal)
    await vi.waitFor(() => expect(FakeWorker.instances).toHaveLength(1))
    FakeWorker.instances[0].onerror?.()
    await expect(result).resolves.toEqual({
      ok: false,
      message: 'The diagram renderer could not start.',
    })
  })

  it('reads the diagram colours from the active theme', async () => {
    document.documentElement.dataset.theme = 'light'
    document.documentElement.style.setProperty('--secondary', '#e8edf4')
    const result = renderMermaid('a', new AbortController().signal)
    await vi.waitFor(() => expect(FakeWorker.instances).toHaveLength(1))
    expect(FakeWorker.instances[0].posted[0].palette).toMatchObject({
      dark: false,
      node: '#e8edf4',
    })
    FakeWorker.instances[0].reply(ok)
    await result
    document.documentElement.style.removeProperty('--secondary')
  })
})
