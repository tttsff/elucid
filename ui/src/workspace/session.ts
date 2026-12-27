import { EditorWorkspaceService, type WorkspaceDocument, type WorkspaceSelection } from './editorWorkspace'
import { WorkspaceUiStateService } from './uiState'
import type { WorkspaceSnapshotSummary, WorkspaceSnapshotV1 } from '../types'

export type WorkspaceTabKind = 'text' | 'preview' | 'image' | 'git_diff'
export type WorkspaceTabDescriptor = {
  tabId: string
  kind: WorkspaceTabKind
  path: string
  languageId?: string | null
}
export type WorkspaceSessionPosition = {
  line: number
  column: number
  scrollTopLine: number
  scrollTopLineOffsetPx: number
  scrollLeftPx: number
  selections: WorkspaceSelection[]
}
export type WorkspaceSessionState = {
  tabs: WorkspaceTabDescriptor[]
  activeTabId: string | null
  positions: Record<string, WorkspaceSessionPosition>
  sidebarViewId: string
  expandedFolders: string[]
  activeCodePaneTab: string
  lastAgentSessionId?: string
  lastStoryActionId?: string
  terminalTabs: unknown[]
  closedTabs: WorkspaceTabDescriptor[]
}
export type RestoreSummary = {
  restored: number
  skipped: number
  errors: string[]
}
export type WorkspaceRestoreProvider = {
  list: () => Promise<WorkspaceSnapshotSummary[]>
  load: (projectRoot: string, generation: number) => Promise<WorkspaceSnapshotV1>
  save?: (snapshot: WorkspaceSnapshotV1) => Promise<unknown>
}

type Listener = () => void
type SessionOptions = {
  workspace: EditorWorkspaceService
  uiState: WorkspaceUiStateService
  projectRoot: string
  generation: number
  provider?: WorkspaceRestoreProvider
  onSidebarView?: (view: string) => void
}

const EMPTY_STATE = (): WorkspaceSessionState => ({
  tabs: [],
  activeTabId: null,
  positions: {},
  sidebarViewId: 'explorer',
  expandedFolders: [],
  activeCodePaneTab: 'code',
  terminalTabs: [],
  closedTabs: [],
})

/** Owns phase-5 tab descriptors/order only; text content stays in phase 4. */
export class WorkspaceSession {
  private workspace: EditorWorkspaceService
  private uiState: WorkspaceUiStateService
  private projectRoot: string
  private generation: number
  private provider?: WorkspaceRestoreProvider
  private onSidebarView?: (view: string) => void
  private state = EMPTY_STATE()
  private listeners = new Set<Listener>()
  private sequence = 0
  private saveTimer?: ReturnType<typeof setTimeout>
  private lastErrorValue: string | null = null

  constructor(options: SessionOptions) {
    this.workspace = options.workspace
    this.uiState = options.uiState
    this.projectRoot = options.projectRoot
    this.generation = options.generation
    this.provider = options.provider
    this.onSidebarView = options.onSidebarView
  }

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getState(): WorkspaceSessionState {
    return {
      ...this.state,
      tabs: this.state.tabs.map((tab) => ({ ...tab })),
      positions: Object.fromEntries(
        Object.entries(this.state.positions).map(([id, position]) => [id, { ...position }]),
      ),
      expandedFolders: [...this.state.expandedFolders],
      terminalTabs: this.state.terminalTabs.map((tab) => structuredClone(tab)),
      closedTabs: this.state.closedTabs.map((tab) => ({ ...tab })),
    }
  }

  get lastError(): string | null {
    return this.lastErrorValue
  }

  open(input: {
    tabId?: string
    kind: WorkspaceTabKind
    path: string
    languageId?: string | null
    activate?: boolean
  }): WorkspaceTabDescriptor {
    validateRelative(input.path)
    if (input.kind === 'text') {
      const document = this.workspace.openDocument({
        path: input.path,
        languageId: input.languageId ?? undefined,
        activate: input.activate !== false,
      })
      const existing = this.state.tabs.find((tab) => tab.tabId === document.handle)
      const descriptor: WorkspaceTabDescriptor = {
        tabId: document.handle,
        kind: 'text',
        path: document.path,
        languageId: document.languageId ?? input.languageId,
      }
      if (existing) Object.assign(existing, descriptor)
      else this.state.tabs.push(descriptor)
      if (input.activate !== false) this.state.activeTabId = document.handle
      this.emit()
      return descriptor
    }

    const tabId = input.tabId ?? `phase5-tab-${++this.sequence}`
    const existing = this.state.tabs.find((tab) => tab.tabId === tabId)
    if (existing) {
      if (input.activate !== false) this.state.activeTabId = tabId
      this.emit()
      return existing
    }
    if (this.state.tabs.some((tab) => tab.kind === input.kind && tab.path === input.path)) {
      throw new Error(`tab already open: ${input.kind}:${input.path}`)
    }
    const descriptor: WorkspaceTabDescriptor = {
      tabId,
      kind: input.kind,
      path: input.path,
      languageId: input.languageId,
    }
    this.state.tabs.push(descriptor)
    if (input.activate !== false) this.state.activeTabId = tabId
    this.emit()
    return descriptor
  }

  activate(tabId: string): void {
    const descriptor = this.state.tabs.find((tab) => tab.tabId === tabId)
    if (!descriptor) return
    if (descriptor.kind === 'text') this.workspace.activateDocument(tabId)
    this.state.activeTabId = tabId
    this.emit()
  }

  close(tabId: string): void {
    const index = this.state.tabs.findIndex((tab) => tab.tabId === tabId)
    if (index < 0) return
    const [descriptor] = this.state.tabs.splice(index, 1)
    if (descriptor.kind === 'text' && !this.workspace.closeDocument(tabId)) {
      this.state.tabs.splice(index, 0, descriptor)
      throw new Error('document apply hold is active')
    }
    this.state.closedTabs.push(descriptor)
    if (this.state.activeTabId === tabId) {
      this.state.activeTabId = this.state.tabs[Math.min(index, this.state.tabs.length - 1)]?.tabId ?? null
    }
    this.emit()
  }

  move(tabId: string, direction: -1 | 1): void {
    const index = this.state.tabs.findIndex((tab) => tab.tabId === tabId)
    const target = index + direction
    if (index < 0 || target < 0 || target >= this.state.tabs.length) return
    const [descriptor] = this.state.tabs.splice(index, 1)
    this.state.tabs.splice(target, 0, descriptor)
    this.emit()
  }

  reopenClosed(): WorkspaceTabDescriptor | undefined {
    const descriptor = this.state.closedTabs.pop()
    if (!descriptor) return undefined
    if (descriptor.kind === 'text') {
      const document = this.workspace.openDocument({
        path: descriptor.path,
        languageId: descriptor.languageId ?? undefined,
        activate: true,
      })
      descriptor.tabId = document.handle
    }
    if (!this.state.tabs.some((tab) => tab.tabId === descriptor.tabId)) {
      this.state.tabs.push(descriptor)
    }
    this.state.activeTabId = descriptor.tabId
    this.emit()
    return descriptor
  }

  collect(): WorkspaceSessionState {
    const positions: Record<string, WorkspaceSessionPosition> = {}
    for (const tab of this.state.tabs) {
      if (tab.kind !== 'text') continue
      const document = this.workspace.getDocument(tab.tabId)
      if (!document) continue
      positions[tab.tabId] = {
        line: document.cursor.line,
        column: document.cursor.column,
        scrollTopLine: document.scroll.topLine,
        scrollTopLineOffsetPx: document.scroll.topLineOffsetPx,
        scrollLeftPx: document.scroll.leftPx,
        selections: document.selections.map((selection) => ({
          anchor: { ...selection.anchor },
          head: { ...selection.head },
        })),
      }
    }
    const ui = this.uiState.snapshot()
    return {
      ...this.getState(),
      positions,
      expandedFolders: ui.expandedFolders,
      activeCodePaneTab: ui.activeCodePaneTab,
    }
  }

  toSnapshot(): WorkspaceSnapshotV1 {
    const state = this.collect()
    return {
      schema: 1,
      projectRoot: this.projectRoot,
      savedAtMs: Date.now(),
      tabs: state.tabs.map((tab) => ({ id: tab.tabId, kind: tab.kind, path: tab.path })),
      activeResourceId: state.activeTabId,
      positions: state.positions,
      sidebarViewId: state.sidebarViewId,
      expandedFolders: state.expandedFolders,
      activeCodePaneTab: state.activeCodePaneTab,
      lastAgentSessionId: state.lastAgentSessionId,
      lastStoryActionId: state.lastStoryActionId,
      terminalTabs: state.terminalTabs,
    } as WorkspaceSnapshotV1
  }

  async restoreLatest(): Promise<RestoreSummary> {
    if (!this.provider) throw new Error('no workspace restore provider')
    const summaries = await this.provider.list()
    const latest = summaries.sort((left, right) => right.savedAtMs - left.savedAtMs)[0]
    if (!latest) return { restored: 0, skipped: 0, errors: [] }
    const snapshot = await this.provider.load(this.projectRoot, this.generation)
    return this.restore(snapshot)
  }

  restore(snapshot: WorkspaceSnapshotV1): RestoreSummary {
    const summary: RestoreSummary = { restored: 0, skipped: 0, errors: [] }
    const next = EMPTY_STATE()
    const record = snapshot as Record<string, unknown>
    const tabs = Array.isArray(record.tabs) ? record.tabs : []
    for (const value of tabs) {
      const tab = value as Record<string, unknown>
      const kind = tab.kind as WorkspaceTabKind
      const path = String(tab.path ?? '')
      const tabId = String(tab.id ?? '')
      if (!path || !tabId || !['text', 'preview', 'image', 'git_diff'].includes(kind)) {
        summary.skipped += 1
        continue
      }
      if (kind === 'text') {
        let document: WorkspaceDocument | undefined
        try {
          document = this.workspace.getDocument(path)
          if (!document) {
            document = this.workspace.openDocument({ path, activate: false })
          }
        } catch (error) {
          summary.errors.push(errorMessage(error))
          summary.skipped += 1
          continue
        }
        if (document.dirty || document.loading) {
          summary.skipped += 1
          continue
        }
      }
      next.tabs.push({ tabId, kind, path })
      summary.restored += 1
    }
    const active = String(record.activeResourceId ?? '')
    next.activeTabId = next.tabs.some((tab) => tab.tabId === active) ? active : null
    next.sidebarViewId = String(record.sidebarViewId ?? 'explorer')
    next.expandedFolders = Array.isArray(record.expandedFolders)
      ? record.expandedFolders.map(String)
      : []
    next.activeCodePaneTab = String(record.activeCodePaneTab ?? 'code')
    next.lastAgentSessionId = optionalString(record.lastAgentSessionId)
    next.lastStoryActionId = optionalString(record.lastStoryActionId)
    next.terminalTabs = Array.isArray(record.terminalTabs) ? record.terminalTabs : []
    const positions = record.positions as Record<string, Record<string, unknown>> | undefined
    if (positions) {
      for (const tab of next.tabs) {
        const position = positions[tab.tabId]
        if (!position) continue
        next.positions[tab.tabId] = {
          line: number(position.line, 1),
          column: number(position.column, 1),
          scrollTopLine: number(position.scrollTopLine, 1),
          scrollTopLineOffsetPx: number(position.scrollTopLineOffsetPx, 0),
          scrollLeftPx: number(position.scrollLeftPx, 0),
          selections: Array.isArray(position.selections)
            ? position.selections.map((selection) => ({
                anchor: {
                  line: number(selection.anchor?.line, 1),
                  column: number(selection.anchor?.column, 1),
                },
                head: {
                  line: number(selection.head?.line, 1),
                  column: number(selection.head?.column, 1),
                },
              }))
            : [],
        }
        if (tab.kind === 'text') {
          const document = this.workspace.getDocument(tab.tabId)
          if (document) {
            this.workspace.setCursor(tab.tabId, {
              line: next.positions[tab.tabId].line,
              column: next.positions[tab.tabId].column,
            })
            this.workspace.setScroll(tab.tabId, {
              topLine: next.positions[tab.tabId].scrollTopLine,
              topLineOffsetPx: next.positions[tab.tabId].scrollTopLineOffsetPx,
              leftPx: next.positions[tab.tabId].scrollLeftPx,
            })
            this.workspace.setSelection(tab.tabId, next.positions[tab.tabId].selections)
          }
        }
      }
    }
    this.state = next
    this.uiState.restore({
      expandedFolders: next.expandedFolders,
      activeCodePaneTab: next.activeCodePaneTab,
    })
    this.onSidebarView?.(next.sidebarViewId)
    this.emit()
    return summary
  }

  scheduleSave(): void {
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.saveTimer = setTimeout(() => {
      void this.flush()
    }, 1000)
  }

  async flush(): Promise<boolean> {
    if (this.saveTimer) {
      clearTimeout(this.saveTimer)
      this.saveTimer = undefined
    }
    if (!this.provider?.save) return true
    try {
      await this.provider.save(this.toSnapshot())
      this.lastErrorValue = null
      return true
    } catch (error) {
      this.lastErrorValue = errorMessage(error)
      return false
    }
  }

  dispose(): void {
    if (this.saveTimer) clearTimeout(this.saveTimer)
    this.saveTimer = undefined
    this.listeners.clear()
  }

  private emit(): void {
    for (const listener of this.listeners) listener()
  }
}

function validateRelative(path: string): void {
  if (
    !path ||
    path.startsWith('/') ||
    path.startsWith('\\') ||
    path.includes('\\') ||
    path.includes('\0') ||
    path.split('/').some((part) => !part || part === '.' || part === '..')
  ) {
    throw new Error(`invalid project-relative path: ${path}`)
  }
}

function optionalString(value: unknown): string | undefined {
  return typeof value === 'string' && value.length > 0 ? value : undefined
}

function number(value: unknown, fallback: number): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error)
}
