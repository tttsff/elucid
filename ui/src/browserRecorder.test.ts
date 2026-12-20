import { readFileSync } from 'node:fs'
import { JSDOM } from 'jsdom'
import { describe, expect, it } from 'vitest'

const recorderSource = readFileSync('../agents/browser/recorder.js', 'utf8')

type RecorderCall = {
  url: string
  body: string | null
}

function installRecorder(html: string) {
  const dom = new JSDOM(html, {
    url: 'http://localhost/',
    runScripts: 'outside-only',
    pretendToBeVisual: true,
  })
  const { window } = dom
  const calls: RecorderCall[] = []
  const recorderWindow = window as unknown as {
    __ENGINE_RECORDER__?: unknown
  }
  recorderWindow.__ENGINE_RECORDER__ = {
    token: 'test-token',
    events: '/_engine/events',
    values: false,
    config: '/_engine/config',
    adapters: [],
  }
  window.fetch = ((input: unknown, init?: { body?: unknown }) => {
    calls.push({
      url: String(input),
      body: typeof init?.body === 'string' ? init.body : null,
    })
    return Promise.resolve({
      ok: true,
      json: async () => ({ valuesMode: false }),
    })
  }) as typeof window.fetch
  window.eval(recorderSource)
  return { dom, window, calls }
}

async function actionStarted(calls: RecorderCall[]) {
  await new Promise((resolve) => setTimeout(resolve, 20))
  for (const call of calls) {
    if (!call.body) continue
    try {
      const event = JSON.parse(call.body) as { type?: string; label?: string }
      if (event.type === 'action_started') return event.label ?? null
    } catch {
      // Event bodies are JSON; ignore anything else.
    }
  }
  return null
}

describe('browser recorder target labels', () => {
  it('uses the nearest interactive ancestor when the clicked target is an icon span', async () => {
    const { window, calls } = installRecorder(
      '<details><summary aria-label="Open menu"><span id="icon"></span></summary></details>',
    )
    window.document
      .getElementById('icon')
      ?.dispatchEvent(new window.MouseEvent('click', { bubbles: true }))
    expect(await actionStarted(calls)).toBe('Click "Open menu"')
    window.dispatchEvent(new window.Event('pagehide'))
    window.close()
  })

  it('ignores decorative aria-hidden text in an interactive control label', async () => {
    const { window, calls } = installRecorder(
      '<button type="button"><span id="button-text">Tjänster</span><span aria-hidden="true">→</span></button>',
    )
    window.document
      .getElementById('button-text')
      ?.dispatchEvent(new window.MouseEvent('click', { bubbles: true }))
    expect(await actionStarted(calls)).toBe('Click "Tjänster"')
    window.dispatchEvent(new window.Event('pagehide'))
    window.close()
  })
})
