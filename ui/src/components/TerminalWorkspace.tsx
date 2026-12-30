import { Suspense, lazy, useCallback, useEffect, useRef, useState } from 'react'
import { Search, Settings } from 'lucide-react'
import type { Theme } from '../theme'
import { terminalScrollback } from '../terminal/title'
import type {
  TerminalTab,
  TerminalWorkspaceController,
} from '../terminal/workspace'
import { TerminalTabs } from './TerminalTabs'
import type { TerminalSearchHandle, TerminalSearchOptions } from './TerminalView'
import { TerminalSearchBar } from './TerminalSearchBar'
import { TerminalHistorySettings } from './TerminalHistorySettings'
import { DormantTerminalView } from './DormantTerminalView'
import {
  clearDormantTerminals,
  loadDormantTerminals,
  saveDormantTerminals,
  upsertDormantTerminal,
  type DormantTerminalRecord,
} from '../terminal/historyStore'
import type { WorkspacePreferences } from '../types'

// The terminal emulator is a quarter of the code of the app, and many visits
// never open a terminal.
const TerminalView = lazy(() =>
  import('./TerminalView').then((module) => ({ default: module.TerminalView })),
)
import { confirmAction } from '../confirm'

export type TerminalCommandRequest = {
  id: 'toggle' | 'new' | 'search'
  token: number
}

export type TerminalWorkspaceProps = {
  controller: TerminalWorkspaceController
  theme: Theme
  commands?: TerminalCommandRequest | null
  shellIntegration?: boolean
  onShellIntegrationChange?: (value: boolean) => void
  scrollback?: number
  onScrollbackChange?: (value: number) => void
  historyPreferences?: WorkspacePreferences | null
  onHistoryPreferencesChange?: (preferences: WorkspacePreferences, purgeCount: number) => void
  loadHistoryPreferences?: boolean
  projectRoot?: string
}

const DEFAULT_SEARCH_OPTIONS: TerminalSearchOptions = {
  caseSensitive: false,
  wholeWord: false,
  regex: false,
}

function isLive(tab: TerminalTab): boolean {
  return tab.status === 'starting' || tab.status === 'running'
}

// Must stay in sync with the tab strip's internal ids in TerminalTabs.tsx.
function terminalTabDomId(id: string): string {
  return `terminal-tab-${id}`
}

function terminalPanelDomId(id: string): string {
  return `terminal-panel-${id}`
}

/**
 * Presents the controller's tabs with search and safe links. All PTY
 * lifetime stays in the controller: hiding a view, closing the search bar
 * or switching tabs never touches the PTY.
 */
export function TerminalWorkspace({
  controller,
  theme,
  commands = null,
  shellIntegration = true,
  onShellIntegrationChange,
  scrollback = 5000,
  onScrollbackChange,
  historyPreferences,
  onHistoryPreferencesChange,
  loadHistoryPreferences = false,
  projectRoot = '',
}: TerminalWorkspaceProps) {
  const rootRef = useRef<HTMLDivElement | null>(null)
  const settingsRef = useRef<HTMLDivElement | null>(null)
  const panelRefs = useRef(new Map<string, HTMLDivElement | null>())
  const handlesRef = useRef(new Map<string, TerminalSearchHandle>())
  const controllerRef = useRef(controller)
  const tokensRef = useRef(new Map<string, number>())
  const snapshotRef = useRef(
    new Map<string, { status: string; title: string }>(),
  )
  const hadTabsRef = useRef(false)
  useEffect(() => {
    controllerRef.current = controller
  })

  const [searchOpen, setSearchOpen] = useState(false)
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [localPreferences, setLocalPreferences] =
    useState<WorkspacePreferences | null>(historyPreferences ?? null)
  const [dormant, setDormant] = useState<DormantTerminalRecord[]>([])
  const dormantRef = useRef<DormantTerminalRecord[]>([])
  dormantRef.current = dormant
  const preferences = historyPreferences ?? localPreferences
  const rememberHistory = preferences?.rememberTerminalHistory ?? false
  const projectRootRef = useRef(projectRoot)
  projectRootRef.current = projectRoot
  const rememberHistoryRef = useRef(rememberHistory)
  rememberHistoryRef.current = rememberHistory
  const preferencesLoaded = preferences !== null
  const [query, setQuery] = useState('')
  const [options, setOptions] = useState<TerminalSearchOptions>(
    DEFAULT_SEARCH_OPTIONS,
  )
  const [announcement, setAnnouncement] = useState('')

  useEffect(() => {
    if (!loadHistoryPreferences || historyPreferences || localPreferences) return
    let active = true
    void import('../api')
      .then(async (api) => {
        if (typeof api.workspacePreferences !== 'function') return
        const next = await api.workspacePreferences()
        if (active) setLocalPreferences(next)
      })
      .catch(() => undefined)
    return () => {
      active = false
    }
  }, [loadHistoryPreferences, historyPreferences, localPreferences])

  useEffect(() => {
    if (!preferencesLoaded) return
    if (!projectRoot) {
      setDormant([])
      return
    }
    if (!rememberHistory) {
      clearDormantTerminals(projectRoot)
      setDormant([])
      return
    }
    setDormant(loadDormantTerminals(projectRoot))
  }, [projectRoot, rememberHistory, preferencesLoaded])

  const handleSnapshot = useCallback((tabId: string, data: string) => {
    const root = projectRootRef.current
    if (!rememberHistoryRef.current || !root || data.trim().length === 0) return
    const tab = controllerRef.current.tabs.find((candidate) => candidate.id === tabId)
    const next = upsertDormantTerminal(dormantRef.current, {
      id: tabId,
      title: tab?.title ?? 'Terminal',
      cwd: tab?.cwd ?? '',
      history: { data, savedAtMs: Date.now() },
    })
    dormantRef.current = next
    saveDormantTerminals(root, next)
    setDormant(next)
  }, [])

  const clearDormant = useCallback((id?: string) => {
    const root = projectRootRef.current
    const current = dormantRef.current
    const next = id ? current.filter((record) => record.id !== id) : []
    dormantRef.current = next
    if (root) {
      if (next.length === 0) clearDormantTerminals(root)
      else saveDormantTerminals(root, next)
    }
    setDormant(next)
  }, [])

  const startDormant = useCallback(
    (record: DormantTerminalRecord) => {
      clearDormant(record.id)
      void controllerRef.current.addTab()
    },
    [clearDormant],
  )


  const { tabs, activeId } = controller
  const activeTab = tabs.find((tab) => tab.id === activeId) ?? null

  // Close the settings menu on Escape or a click outside it.
  useEffect(() => {
    if (!settingsOpen) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setSettingsOpen(false)
    }
    const onPointerDown = (event: PointerEvent) => {
      if (!settingsRef.current?.contains(event.target as Node)) {
        setSettingsOpen(false)
      }
    }
    document.addEventListener('keydown', onKeyDown)
    document.addEventListener('pointerdown', onPointerDown)
    return () => {
      document.removeEventListener('keydown', onKeyDown)
      document.removeEventListener('pointerdown', onPointerDown)
    }
  }, [settingsOpen])

  const handleAdd = useCallback(() => {
    void controllerRef.current.addTab()
  }, [])

  const requestClose = useCallback(async (id: string) => {
    const tab = controllerRef.current.tabs.find((tab) => tab.id === id)
    if (!tab) return
    if (
      isLive(tab) &&
      !(await confirmAction(
        `Close ${tab.title}? The running shell and its processes will be terminated.`,
      ))
    ) {
      return
    }
    // Closing the last tab drops the search bar in the same event, so the
    // next new terminal does not reopen a stale search.
    if (controllerRef.current.tabs.length === 1) {
      setSearchOpen(false)
    }
    void controllerRef.current.closeTab(id)
  }, [])

  const requestCloseOthers = useCallback(async (id: string) => {
    const tabsToClose = controllerRef.current.tabs.filter(
      (tab) => tab.id !== id,
    )
    if (!controllerRef.current.tabs.some((tab) => tab.id === id)) return
    const anyLive = tabsToClose.some((tab) => isLive(tab))
    if (
      anyLive &&
      !(await confirmAction(
        'Close other terminals? The running shells and their processes will be terminated.',
      ))
    ) {
      return
    }
    for (const tab of tabsToClose) {
      void controllerRef.current.closeTab(tab.id)
    }
  }, [])

  const requestRestart = useCallback(async (id: string) => {
    const tab = controllerRef.current.tabs.find((tab) => tab.id === id)
    if (!tab) return
    if (
      isLive(tab) &&
      !(await confirmAction(
        `Restart ${tab.title}? The running shell and its processes will be terminated.`,
      ))
    ) {
      return
    }
    void controllerRef.current.restartTab(id)
  }, [])

  const handleSelect = useCallback((id: string) => {
    controllerRef.current.activateTab(id)
  }, [])

  const handleRename = useCallback((id: string, title: string | null) => {
    controllerRef.current.renameTab(id, title)
  }, [])

  const closeSearch = useCallback(() => {
    setSearchOpen(false)
    const id = controllerRef.current.activeId ?? ''
    handlesRef.current.get(id)?.clearSearch()
    panelRefs.current
      .get(id)
      ?.querySelector<HTMLTextAreaElement>('.xterm-helper-textarea')
      ?.focus()
  }, [])

  // Polite result status for the active tab's search addon (match/no match).
  const handleSearchResults = useCallback((resultCount: number) => {
    setAnnouncement(
      resultCount === 0
        ? 'No results'
        : `${resultCount} result${resultCount === 1 ? '' : 's'}`,
    )
  }, [])

  const runSearch = useCallback(
    (direction: 'next' | 'previous') => {
      const id = controllerRef.current.activeId
      const handle = id ? handlesRef.current.get(id) : null
      if (!handle || query === '') return
      if (direction === 'next') handle.searchNext(query, options)
      else handle.searchPrevious(query, options)
    },
    [query, options],
  )

  // Announce adds, closes, exits and failures through the live region by
  // diffing the controller's tab snapshots between renders, and drop
  // search handles of views that unmounted with their tab.
  useEffect(() => {
    const previous = snapshotRef.current
    const next = new Map<string, { status: string; title: string }>()
    let message: string | null = null
    for (const tab of tabs) {
      next.set(tab.id, { status: tab.status, title: tab.title })
      const was = previous.get(tab.id)
      if (!was) {
        message = `${tab.title} added`
      } else if (was.status !== tab.status) {
        if (tab.status === 'exited') message = `${tab.title} exited`
        else if (tab.status === 'failed') {
          message = `${tab.title} failed: ${tab.error ?? 'unknown error'}`
        }
      }
    }
    let removed = false
    for (const [id, was] of previous) {
      if (!next.has(id)) {
        message = `${was.title} closed`
        removed = true
      }
    }
    for (const id of handlesRef.current.keys()) {
      if (!next.has(id)) handlesRef.current.delete(id)
    }
    snapshotRef.current = next
    if (message !== null) setAnnouncement(message)
    // Return focus to the new active tab when a tab closed and others
    // remain; the empty-state effect below covers the zero-tabs case.
    // Adds, exits, renames and search changes never move focus here.
    if (removed && next.size > 0 && activeId) {
      document.getElementById(terminalTabDomId(activeId))?.focus()
    }
  }, [tabs, activeId])

  // Focus the empty state's action once the last tab has closed. The
  // stale search bar is reset in the explicit close path (requestClose).
  useEffect(() => {
    if (tabs.length > 0) {
      hadTabsRef.current = true
      return
    }
    if (hadTabsRef.current) {
      hadTabsRef.current = false
      rootRef.current
        ?.querySelector<HTMLButtonElement>('.terminal-empty-button')
        ?.focus()
    }
  }, [tabs.length])

  useEffect(() => {
    if (!commands) return
    if (tokensRef.current.get(commands.id) === commands.token) return
    tokensRef.current.set(commands.id, commands.token)
    if (commands.id === 'new') {
      handleAdd()
    } else if (commands.id === 'search') {
      if (controllerRef.current.activeId) setSearchOpen(true)
    }
    // 'toggle' targets the bottom panel, which the editor owns (Task 4).
  }, [commands, handleAdd])

  // The settings overflow stays reachable in the empty state: the option
  // applies to terminals opened next, when none exist yet.
  const settingsControl = (
    <div className="terminal-settings" ref={settingsRef}>
      <button
        type="button"
        id="terminal-settings-button"
        className="terminal-settings-button"
        aria-label="Terminal settings"
        aria-haspopup="menu"
        aria-expanded={settingsOpen}
        onClick={() => setSettingsOpen((open) => !open)}
      >
        <Settings size={13} aria-hidden="true" />
      </button>
      {settingsOpen ? (
        <div
          className="terminal-settings-menu"
          role="menu"
          aria-labelledby="terminal-settings-button"
        >
          <button
            type="button"
            role="menuitemcheckbox"
            aria-checked={shellIntegration}
            className="terminal-settings-item"
            onClick={() => {
              onShellIntegrationChange?.(!shellIntegration)
              setSettingsOpen(false)
            }}
          >
            Automatic shell integration
          </button>
          <label className="terminal-settings-item">
            Scrollback
            <input
              type="number"
              min={100}
              max={50_000}
              value={scrollback}
              onChange={(event) =>
                onScrollbackChange?.(terminalScrollback(Number(event.target.value)))
              }
            />
          </label>
          <TerminalHistorySettings
            preferences={preferences}
            onChange={(next, purgeCount) => {
              setLocalPreferences(next)
              onHistoryPreferencesChange?.(next, purgeCount)
            }}
            loadPreferences={loadHistoryPreferences}
          />
          {activeTab?.status === 'running' && !activeTab.shellIntegration ? (
            <div className="terminal-settings-note" role="note">
              Shell integration unavailable for this shell.
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  )

  const visibleDormant = dormant.filter(
    (record) => !tabs.some((tab) => tab.id === record.id),
  )

  return (
    <div className="terminal-workspace" ref={rootRef}>
      {tabs.length > 0 ? (
        <div className="terminal-tabs-row">
          <TerminalTabs
            tabs={tabs}
            activeId={activeId}
            onSelect={handleSelect}
            onAdd={handleAdd}
            onClose={requestClose}
            onCloseOthers={requestCloseOthers}
            onRename={handleRename}
            onRestart={requestRestart}
          />
          <button
            type="button"
            className="terminal-search-open"
            aria-label="Search terminal"
            aria-pressed={searchOpen}
            onClick={() => setSearchOpen((open) => !open)}
          >
            <Search size={13} aria-hidden="true" />
          </button>
          {settingsControl}
        </div>
      ) : (
        <div className="terminal-tabs-row">{settingsControl}</div>
      )}
      <div className="terminal-workspace-body">
        {tabs.length === 0 ? (
          <div className="terminal-empty">
            <p>No terminals are open.</p>
            <button
              type="button"
              className="terminal-empty-button"
              onClick={handleAdd}
            >
              New terminal
            </button>
            {rememberHistory && visibleDormant.length > 0 ? (
              <section
                className="terminal-dormant"
                aria-label="Previous terminal history"
              >
                <header className="terminal-dormant-head">
                  <h4>Previous terminal history</h4>
                  <button
                    type="button"
                    className="terminal-dormant-clear"
                    onClick={() => clearDormant()}
                  >
                    Clear all
                  </button>
                </header>
                {visibleDormant.map((record) => (
                  <DormantTerminalView
                    key={record.id}
                    tab={{
                      id: record.id,
                      title: record.title,
                      cwd: record.cwd,
                      history: record.history,
                    }}
                    projectRoot={projectRoot}
                    onStart={() => startDormant(record)}
                    onClear={(id) => clearDormant(id)}
                  />
                ))}
              </section>
            ) : null}
          </div>
        ) : (
          tabs.map((tab) => (
            <div
              key={tab.id}
              id={terminalPanelDomId(tab.id)}
              role="tabpanel"
              aria-labelledby={terminalTabDomId(tab.id)}
              className="terminal-tabpanel"
              hidden={tab.id !== activeId}
              ref={(el) => {
                if (el) panelRefs.current.set(tab.id, el)
                else panelRefs.current.delete(tab.id)
              }}
            >
              <Suspense fallback={null}>
                <TerminalView
                  tab={tab}
                  controller={controller}
                  theme={theme}
                  scrollback={scrollback}
                  active={tab.id === activeId}
                  onSearchReady={(handle) => {
                    handlesRef.current.set(tab.id, handle)
                  }}
                  onSearchResults={handleSearchResults}
                  onSnapshot={(data) => handleSnapshot(tab.id, data)}
                />
              </Suspense>
            </div>
          ))
        )}
        {searchOpen && activeTab ? (
          <TerminalSearchBar
            query={query}
            options={options}
            onQueryChange={setQuery}
            onOptionsChange={setOptions}
            onNext={() => runSearch('next')}
            onPrevious={() => runSearch('previous')}
            onClose={closeSearch}
          />
        ) : null}
      </div>
      <div className="terminal-live" role="status" aria-live="polite">
        {announcement}
      </div>
    </div>
  )
}
