import type { MermaidPalette, MermaidResult } from './render'

const TIMEOUT_MS = 10_000

let worker: Worker | null = null
let pending = 0
let tail: Promise<unknown> = Promise.resolve()

function stopWorker() {
  worker?.terminate()
  worker = null
}

function readPalette(): MermaidPalette {
  const root = document.documentElement
  const style = getComputedStyle(root)
  const token = (name: string) => style.getPropertyValue(name).trim()
  return {
    dark: root.dataset.theme !== 'light',
    background: token('--code-bg'),
    node: token('--secondary'),
    nodeBorder: token('--ink-faint'),
    text: token('--ink-primary'),
    line: token('--ink-muted'),
    group: token('--panel'),
    note: token('--accent'),
  }
}

function draw(source: string): Promise<MermaidResult> {
  return new Promise((resolve) => {
    const active = (worker ??= new Worker(new URL('./worker.ts', import.meta.url), {
      type: 'module',
    }))
    const finish = (result: MermaidResult) => {
      clearTimeout(timer)
      resolve(result)
    }
    const fail = (message: string) => {
      stopWorker()
      finish({ ok: false, message })
    }
    const timer = setTimeout(() => fail('The diagram took too long to draw.'), TIMEOUT_MS)
    active.onmessage = (event: MessageEvent<MermaidResult>) => finish(event.data)
    active.onerror = () => fail('The diagram renderer could not start.')
    active.postMessage({ source, palette: readPalette() })
  })
}

/**
 * Draws one diagram at a time in a worker, so the timeout covers a single diagram and a slow
 * one never blocks the UI. The worker lives only while there is something to draw. Resolves
 * to null when `signal` aborts before the diagram's turn.
 */
export function renderMermaid(
  source: string,
  signal: AbortSignal,
): Promise<MermaidResult | null> {
  pending += 1
  const result = tail
    .then(() => (signal.aborted ? null : draw(source)))
    .finally(() => {
      pending -= 1
      if (pending === 0) stopWorker()
    })
  tail = result.catch(() => undefined)
  return result
}
