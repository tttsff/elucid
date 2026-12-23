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

function TabPlaceholder({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="skills-memory-placeholder">
      <h2>{title}</h2>
      <p>{children}</p>
    </div>
  )
}

export function SkillsMemoryDialog({
  open,
  onOpenChange,
  projectRoot = null,
  onDirtyChange,
  initialTab = 'skills',
  memoryTab,
  historyTab,
}: SkillsMemoryDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [activeTab, setActiveTab] = useState<SkillsMemoryTab>(initialTab)
  const [visitedTabs, setVisitedTabs] = useState<Set<SkillsMemoryTab>>(
    () => new Set([initialTab]),
  )
  const [skillsDirty, setSkillsDirty] = useState(false)
  const [trackedOpen, setTrackedOpen] = useState(open)
  const tabRefs = useRef<Partial<Record<SkillsMemoryTab, HTMLButtonElement | null>>>(
    {},
  )

  // Reset the tab view whenever the dialog opens or closes so a reopened dialog
  // never carries over the previous draft or an old lazy panel selection.
  if (trackedOpen !== open) {
    setTrackedOpen(open)
    if (open) {
      setActiveTab(initialTab)
      setVisitedTabs(new Set([initialTab]))
      setSkillsDirty(false)
    }
  }

  const dirtyCallback = useRef(onDirtyChange)
  useEffect(() => {
    dirtyCallback.current = onDirtyChange
  })
  useEffect(() => {
    dirtyCallback.current?.(skillsDirty)
  }, [skillsDirty])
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
                        <TabPlaceholder title="Memory">
                          Memory management is not connected in this build. The Memory
                          tab will provide profile, entries, review and import controls.
                        </TabPlaceholder>
                      )
                    ) : (
                      historyTab ?? (
                        <TabPlaceholder title="History">
                          History is not connected in this build. The History tab will
                          provide redacted session search and project navigation.
                        </TabPlaceholder>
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
