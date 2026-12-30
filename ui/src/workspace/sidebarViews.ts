export const SIDEBAR_STORAGE_KEY_V1 = 'engine.workspace.editorSidebar.v1'
export const SIDEBAR_STORAGE_KEY_V2 = 'engine.workspace.editorSidebar.v2'

export type SidebarViewId = 'explorer' | 'tests' | 'git'

export type SidebarViewDefinition = {
  id: SidebarViewId
  label: string
  order: number
  available?: () => boolean
  activate?: () => void
  dispose?: () => void
}

export class SidebarRegistry {
  private definitions = new Map<SidebarViewId, SidebarViewDefinition>()
  private active = new Set<SidebarViewId>()
  private restorePausedState = false

  register(definition: SidebarViewDefinition): () => void {
    if (this.definitions.has(definition.id)) {
      throw new Error(`sidebar view already registered: ${definition.id}`)
    }
    this.definitions.set(definition.id, definition)
    return () => this.unregister(definition.id)
  }

  unregister(id: SidebarViewId): boolean {
    const definition = this.definitions.get(id)
    if (!definition) return false
    this.active.delete(id)
    definition.dispose?.()
    this.definitions.delete(id)
    return true
  }

  availableViews(): SidebarViewDefinition[] {
    return [...this.definitions.values()]
      .filter((definition) => definition.available?.() ?? true)
      .sort((left, right) => left.order - right.order)
  }

  activate(id: SidebarViewId, restore = false): boolean {
    if (restore) {
      this.restorePausedState = true
      return false
    }
    const definition = this.definitions.get(id)
    if (!definition || !(definition.available?.() ?? true)) return false
    this.active.add(id)
    definition.activate?.()
    return true
  }

  deactivate(id: SidebarViewId): void {
    this.active.delete(id)
  }

  isActive(id: SidebarViewId): boolean {
    return this.active.has(id)
  }

  get restorePaused(): boolean {
    return this.restorePausedState
  }

  clearActivation(): void {
    this.active.clear()
    this.restorePausedState = false
  }
}

export type SidebarSnapshot = { view: SidebarViewId }

/** The only writer of the sidebar selection key. A handover retires this owner. */
export class SidebarStorageOwner {
  private retired = false

  read(storage: Storage = window.localStorage): SidebarViewId {
    const current = storage.getItem(SIDEBAR_STORAGE_KEY_V2)
    if (current) return parseView(current)
    const legacy = storage.getItem(SIDEBAR_STORAGE_KEY_V1)
    if (legacy) {
      storage.setItem(SIDEBAR_STORAGE_KEY_V2, legacy)
      storage.removeItem(SIDEBAR_STORAGE_KEY_V1)
      return parseView(legacy)
    }
    return 'explorer'
  }

  write(view: SidebarViewId, storage: Storage = window.localStorage): void {
    if (this.retired) throw new Error('sidebar storage owner has been retired')
    storage.setItem(SIDEBAR_STORAGE_KEY_V2, JSON.stringify({ view }))
    storage.removeItem(SIDEBAR_STORAGE_KEY_V1)
  }

  handover(storage: Storage = window.localStorage): SidebarSnapshot {
    const snapshot = { view: this.read(storage) }
    this.retired = true
    return snapshot
  }
}

function parseView(raw: string): SidebarViewId {
  try {
    const parsed = JSON.parse(raw) as { view?: unknown }
    if (parsed.view === 'tests') return 'tests'
    if (parsed.view === 'git') return 'git'
    return 'explorer'
  } catch {
    return 'explorer'
  }
}
