import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  cancelCodeCompletion,
  codeComplete,
  getCodeCompletionStatus,
} from '../api'
import { useInlineCompletion } from './useInlineCompletion'

vi.mock('../api', () => ({
  getCodeCompletionStatus: vi.fn(),
  codeComplete: vi.fn(),
  cancelCodeCompletion: vi.fn(),
}))

const status = vi.mocked(getCodeCompletionStatus)
const complete = vi.mocked(codeComplete)
const cancel = vi.mocked(cancelCodeCompletion)

function answer(text: string, extra: Partial<{ cancelled: boolean; unavailable: string | null }> = {}) {
  return {
    requestId: 1,
    text,
    model: 'qwen2.5-coder:1.5b',
    cancelled: false,
    unavailable: null,
    ...extra,
  }
}

describe('useInlineCompletion', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    status.mockResolvedValue({
      available: true,
      providerId: 'ollama',
      providerName: 'Ollama',
      model: 'qwen2.5-coder:1.5b',
      message: null,
    })
    complete.mockResolvedValue(answer('total'))
    cancel.mockResolvedValue(undefined)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.clearAllMocks()
  })

  it('does nothing while the setting is off', async () => {
    const { result } = renderHook(() =>
      useInlineCompletion({ enabled: false, lspCompletionOpen: false }),
    )
    act(() => result.current.onEdit({ path: 'a.ts', language: null, doc: 'const x = ', head: 10 }))
    await act(() => vi.advanceTimersByTimeAsync(1000))
    expect(status).not.toHaveBeenCalled()
    expect(complete).not.toHaveBeenCalled()
  })

  it('debounces typing and shows the suggestion for the latest text', async () => {
    const { result } = renderHook(() =>
      useInlineCompletion({ enabled: true, lspCompletionOpen: false }),
    )
    await act(() => vi.advanceTimersByTimeAsync(0))
    act(() => result.current.onEdit({ path: 'a.ts', language: 'typescript', doc: 'const x = ', head: 10 }))
    act(() => result.current.onEdit({ path: 'a.ts', language: 'typescript', doc: 'const x = t', head: 11 }))
    expect(complete).not.toHaveBeenCalled()
    await act(() => vi.advanceTimersByTimeAsync(300))
    expect(complete).toHaveBeenCalledTimes(1)
    expect(complete.mock.calls[0][1]).toEqual({
      path: 'a.ts',
      prefix: 'const x = t',
      suffix: '',
      language: 'typescript',
    })
    expect(result.current.suggestion).toMatchObject({ from: 11, text: 'total', doc: 'const x = t' })
  })

  it('drops an answer that arrives after the user kept typing', async () => {
    let resolveFirst: (value: ReturnType<typeof answer>) => void = () => undefined
    complete.mockImplementationOnce(
      () => new Promise((resolve) => (resolveFirst = resolve)),
    )
    const { result } = renderHook(() =>
      useInlineCompletion({ enabled: true, lspCompletionOpen: false }),
    )
    act(() => result.current.onEdit({ path: 'a.ts', language: null, doc: 'let a = ', head: 8 }))
    await act(() => vi.advanceTimersByTimeAsync(300))
    act(() => result.current.onEdit({ path: 'a.ts', language: null, doc: 'let a = 1', head: 9 }))
    await act(async () => resolveFirst(answer('stale')))
    expect(result.current.suggestion).toBeNull()
    expect(cancel).toHaveBeenCalled()
  })

  it('skips secret files and explains when no local model is available', async () => {
    status.mockResolvedValue({
      available: false,
      providerId: null,
      providerName: null,
      model: null,
      message: 'No local model server is configured.',
    })
    const { result } = renderHook(() =>
      useInlineCompletion({ enabled: true, lspCompletionOpen: false }),
    )
    await act(() => vi.advanceTimersByTimeAsync(0))
    expect(result.current.notice).toBe('No local model server is configured.')
    act(() => result.current.onEdit({ path: '.env', language: null, doc: 'TOKEN=', head: 6 }))
    await act(() => vi.advanceTimersByTimeAsync(500))
    expect(complete).not.toHaveBeenCalled()
  })

  it('waits while the language-server completion list is open', async () => {
    const { result } = renderHook(() =>
      useInlineCompletion({ enabled: true, lspCompletionOpen: true }),
    )
    act(() => result.current.onEdit({ path: 'a.ts', language: null, doc: 'const x = ', head: 10 }))
    await act(() => vi.advanceTimersByTimeAsync(500))
    expect(complete).not.toHaveBeenCalled()
  })
})
