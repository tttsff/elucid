import { Dialog } from '@base-ui/react/dialog'
import { Brain, History, ShieldCheck, X } from 'lucide-react'
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react'
import { useDialogFocusReturn } from '../focusReturn'
import { memoryOverview } from '../api'
import { MemoryManager } from './MemoryManager'
import { SessionHistory } from './SessionHistory'
import { SkillsManager } from './SkillsManager'

export type SkillsMemoryTab = 'skills' | 'memory' | 'history'

export type SkillsMemoryDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  projectRoot?: string | null
  onDirtyChange?: (dirty: boolean) => void
  initialTab?: SkillsMemoryTab
  memoryTab?: ReactNode
  historyTab?: ReactNode
  /**
   * App-owned source-session navigation for memory entries (Task 11). The
   * default MemoryManager receives this while the Memory tab is the built-in
   * body; a custom `memoryTab` owns its own props instead.
   */
  onOpenSourceSession?: (sessionId: string) => void
  /**
   * App-owned History navigation seam (Task 11). The default SessionHistory
   * passes the hit's sessionId/projectRoot without performing a project switch
   * itself.
   */
  onOpenSession?: (sessionId: string, projectRoot: string | null) => void
}

const TABS: Array<{ id: SkillsMemoryTab; label: string }> = [
  { id: 'skills', label: 'Skills' },
  { id: 'memory', label: 'Memory' },
  { id: 'history', label: 'History' },
]

function tabId(tab: SkillsMemoryTab): string {
  return `skills-memory-tab-${tab}`
}

function panelId(tab: SkillsMemoryTab): string {
  return `skills-memory-panel-${tab}`
}

function TabIcon({ tab }: { tab: SkillsMemoryTab }) {
  if (tab === 'skills') {
    return <ShieldCheck size={13} aria-hidden="true" />
  }
  if (tab === 'memory') {
    return <Brain size={13} aria-hidden="true" />
  }
  return <History size={13} aria-hidden="true" />
}

export function SkillsMemoryDialog({
  open,
  onOpenChange,
  projectRoot = null,
  onDirtyChange,
  initialTab = 'skills',
  memoryTab,
  historyTab,
  onOpenSourceSession,
  onOpenSession,
}: SkillsMemoryDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [activeTab, setActiveTab] = useState<SkillsMemoryTab>(initialTab)
  const [visitedTabs, setVisitedTabs] = useState<Set<SkillsMemoryTab>>(
    () => new Set([initialTab]),
  )
  const [skillsDirty, setSkillsDirty] = useState(false)
  const [memoryDirty, setMemoryDirty] = useState(false)
  const [historyDirty, setHistoryDirty] = useState(false)
  const [pendingBadge, setPendingBadge] = useState(0)
  const [trackedOpen, setTrackedOpen] = useState(open)
  const tabRefs = useRef<Partial<Record<SkillsMemoryTab, HTMLButtonElement | null>>>(
    {},
  )

  // Reset the tab view whenever the dialog opens or closes so a reopened dialog
  // never carries over the previous draft or an old lazy panel selection.
  if (trackedOpen !== open) {
    setTrackedOpen(open)
    if (!open) setPendingBadge(0)
    if (open) {
      setActiveTab(initialTab)
      setVisitedTabs(new Set([initialTab]))
      setSkillsDirty(false)
      setMemoryDirty(false)
      setHistoryDirty(false)
    }
  }

  useEffect(() => {
    if (!open || memoryTab) return
    let active = true
    void memoryOverview()
      .then((overview) => {
        if (!active) return
        setPendingBadge(
          overview.global.pending + (projectRoot ? (overview.project?.pending ?? 0) : 0),
        )
      })
      .catch(() => {
        if (active) setPendingBadge(0)
      })
    return () => {
      active = false
    }
  }, [open, projectRoot, memoryTab])

  const dirtyCallback = useRef(onDirtyChange)
  useEffect(() => {
    dirtyCallback.current = onDirtyChange
  })
  useEffect(() => {
    dirtyCallback.current?.(skillsDirty || memoryDirty || historyDirty)
  }, [skillsDirty, memoryDirty, historyDirty])
  useEffect(
    () => () => {
      dirtyCallback.current?.(false)
    },
    [],
  )

  function selectTab(tab: SkillsMemoryTab) {
    setActiveTab(tab)
    setVisitedTabs((previous) => {
      if (previous.has(tab)) return previous
      const next = new Set(previous)
      next.add(tab)
      return next
    })
  }

  function handleTabKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    const index = TABS.findIndex((tab) => tab.id === activeTab)
    let nextIndex: number | null = null
    if (event.key === 'ArrowRight') {
      nextIndex = (index + 1) % TABS.length
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (index - 1 + TABS.length) % TABS.length
    } else if (event.key === 'Home') {
      nextIndex = 0
    } else if (event.key === 'End') {
      nextIndex = TABS.length - 1
    }
    if (nextIndex === null) return
    event.preventDefault()
    const nextTab = TABS[nextIndex]?.id ?? activeTab
    selectTab(nextTab)
    tabRefs.current[nextTab]?.focus()
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog skills-memory-dialog"
          aria-label="Skills & memory"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <ShieldCheck size={16} aria-hidden="true" /> Skills &amp; memory
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Manage agent skills, optional roots, imports and exports. Skills are
                content, not permissions; nothing here runs a script. Memory and History
                live in the other tabs.
              </Dialog.Description>
              <p className="skills-memory-egress-warning">
                Skills, memory and recalled sessions are untrusted context and may
                be sent to the selected remote model. Existing web/search tools may
                also send data outside this machine.
              </p>
            </div>
            <Dialog.Close
              className="palette-close"
              aria-label="Close skills and memory"
            >
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div
            className="code-tabs skills-memory-tabs"
            role="tablist"
            aria-label="Skills and memory sections"
            onKeyDown={handleTabKeyDown}
          >
            {TABS.map((tab) => {
              const selected = activeTab === tab.id
              return (
                <button
                  key={tab.id}
                  ref={(element) => {
                    tabRefs.current[tab.id] = element
                  }}
                  type="button"
                  role="tab"
                  id={tabId(tab.id)}
                  aria-selected={selected}
                  aria-controls={panelId(tab.id)}
                  tabIndex={selected ? 0 : -1}
                  className={`code-tab${selected ? ' is-active' : ''}`}
                  onClick={() => selectTab(tab.id)}
                >
                  <TabIcon tab={tab.id} />
                  {tab.label}
                  {tab.id === 'memory' && pendingBadge > 0 ? (
                    <span className="skills-tab-badge" aria-hidden="true" title={`${pendingBadge} pending memory proposals`}>
                      {pendingBadge}
                    </span>
                  ) : null}
                </button>
              )
            })}
          </div>

          <div className="skills-memory-panels">
            {TABS.map((tab) => {
              const visited = visitedTabs.has(tab.id)
              return (
                <div
                  key={tab.id}
                  id={panelId(tab.id)}
                  role="tabpanel"
                  aria-labelledby={tabId(tab.id)}
                  tabIndex={0}
                  hidden={activeTab !== tab.id}
                  className="skills-memory-panel"
                >
                  {visited ? (
                    tab.id === 'skills' ? (
                      <SkillsManager
                        projectRoot={projectRoot}
                        onDirtyChange={setSkillsDirty}
                      />
                    ) : tab.id === 'memory' ? (
                      memoryTab ?? (
                        <MemoryManager
                          projectRoot={projectRoot}
                          onDirtyChange={setMemoryDirty}
                          onOpenSourceSession={onOpenSourceSession}
                        />
                      )
                    ) : (
                      historyTab ?? (
                        <SessionHistory
                          onOpenSession={onOpenSession}
                          onDirtyChange={setHistoryDirty}
                        />
                      )
                    )
                  ) : null}
                </div>
              )
            })}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
