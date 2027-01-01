import {
  DocumentWriteLocks,
  type DocumentLock,
} from '../documentOperations'
import { normalizeRelativePath } from './io'

export type WorkspaceLineEnding = '\n' | '\r\n' | '\r'

export type WorkspacePosition = { line: number; column: number }
export type WorkspaceSelection = {
  anchor: WorkspacePosition
  head: WorkspacePosition
}
export type WorkspaceScroll = {
  topLine: number
  topLineOffsetPx: number
  leftPx: number
}

export type WorkspaceDocument = {
  handle: string
  path: string
  languageId?: string
  lineEnding: WorkspaceLineEnding
  content: string
  savedContent: string
  savedContentHash: string
  fileHash: string
  version: number
  dirty: boolean
  loading: boolean
  saving: boolean
  readOnly: boolean
  cursor: WorkspacePosition
  selections: WorkspaceSelection[]
  scroll: WorkspaceScroll
}

export type WorkspaceDocumentInput = {
  path: string
  languageId?: string
  lineEnding?: WorkspaceLineEnding
  readOnly?: boolean
  activate?: boolean
  focus?: boolean
}

export type WorkspaceReveal = {
  handle?: string
  path?: string
  line: number
  column?: number
  endLine?: number
  endColumn?: number
  focus?: boolean
  token?: number
}

export type WorkspaceLockOptions = { owner: string; reason: string }
export type WorkspaceApplyHoldOptions = WorkspaceLockOptions & {
  requireClean?: boolean
}
export type WorkspaceApplyHold = {
  token: string
  paths: string[]
  owner: string
  reason: string
}
type ApplyHoldRecord = {
  hold: WorkspaceApplyHold
  locks: DocumentLock[]
}

export type WorkspaceEvent = {
  type: 'open' | 'close' | 'active' | 'content' | 'save' | 'state'
  document: WorkspaceDocument
  previousContent?: string
  previousVersion?: number
}

type Listener = (event: WorkspaceEvent) => void

function snapshot(document: WorkspaceDocument): WorkspaceDocument {
  return {
    ...document,
    selections: document.selections.map((selection) => ({
      anchor: { ...selection.anchor },
      head: { ...selection.head },
    })),
    scroll: { ...document.scroll },
  }
}

function position(line: number, column = 1): WorkspacePosition {
  return { line: Math.max(1, Math.floor(line)), column: Math.max(1, Math.floor(column)) }
}

function clampPosition(text: string, target: WorkspacePosition): WorkspacePosition {
  const lines = text.split('\n')
  const line = Math.min(Math.max(1, target.line), lines.length)
  const column = Math.min(
    Math.max(1, target.column),
    lines[line - 1].length + 1,
  )
  return { line, column }
}

export class EditorWorkspaceService {
  readonly locks: DocumentWriteLocks
  private documents = new Map<string, WorkspaceDocument>()
  private handles = new Map<string, string>()
  private activeHandle: string | null = null
  private listeners = new Set<Listener>()
  private sequence = 0
  private holdSequence = 0
  private mutationTail: Promise<unknown> = Promise.resolve()
  private applyHolds = new Map<string, ApplyHoldRecord>()
  private applyHoldByPath = new Map<string, string>()

  constructor(locks = new DocumentWriteLocks()) {
    this.locks = locks
    this.locks.subscribe((event) => {
      if (event.type === 'lost' || event.type === 'released') {
        this.handleApplyHoldLockLoss(event.path)
      }
    })
  }

  openDocument(input: WorkspaceDocumentInput): WorkspaceDocument {
    const path = normalizeRelativePath(input.path)
    if (!path) throw new Error(`invalid project-relative path: ${input.path}`)
    const existingHandle = this.handles.get(path)
    if (existingHandle) {
      if (input.activate !== false) this.activateDocument(existingHandle)
      return this.documents.get(existingHandle)!
    }
    if (this.applyHoldByPath.has(path)) {
      throw new Error(`document apply hold is active: ${path}`)
    }
    const handle = `document-${++this.sequence}`
    const document: WorkspaceDocument = {
      handle,
      path,
      languageId: input.languageId,
      lineEnding: input.lineEnding ?? '\n',
      content: '',
      savedContent: '',
      savedContentHash: '',
      fileHash: '',
      version: 1,
      dirty: false,
      loading: true,
      saving: false,
      readOnly: input.readOnly ?? false,
      cursor: position(1),
      selections: [{ anchor: position(1), head: position(1) }],
      scroll: { topLine: 1, topLineOffsetPx: 0, leftPx: 0 },
    }
    this.documents.set(handle, document)
    this.handles.set(path, handle)
    if (input.activate !== false) this.activeHandle = handle
    this.emit('open', document)
    return document
  }

  activateDocument(handle: string): WorkspaceDocument {
    const document = this.requireDocument(handle)
    this.activeHandle = handle
    this.emit('active', document)
    return document
  }

  closeDocument(handleOrPath: string): boolean {
    const handle = this.handles.get(handleOrPath) ?? handleOrPath
    const document = this.documents.get(handle)
    if (!document) return false
    if (this.applyHoldByPath.has(document.path)) return false
    this.locks.lose(document.path)
    this.documents.delete(handle)
    this.handles.delete(document.path)
    if (this.activeHandle === handle) this.activeHandle = null
    this.emit('close', document)
    return true
  }

  /** Follows a rename on disk. The handle and any unsaved text are kept. */
  renameDocument(handleOrPath: string, nextPath: string): boolean {
    const handle = this.handles.get(handleOrPath) ?? handleOrPath
    const document = this.documents.get(handle)
    const path = normalizeRelativePath(nextPath)
    if (!document || !path || document.path === path) return false
    if (this.handles.has(path)) this.closeDocument(path)
    this.locks.lose(document.path)
    this.emit('close', document)
    this.handles.delete(document.path)
    document.path = path
    this.handles.set(path, handle)
    this.emit('open', document)
    return true
  }

  getDocument(handleOrPath: string): WorkspaceDocument | undefined {
    const handle = this.handles.get(handleOrPath) ?? handleOrPath
    return this.documents.get(handle)
  }

  getActiveDocument(): WorkspaceDocument | undefined {
    return this.activeHandle ? this.documents.get(this.activeHandle) : undefined
  }

  getOpenTextDocuments(): WorkspaceDocument[] {
    return [...this.documents.values()]
  }

  /**
   * A write lock only keeps other writers away. The editor buffer stays
   * editable while a save or a format holds it, so the text must still land
   * here; otherwise a later save would write an older version of the file.
   */
  updateContent(handleOrPath: string, content: string): WorkspaceDocument {
    const document = this.requireDocument(handleOrPath)
    if (
      document.readOnly ||
      this.applyHoldByPath.has(document.path) ||
      content === document.content
    ) {
      return document
    }
    const previousContent = document.content
    const previousVersion = document.version
    document.content = content
    document.version += 1
    document.dirty = content !== document.savedContent
    this.emit('content', document, previousContent, previousVersion)
    return document
  }

  async setSavedContent(
    handleOrPath: string,
    input: {
      content: string
      fileHash: string
      lineEnding?: WorkspaceLineEnding
    },
  ): Promise<WorkspaceDocument> {
    const document = this.requireDocument(handleOrPath)
    const previousContent = document.content
    const previousVersion = document.version
    document.content = input.content
    document.savedContent = input.content
    document.fileHash = input.fileHash
    document.savedContentHash = input.fileHash
    document.lineEnding = input.lineEnding ?? document.lineEnding
    document.dirty = false
    document.loading = false
    this.emit(
      document.content !== previousContent ? 'content' : 'state',
      document,
      previousContent,
      previousVersion,
    )
    return document
  }

  setCursor(handleOrPath: string, cursor: WorkspacePosition): void {
    const document = this.requireDocument(handleOrPath)
    document.cursor = clampPosition(document.content, cursor)
    this.emit()
  }

  setSelection(
    handleOrPath: string,
    selections: WorkspaceSelection[],
  ): void {
    const document = this.requireDocument(handleOrPath)
    document.selections = selections.map((selection) => ({
      anchor: clampPosition(document.content, selection.anchor),
      head: clampPosition(document.content, selection.head),
    }))
    this.emit()
  }

  setScroll(handleOrPath: string, scroll: WorkspaceScroll): void {
    const document = this.requireDocument(handleOrPath)
    document.scroll = { ...scroll }
    this.emit()
  }

  getCursor(handleOrPath: string): WorkspacePosition {
    return { ...this.requireDocument(handleOrPath).cursor }
  }

  getSelection(handleOrPath: string): WorkspaceSelection[] {
    return this.requireDocument(handleOrPath).selections.map((selection) => ({
      anchor: { ...selection.anchor },
      head: { ...selection.head },
    }))
  }

  getScroll(handleOrPath: string): WorkspaceScroll {
    return { ...this.requireDocument(handleOrPath).scroll }
  }

  reveal(input: WorkspaceReveal): WorkspacePosition {
    const handle = input.handle ?? this.handles.get(input.path ?? '')
    if (!handle) throw new Error('document is not open')
    const document = this.documents.get(handle)!
    this.activeHandle = handle
    const target = clampPosition(document.content, position(input.line, input.column))
    const end = input.endLine || input.endColumn
      ? clampPosition(
          document.content,
          position(input.endLine ?? target.line, input.endColumn ?? target.column),
        )
      : target
    document.cursor = target
    document.selections = [{ anchor: target, head: end }]
    this.emit()
    return target
  }

  async acquireDocumentWriteLock(
    handleOrPath: string,
    options: WorkspaceLockOptions,
  ): Promise<DocumentLock> {
    const document = this.requireDocument(handleOrPath)
    return this.locks.acquire(document.path, `${options.owner}: ${options.reason}`)
  }

  releaseDocumentWriteLock(token: string): boolean {
    for (const record of this.applyHolds.values()) {
      const lock = record.locks.find((candidate) => candidate.token === token)
      if (lock) {
        this.handleApplyHoldLockLoss(lock.path)
        return true
      }
    }
    return this.locks.release(token)
  }

  async acquireDocumentApplyHold(
    handleOrPaths: string | string[],
    options: WorkspaceApplyHoldOptions,
  ): Promise<WorkspaceApplyHold> {
    const inputs = Array.isArray(handleOrPaths) ? handleOrPaths : [handleOrPaths]
    const paths: string[] = []
    for (const input of inputs) {
      const path = this.getDocument(input)?.path ?? normalizeRelativePath(input)
      if (!path) throw new Error('apply hold requires valid project-relative paths')
      if (!paths.includes(path)) paths.push(path)
    }
    if (paths.length === 0) {
      throw new Error('apply hold requires valid project-relative paths')
    }
    if (paths.some((path) => this.applyHoldByPath.has(path))) {
      throw new Error(`document apply hold is already active: ${paths[0]}`)
    }
    const documents = paths.map((path) => this.getDocument(path))
    if (
      options.requireClean !== false &&
      documents.some((document) => document?.dirty)
    ) {
      throw new Error('dirty document cannot enter an apply hold')
    }
    const locks: DocumentLock[] = []
    try {
      for (const document of documents) {
        if (document) {
          locks.push(
            this.locks.acquire(
              document.path,
              `${options.owner}: ${options.reason}`,
            ),
          )
        }
      }
    } catch (error) {
      for (const lock of locks) this.locks.release(lock.token)
      throw error
    }
    const hold: WorkspaceApplyHold = {
      token: `document-apply-hold-${++this.holdSequence}`,
      paths,
      owner: options.owner,
      reason: options.reason,
    }
    this.applyHolds.set(hold.token, { hold, locks })
    for (const path of paths) this.applyHoldByPath.set(path, hold.token)
    this.emitApplyHold(hold)
    return { ...hold, paths: [...paths] }
  }

  releaseDocumentApplyHold(token: string): boolean {
    const record = this.applyHolds.get(token)
    if (!record) return false
    this.applyHolds.delete(token)
    for (const path of record.hold.paths) this.applyHoldByPath.delete(path)
    for (const lock of record.locks) this.locks.release(lock.token)
    this.emitApplyHold(record.hold)
    return true
  }

  isDocumentApplyHeld(handleOrPath: string): boolean {
    const path = this.getDocument(handleOrPath)?.path ?? normalizeRelativePath(handleOrPath)
    return path ? this.applyHoldByPath.has(path) : false
  }

  applyHoldReason(handleOrPath: string): string | null {
    const path = this.getDocument(handleOrPath)?.path ?? normalizeRelativePath(handleOrPath)
    const token = path ? this.applyHoldByPath.get(path) : undefined
    return token ? this.applyHolds.get(token)?.hold.reason ?? null : null
  }

  effectiveWritable(handleOrPath: string): boolean {
    const document = this.requireDocument(handleOrPath)
    return !document.readOnly && this.locks.effectiveWritable(document.path, true)
  }

  async saveDocument(
    handleOrPath: string,
    writer: (input: {
      content: string
      expectedHash: string
    }) => Promise<{ fileHash: string }>,
  ): Promise<{ content: string; fileHash: string; savedContentHash: string }> {
    const document = this.requireDocument(handleOrPath)
    if (document.saving) throw new Error('document save is already in flight')
    if (document.readOnly) throw new Error('document is read-only')
    document.saving = true
    this.emit()
    const run = this.mutationTail.then(async () => {
      const current = this.requireDocument(handleOrPath)
      const lock = await this.acquireDocumentWriteLock(handleOrPath, {
        owner: 'editor',
        reason: 'save',
      })
      current.saving = true
      const content = current.content
      this.emit()
      try {
        if (!this.documents.has(current.handle) || this.locks.reason(current.path) === null) {
          throw new Error('document write lock was lost')
        }
        const result = await writer({
          content,
          expectedHash: current.fileHash,
        })
        if (!this.documents.has(current.handle)) {
          throw new Error('document closed during save')
        }
        if (this.locks.reason(current.path) === null) {
          throw new Error('document write lock was lost')
        }
        current.savedContent = content
        current.fileHash = result.fileHash
        current.savedContentHash = result.fileHash
        current.dirty = current.content !== content
        this.emit('save', current)
        return {
          content,
          fileHash: result.fileHash,
          savedContentHash: result.fileHash,
        }
      } finally {
        current.saving = false
        this.locks.release(lock.token)
        this.emit()
      }
    })
    this.mutationTail = run.catch(() => {
      document.saving = false
      this.emit()
      return undefined
    })
    return run
  }

  async savedContentHash(handleOrPath: string): Promise<string> {
    // Engine's fileHash is computed over the exact saved disk bytes. The
    // buffer is LF-normalized, so recomputing here would lose BOM/EOL identity.
    return this.requireDocument(handleOrPath).savedContentHash
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  private handleApplyHoldLockLoss(path: string): void {
    const token = this.applyHoldByPath.get(path)
    if (!token) return
    const record = this.applyHolds.get(token)
    if (!record) return
    this.applyHolds.delete(token)
    for (const heldPath of record.hold.paths) {
      this.applyHoldByPath.delete(heldPath)
    }
    for (const lock of record.locks) {
      if (lock.path !== path) this.locks.release(lock.token)
    }
    this.emitApplyHold(record.hold)
  }

  private emitApplyHold(hold: WorkspaceApplyHold): void {
    for (const path of hold.paths) {
      const document = this.getDocument(path)
      if (document) this.emit('state', document)
    }
  }

  private requireDocument(handleOrPath: string): WorkspaceDocument {
    const handle = this.handles.get(handleOrPath) ?? handleOrPath
    const document = this.documents.get(handle)
    if (!document) throw new Error(`document is not open: ${handleOrPath}`)
    return document
  }

  private emit(
    type: WorkspaceEvent['type'] = 'state',
    document?: WorkspaceDocument,
    previousContent?: string,
    previousVersion?: number,
  ) {
    const target = document ?? (this.activeHandle ? this.documents.get(this.activeHandle) : undefined)
    if (!target) return
    const event: WorkspaceEvent = {
      type,
      document: snapshot(target),
      previousContent,
      previousVersion,
    }
    for (const listener of this.listeners) listener(event)
  }
}
