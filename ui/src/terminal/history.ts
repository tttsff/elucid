export const TERMINAL_HISTORY_IDLE_MS = 5000
export const TERMINAL_HISTORY_MAX_PER_TAB = 128 * 1024
export const TERMINAL_HISTORY_MAX_PER_PROJECT = 1024 * 1024
export const TERMINAL_HISTORY_MAX_AGE_MS = 7 * 24 * 60 * 60 * 1000

/** Remove terminal escape sequences and control characters for a plain-text view. */
export function stripTerminalAnsi(input: string): string {
  return input
    .replace(/\u001b\][^\u0007\u001b]*(?:\u0007|\u001b\\)/g, '')
    .replace(/\u001b[PX^_][\s\S]*?(?:\u001b\\|\u0007)/g, '')
    .replace(/\u001b\[[0-?]*[ -/]*[@-~]/g, '')
    .replace(/\u001b[()][0-9A-Za-z]/g, '')
    .replace(/\u001b[@-Z\\-_]/g, '')
    .replace(/\r/g, '')
    .replace(/\u0008/g, '')
    .replace(/[\u0000-\u0008\u000b-\u001f\u007f]/g, '')
}

export type DormantTerminalHistory = {
  data: string
  savedAtMs: number
}

export class TerminalHistoryCapture {
  private entries = new Map<string, DormantTerminalHistory>()
  private timers = new Map<string, ReturnType<typeof setTimeout>>()
  private onChange?: (entries: Map<string, DormantTerminalHistory>) => void

  constructor(onChange?: (entries: Map<string, DormantTerminalHistory>) => void) {
    this.onChange = onChange
  }

  capture(tabId: string, data: string, now = Date.now()): void {
    const bounded = data.slice(0, TERMINAL_HISTORY_MAX_PER_TAB)
    this.entries.set(tabId, { data: bounded, savedAtMs: now })
    this.enforceProjectBound()
    this.emit()
  }

  schedule(tabId: string, callback: () => void): void {
    const existing = this.timers.get(tabId)
    if (existing) clearTimeout(existing)
    this.timers.set(
      tabId,
      setTimeout(() => {
        this.timers.delete(tabId)
        callback()
      }, TERMINAL_HISTORY_IDLE_MS),
    )
  }

  flush(tabId: string): DormantTerminalHistory | undefined {
    const timer = this.timers.get(tabId)
    if (timer) clearTimeout(timer)
    this.timers.delete(tabId)
    return this.entries.get(tabId)
  }

  expire(now = Date.now()): number {
    let removed = 0
    for (const [tabId, entry] of this.entries) {
      if (entry.savedAtMs < now - TERMINAL_HISTORY_MAX_AGE_MS) {
        this.entries.delete(tabId)
        removed += 1
      }
    }
    this.enforceProjectBound()
    this.emit()
    return removed
  }

  clear(tabId?: string): void {
    if (tabId) {
      this.entries.delete(tabId)
      const timer = this.timers.get(tabId)
      if (timer) clearTimeout(timer)
      this.timers.delete(tabId)
    } else {
      for (const timer of this.timers.values()) clearTimeout(timer)
      this.timers.clear()
      this.entries.clear()
    }
    this.emit()
  }

  entriesSnapshot(): Map<string, DormantTerminalHistory> {
    return new Map(this.entries)
  }

  private enforceProjectBound(): void {
    let total = [...this.entries.values()].reduce((sum, entry) => sum + entry.data.length, 0)
    const entries = [...this.entries.entries()].sort((left, right) => left[1].savedAtMs - right[1].savedAtMs)
    for (const [tabId] of entries) {
      if (total <= TERMINAL_HISTORY_MAX_PER_PROJECT) break
      const entry = this.entries.get(tabId)
      this.entries.delete(tabId)
      total -= entry?.data.length ?? 0
    }
  }

  private emit(): void {
    this.onChange?.(this.entriesSnapshot())
  }
}
