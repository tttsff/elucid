import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  capDormantRecords,
  clearDormantTerminals,
  loadDormantTerminals,
  saveDormantTerminals,
  TERMINAL_HISTORY_STORAGE_KEY,
  upsertDormantTerminal,
  type DormantTerminalRecord,
} from './historyStore'
import {
  TERMINAL_HISTORY_MAX_AGE_MS,
  TERMINAL_HISTORY_MAX_PER_TAB,
} from './history'

function record(id: string, data: string, savedAtMs = Date.now()): DormantTerminalRecord {
  return { id, title: `Terminal ${id}`, cwd: '/repo', history: { data, savedAtMs } }
}

beforeEach(() => {
  vi.useRealTimers()
  window.localStorage.clear()
})

describe('terminal history store', () => {
  it('saves and loads records per project and clears them', () => {
    const first = record('a', 'one\ntwo')
    const second = record('b', 'other')
    saveDormantTerminals('/repo', [first])
    saveDormantTerminals('/other', [second])
    expect(loadDormantTerminals('/repo')).toEqual([first])
    expect(loadDormantTerminals('/other')).toEqual([second])
    clearDormantTerminals('/repo')
    expect(loadDormantTerminals('/repo')).toEqual([])
    expect(loadDormantTerminals('/other')).toHaveLength(1)
    clearDormantTerminals()
    expect(window.localStorage.getItem(TERMINAL_HISTORY_STORAGE_KEY)).toBeNull()
  })

  it('caps per-tab size, drops expired entries and keeps the newest first', () => {
    const now = Date.now()
    const long = 'x'.repeat(TERMINAL_HISTORY_MAX_PER_TAB + 50)
    const capped = capDormantRecords(
      [
        record('old', 'stale', now - TERMINAL_HISTORY_MAX_AGE_MS - 1),
        record('small', 'small', now - 100),
        record('big', long, now),
      ],
      now,
    )
    expect(capped.map((item) => item.id)).toEqual(['big', 'small'])
    expect(capped[0]?.history.data).toHaveLength(TERMINAL_HISTORY_MAX_PER_TAB)
  })

  it('upserts by tab id and keeps the most recent snapshot', () => {
    const now = Date.now()
    const first = upsertDormantTerminal([], record('a', 'first', now - 10), now)
    const second = upsertDormantTerminal(first, record('a', 'second', now), now)
    expect(second).toHaveLength(1)
    expect(second[0]?.history.data).toBe('second')
    const third = upsertDormantTerminal(second, record('b', 'other', now), now)
    expect(third.map((item) => item.id)).toEqual(['b', 'a'])
  })

  it('survives corrupt storage without throwing', () => {
    window.localStorage.setItem(TERMINAL_HISTORY_STORAGE_KEY, '{not json')
    expect(loadDormantTerminals('/repo')).toEqual([])
    saveDormantTerminals('/repo', [record('a', 'ok')])
    expect(loadDormantTerminals('/repo')[0]?.history.data).toBe('ok')
  })
})
