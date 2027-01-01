import {
  sendEditorLspCommand,
  startEditorLsp,
  stopEditorLsp,
  subscribeEditorLsp,
  setEditorLspTrust,
  readFile,
  writeFile,
} from './api'
import { detectLineEnding, fromLf, toLf } from './lineEndings'
import type {
  EditorLspCommand,
  EditorLspEventEnvelope,
  EditorLspTrustDecision,
} from './types'

export type LspDiagnostic = {
  uri: string
  message: string
  severity: number
  range?: {
    start: { line: number; character: number }
    end: { line: number; character: number }
  }
  version?: number
}

type DocumentState = { version: number; text: string; uri: string }
type Listener = () => void

export type CompletionItemView = {
  label: string
  kind?: number
  disabled?: boolean
  reason?: string
}
export type LspTextEdit = {
  range: {
    start: { line: number; character: number }
    end: { line: number; character: number }
  }
  text: string
}

export type CompletionState = {
  token: number
  serverId: string
  path: string
  position: { line: number; character: number }
  items: CompletionItemView[]
  resolved?: unknown
  error?: string
}

function eventKind(event: unknown): string | null {
  if (typeof event === 'string') return event
  if (event && typeof event === 'object') return Object.keys(event)[0] ?? null
  return null
}

function eventValue(event: unknown, kind: string): unknown {
  if (!event || typeof event !== 'object') return undefined
  return (event as Record<string, unknown>)[kind]
}

function positionAt(text: string, offset: number) {
  const lineStart = text.lastIndexOf('\n', Math.max(0, offset - 1)) + 1
  return {
    line: text.slice(0, lineStart).split('\n').length - 1,
    // JavaScript strings already use UTF-16 code units.
    character: offset - lineStart,
  }
}

function offsetAt(text: string, position: { line: number; character: number }) {
  const lines = text.split('\n')
  if (position.line < 0 || position.line >= lines.length) return null
  const lineStart = lines
    .slice(0, position.line)
    .reduce((total, line) => total + line.length + 1, 0)
  const offset = lineStart + position.character
  return offset <= text.length ? offset : null
}

function changeBetween(before: string, after: string) {
  if (before === after) return null
  let prefix = 0
  while (
    prefix < before.length &&
    prefix < after.length &&
    before[prefix] === after[prefix]
  ) {
    prefix += 1
  }
  let suffix = 0
  while (
    suffix < before.length - prefix &&
    suffix < after.length - prefix &&
    before[before.length - 1 - suffix] === after[after.length - 1 - suffix]
  ) {
    suffix += 1
  }
  return {
    range: {
      start: positionAt(before, prefix),
      end: positionAt(before, before.length - suffix),
    },
    text: after.slice(prefix, after.length - suffix),
  }
}

function pathToUri(root: string, path: string): string {
  const normalizedRoot = root.replace(/\\/g, '/').replace(/\/$/, '')
  const encoded = path
    .split('/')
    .map((part) => encodeURIComponent(part))
    .join('/')
  return `file://${normalizedRoot}/${encoded}`
}

function pathFromUri(root: string, uri: string): string | null {
  const prefix = `file://${root.replace(/\/$/, '')}/`
  if (!uri.startsWith(prefix)) return null
  return decodeURIComponent(uri.slice(prefix.length))
}

function languageId(language: string | null): string | null {
  switch (language) {
    case 'ts':
    case 'typescript':
      return 'typescript'
    case 'tsx':
      return 'typescriptreact'
    case 'js':
    case 'javascript':
      return 'javascript'
    case 'jsx':
      return 'javascriptreact'
    case 'py':
    case 'python':
      return 'python'
    case 'java':
      return 'java'
    case 'rs':
    case 'rust':
      return 'rust'
    case 'go':
      return 'go'
    default:
      return null
  }
}

/** Shared webview-side LSP state. The Engine remains the only process owner. */
export class EditorLspClient {
  private root = ''
  private ready = new Set<string>()
  private documents = new Map<string, Map<string, DocumentState>>()
  private diagnostics = new Map<
    string,
    { items: LspDiagnostic[]; truncated: boolean; version?: number }
  >()
  private listeners = new Set<Listener>()
  private subscribed = false
  private completions = new Map<number, CompletionState>()
  private requestSequence = 0
  private capabilities = new Map<string, unknown>()
  private documentChangeHandler:
    | ((serverId: string, path: string, text: string) => void | Promise<void>)
    | undefined
  private pendingRequests = new Map<
    number,
    {
      resolve: (value: unknown) => void
      reject: (reason: unknown) => void
      timeout: ReturnType<typeof setTimeout>
    }
  >()

  setProjectRoot(root: string) {
    if (this.root === root) return
    this.root = root
    this.ready.clear()
    this.documents.clear()
    this.diagnostics.clear()
    this.emit()
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  readyServers(): string[] {
    return [...this.ready].sort()
  }

  diagnosticsFor(path: string): LspDiagnostic[] {
    return this.diagnostics.get(pathToUri(this.root, path))?.items ?? []
  }

  diagnosticsStateFor(
    path: string,
  ): { items: LspDiagnostic[]; truncated: boolean } {
    const state = this.diagnostics.get(pathToUri(this.root, path))
    return { items: state?.items ?? [], truncated: state?.truncated ?? false }
  }

  async connect(): Promise<void> {
    if (this.subscribed) return
    this.subscribed = true
    try {
      await subscribeEditorLsp((envelope: EditorLspEventEnvelope) =>
        this.handle(envelope),
      )
    } catch (error) {
      this.subscribed = false
      throw error
    }
  }

  async start(serverId: string): Promise<void> {
    await this.connect()
    await startEditorLsp(serverId)
  }

  async stop(serverId: string): Promise<void> {
    await stopEditorLsp(serverId)
    this.ready.delete(serverId)
    this.documents.delete(serverId)
    this.emit()
  }

  async setTrust(
    serverId: string,
    decision: EditorLspTrustDecision,
  ): Promise<void> {
    await setEditorLspTrust(serverId, decision)
    if (decision === 'declined') {
      this.ready.delete(serverId)
      this.documents.delete(serverId)
      this.emit()
    }
  }

  sendCommand(serverId: string, command: EditorLspCommand): Promise<void> {
    return sendEditorLspCommand(serverId, command)
  }

  setDocumentChangeHandler(
    handler:
      | ((serverId: string, path: string, text: string) => void | Promise<void>)
      | undefined,
  ): void {
    this.documentChangeHandler = handler
  }

  uriForPath(path: string): string {
    return pathToUri(this.root, path)
  }

  pathForUri(uri: string): string | null {
    return pathFromUri(this.root, uri)
  }

  rememberDocument(
    serverId: string,
    document: { path: string; version: number; content: string },
  ): void {
    const documents = this.documents.get(serverId) ?? new Map()
    documents.set(document.path, {
      version: document.version,
      text: document.content,
      uri: pathToUri(this.root, document.path),
    })
    this.documents.set(serverId, documents)
  }

  forgetDocument(serverId: string, path: string): void {
    this.documents.get(serverId)?.delete(path)
    this.diagnostics.delete(pathToUri(this.root, path))
  }

  supportsDidSave(serverId: string): boolean {
    const capabilities = this.capabilities.get(serverId) as
      | { textDocumentSync?: { save?: unknown } | number }
      | undefined
    const sync = capabilities?.textDocumentSync
    return Boolean(sync && typeof sync === 'object' && sync.save)
  }

  async openDocument(
    serverId: string,
    path: string,
    language: string | null,
    text: string,
  ): Promise<boolean> {
    const languageIdValue = languageId(language)
    if (!this.ready.has(serverId) || !languageIdValue) return false
    const documents = this.documents.get(serverId) ?? new Map()
    if (documents.has(path)) return true
    const uri = pathToUri(this.root, path)
    const command: EditorLspCommand = {
      open: {
        path,
        languageId: languageIdValue,
        version: 1,
        text,
      },
    }
    await sendEditorLspCommand(serverId, command)
    documents.set(path, { version: 1, text, uri })
    this.documents.set(serverId, documents)
    return true
  }

  async changeDocument(
    serverId: string,
    path: string,
    text: string,
  ): Promise<boolean> {
    const document = this.documents.get(serverId)?.get(path)
    if (!document || document.text === text) return false
    const change = changeBetween(document.text, text)
    if (!change) return false
    const version = document.version + 1
    const uri = pathToUri(this.root, path)
    if (this.diagnostics.get(uri)?.version === undefined) {
      this.diagnostics.delete(uri)
    }
    if (this.documentChangeHandler) {
      await this.documentChangeHandler(serverId, path, text)
      document.version = version
      document.text = text
      return true
    }
    const command: EditorLspCommand = {
      change: { path, version, changes: [change] },
    }
    await sendEditorLspCommand(serverId, command)
    document.version = version
    document.text = text
    for (const [token, completion] of this.completions) {
      if (completion.serverId === serverId && completion.path === path) {
        this.completions.delete(token)
      }
    }
    return true
  }

  async saveDocument(serverId: string, path: string): Promise<void> {
    if (!this.documents.get(serverId)?.has(path)) return
    await sendEditorLspCommand(serverId, { save: { path } })
  }

  async closeDocument(serverId: string, path: string): Promise<void> {
    if (!this.documents.get(serverId)?.has(path)) return
    await sendEditorLspCommand(serverId, { close: { path } })
    this.documents.get(serverId)?.delete(path)
    this.diagnostics.delete(pathToUri(this.root, path))
  }

  requestLsp<T>(
    serverId: string,
    method: string,
    params: unknown,
  ): Promise<T> {
    if (!this.ready.has(serverId)) {
      return Promise.reject(new Error('LSP server is not ready'))
    }
    const token = ++this.requestSequence
    return new Promise<T>((resolve, reject) => {
      const timeout = setTimeout(() => {
        this.pendingRequests.delete(token)
        reject(new Error(`LSP request ${method} timed out`))
      }, 10_000)
      this.pendingRequests.set(token, {
        resolve: (value) => resolve(value as T),
        reject,
        timeout,
      })
      void sendEditorLspCommand(serverId, {
        request: { requestId: token, method, params },
      }).catch((error) => {
        clearTimeout(timeout)
        this.pendingRequests.delete(token)
        reject(error)
      })
    })
  }

  async requestCompletion(
    serverId: string,
    path: string,
    position: { line: number; character: number },
  ): Promise<number> {
    if (!this.ready.has(serverId)) throw new Error('LSP server is not ready')
    const token = ++this.requestSequence
    const uri = pathToUri(this.root, path)
    await sendEditorLspCommand(serverId, {
      request: {
        requestId: token,
        method: 'textDocument/completion',
        params: { textDocument: { uri }, position },
      },
    })
    this.completions.set(token, {
      token,
      serverId,
      path,
      position,
      items: [],
    })
    return token
  }

  completion(token: number): CompletionState | undefined {
    return this.completions.get(token)
  }

  latestCompletion(path: string): CompletionState | undefined {
    return [...this.completions.values()]
      .reverse()
      .find((completion) => completion.path === path)
  }

  async resolveCompletion(token: number, index: number): Promise<void> {
    const completion = this.completions.get(token)
    if (!completion) throw new Error('completion token is unknown')
    await sendEditorLspCommand(completion.serverId, {
      request: {
        requestId: token,
        method: 'completionItem/resolve',
        params: { index },
      },
    })
  }

  private applyEditsToText(text: string, edits: LspTextEdit[]): string {
    const sorted = edits
      .map((edit) => ({
        ...edit,
        from: offsetAt(text, edit.range.start),
        to: offsetAt(text, edit.range.end),
      }))
      .filter((edit): edit is typeof edit & { from: number; to: number } =>
        edit.from !== null && edit.to !== null && edit.from <= edit.to,
      )
      .sort((left, right) => right.from - left.from)
    let updated = text
    for (const edit of sorted) {
      updated = updated.slice(0, edit.from) + edit.text + updated.slice(edit.to)
    }
    return updated
  }

  async applyTextEdits(
    serverId: string,
    path: string,
    edits: LspTextEdit[],
  ): Promise<string> {
    const document = this.documents.get(serverId)?.get(path)
    if (!document) throw new Error('document is not open')
    const text = this.applyEditsToText(document.text, edits)
    await this.changeDocument(serverId, path, text)
    return text
  }

  async renameDocument(
    serverId: string,
    path: string,
    position: { line: number; character: number },
    newName: string,
  ): Promise<Record<string, string>> {
    const uri = pathToUri(this.root, path)
    const edit = await this.requestLsp<{
      changes?: Record<string, LspTextEdit[]>
      documentChanges?: Array<{
        kind?: string
        textDocument?: { uri?: string }
        edits?: LspTextEdit[]
      }>
    } | null>(serverId, 'textDocument/rename', {
      textDocument: { uri },
      position,
      newName,
    })
    const byUri = new Map<string, LspTextEdit[]>()
    for (const [changeUri, edits] of Object.entries(edit?.changes ?? {})) {
      byUri.set(changeUri, [...(byUri.get(changeUri) ?? []), ...edits])
    }
    for (const change of edit?.documentChanges ?? []) {
      if (change.kind && change.kind !== 'update') {
        throw new Error('rename contains an unsupported resource operation')
      }
      const changeUri = change.textDocument?.uri
      if (changeUri) {
        byUri.set(changeUri, [
          ...(byUri.get(changeUri) ?? []),
          ...(change.edits ?? []),
        ])
      }
    }
    const targets = new Map<string, string>()
    const unopened = new Map<
      string,
      { content: string; fileHash: string; lineEnding: '\n' | '\r\n' | '\r' }
    >()
    for (const changeUri of byUri.keys()) {
      const target = pathFromUri(this.root, changeUri)
      if (!target) throw new Error('rename target is outside the project')
      targets.set(changeUri, target)
      if (!this.documents.get(serverId)?.has(target)) {
        const source = await readFile(target)
        unopened.set(changeUri, {
          content: toLf(source.content),
          fileHash: source.fileHash,
          lineEnding: detectLineEnding(source.content),
        })
      }
    }
    const updated: Record<string, string> = {}
    for (const [changeUri, target] of targets) {
      const edits = byUri.get(changeUri) ?? []
      if (this.documents.get(serverId)?.has(target)) {
        updated[target] = await this.applyTextEdits(serverId, target, edits)
      } else {
        const source = unopened.get(changeUri)
        if (!source) throw new Error('rename target could not be read')
        const updatedText = this.applyEditsToText(source.content, edits)
        await writeFile({
          path: target,
          content: fromLf(updatedText, source.lineEnding),
          expectedHash: source.fileHash,
          create: false,
        })
      }
    }
    return updated
  }

  /** `currentText` is the editor's text; edits for older text are refused. */
  async formatDocument(
    serverId: string,
    path: string,
    currentText?: () => string | undefined,
  ): Promise<string> {
    const uri = pathToUri(this.root, path)
    const before = this.documents.get(serverId)?.get(path)?.text
    const edits = await this.requestLsp<LspTextEdit[]>(
      serverId,
      'textDocument/formatting',
      {
        textDocument: { uri },
        options: { tabSize: 2, insertSpaces: true },
      },
    )
    if (
      before !== undefined &&
      (this.documents.get(serverId)?.get(path)?.text !== before ||
        (currentText && currentText() !== before))
    ) {
      throw new Error('The file changed while it was being formatted. Format it again.')
    }
    return this.applyTextEdits(serverId, path, edits ?? [])
  }

  async quickFix(
    serverId: string,
    path: string,
    range: LspTextEdit['range'],
    diagnostics: LspDiagnostic[],
  ): Promise<string | undefined> {
    const uri = pathToUri(this.root, path)
    const actions = await this.requestLsp<
      Array<{
        edit?: {
          changes?: Record<string, LspTextEdit[]>
          documentChanges?: Array<{
            textDocument?: { uri?: string }
            edits?: LspTextEdit[]
            kind?: string
          }>
        }
      }>
    >(serverId, 'textDocument/codeAction', {
      textDocument: { uri },
      range,
      context: { diagnostics, only: ['quickfix'] },
    })
    for (const action of actions ?? []) {
      const edits: LspTextEdit[] = []
      if (action.edit?.changes) {
        for (const [changeUri, changeEdits] of Object.entries(
          action.edit.changes,
        )) {
          if (changeUri === uri) edits.push(...changeEdits)
        }
      }
      for (const change of action.edit?.documentChanges ?? []) {
        if (change.kind && change.kind !== 'update') continue
        if (change.textDocument?.uri && change.textDocument.uri !== uri) continue
        edits.push(...(change.edits ?? []))
      }
      if (edits.length > 0) {
        return this.applyTextEdits(serverId, path, edits)
      }
    }
    return undefined
  }

  async applyCompletion(token: number): Promise<string> {
    const completion = this.completions.get(token)
    if (!completion?.resolved) throw new Error('completion was not resolved')
    const document = this.documents.get(completion.serverId)?.get(completion.path)
    if (!document) throw new Error('completion document is not open')
    const item = completion.resolved as {
      label?: string
      command?: unknown
      insertReplace?: unknown
      insertTextFormat?: number
      additionalTextEdits?: Array<{
        range: {
          start: { line: number; character: number }
          end: { line: number; character: number }
        }
        text: string
      }>
    }
    if (item.command || item.insertReplace || item.insertTextFormat === 2) {
      throw new Error('this completion item cannot be applied')
    }
    const label = item.label ?? ''
    const cursor = offsetAt(document.text, completion.position)
    if (cursor === null) throw new Error('completion position is invalid')
    let wordStart = cursor
    while (
      wordStart > 0 &&
      /[A-Za-z0-9_$]/.test(document.text[wordStart - 1] ?? '')
    ) {
      wordStart -= 1
    }
    const edits = [
      {
        range: {
          start: completion.position,
          end: completion.position,
        },
        text: label,
        from: wordStart,
        to: cursor,
      },
      ...(item.additionalTextEdits ?? []).map((edit) => ({
        ...edit,
        from: offsetAt(document.text, edit.range.start),
        to: offsetAt(document.text, edit.range.end),
      })),
    ]
    let text = document.text
    const sorted = edits
      .map((edit) => ({ ...edit, from: edit.from ?? offsetAt(text, edit.range.start), to: edit.to ?? offsetAt(text, edit.range.end) }))
      .filter((edit): edit is typeof edit & { from: number; to: number } => edit.from !== null && edit.to !== null)
      .sort((left, right) => right.from - left.from)
    for (const edit of sorted) {
      text = text.slice(0, edit.from) + edit.text + text.slice(edit.to)
    }
    await this.changeDocument(completion.serverId, completion.path, text)
    return text
  }

  private handle(envelope: EditorLspEventEnvelope) {
    const kind = eventKind(envelope.event)
    if (kind === 'ready') {
      this.ready.add(envelope.serverId)
      const ready = eventValue(envelope.event, kind) as
        | { capabilities?: unknown }
        | undefined
      this.capabilities.set(envelope.serverId, ready?.capabilities)
    } else if (kind === 'error' || kind === 'closed') {
      this.ready.delete(envelope.serverId)
      this.documents.delete(envelope.serverId)
    } else if (kind === 'response') {
      const response = eventValue(envelope.event, kind) as
        | { requestId?: number; result?: unknown; error?: unknown }
        | undefined
      if (typeof response?.requestId === 'number') {
        const pending = this.pendingRequests.get(response.requestId)
        if (pending) {
          clearTimeout(pending.timeout)
          this.pendingRequests.delete(response.requestId)
          if (response.error) pending.reject(response.error)
          else pending.resolve(response.result)
        }
      }
    } else if (kind === 'notification') {
      const notification = eventValue(envelope.event, kind) as
        | { method?: string; params?: unknown }
        | undefined
      if (notification?.method === 'elucid/completionReady') {
        const params = notification.params as
          | { token?: number; items?: CompletionItemView[]; error?: string }
          | undefined
        if (typeof params?.token === 'number') {
          const completion = this.completions.get(params.token)
          if (completion) {
            completion.items = params.items ?? []
            completion.error = params.error
          }
        }
      } else if (notification?.method === 'elucid/completionResolved') {
        const params = notification.params as
          | { token?: number; item?: unknown; error?: string }
          | undefined
        if (typeof params?.token === 'number') {
          const completion = this.completions.get(params.token)
          if (completion) {
            completion.resolved = params.item
            completion.error = params.error
          }
        }
      }
      if (notification?.method === 'textDocument/publishDiagnostics') {
        const params = notification.params as
          | {
              uri?: string
              diagnostics?: Array<Record<string, unknown>>
              version?: number
            }
          | undefined
        if (params?.uri && Array.isArray(params.diagnostics)) {
          const uri = params.uri
          if (!pathFromUri(this.root, uri)) return
          const document = [...this.documents.values()]
            .flatMap((documents) => [...documents.values()])
            .find((candidate) => candidate.uri === uri)
          if (!document) return
          if (
            typeof params.version === 'number' &&
            params.version !== document.version
          ) {
            return
          }
          const diagnostics = params.diagnostics.flatMap((diagnostic) => {
            const range = diagnostic.range as LspDiagnostic['range'] | undefined
            if (
              range &&
              (!Number.isInteger(range.start.line) ||
                !Number.isInteger(range.start.character) ||
                !Number.isInteger(range.end.line) ||
                !Number.isInteger(range.end.character) ||
                range.start.line < 0 ||
                range.start.character < 0 ||
                range.end.line < 0 ||
                range.end.character < 0 ||
                range.start.line > range.end.line ||
                (range.start.line === range.end.line &&
                  range.start.character > range.end.character))
            ) {
              return []
            }
            return [
              {
                uri,
                message: String(diagnostic.message ?? ''),
                severity: Number(diagnostic.severity ?? 1),
                range,
                version:
                  typeof diagnostic.version === 'number'
                    ? diagnostic.version
                    : undefined,
              },
            ]
          })
          const truncated = diagnostics.length > 500
          const items = diagnostics.slice(0, 500)
          const previous = this.diagnostics.get(uri)
          const nextItems = previous && diagnostics.length === 0 ? [] : items
          const next: typeof previous extends infer T ? T : never = {
            items: nextItems,
            truncated: truncated || (previous?.truncated ?? false),
            version: params.version,
          }
          this.diagnostics.set(uri, next)
          let total = 0
          for (const [key, state] of this.diagnostics) {
            total += state.items.length
            if (total > 5000) {
              this.diagnostics.delete(key)
              next.truncated = true
            }
          }
        }
      }
    }
    this.emit()
  }

  private emit() {
    for (const listener of this.listeners) listener()
  }
}

export const editorLspClient = new EditorLspClient()
