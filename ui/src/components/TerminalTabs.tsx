import { useEffect, useRef, useState } from 'react'
import type { KeyboardEvent as ReactKeyboardEvent } from 'react'
import { MoreHorizontal, Plus, X } from 'lucide-react'
import type { TerminalTab } from '../terminal/workspace'
import { isImeKey } from '../imeComposition'

// Keep in sync with `--terminal-tab-actions-width` in styles.css
// (2 × 18px actions + 6px gap).
const TERMINAL_TAB_ACTIONS_WIDTH = 42

export type TerminalTabsProps = {
  tabs: TerminalTab[]
  activeId: string | null
  onSelect(id: string): void
  onAdd(): void
  onClose(id: string): void
  onCloseOthers(id: string): void
  onRename(id: string, title: string | null): void
  onRestart(id: string): void
}

function terminalTabDomId(id: string): string {
  return `terminal-tab-${id}`
}

function terminalPanelDomId(id: string): string {
  return `terminal-panel-${id}`
}

function terminalActionsDomId(id: string): string {
  return `terminal-tab-actions-${id}`
}

function statusLabel(tab: TerminalTab): string {
  if (tab.status === 'starting') return 'starting'
  if (tab.status === 'failed') return 'failed'
  if (tab.status === 'exited') return 'exited'
  return tab.promptState === 'running' ? 'running' : 'idle'
}

export function TerminalTabs({
  tabs,
  activeId,
  onSelect,
  onAdd,
  onClose,
  onCloseOthers,
  onRename,
  onRestart,
}: TerminalTabsProps) {
  const tabRefs = useRef(new Map<string, HTMLDivElement | null>())
  const tablistRef = useRef<HTMLDivElement | null>(null)
  const [renamingId, setRenamingId] = useState<string | null>(null)
  const [renameValue, setRenameValue] = useState('')
  const [menuOpenId, setMenuOpenId] = useState<string | null>(null)
  const [tabOffsets, setTabOffsets] = useState(
    new Map<string, { left: number; width: number }>(),
  )

  // The action strips are tablist siblings positioned over each tab's
  // right edge; sync their offsets whenever tabs render or resize, and
  // when the tablist scrolls horizontally (offsetLeft is unaffected by
  // scroll, so subtract the scroll offset).
  useEffect(() => {
    const measure = () => {
      const scrollLeft = tablistRef.current?.scrollLeft ?? 0
      const next = new Map<string, { left: number; width: number }>()
      for (const tab of tabs) {
        const el = tabRefs.current.get(tab.id)
        if (el) {
          next.set(tab.id, {
            left: el.offsetLeft - scrollLeft,
            width: el.offsetWidth,
          })
        }
      }
      setTabOffsets(next)
    }
    measure()
    const tablist = tablistRef.current
    tablist?.addEventListener('scroll', measure, { passive: true })
    if (typeof ResizeObserver === 'undefined') {
      return () => tablist?.removeEventListener('scroll', measure)
    }
    const observer = new ResizeObserver(measure)
    for (const tab of tabs) {
      const el = tabRefs.current.get(tab.id)
      if (el) observer.observe(el)
    }
    return () => {
      tablist?.removeEventListener('scroll', measure)
      observer.disconnect()
    }
  }, [tabs])

  function moveFocus(fromId: string, delta: number | 'first' | 'last') {
    const index = tabs.findIndex((tab) => tab.id === fromId)
    if (index < 0) return
    const next =
      delta === 'first'
        ? tabs[0]
        : delta === 'last'
          ? tabs[tabs.length - 1]
          : tabs[(index + delta + tabs.length) % tabs.length]
    if (next) tabRefs.current.get(next.id)?.focus()
  }

  function handleTabKeyDown(event: ReactKeyboardEvent<HTMLDivElement>, id: string) {
    if (event.key === 'ArrowRight') {
      event.preventDefault()
      moveFocus(id, 1)
    } else if (event.key === 'ArrowLeft') {
      event.preventDefault()
      moveFocus(id, -1)
    } else if (event.key === 'Home') {
      event.preventDefault()
      moveFocus(id, 'first')
    } else if (event.key === 'End') {
      event.preventDefault()
      moveFocus(id, 'last')
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      onSelect(id)
    } else if (event.key === 'Escape') {
      setMenuOpenId(null)
    }
  }

  function commitRename(id: string) {
    setRenamingId(null)
    onRename(id, renameValue.trim() === '' ? null : renameValue.trim())
  }

  return (
    <div className="terminal-tabs">
      {/*
       * The tablist holds only `tab` elements, and each tab holds only
       * non-interactive content, so axe sees neither an unowned wrapper
       * nor interactive controls nested inside the tab. The per-tab
       * close/menu controls are siblings positioned over the tab.
       */}
      <div
        className="terminal-tablist"
        ref={tablistRef}
        role="tablist"
        aria-label="Terminals"
      >
        {tabs.map((tab) => {
          const active = tab.id === activeId
          const label = statusLabel(tab)
          const renaming = renamingId === tab.id
          return (
            <div
              key={tab.id}
              ref={(el) => {
                if (el) tabRefs.current.set(tab.id, el)
                else tabRefs.current.delete(tab.id)
              }}
              id={terminalTabDomId(tab.id)}
              role="tab"
              aria-selected={active}
              aria-controls={terminalPanelDomId(tab.id)}
              aria-label={`${tab.title} — ${label}`}
              title={tab.shell ? `${tab.shell} in ${tab.cwd}` : tab.title}
              tabIndex={active ? 0 : -1}
              className={`terminal-tab${active ? ' is-active' : ''}`}
              onClick={() => onSelect(tab.id)}
              onKeyDown={(event) => handleTabKeyDown(event, tab.id)}
            >
              <span
                className={`terminal-tab-status is-${label}`}
                aria-hidden="true"
              />
              {renaming ? (
                <input
                  className="terminal-tab-rename"
                  aria-label="Terminal name"
                  value={renameValue}
                  onChange={(event) => setRenameValue(event.target.value)}
                  onBlur={() => commitRename(tab.id)}
                  onKeyDown={(event) => {
                    if (isImeKey(event)) return
                    if (event.key === 'Enter') {
                      event.preventDefault()
                      commitRename(tab.id)
                    } else if (event.key === 'Escape') {
                      event.preventDefault()
                      setRenamingId(null)
                    }
                  }}
                  onClick={(event) => event.stopPropagation()}
                  autoFocus
                />
              ) : (
                <span
                  className="terminal-tab-title"
                  onDoubleClick={() => {
                    setMenuOpenId(null)
                    setRenameValue(tab.title)
                    setRenamingId(tab.id)
                  }}
                >
                  {tab.title}
                </span>
              )}
              {/* Reserves the action-strip width inside the tab's border. */}
              <span className="terminal-tab-spacer" aria-hidden="true" />
            </div>
          )
        })}
      </div>
      {tabs.map((tab) => {
        const offset = tabOffsets.get(tab.id)
        return (
          <div
            key={`actions-${tab.id}`}
            id={terminalActionsDomId(tab.id)}
            className="terminal-tab-actions"
            style={
              offset
                ? {
                    left: offset.left + offset.width - TERMINAL_TAB_ACTIONS_WIDTH,
                    width: TERMINAL_TAB_ACTIONS_WIDTH,
                  }
                : undefined
            }
          >
          <button
            type="button"
            className="terminal-tab-action"
            aria-label={`Close ${tab.title}`}
            title="Close terminal"
            onClick={(event) => {
              event.stopPropagation()
              setMenuOpenId(null)
              onClose(tab.id)
            }}
          >
            <X size={12} aria-hidden="true" />
          </button>
          <button
            type="button"
            id={`terminal-tab-menu-button-${tab.id}`}
            className="terminal-tab-action"
            aria-label={`${tab.title} options`}
            aria-haspopup="menu"
            aria-expanded={menuOpenId === tab.id}
            onClick={(event) => {
              event.stopPropagation()
              setMenuOpenId(menuOpenId === tab.id ? null : tab.id)
            }}
          >
            <MoreHorizontal size={12} aria-hidden="true" />
          </button>
          {menuOpenId === tab.id ? (
            <div
              className="terminal-tab-menu"
              role="menu"
              aria-labelledby={`terminal-tab-menu-button-${tab.id}`}
            >
              <button
                type="button"
                role="menuitem"
                onClick={(event) => {
                  event.stopPropagation()
                  setMenuOpenId(null)
                  setRenameValue(tab.title)
                  setRenamingId(tab.id)
                }}
              >
                Rename
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={(event) => {
                  event.stopPropagation()
                  setMenuOpenId(null)
                  onRestart(tab.id)
                }}
              >
                Restart
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={(event) => {
                  event.stopPropagation()
                  setMenuOpenId(null)
                  onClose(tab.id)
                }}
              >
                Close
              </button>
              <button
                type="button"
                role="menuitem"
                onClick={(event) => {
                  event.stopPropagation()
                  setMenuOpenId(null)
                  onCloseOthers(tab.id)
                }}
              >
                Close others
              </button>
            </div>
          ) : null}
          </div>
        )
      })}
      <button
        type="button"
        className="terminal-add"
        aria-label="New terminal"
        title="New terminal"
        onClick={onAdd}
      >
        <Plus size={13} aria-hidden="true" />
      </button>
    </div>
  )
}
