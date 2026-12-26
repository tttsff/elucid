import type { EditorLspClient } from '../lspClient'
import {
  EditorWorkspaceService,
  type WorkspaceDocument,
  type WorkspaceEvent,
} from '../workspace/editorWorkspace'

export type LspControllerClient = Pick<
  EditorLspClient,
  | 'sendCommand'
  | 'readyServers'
  | 'supportsDidSave'
  | 'subscribe'
  | 'setDocumentChangeHandler'
  | 'rememberDocument'
  | 'forgetDocument'
>

type SentDocument = { text: string; version: number }
type PendingEvent = { serverId: string; event: WorkspaceEvent }

function positionAt(text: string, offset: number) {
  const lineStart = text.lastIndexOf('\n', Math.max(0, offset - 1)) + 1
  return {
    line: text.slice(0, lineStart).split('\n').length - 1,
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

/** Owns LSP protocol state only; workspace text/version remain in the registry. */
export class LspWorkspaceController {
  private unsubscribeWorkspace?: () => void
  private unsubscribeClient?: () => void
  private queues = new Map<string, Promise<void>>()
  private pending = new Map<string, PendingEvent>()
  private sent = new Map<string, Map<string, SentDocument>>()
  private generation = 0
  private started = false

  private workspace: EditorWorkspaceService
  private client: LspControllerClient

  constructor(workspace: EditorWorkspaceService, client: LspControllerClient) {
    this.workspace = workspace
    this.client = client
    client.setDocumentChangeHandler((_serverId, path, text) => {
      if (workspace.getDocument(path)) workspace.updateContent(path, text)
    })
  }

  start(): void {
    if (this.started) return
    this.started = true
    this.unsubscribeWorkspace = this.workspace.subscribe((event) => {
      if (
        event.type === 'open' ||
        event.type === 'content' ||
        event.type === 'close' ||
        event.type === 'save'
      ) {
        this.enqueueAll(event)
      }
    })
    this.unsubscribeClient = this.client.subscribe(() => this.syncAll())
    this.syncAll()
  }

  dispose(): void {
    this.started = false
    this.generation += 1
    this.unsubscribeWorkspace?.()
    this.unsubscribeClient?.()
    this.queues.clear()
    this.pending.clear()
    this.sent.clear()
  }

  private syncAll(): void {
    if (!this.started) return
    for (const serverId of this.client.readyServers()) {
      for (const document of this.workspace.getOpenTextDocuments()) {
        this.enqueue(serverId, { type: 'open', document })
      }
    }
  }

  private enqueueAll(event: WorkspaceEvent): void {
    for (const serverId of this.client.readyServers()) {
      this.enqueue(serverId, event)
    }
  }

  private enqueue(serverId: string, event: WorkspaceEvent): Promise<void> {
    const key = `${serverId}:${event.document.path}`
    const generation = this.generation
    const existing = this.queues.get(key)
    if (existing) {
      this.pending.set(key, { serverId, event })
      return existing
    }
    const run = (async () => {
      await Promise.resolve()
      let current: PendingEvent | undefined =
        this.pending.get(key) ?? { serverId, event }
      this.pending.delete(key)
      while (current && generation === this.generation) {
        await this.process(current.serverId, current.event, generation)
        current = this.pending.get(key)
        this.pending.delete(key)
      }
    })()
    this.queues.set(key, run)
    void run.finally(() => {
      if (this.queues.get(key) === run) this.queues.delete(key)
    })
    return run
  }

  private async process(
    serverId: string,
    event: WorkspaceEvent,
    generation: number,
  ): Promise<void> {
    if (generation !== this.generation) return
    const document = event.document
    try {
      if (event.type === 'close') {
        await this.client.sendCommand(serverId, {
          close: { path: document.path },
        })
        this.sent.get(serverId)?.delete(document.path)
        this.client.forgetDocument(serverId, document.path)
        return
      }
      if (event.type === 'save') {
        if (!this.workspace.effectiveWritable(document.handle)) return
        if (this.client.supportsDidSave(serverId)) {
          await this.client.sendCommand(serverId, {
            save: { path: document.path },
          })
        }
        return
      }
      if (event.type === 'content' && !this.workspace.effectiveWritable(document.handle)) {
        return
      }
      const previous = this.sent.get(serverId)?.get(document.path)
      if (event.type === 'open' || !previous) {
        await this.open(serverId, document)
        return
      }
      if (previous.version === document.version && previous.text === document.content) {
        return
      }
      const change = changeBetween(previous.text, document.content)
      if (!change) return
      await this.client.sendCommand(serverId, {
        change: {
          path: document.path,
          version: document.version,
          changes: [change],
        },
      })
      this.remember(serverId, document)
    } catch {
      await this.resync(serverId, document, generation)
    }
  }

  private async open(
    serverId: string,
    document: WorkspaceDocument,
  ): Promise<void> {
    const languageId = document.languageId
    if (!languageId) return
    await this.client.sendCommand(serverId, {
      open: {
        path: document.path,
        languageId,
        version: document.version,
        text: document.content,
      },
    })
    this.remember(serverId, document)
  }

  private async resync(
    serverId: string,
    document: WorkspaceDocument,
    generation: number,
  ): Promise<void> {
    if (generation !== this.generation) return
    try {
      await this.client.sendCommand(serverId, {
        close: { path: document.path },
      })
    } catch {
      // The close may already have happened; didOpen below is the resync.
    }
    await this.open(serverId, document)
  }

  private remember(serverId: string, document: WorkspaceDocument): void {
    this.client.rememberDocument(serverId, document)
    const documents = this.sent.get(serverId) ?? new Map<string, SentDocument>()
    documents.set(document.path, {
      text: document.content,
      version: document.version,
    })
    this.sent.set(serverId, documents)
  }
}
