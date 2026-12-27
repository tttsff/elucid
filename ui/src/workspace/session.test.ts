import { beforeEach, describe, expect, it, vi } from 'vitest'
import { EditorWorkspaceService } from './editorWorkspace'
import { WorkspaceUiStateService } from './uiState'
import { WorkspaceSession, type WorkspaceRestoreProvider } from './session'
import type { WorkspaceSnapshotV1 } from '../types'

function setup(provider?: WorkspaceRestoreProvider) {
  const workspace = new EditorWorkspaceService()
  const uiState = new WorkspaceUiStateService()
  const session = new WorkspaceSession({
    workspace,
    uiState,
    projectRoot: '/repo',
    generation: 7,
    provider,
  })
  return { workspace, uiState, session }
}

describe('WorkspaceSession', () => {
  beforeEach(() => window.localStorage.clear())

  it('keeps text in phase 4 and gives same-path preview a distinct identity', async () => {
    const { workspace, session } = setup()
    const text = session.open({ kind: 'text', path: 'src/a.ts', languageId: 'ts' })
    await workspace.setSavedContent(text.tabId, { content: 'ab', fileHash: 'hash' })
    const preview = session.open({ kind: 'preview', path: 'src/a.ts' })
    expect(text.tabId).toBe(workspace.getDocument('src/a.ts')?.handle)
    expect(preview.tabId).not.toBe(text.tabId)
    expect(session.getState().activeTabId).toBe(preview.tabId)
    workspace.setSelection(text.tabId, [
      { anchor: { line: 1, column: 1 }, head: { line: 1, column: 2 } },
    ])
    expect(session.collect().positions[text.tabId].selections).toEqual([
      { anchor: { line: 1, column: 1 }, head: { line: 1, column: 2 } },
    ])
    session.move(preview.tabId, -1)
    expect(session.getState().tabs.map((tab) => tab.tabId)).toEqual([preview.tabId, text.tabId])
    session.close(text.tabId)
    expect(session.getState().closedTabs).toHaveLength(1)
    session.reopenClosed()
    expect(session.getState().tabs.some((tab) => tab.kind === 'text')).toBe(true)
  })

  it('restores only clean text and applies positions without starting tooling', async () => {
    const { workspace, uiState } = setup()
    const dirty = workspace.openDocument({ path: 'src/dirty.ts' })
    await workspace.setSavedContent(dirty.handle, { content: 'a', fileHash: 'a' })
    workspace.updateContent(dirty.handle, 'ab')
    const clean = workspace.openDocument({ path: 'src/clean.ts' })
    await workspace.setSavedContent(clean.handle, { content: 'c', fileHash: 'c' })
    workspace.setCursor(clean.handle, { line: 1, column: 1 })
    const snapshot = {
      schema: 1,
      projectRoot: '/repo',
      savedAtMs: 1,
      tabs: [
        { id: dirty.handle, kind: 'text', path: 'src/dirty.ts' },
        { id: clean.handle, kind: 'text', path: 'src/clean.ts' },
        { id: 'preview-1', kind: 'preview', path: 'src/clean.ts' },
      ],
      activeResourceId: clean.handle,
      positions: {
        [clean.handle]: {
          line: 1,
          column: 1,
          scrollTopLine: 1,
          scrollTopLineOffsetPx: 0,
          scrollLeftPx: 0,
          selections: [
            { anchor: { line: 1, column: 1 }, head: { line: 1, column: 2 } },
          ],
        },
      },
      sidebarViewId: 'tests',
      expandedFolders: ['src'],
      activeCodePaneTab: 'editor',
      terminalTabs: [],
    } as WorkspaceSnapshotV1
    const onSidebarView = vi.fn()
    const restoring = new WorkspaceSession({
      workspace,
      uiState,
      projectRoot: '/repo',
      generation: 7,
      onSidebarView,
    })
    const summary = restoring.restore(snapshot)
    expect(summary.restored).toBe(2)
    expect(summary.skipped).toBe(1)
    expect(restoring.getState().tabs.map((tab) => tab.path)).toEqual([
      'src/clean.ts',
      'src/clean.ts',
    ])
    expect(restoring.getState().activeTabId).toBe(clean.handle)
    expect(uiState.snapshot()).toEqual({
      expandedFolders: ['src'],
      activeCodePaneTab: 'editor',
    })
    expect(onSidebarView).toHaveBeenCalledWith('tests')
    expect(workspace.getSelection(clean.handle)).toEqual([
      { anchor: { line: 1, column: 1 }, head: { line: 1, column: 2 } },
    ])
  })

  it('uses the provider for latest restore and keeps flush failures non-blocking', async () => {
    const save = vi.fn().mockRejectedValue(new Error('disk full'))
    const provider: WorkspaceRestoreProvider = {
      list: vi.fn().mockResolvedValue([
        { id: 'old', projectRoot: '/repo', savedAtMs: 1, tabCount: 0, hasHistory: false },
        { id: 'new', projectRoot: '/repo', savedAtMs: 2, tabCount: 0, hasHistory: false },
      ]),
      load: vi.fn().mockResolvedValue({ schema: 1, tabs: [] }),
      save,
    }
    const { session } = setup(provider)
    await session.restoreLatest()
    expect(provider.load).toHaveBeenCalledWith('/repo', 7)
    session.scheduleSave()
    expect(await session.flush()).toBe(false)
    expect(session.lastError).toBe('disk full')
  })
})
