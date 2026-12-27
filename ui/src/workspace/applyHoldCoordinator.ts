import { EditorWorkspaceService, type WorkspaceApplyHold } from './editorWorkspace'

export type ApplyHoldLease = {
  applyId: string
  paths: Set<string>
  holds: WorkspaceApplyHold[]
}

type CoordinatorOptions = {
  workspace: EditorWorkspaceService
  generation: () => number
  confirm: (applyId: string, generation: number, dirtyPaths: string[]) => Promise<unknown>
  cancel?: (applyId: string) => Promise<unknown>
  onLost?: () => void
}

export class ApplyHoldCoordinator {
  private workspace: EditorWorkspaceService
  private generation: () => number
  private confirmAction: (applyId: string, generation: number, dirtyPaths: string[]) => Promise<unknown>
  private cancelAction?: (applyId: string) => Promise<unknown>
  private onLost?: () => void
  private lease: ApplyHoldLease | null = null
  private lost = false
  private unsubscribe?: () => void

  constructor(options: CoordinatorOptions) {
    this.workspace = options.workspace
    this.generation = options.generation
    this.confirmAction = options.confirm
    this.cancelAction = options.cancel
    this.onLost = options.onLost
  }

  isLost(): boolean {
    return this.lost
  }

  async acquire(applyId: string, paths: Iterable<string>): Promise<ApplyHoldLease> {
    if (this.lease) throw new Error('apply hold is already active')
    const normalized = new Set(paths)
    this.assertClean(normalized)
    const hold = await this.workspace.acquireDocumentApplyHold([...normalized], {
      owner: 'phase5-apply',
      reason: 'applying approved change',
      requireClean: true,
    })
    this.lease = { applyId, paths: normalized, holds: [hold] }
    this.lost = false
    this.unsubscribe = this.workspace.locks.subscribe((event) => {
      if ((event.type === 'lost' || event.type === 'released') && this.lease?.paths.has(event.path)) {
        this.lost = true
        this.onLost?.()
      }
    })
    return this.lease
  }

  async confirm(applyId: string): Promise<unknown> {
    const lease = this.requireLease(applyId)
    try {
      if (this.lost) throw new Error('apply hold was lost')
      const openPaths = this.workspace
        .getOpenTextDocuments()
        .map((document) => document.path)
        .filter((path) => lease.paths.has(path))
      for (const path of openPaths) {
        if (!this.workspace.getDocument(path)) throw new Error('apply target closed')
      }
      this.assertClean(lease.paths)
      const dirtyPaths = this.workspace
        .getOpenTextDocuments()
        .filter((document) => document.dirty && lease.paths.has(document.path))
        .map((document) => document.path)
      return await this.confirmAction(applyId, this.generation(), dirtyPaths)
    } finally {
      this.release()
    }
  }

  async cancel(applyId: string): Promise<unknown> {
    this.requireLease(applyId)
    try {
      return await this.cancelAction?.(applyId)
    } finally {
      this.release()
    }
  }

  release(): void {
    if (!this.lease) return
    for (const hold of this.lease.holds) this.workspace.releaseDocumentApplyHold(hold.token)
    this.lease = null
    this.unsubscribe?.()
    this.unsubscribe = undefined
  }

  private requireLease(applyId: string): ApplyHoldLease {
    if (!this.lease || this.lease.applyId !== applyId) {
      throw new Error('apply hold not found')
    }
    return this.lease
  }

  private assertClean(paths: Set<string>): void {
    const dirty = this.workspace
      .getOpenTextDocuments()
      .filter((document) => paths.has(document.path) && document.dirty)
    if (dirty.length > 0) throw new Error(`dirty apply target: ${dirty[0].path}`)
  }
}
