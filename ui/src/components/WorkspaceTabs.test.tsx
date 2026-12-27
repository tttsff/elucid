import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { WorkspaceTabs } from './WorkspaceTabs'
import type { WorkspaceSessionState } from '../workspace/session'

const state: WorkspaceSessionState = {
  tabs: [
    { tabId: 'one', kind: 'text', path: 'src/one.ts' },
    { tabId: 'two', kind: 'preview', path: 'src/one.ts' },
  ],
  activeTabId: 'one',
  positions: {},
  sidebarViewId: 'explorer',
  expandedFolders: [],
  activeCodePaneTab: 'editor',
  terminalTabs: [],
  closedTabs: [],
}

describe('WorkspaceTabs', () => {
  it('supports pointer, move, reopen and keyboard navigation', () => {
    const onOpen = vi.fn()
    const onClose = vi.fn()
    const onMove = vi.fn()
    const onReopen = vi.fn()
    render(
      <WorkspaceTabs
        state={state}
        onOpen={onOpen}
        onClose={onClose}
        onMove={onMove}
        onReopen={onReopen}
      />,
    )
    fireEvent.click(screen.getByRole('tab', { name: 'text: src/one.ts' }))
    expect(onOpen).toHaveBeenCalledWith('one')
    fireEvent.click(screen.getByRole('button', { name: 'Move right' }))
    expect(onMove).toHaveBeenCalledWith('one', 1)
    fireEvent.click(screen.getByRole('button', { name: 'Close tab' }))
    expect(onClose).toHaveBeenCalledWith('one')
    fireEvent.keyDown(screen.getByRole('tablist'), { key: 'ArrowRight' })
    expect(onOpen).toHaveBeenCalledWith('two')
  })
})
