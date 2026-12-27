import { describe, expect, it, vi } from 'vitest'
import { TerminalHistoryCapture, TERMINAL_HISTORY_MAX_PER_TAB } from './history'

describe('TerminalHistoryCapture', () => {
  it('captures, flushes, expires and enforces project bounds', () => {
    const capture = new TerminalHistoryCapture()
    capture.capture('one', 'x'.repeat(TERMINAL_HISTORY_MAX_PER_TAB + 10), 1)
    expect(capture.entriesSnapshot().get('one')?.data).toHaveLength(TERMINAL_HISTORY_MAX_PER_TAB)
    for (let index = 0; index < 9; index += 1) {
      capture.capture(`tab-${index}`, 'y'.repeat(TERMINAL_HISTORY_MAX_PER_TAB), index + 2)
    }
    expect(capture.entriesSnapshot().has('tab-0')).toBe(false)
    expect(capture.entriesSnapshot().size).toBe(8)
    capture.clear()
    capture.capture('old', 'old', 1)
    capture.capture('new', 'new', 8 * 24 * 60 * 60 * 1000)
    expect(capture.expire(8 * 24 * 60 * 60 * 1000 + 1)).toBe(1)
    expect(capture.entriesSnapshot().has('old')).toBe(false)
    expect(capture.entriesSnapshot().has('new')).toBe(true)
    const callback = vi.fn()
    capture.schedule('four', callback)
    capture.flush('four')
    expect(callback).not.toHaveBeenCalled()
    capture.clear()
    expect(capture.entriesSnapshot().size).toBe(0)
  })
})
