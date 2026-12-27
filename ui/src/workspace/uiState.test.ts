import { describe, expect, it, vi } from 'vitest'
import { WorkspaceUiStateService } from './uiState'

describe('WorkspaceUiStateService', () => {
  it('owns expanded folders and the active Code pane tab with snapshots', () => {
    const service = new WorkspaceUiStateService()
    const listener = vi.fn()
    const unsubscribe = service.subscribe(listener)

    service.addExpandedFolders(['src', 'src/components'])
    service.toggleExpandedFolder('src')
    service.setActiveCodePaneTab('api')
    expect([...service.getExpandedFolders()]).toEqual(['src/components'])
    expect(service.getActiveCodePaneTab()).toBe('api')
    expect(service.snapshot()).toEqual({
      expandedFolders: ['src/components'],
      activeCodePaneTab: 'api',
    })
    expect(listener).toHaveBeenCalled()

    const restored = new WorkspaceUiStateService()
    restored.restore(service.snapshot())
    expect(restored.snapshot()).toEqual(service.snapshot())
    unsubscribe()
    service.setActiveCodePaneTab('editor')
    expect(listener).toHaveBeenCalledTimes(3)
  })
})
