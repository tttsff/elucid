export type WorkspaceUiStateSnapshot = {
  expandedFolders: string[]
  activeCodePaneTab: string
}

/** Single live owner for the phase-4 UI state consumed by phase-5 snapshots. */
export class WorkspaceUiStateService {
  private expanded = new Set<string>()
  private activeCodePaneTab = 'code'
  private listeners = new Set<() => void>()

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => this.listeners.delete(listener)
  }

  getExpandedFolders = (): Set<string> => this.expanded
  getActiveCodePaneTab = (): string => this.activeCodePaneTab

  setExpandedFolders(folders: Iterable<string>): void {
    const next = new Set(folders)
    if (
      next.size === this.expanded.size &&
      [...next].every((folder) => this.expanded.has(folder))
    ) {
      return
    }
    this.expanded = next
    this.emit()
  }

  addExpandedFolders(folders: Iterable<string>): void {
    const next = new Set(this.expanded)
    for (const folder of folders) next.add(folder)
    this.setExpandedFolders(next)
  }

  toggleExpandedFolder(folder: string): void {
    const next = new Set(this.expanded)
    if (next.has(folder)) next.delete(folder)
    else next.add(folder)
    this.setExpandedFolders(next)
  }

  setActiveCodePaneTab(tab: string): void {
    if (tab === this.activeCodePaneTab) return
    this.activeCodePaneTab = tab
    this.emit()
  }

  snapshot(): WorkspaceUiStateSnapshot {
    return {
      expandedFolders: [...this.expanded].sort(),
      activeCodePaneTab: this.activeCodePaneTab,
    }
  }

  restore(snapshot: WorkspaceUiStateSnapshot): void {
    this.setExpandedFolders(snapshot.expandedFolders)
    this.setActiveCodePaneTab(snapshot.activeCodePaneTab)
  }

  private emit(): void {
    for (const listener of this.listeners) listener()
  }
}
