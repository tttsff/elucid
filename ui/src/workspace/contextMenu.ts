export type WorkspaceContextMenuTarget = {
  path: string
  line?: number
  column?: number
}

export type WorkspaceContextMenuAction<TTarget = WorkspaceContextMenuTarget> = {
  id: string
  label: string
  order?: number
  available?: (target: TTarget) => boolean
  run: (target: TTarget) => void | Promise<void>
}

/**
 * Phase-5 context actions have one owner and one target-resolution path.
 * The editor/Explorer supplies the target; the registry only resolves,
 * filters and executes actions. It never opens a second context menu itself.
 */
export class ContextMenuRegistry<TTarget = WorkspaceContextMenuTarget> {
  private actions = new Map<string, WorkspaceContextMenuAction<TTarget>>()
  private resolveTarget?: (source: unknown) => TTarget | null

  constructor(resolveTarget?: (source: unknown) => TTarget | null) {
    this.resolveTarget = resolveTarget
  }

  register(action: WorkspaceContextMenuAction<TTarget>): () => void {
    if (this.actions.has(action.id)) {
      throw new Error(`context menu action already registered: ${action.id}`)
    }
    this.actions.set(action.id, action)
    return () => this.unregister(action.id)
  }

  unregister(id: string): boolean {
    return this.actions.delete(id)
  }

  actionsFor(target: TTarget): WorkspaceContextMenuAction<TTarget>[] {
    return [...this.actions.values()]
      .filter((action) => action.available?.(target) ?? true)
      .sort((left, right) => (left.order ?? 1000) - (right.order ?? 1000))
  }

  actionsForSource(source: unknown): WorkspaceContextMenuAction<TTarget>[] {
    const target = this.resolveTarget?.(source)
    return target ? this.actionsFor(target) : []
  }

  async execute(id: string, target: TTarget): Promise<boolean> {
    const action = this.actions.get(id)
    if (!action || !(action.available?.(target) ?? true)) return false
    await action.run(target)
    return true
  }

  async executeForSource(
    id: string,
    source: unknown,
  ): Promise<boolean> {
    const target = this.resolveTarget?.(source)
    return target ? this.execute(id, target) : false
  }

  clear(): void {
    this.actions.clear()
  }
}
