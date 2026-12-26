import {
  sendEditorLspCommand,
  startEditorLsp,
  stopEditorLsp,
  subscribeEditorLsp,
  setEditorLspTrust,
} from './api'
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
  private diagnostics = new Map<string, LspDiagnostic[]>()
  private listeners = new Set<Listener>()
  private subscribed = false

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
    return this.diagnostics.get(pathToUri(this.root, path)) ?? []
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
    const command: EditorLspCommand = {
      change: { path, version, changes: [change] },
    }
    await sendEditorLspCommand(serverId, command)
    document.version = version
    document.text = text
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
  }

  private handle(envelope: EditorLspEventEnvelope) {
    const kind = eventKind(envelope.event)
    if (kind === 'ready') {
      this.ready.add(envelope.serverId)
    } else if (kind === 'error' || kind === 'closed') {
      this.ready.delete(envelope.serverId)
      this.documents.delete(envelope.serverId)
    } else if (kind === 'notification') {
      const notification = eventValue(envelope.event, kind) as
        | { method?: string; params?: unknown }
        | undefined
      if (notification?.method === 'textDocument/publishDiagnostics') {
        const params = notification.params as
          | { uri?: string; diagnostics?: Array<Record<string, unknown>> }
          | undefined
        if (params?.uri && Array.isArray(params.diagnostics)) {
          const diagnostics = params.diagnostics
            .map((diagnostic) => ({
              uri: params.uri ?? '',
              message: String(diagnostic.message ?? ''),
              severity: Number(diagnostic.severity ?? 1),
              range: diagnostic.range as LspDiagnostic['range'],
              version: typeof diagnostic.version === 'number'
                ? diagnostic.version
                : undefined,
            }))
          this.diagnostics.set(params.uri, diagnostics)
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
