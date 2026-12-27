import { useRef } from 'react'
import type { WorkspaceSessionState } from '../workspace/session'

export function WorkspaceTabs({
  state,
  onOpen,
  onClose,
  onMove,
  onReopen,
}: {
  state: WorkspaceSessionState
  onOpen: (tabId: string) => void
  onClose: (tabId: string) => void
  onMove: (tabId: string, direction: -1 | 1) => void
  onReopen: () => void
}) {
  const refs = useRef<Array<HTMLButtonElement | null>>([])
  const focus = (index: number) => refs.current[index]?.focus()
  const onKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const current = state.tabs.findIndex((tab) => tab.tabId === state.activeTabId)
    let next = current
    if (event.key === 'ArrowRight') next = Math.min(current + 1, state.tabs.length - 1)
    else if (event.key === 'ArrowLeft') next = Math.max(current - 1, 0)
    else if (event.key === 'Home') next = 0
    else if (event.key === 'End') next = state.tabs.length - 1
    else return
    event.preventDefault()
    if (next >= 0 && next < state.tabs.length) {
      onOpen(state.tabs[next].tabId)
      focus(next)
    }
  }
  return (
    <div>
      <div role="tablist" aria-label="Workspace tabs" onKeyDown={onKeyDown}>
        {state.tabs.map((tab, index) => (
          <button
            key={tab.tabId}
            ref={(element) => { refs.current[index] = element }}
            type="button"
            role="tab"
            aria-label={`${tab.kind}: ${tab.path}`}
            aria-selected={state.activeTabId === tab.tabId}
            tabIndex={state.activeTabId === tab.tabId ? 0 : -1}
            onClick={() => onOpen(tab.tabId)}
          >
            {tab.path}
          </button>
        ))}
      </div>
      <button type="button" onClick={() => state.activeTabId && onMove(state.activeTabId, -1)}>
        Move left
      </button>
      <button type="button" onClick={() => state.activeTabId && onMove(state.activeTabId, 1)}>
        Move right
      </button>
      <button type="button" onClick={onReopen} disabled={state.closedTabs.length === 0}>
        Reopen closed tab
      </button>
      {state.activeTabId ? (
        <button type="button" onClick={() => onClose(state.activeTabId!)}>
          Close tab
        </button>
      ) : null}
    </div>
  )
}
