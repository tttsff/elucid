import { describe, expect, it, vi } from 'vitest'
import { CommandRegistry } from './commands'
import { ContextMenuRegistry, type WorkspaceContextMenuTarget } from './contextMenu'
import { DecorationLaneRegistry } from './decorationLanes'
import { EditorWorkspaceService } from './editorWorkspace'
import { WorkspaceUiStateService } from './uiState'

describe('phase 5 handoff contract', () => {
  it('composes a fake Git consumer without a second workspace host', async () => {
    const workspace = new EditorWorkspaceService()
    const document = workspace.openDocument({ path: 'src/a.ts' })
    await workspace.setSavedContent(document.handle, {
      content: 'a',
      fileHash: 'base-hash',
    })
    const lanes = new DecorationLaneRegistry<string>()
    lanes.register({ id: 'diagnostics', order: 10, getDecorations: () => ['diagnostic'] })
    lanes.register({ id: 'tests', order: 20, getDecorations: () => ['test'] })
    lanes.register({ id: 'git', order: 30, getDecorations: () => ['git'] })
    expect(lanes.compose({})).toEqual(['diagnostic', 'test', 'git'])

    const commands = new CommandRegistry()
    const gitStatus = vi.fn()
    commands.register({ id: 'git.status', label: 'Git status', run: gitStatus })
    const contextMenu = new ContextMenuRegistry<WorkspaceContextMenuTarget>(
      (source) => source as WorkspaceContextMenuTarget,
    )
    contextMenu.register({ id: 'git.status', label: 'Git status', run: gitStatus })
    expect(await commands.execute('git.status')).toBe(true)
    expect(await contextMenu.executeForSource('git.status', { path: 'src/a.ts' })).toBe(true)
    expect(gitStatus).toHaveBeenCalledTimes(2)

    const uiState = new WorkspaceUiStateService()
    uiState.addExpandedFolders(['src'])
    uiState.setActiveCodePaneTab('editor')
    expect(uiState.snapshot()).toEqual({
      expandedFolders: ['src'],
      activeCodePaneTab: 'editor',
    })

    const hold = await workspace.acquireDocumentApplyHold(document.handle, {
      owner: 'phase5-contract',
      reason: 'apply',
    })
    expect(workspace.closeDocument(document.handle)).toBe(false)
    expect(workspace.releaseDocumentApplyHold(hold.token)).toBe(true)
    await workspace.saveDocument(document.handle, async () => ({ fileHash: 'next-hash' }))
    expect(workspace.getDocument(document.handle)?.fileHash).toBe('next-hash')
  })
})
