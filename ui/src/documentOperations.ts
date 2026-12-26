export type DocumentLock = {
  token: string
  path: string
  reason: string
}

export type DocumentLockEvent = {
  type: 'acquired' | 'released' | 'lost'
  path: string
  reason?: string
}

type Listener = (event: DocumentLockEvent) => void

/** Token-owned write locks. A lock can only be released by its owner token. */
export class DocumentWriteLocks {
  private locks = new Map<string, DocumentLock>()
  private listeners = new Set<Listener>()
  private sequence = 0

  acquire(path: string, reason: string): DocumentLock {
    const current = this.locks.get(path)
    if (current) {
      throw new Error(`document is write-locked: ${current.reason}`)
    }
    const lock = { token: `document-lock-${++this.sequence}`, path, reason }
    this.locks.set(path, lock)
    this.emit({ type: 'acquired', path, reason })
    return lock
  }

  release(token: string): boolean {
    const entry = [...this.locks.entries()].find(([, lock]) => lock.token === token)
    if (!entry) return false
    const [path, lock] = entry
    this.locks.delete(path)
    this.emit({ type: 'released', path, reason: lock.reason })
    return true
  }

  lose(path: string): boolean {
    const lock = this.locks.get(path)
    if (!lock) return false
    this.locks.delete(path)
    this.emit({ type: 'lost', path, reason: lock.reason })
    return true
  }

  reason(path: string): string | null {
    return this.locks.get(path)?.reason ?? null
  }

  effectiveWritable(path: string, baseWritable: boolean): boolean {
    return baseWritable && !this.locks.has(path)
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  private emit(event: DocumentLockEvent) {
    for (const listener of this.listeners) listener(event)
  }
}
