import { useCallback, useEffect, useRef, useState } from 'react'
import type {
  TerminalEvent,
  TerminalInfo,
  TerminalOpenRequest,
} from '../types'
import type { TerminalClient } from './terminalClient'
import { deriveTerminalTitle } from './title'

export type TerminalTabStatus = 'starting' | 'running' | 'exited' | 'failed'

export type TerminalPromptState = 'idle' | 'running' | 'unknown'

export type TerminalTab = {
  id: string
  ptyId: string | null
  generation: number
  title: string
  customTitle: string | null
  oscTitle?: string | null
  terminalNumber?: number
  shell: string
  cwd: string
  shellIntegration: boolean
  status: TerminalTabStatus
  exit: { code: number | null; signal: string | null } | null
  error: string | null
  promptState: TerminalPromptState
}

export type TerminalEventListeners = (event: TerminalEvent) => void

export type TerminalWorkspaceController = {
  tabs: TerminalTab[]
  activeId: string | null
  activeTab: TerminalTab | null
  addTab(): Promise<void>
  closeTab(id: string): Promise<void>
  restartTab(id: string): Promise<void>
  activateTab(id: string): void
  renameTab(id: string, title: string | null): void
  write(id: string, data: string): void
  resize(id: string, cols: number, rows: number): void
  setTitle(id: string, title: string): void
  setCwd(id: string, cwd: string): void
  setPromptState(id: string, state: TerminalPromptState): void
  attach(id: string, listener: TerminalEventListeners): () => void
  liveCount: number
  closeAll(): Promise<void>
}

export type UseTerminalWorkspaceOptions = {
  client: TerminalClient
  projectRoot: string
  shellIntegration: boolean
  createId?: () => string
}

export const TERMINAL_INITIAL_COLS = 80
export const TERMINAL_INITIAL_ROWS = 24

/**
 * Bound for per-tab early events (before a view attaches). The cost of an
 * output chunk is its decoded string length in code units; on overflow the
 * oldest queued events are discarded until the buffer fits again.
 */
export const TERMINAL_EVENT_BUFFER_LIMIT_BYTES = 1024 * 1024

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The terminal could not be started.'
}

function initialRequest(
  cwd: string,
  shellIntegration: boolean,
): TerminalOpenRequest {
  return {
    cols: TERMINAL_INITIAL_COLS,
    rows: TERMINAL_INITIAL_ROWS,
    cwd,
    shellIntegration,
  }
}

/**
 * Owns multi-tab terminal PTY lifetime: opening, restarting, closing and
 * event routing live here, not in the future xterm views. Hiding a panel or
 * re-rendering never closes a PTY; only closeTab/closeAll/unmount do.
 */
export function useTerminalWorkspace({
  client,
  projectRoot,
  shellIntegration,
  createId,
}: UseTerminalWorkspaceOptions): TerminalWorkspaceController {
  const [tabs, setTabs] = useState<TerminalTab[]>([])
  const [activeId, setActiveId] = useState<string | null>(null)

  const clientRef = useRef(client)
  const projectRootRef = useRef(projectRoot)
  const shellIntegrationRef = useRef(shellIntegration)
  const createIdRef = useRef(createId)
  useEffect(() => {
    clientRef.current = client
    projectRootRef.current = projectRoot
    shellIntegrationRef.current = shellIntegration
    createIdRef.current = createId
  })

  // Synchronous source of truth for guards and stable callbacks; `tabs`
  // state mirrors it for rendering. Tab objects are always replaced, never
  // mutated in place.
  const tabsRef = useRef<TerminalTab[]>([])
  const activeIdRef = useRef<string | null>(null)
  const titleSeqRef = useRef(0)
  const autoTitlesRef = useRef(new Map<string, string>())
  const queuesRef = useRef(new Map<string, TerminalEvent[]>())
  const queueBytesRef = useRef(new Map<string, number>())
  const listenersRef = useRef(new Map<string, TerminalEventListeners>())
  const pendingInputRef = useRef(new Map<string, string>())

  const commitTabs = useCallback((next: TerminalTab[]) => {
    tabsRef.current = next
    setTabs(next)
  }, [])

  const updateTab = useCallback(
    (id: string, patch: Partial<TerminalTab>) => {
      commitTabs(
        tabsRef.current.map((tab) =>
          tab.id === id ? { ...tab, ...patch } : tab,
        ),
      )
    },
    [commitTabs],
  )

  const clearBuffer = useCallback((id: string) => {
    queuesRef.current.delete(id)
    queueBytesRef.current.delete(id)
  }, [])

  const deliver = useCallback(
    (id: string, event: TerminalEvent) => {
      const listener = listenersRef.current.get(id)
      if (listener) {
        listener(event)
        return
      }
      const queue = queuesRef.current.get(id) ?? []
      queue.push(event)
      queuesRef.current.set(id, queue)
      const cost = event.type === 'output' ? event.data.length : 0
      let bytes = (queueBytesRef.current.get(id) ?? 0) + cost
      // Keep the newest event even when it alone exceeds the bound and drop
      // the oldest queued events only when the buffer overflows.
      while (bytes > TERMINAL_EVENT_BUFFER_LIMIT_BYTES && queue.length > 1) {
        const dropped = queue.shift()
        if (dropped && dropped.type === 'output') {
          bytes -= dropped.data.length
        }
      }
      queueBytesRef.current.set(id, bytes)
    },
    [],
  )

  // Events carry the generation of the open call that registered them, so
  // late output/exit for a closed or restarted tab is ignored.
  const handleEvent = useCallback(
    (tabId: string, generation: number, event: TerminalEvent) => {
      const tab = tabsRef.current.find((candidate) => candidate.id === tabId)
      if (!tab || tab.generation !== generation) return
      if (event.type === 'exit') {
        updateTab(tabId, {
          status: 'exited',
          exit: { code: event.code, signal: event.signal },
        })
      }
      deliver(tabId, event)
    },
    [deliver, updateTab],
  )

  const applyOpenResult = useCallback(
    (tabId: string, generation: number, info: TerminalInfo) => {
      const tab = tabsRef.current.find((candidate) => candidate.id === tabId)
      if (!tab || tab.generation !== generation) {
        // The tab was closed or restarted while open was pending: do not
        // resurrect it, and close the PTY that resolved too late.
        void clientRef.current.close(info.id).catch(() => {})
        return
      }
      updateTab(tabId, {
        ptyId: info.id,
        shell: info.shell,
        cwd: info.cwd,
        shellIntegration:
          typeof info.shellIntegration === 'boolean'
            ? info.shellIntegration
            : tab.shellIntegration,
        status: 'running',
      })
    },
    [updateTab],
  )

  const openTab = useCallback(async (): Promise<void> => {
    const id = createIdRef.current
      ? createIdRef.current()
      : crypto.randomUUID()
    const generation = 0
    const active = tabsRef.current.find(
      (tab) => tab.id === activeIdRef.current,
    )
    const inheritedCwd = active ? active.cwd : projectRootRef.current
    titleSeqRef.current += 1
    const autoTitle = `Terminal ${titleSeqRef.current}`
    autoTitlesRef.current.set(id, autoTitle)
    const tab: TerminalTab = {
      id,
      ptyId: null,
      generation,
      title: autoTitle,
      customTitle: null,
      shell: '',
      cwd: inheritedCwd,
      shellIntegration: shellIntegrationRef.current,
      status: 'starting',
      exit: null,
      error: null,
      promptState: 'unknown',
    }
    commitTabs([...tabsRef.current, tab])
    activeIdRef.current = id
    setActiveId(id)
    try {
      const info = await clientRef.current.open(
        initialRequest(inheritedCwd, tab.shellIntegration),
        (event) => handleEvent(id, generation, event),
      )
      applyOpenResult(id, generation, info)
    } catch (error) {
      const current = tabsRef.current.find((candidate) => candidate.id === id)
      if (!current || current.generation !== generation) return
      updateTab(id, { status: 'failed', error: errorMessage(error) })
    }
  }, [applyOpenResult, commitTabs, handleEvent, updateTab])

  const restartTab = useCallback(
    async (id: string): Promise<void> => {
      const tab = tabsRef.current.find((candidate) => candidate.id === id)
      if (!tab) return
      const generation = tab.generation + 1
      if (tab.ptyId) {
        void clientRef.current.close(tab.ptyId).catch(() => {})
      }
      clearBuffer(id)
      updateTab(id, {
        generation,
        ptyId: null,
        status: 'starting',
        exit: null,
        error: null,
        promptState: 'unknown',
      })
      try {
        const info = await clientRef.current.open(
          initialRequest(tab.cwd, tab.shellIntegration),
          (event) => handleEvent(id, generation, event),
        )
        applyOpenResult(id, generation, info)
      } catch (error) {
        const current = tabsRef.current.find(
          (candidate) => candidate.id === id,
        )
        if (!current || current.generation !== generation) return
        updateTab(id, { status: 'failed', error: errorMessage(error) })
      }
    },
    [applyOpenResult, clearBuffer, handleEvent, updateTab],
  )

  const closeTab = useCallback(
    async (id: string): Promise<void> => {
      const index = tabsRef.current.findIndex((tab) => tab.id === id)
      if (index < 0) return
      const tab = tabsRef.current[index]
      commitTabs(tabsRef.current.filter((candidate) => candidate.id !== id))
      autoTitlesRef.current.delete(id)
      clearBuffer(id)
      listenersRef.current.delete(id)
      if (tab.ptyId) {
        void clientRef.current.close(tab.ptyId).catch(() => {})
      }
      if (activeIdRef.current === id) {
        const next =
          tabsRef.current[Math.min(index, tabsRef.current.length - 1)] ?? null
        activeIdRef.current = next ? next.id : null
        setActiveId(activeIdRef.current)
      }
    },
    [clearBuffer, commitTabs],
  )

  const closeAll = useCallback(async (): Promise<void> => {
    const ptyIds = tabsRef.current
      .map((tab) => tab.ptyId)
      .filter((ptyId): ptyId is string => ptyId !== null)
    commitTabs([])
    activeIdRef.current = null
    setActiveId(null)
    autoTitlesRef.current.clear()
    queuesRef.current.clear()
    queueBytesRef.current.clear()
    listenersRef.current.clear()
    await Promise.all(
      ptyIds.map((ptyId) => clientRef.current.close(ptyId).catch(() => {})),
    )
  }, [commitTabs])

  // Runs once per real unmount (closeAll is stable), closing only the PTYs
  // still owned by this hook instance.
  useEffect(() => {
    return () => {
      void closeAll().catch(() => {})
    }
  }, [closeAll])

  const activateTab = useCallback((id: string) => {
    if (!tabsRef.current.some((tab) => tab.id === id)) return
    activeIdRef.current = id
    setActiveId(id)
  }, [])

  const renameTab = useCallback(
    (id: string, title: string | null) => {
      const customTitle = title === null ? null : String(title)
      const tab = tabsRef.current.find((candidate) => candidate.id === id)
      updateTab(id, {
        customTitle,
        title: deriveTerminalTitle({
          customTitle,
          oscTitle: tab?.oscTitle,
          cwd: tab?.cwd,
          shell: tab?.shell,
          terminalNumber: tab?.terminalNumber ?? 1,
        }),
      })
    },
    [updateTab],
  )

  const setTitle = useCallback(
    (id: string, title: string) => {
      autoTitlesRef.current.set(id, title)
      const tab = tabsRef.current.find((candidate) => candidate.id === id)
      if (tab) {
        updateTab(id, {
          oscTitle: title,
          ...(tab.customTitle === null
            ? {
                title: deriveTerminalTitle({
                  customTitle: tab.customTitle,
                  oscTitle: title,
                  cwd: tab.cwd,
                  shell: tab.shell,
                  terminalNumber: tab.terminalNumber ?? 1,
                }),
              }
            : {}),
        })
      }
    },
    [updateTab],
  )

  const setCwd = useCallback(
    (id: string, cwd: string) => {
      const tab = tabsRef.current.find((candidate) => candidate.id === id)
      updateTab(id, {
        cwd,
        title: deriveTerminalTitle({
          customTitle: tab?.customTitle,
          oscTitle: tab?.oscTitle,
          cwd,
          shell: tab?.shell,
          terminalNumber: tab?.terminalNumber ?? 1,
        }),
      })
    },
    [updateTab],
  )

  const setPromptState = useCallback(
    (id: string, state: TerminalPromptState) => {
      updateTab(id, { promptState: state })
    },
    [updateTab],
  )

  const write = useCallback((id: string, data: string) => {
    const tab = tabsRef.current.find((candidate) => candidate.id === id)
    const ptyId = tab?.ptyId
    if (!ptyId) return
    const waiting = pendingInputRef.current.get(ptyId)
    if (waiting !== undefined) {
      pendingInputRef.current.set(ptyId, waiting + data)
      return
    }
    // One write at a time: concurrent commands can reach the shell in any
    // order, which would scramble fast typing and pasted text.
    const send = async (first: string) => {
      let next = first
      while (next) {
        pendingInputRef.current.set(ptyId, '')
        await clientRef.current.write(ptyId, next).catch(() => {})
        next = pendingInputRef.current.get(ptyId) ?? ''
      }
      pendingInputRef.current.delete(ptyId)
    }
    void send(data)
  }, [])

  const resize = useCallback((id: string, cols: number, rows: number) => {
    const tab = tabsRef.current.find((candidate) => candidate.id === id)
    if (!tab?.ptyId) return
    void clientRef.current.resize(tab.ptyId, cols, rows).catch(() => {})
  }, [])

  // Attaching flushes the early-event queue in order; detaching returns to
  // queueing so a re-attaching view still sees everything since the last
  // flush.
  const attach = useCallback(
    (id: string, listener: TerminalEventListeners): (() => void) => {
      if (!tabsRef.current.some((tab) => tab.id === id)) {
        return () => {}
      }
      listenersRef.current.set(id, listener)
      const queue = queuesRef.current.get(id) ?? []
      clearBuffer(id)
      for (const event of queue) {
        listener(event)
      }
      return () => {
        if (listenersRef.current.get(id) === listener) {
          listenersRef.current.delete(id)
        }
      }
    },
    [clearBuffer],
  )

  const liveCount = tabs.filter(
    (tab) => tab.status === 'starting' || tab.status === 'running',
  ).length

  return {
    tabs,
    activeId,
    activeTab: tabs.find((tab) => tab.id === activeId) ?? null,
    addTab: openTab,
    closeTab,
    restartTab,
    activateTab,
    renameTab,
    write,
    resize,
    setTitle,
    setCwd,
    setPromptState,
    attach,
    liveCount,
    closeAll,
  }
}
