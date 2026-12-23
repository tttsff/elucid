import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type FormEvent,
  type KeyboardEvent as ReactKeyboardEvent,
} from 'react'
import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  FileCode2,
  FilePlus2,
  Folder,
  FolderOpen,
  FolderPlus,
  LoaderCircle,
  PencilLine,
  RefreshCw,
  Save,
  SquareTerminal,
  Trash2,
  X,
} from 'lucide-react'
import {
  createFolder,
  deleteFile,
  deleteFolder,
  getIndexReport,
  readFile,
  renameFile,
  renameFolder,
  writeFile,
} from '../api'
import { detectLineEnding, fromLf, toLf, type LineEnding } from '../lineEndings'
import {
  buildFileTree,
  editableProjectFiles,
  parentDirectories,
  type FileTreeEntry,
} from '../fileTree'
import { tauriTerminalClient } from '../terminal/terminalClient'
import { useTerminalSettings } from '../terminal/settings'
import { useTerminalWorkspace } from '../terminal/workspace'
import { tauriTestClient, type TestClient } from '../testing/testClient'
import { useTestWorkspace } from '../testing/testWorkspace'
import type { Theme } from '../theme'
import type { IndexReport } from '../types'
import { Button } from './ui/button'
import { BottomPanel } from './BottomPanel'
import { useBottomPanelLayout } from './bottomPanelLayout'
import {
  TestExplorer,
  type TestExplorerActions,
} from './TestExplorer'
import {
  isSafeTestSourcePath,
  TestResultsPanel,
} from './TestResultsPanel'
import {
  TerminalWorkspace,
  type TerminalCommandRequest,
} from './TerminalWorkspace'

const CodeEditor = lazy(() =>
  import('./CodeEditor').then((module) => ({ default: module.CodeEditor })),
)

export type EditorOpenRequest = {
  path: string
  language: string | null
  token: number
}

const BOTTOM_PANEL_TAB_IDS = ['terminal', 'test-results']

export const EDITOR_SIDEBAR_STORAGE_KEY = 'engine.workspace.editorSidebar.v1'

export type EditorSidebarView = 'explorer' | 'tests'

function loadEditorSidebarView(): EditorSidebarView {
  try {
    const raw = window.localStorage.getItem(EDITOR_SIDEBAR_STORAGE_KEY)
    if (!raw) return 'explorer'
    const parsed = JSON.parse(raw) as unknown
    if (
      parsed &&
      typeof parsed === 'object' &&
      (parsed as Record<string, unknown>).view === 'tests'
    ) {
      return 'tests'
    }
  } catch {
    // A corrupt or unavailable preference falls back to Explorer.
  }
  return 'explorer'
}

function saveEditorSidebarView(view: EditorSidebarView): void {
  try {
    window.localStorage.setItem(
      EDITOR_SIDEBAR_STORAGE_KEY,
      JSON.stringify({ view }),
    )
  } catch {
    // The view still applies for this session when storage fails.
  }
}

export type EditorTerminalSummary = {
  open: number
  live: number
}

export type EditorPaneProps = {
  projectRoot: string | null
  indexRevision: number | null
  fileRevision?: number
  theme: Theme
  active: boolean
  openRequest?: EditorOpenRequest | null
  onDirtyChange?: (dirtyTabs: number) => void
  zen?: boolean
  terminalCommand?: TerminalCommandRequest | null
  onTerminalSessionsChange?: (summary: EditorTerminalSummary) => void
  testClient?: TestClient
}

type EditorTab = {
  path: string
  language: string | null
  content: string
  savedContent: string
  lineEnding: LineEnding
  fileHash: string
  diskChanged: boolean
  loading: boolean
  saving: boolean
  loadError: string | null
  saveError: string | null
}

type FileDialog =
  | { mode: 'create' }
  | { mode: 'rename'; path: string }
  | { mode: 'create-folder' }
  | { mode: 'rename-folder'; path: string }

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The requested file operation failed.'
}

function fileName(path: string): string {
  return path.split('/').pop() ?? path
}

function isWithinFolder(path: string, folder: string): boolean {
  return path === folder || path.startsWith(`${folder}/`)
}

function replaceFolderPrefix(path: string, from: string, to: string): string {
  if (path === from) return to
  if (!path.startsWith(`${from}/`)) return path
  return `${to}${path.slice(from.length)}`
}

function TreeBranch({
  entries,
  level,
  expanded,
  activePath,
  onToggle,
  onOpen,
  onRenameFolder,
  onDeleteFolder,
  folderActionsDisabled,
}: {
  entries: FileTreeEntry[]
  level: number
  expanded: Set<string>
  activePath: string | null
  onToggle: (path: string) => void
  onOpen: (path: string, language: string | null) => void
  onRenameFolder: (path: string) => void
  onDeleteFolder: (path: string) => void
  folderActionsDisabled: boolean
}) {
  return (
    <>
      {entries.map((entry) => {
        const indent = { paddingLeft: `${8 + level * 12}px` }
        if (entry.kind === 'dir') {
          const isExpanded = expanded.has(entry.path)
          return (
            <li key={entry.path}>
              <div className="editor-tree-dir-row">
                <button
                  type="button"
                  className="editor-tree-row editor-tree-dir"
                  style={indent}
                  aria-expanded={isExpanded}
                  aria-label={entry.path}
                  onClick={() => onToggle(entry.path)}
                  title={entry.path}
                >
                  {isExpanded ? (
                    <ChevronDown size={13} aria-hidden="true" />
                  ) : (
                    <ChevronRight size={13} aria-hidden="true" />
                  )}
                  {isExpanded ? (
                    <FolderOpen size={14} aria-hidden="true" />
                  ) : (
                    <Folder size={14} aria-hidden="true" />
                  )}
                  <span className="editor-tree-name">{entry.name}</span>
                </button>
                <button
                  type="button"
                  className="editor-tree-action"
                  aria-label={`Rename folder ${entry.path}`}
                  title={`Rename folder ${entry.path}`}
                  disabled={folderActionsDisabled}
                  onClick={() => onRenameFolder(entry.path)}
                >
                  <PencilLine size={12} aria-hidden="true" />
                </button>
                <button
                  type="button"
                  className="editor-tree-action"
                  aria-label={`Delete folder ${entry.path}`}
                  title={`Delete folder ${entry.path}`}
                  disabled={folderActionsDisabled}
                  onClick={() => onDeleteFolder(entry.path)}
                >
                  <Trash2 size={12} aria-hidden="true" />
                </button>
              </div>
              {isExpanded && entry.children.length > 0 ? (
                <ul>
                  <TreeBranch
                    entries={entry.children}
                    level={level + 1}
                    expanded={expanded}
                    activePath={activePath}
                    onToggle={onToggle}
                    onOpen={onOpen}
                    onRenameFolder={onRenameFolder}
                    onDeleteFolder={onDeleteFolder}
                    folderActionsDisabled={folderActionsDisabled}
                  />
                </ul>
              ) : null}
            </li>
          )
        }
        const active = entry.path === activePath
        return (
          <li key={entry.path}>
            <button
              type="button"
              className={`editor-tree-row editor-tree-file${active ? ' is-active' : ''}`}
              style={indent}
              aria-current={active ? 'true' : undefined}
              aria-label={entry.path}
              onClick={() => onOpen(entry.path, entry.language)}
              title={entry.path}
            >
              <FileCode2 size={14} aria-hidden="true" />
              <span className="editor-tree-name">{entry.name}</span>
            </button>
          </li>
        )
      })}
    </>
  )
}

export function EditorPane({
  projectRoot,
  indexRevision,
  fileRevision = 0,
  theme,
  active,
  openRequest = null,
  onDirtyChange,
  zen = false,
  terminalCommand = null,
  onTerminalSessionsChange,
  testClient,
}: EditorPaneProps) {
  const [report, setReport] = useState<IndexReport | null>(null)
  const [filesError, setFilesError] = useState<string | null>(null)
  const [filesLoading, setFilesLoading] = useState(false)
  const [filesRefresh, setFilesRefresh] = useState(0)
  const [tabs, setTabs] = useState<EditorTab[]>([])
  const [activePath, setActivePath] = useState<string | null>(null)
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set())
  const [pendingClose, setPendingClose] = useState<string | null>(null)
  const [fileDialog, setFileDialog] = useState<FileDialog | null>(null)
  const [fileDialogPath, setFileDialogPath] = useState('')
  const [fileActionBusy, setFileActionBusy] = useState(false)
  const [fileActionError, setFileActionError] = useState<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<string | null>(null)
  const [pendingFolderDelete, setPendingFolderDelete] = useState<string | null>(null)
  const { settings: terminalSettings, setShellIntegration } =
    useTerminalSettings()
  const terminalController = useTerminalWorkspace({
    client: tauriTerminalClient,
    projectRoot: projectRoot ?? '',
    shellIntegration: terminalSettings.shellIntegration,
  })
  const [sidebarView, setSidebarView] =
    useState<EditorSidebarView>(loadEditorSidebarView)
  const [testsOpened, setTestsOpened] = useState(
    () => loadEditorSidebarView() === 'tests',
  )
  const sidebarTabRefs = useRef<Array<HTMLButtonElement | null>>([])
  const terminalToggleRef = useRef<HTMLButtonElement | null>(null)
  const {
    layout: terminalLayout,
    setLayout: setTerminalLayout,
    toggle: toggleTerminalPanel,
    openTab: openPanelTab,
  } = useBottomPanelLayout(BOTTOM_PANEL_TAB_IDS)
  const terminalPanelActive =
    terminalLayout.open && terminalLayout.activeTab === 'terminal'
  const resolvedTestClient = testClient ?? tauriTestClient
  const testWorkspace = useTestWorkspace({
    client: resolvedTestClient,
    projectRoot: projectRoot ?? '',
    onRunStarted: (_info, cause) => {
      if (cause === 'user') openPanelTab('test-results')
    },
  })
  const {
    discover: discoverTests,
    loadedOnce: testCatalogLoaded,
    loading: testDiscoveryLoading,
  } = testWorkspace
  const discoveryRequestedRef = useRef<string | null>(null)
  useEffect(() => {
    discoveryRequestedRef.current = null
  }, [projectRoot])
  useEffect(() => {
    saveEditorSidebarView(sidebarView)
  }, [sidebarView])
  useEffect(() => {
    if (sidebarView === 'tests') setTestsOpened(true)
  }, [sidebarView])
  useEffect(() => {
    if (sidebarView !== 'tests' || !projectRoot) return
    if (testCatalogLoaded || testDiscoveryLoading) return
    if (discoveryRequestedRef.current === projectRoot) return
    discoveryRequestedRef.current = projectRoot
    void discoverTests()
  }, [
    discoverTests,
    projectRoot,
    sidebarView,
    testCatalogLoaded,
    testDiscoveryLoading,
  ])
  const handledTerminalTokenRef = useRef(0)
  useEffect(() => {
    if (!terminalCommand) return
    if (terminalCommand.token === handledTerminalTokenRef.current) return
    handledTerminalTokenRef.current = terminalCommand.token
    if (terminalCommand.id === 'toggle') {
      toggleTerminalPanel()
    } else {
      openPanelTab('terminal')
    }
  }, [terminalCommand, toggleTerminalPanel, openPanelTab])
  const tabsRef = useRef(tabs)
  const editorFocusRequestRef = useRef<{ path: string; token: number } | null>(null)
  const dirtyTabs = tabs.reduce(
    (count, tab) => count + (tab.content !== tab.savedContent ? 1 : 0),
    0,
  )

  useEffect(() => {
    onDirtyChange?.(dirtyTabs)
  }, [dirtyTabs, onDirtyChange])

  const terminalOpenCount = terminalController.tabs.length
  const terminalLiveCount = terminalController.liveCount
  useEffect(() => {
    onTerminalSessionsChange?.({
      open: terminalOpenCount,
      live: terminalLiveCount,
    })
  }, [terminalOpenCount, terminalLiveCount, onTerminalSessionsChange])

  useEffect(() => {
    tabsRef.current = tabs
  }, [tabs])

  useEffect(() => {
    if (!projectRoot) return
    const watched = tabsRef.current
      .filter((tab) => !tab.loading && !tab.saving)
      .map((tab) => ({ path: tab.path, fileHash: tab.fileHash }))
    if (watched.length === 0) return
    let cancelled = false
    void (async () => {
      for (const watchedTab of watched) {
        try {
          const source = await readFile(watchedTab.path)
          if (cancelled) return
          const normalized = toLf(source.content)
          setTabs((previous) =>
            previous.map((tab) => {
              if (
                tab.path !== watchedTab.path ||
                tab.loading ||
                tab.saving ||
                tab.fileHash !== watchedTab.fileHash
              ) {
                return tab
              }
              const dirty = tab.content !== tab.savedContent
              if (dirty) {
                const changed = source.fileHash !== tab.fileHash
                if (changed === tab.diskChanged) return tab
                return { ...tab, diskChanged: changed }
              }
              if (source.fileHash === tab.fileHash) {
                return tab.diskChanged ? { ...tab, diskChanged: false } : tab
              }
              return {
                ...tab,
                content: normalized,
                savedContent: normalized,
                lineEnding: detectLineEnding(source.content),
                fileHash: source.fileHash,
                diskChanged: false,
                loadError: null,
                saveError: null,
              }
            }),
          )
        } catch {
          // The file may disappear during an index refresh. Keep the open
          // buffer; explicit actions report the missing file.
        }
      }
    })()
    return () => {
      cancelled = true
    }
  }, [projectRoot, fileRevision, indexRevision])

  useEffect(() => {
    if (!active || !projectRoot) return
    let cancelled = false
    setFilesLoading(true)
    setFilesError(null)
    void getIndexReport()
      .then((next) => {
        if (cancelled) return
        setReport(next)
        setFilesLoading(false)
      })
      .catch((error: unknown) => {
        if (cancelled) return
        setFilesLoading(false)
        setFilesError(errorMessage(error))
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot, indexRevision, filesRefresh])

  const editableFiles = useMemo(
    () => editableProjectFiles(report?.files ?? []),
    [report],
  )
  const tree = useMemo(
    () => buildFileTree(editableFiles, report?.directories ?? []),
    [editableFiles, report],
  )
  const activeTab = tabs.find((tab) => tab.path === activePath) ?? null
  const editorFocusRequest =
    editorFocusRequestRef.current &&
    activeTab?.path === editorFocusRequestRef.current.path
      ? editorFocusRequestRef.current.token
      : undefined
  const filesBusy =
    filesLoading ||
    (active && projectRoot !== null && report === null && filesError === null)

  async function openFile(path: string, language: string | null) {
    if (
      fileActionBusy &&
      pendingFolderDelete !== null &&
      isWithinFolder(path, pendingFolderDelete)
    ) {
      return
    }
    setActivePath(path)
    setExpanded((previous) => {
      const next = new Set(previous)
      parentDirectories(path).forEach((directory) => next.add(directory))
      return next
    })
    if (tabs.some((tab) => tab.path === path)) return
    setTabs((previous) => [
      ...previous,
      {
        path,
        language,
        content: '',
        savedContent: '',
        lineEnding: '\n',
        fileHash: '',
        diskChanged: false,
        loading: true,
        saving: false,
        loadError: null,
        saveError: null,
      },
    ])
    try {
      const source = await readFile(path)
      const normalized = toLf(source.content)
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === path
            ? {
                ...tab,
                content: normalized,
                savedContent: normalized,
                lineEnding: detectLineEnding(source.content),
                fileHash: source.fileHash,
                diskChanged: false,
                loading: false,
              }
            : tab,
        ),
      )
    } catch (error: unknown) {
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === path
            ? {
                ...tab,
                loading: false,
                loadError: errorMessage(error),
              }
            : tab,
        ),
      )
    }
  }

  const lastOpenRequestRef = useRef<number | null>(null)
  const openFileRef = useRef(openFile)
  openFileRef.current = openFile
  const openLocation = useCallback(
    (path: string, _line: number | null, _column: number | null) => {
      if (!projectRoot || !isSafeTestSourcePath(path)) return
      void openFileRef.current(path, null)
    },
    [projectRoot],
  )
  const clearEditorFocusRequest = useCallback(() => {
    editorFocusRequestRef.current = null
  }, [])

  useEffect(() => {
    if (!active || !openRequest) return
    if (lastOpenRequestRef.current === openRequest.token) return
    lastOpenRequestRef.current = openRequest.token
    editorFocusRequestRef.current = {
      path: openRequest.path,
      token: openRequest.token,
    }
    void openFileRef.current(openRequest.path, openRequest.language)
  }, [active, openRequest])

  function toggleDirectory(path: string) {
    setExpanded((previous) => {
      const next = new Set(previous)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })
  }

  function handleSidebarTabKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (
      event.key !== 'ArrowRight' &&
      event.key !== 'ArrowLeft' &&
      event.key !== 'Home' &&
      event.key !== 'End'
    ) {
      return
    }
    event.preventDefault()
    const views: EditorSidebarView[] = ['explorer', 'tests']
    const currentIndex = views.indexOf(sidebarView)
    let nextIndex = currentIndex
    if (event.key === 'ArrowRight') nextIndex = (currentIndex + 1) % views.length
    else if (event.key === 'ArrowLeft') {
      nextIndex = (currentIndex - 1 + views.length) % views.length
    } else if (event.key === 'Home') nextIndex = 0
    else nextIndex = views.length - 1
    const nextView = views[nextIndex]
    setSidebarView(nextView)
    sidebarTabRefs.current[nextIndex]?.focus()
  }

  const closeTab = useCallback(
    (path: string) => {
      const index = tabs.findIndex((tab) => tab.path === path)
      if (index < 0) return
      const next = tabs.filter((tab) => tab.path !== path)
      setTabs(next)
      if (activePath === path) {
        const replacement = next[Math.min(index, Math.max(0, next.length - 1))]
        setActivePath(replacement?.path ?? null)
      }
      if (pendingClose === path) setPendingClose(null)
    },
    [activePath, pendingClose, tabs],
  )

  function requestClose(path: string) {
    const tab = tabs.find((candidate) => candidate.path === path)
    if (tab && tab.content !== tab.savedContent) {
      setPendingClose(path)
      return
    }
    closeTab(path)
  }

  function updateContent(path: string, content: string) {
    setTabs((previous) =>
      previous.map((tab) => (tab.path === path ? { ...tab, content } : tab)),
    )
  }

  async function saveActiveTab() {
    if (!activeTab || activeTab.loading || activeTab.saving) return
    if (activeTab.content === activeTab.savedContent) return
    const content = activeTab.content
    setTabs((previous) =>
      previous.map((tab) =>
        tab.path === activeTab.path
          ? { ...tab, saving: true, saveError: null }
          : tab,
      ),
    )
    try {
      const saved = await writeFile({
        path: activeTab.path,
        content: fromLf(content, activeTab.lineEnding),
        expectedHash: activeTab.fileHash,
        create: false,
      })
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === activeTab.path
            ? {
                ...tab,
                savedContent: content,
                fileHash: saved.fileHash,
                saving: false,
                diskChanged: false,
              }
            : tab,
        ),
      )
    } catch (error: unknown) {
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === activeTab.path
            ? { ...tab, saving: false, saveError: errorMessage(error) }
            : tab,
        ),
      )
    }
  }

  async function reloadActiveTab() {
    if (!activeTab || activeTab.loading || activeTab.saving) return
    if (
      activeTab.content !== activeTab.savedContent &&
      !window.confirm(
        `Reload ${activeTab.path} from disk and discard your unsaved changes?`,
      )
    ) {
      return
    }
    const path = activeTab.path
    setTabs((previous) =>
      previous.map((tab) =>
        tab.path === path
          ? { ...tab, loading: true, loadError: null, saveError: null }
          : tab,
      ),
    )
    try {
      const source = await readFile(path)
      const normalized = toLf(source.content)
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === path
            ? {
                ...tab,
                content: normalized,
                savedContent: normalized,
                lineEnding: detectLineEnding(source.content),
                fileHash: source.fileHash,
                diskChanged: false,
                loading: false,
              }
            : tab,
        ),
      )
    } catch (error: unknown) {
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === path
            ? { ...tab, loading: false, loadError: errorMessage(error) }
            : tab,
        ),
      )
    }
  }

  function cancelFileDialog() {
    setFileDialog(null)
    setFileDialogPath('')
    setFileActionError(null)
  }

  function startCreateFile() {
    setPendingDelete(null)
    setPendingFolderDelete(null)
    setFileActionError(null)
    setFileDialog({ mode: 'create' })
    setFileDialogPath('')
  }

  function startRenameActive() {
    if (!activeTab) return
    setPendingDelete(null)
    setPendingFolderDelete(null)
    setFileActionError(null)
    setFileDialog({ mode: 'rename', path: activeTab.path })
    setFileDialogPath(activeTab.path)
  }

  function startCreateFolder() {
    if (
      filesBusy ||
      fileActionBusy ||
      pendingDelete !== null ||
      pendingFolderDelete !== null
    ) {
      return
    }
    setPendingDelete(null)
    setPendingFolderDelete(null)
    setFileActionError(null)
    setFileDialog({ mode: 'create-folder' })
    setFileDialogPath('')
  }

  function startRenameFolder(path: string) {
    if (
      filesBusy ||
      fileActionBusy ||
      pendingDelete !== null ||
      pendingFolderDelete !== null
    ) {
      return
    }
    setPendingDelete(null)
    setPendingFolderDelete(null)
    setFileActionError(null)
    setFileDialog({ mode: 'rename-folder', path })
    setFileDialogPath(path)
  }

  function requestDeleteFolder(path: string) {
    if (
      filesBusy ||
      fileActionBusy ||
      pendingDelete !== null ||
      pendingFolderDelete !== null
    ) {
      return
    }
    if (
      tabs.some(
        (tab) =>
          isWithinFolder(tab.path, path) &&
          tab.content !== tab.savedContent,
      )
    ) {
      setFileActionError(
        'Save or discard unsaved changes in files inside this folder before deleting it.',
      )
      return
    }
    setFileDialog(null)
    setFileDialogPath('')
    setPendingDelete(null)
    setFileActionError(null)
    setPendingFolderDelete(path)
  }

  async function confirmDeleteFolder() {
    const folder = pendingFolderDelete
    if (!folder || fileActionBusy) return
    if (
      tabs.some(
        (tab) =>
          isWithinFolder(tab.path, folder) &&
          tab.content !== tab.savedContent,
      )
    ) {
      setFileActionError(
        'Save or discard unsaved changes in files inside this folder before deleting it.',
      )
      return
    }
    setFileActionBusy(true)
    setFileActionError(null)
    try {
      await deleteFolder(folder)
      setTabs((previous) =>
        previous.filter((tab) => !isWithinFolder(tab.path, folder)),
      )
      setActivePath((current) => {
        if (current === null || !isWithinFolder(current, folder)) return current
        const remaining = tabsRef.current.filter(
          (tab) => !isWithinFolder(tab.path, folder),
        )
        return remaining[0]?.path ?? null
      })
      setPendingClose((current) =>
        current !== null && isWithinFolder(current, folder) ? null : current,
      )
      setPendingFolderDelete(null)
      setFilesRefresh((value) => value + 1)
    } catch (error: unknown) {
      setFileActionError(errorMessage(error))
    } finally {
      setFileActionBusy(false)
    }
  }

  async function submitFileDialog(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!fileDialog || fileActionBusy) return
    const nextPath = fileDialogPath.trim()
    if (!nextPath) {
      setFileActionError(
        fileDialog.mode === 'create-folder' ||
          fileDialog.mode === 'rename-folder'
          ? 'Enter a relative folder path.'
          : 'Enter a relative file path.',
      )
      return
    }
    if (
      (fileDialog.mode === 'rename' || fileDialog.mode === 'rename-folder') &&
      nextPath === fileDialog.path
    ) {
      setFileActionError(
        fileDialog.mode === 'rename-folder'
          ? 'Choose a different folder path.'
          : 'Choose a different file path.',
      )
      return
    }
    setFileActionBusy(true)
    setFileActionError(null)
    try {
      if (fileDialog.mode === 'create-folder') {
        const saved = await createFolder(nextPath)
        setFileDialog(null)
        setFileDialogPath('')
        setExpanded((previous) => {
          const next = new Set(previous)
          parentDirectories(saved.path).forEach((directory) =>
            next.add(directory),
          )
          next.add(saved.path)
          return next
        })
        setFilesRefresh((value) => value + 1)
      } else if (fileDialog.mode === 'rename-folder') {
        const from = fileDialog.path
        const saved = await renameFolder(from, nextPath)
        setTabs((previous) =>
          previous.map((tab) => {
            const path = replaceFolderPrefix(tab.path, from, saved.path)
            return path === tab.path ? tab : { ...tab, path }
          }),
        )
        setActivePath((current) =>
          current === null
            ? current
            : replaceFolderPrefix(current, from, saved.path),
        )
        setPendingClose((current) =>
          current === null
            ? current
            : replaceFolderPrefix(current, from, saved.path),
        )
        setExpanded((previous) => {
          const next = new Set<string>()
          for (const directory of previous) {
            next.add(replaceFolderPrefix(directory, from, saved.path))
          }
          parentDirectories(saved.path).forEach((directory) =>
            next.add(directory),
          )
          next.add(saved.path)
          return next
        })
        setFileDialog(null)
        setFileDialogPath('')
        setFilesRefresh((value) => value + 1)
      } else if (fileDialog.mode === 'create') {
        const saved = await writeFile({
          path: nextPath,
          content: '',
          expectedHash: null,
          create: true,
        })
        setFileDialog(null)
        setFileDialogPath('')
        setFilesRefresh((value) => value + 1)
        await openFile(saved.path, null)
      } else {
        const target = tabs.find((tab) => tab.path === fileDialog.path)
        if (!target) {
          setFileActionError('The file is no longer open in the editor.')
          return
        }
        if (target.content !== target.savedContent) {
          setFileActionError('Save or discard unsaved changes before renaming.')
          return
        }
        const saved = await renameFile(
          target.path,
          nextPath,
          target.fileHash,
        )
        setTabs((previous) =>
          previous.map((tab) =>
            tab.path === target.path
              ? { ...tab, path: saved.path, language: null }
              : tab,
          ),
        )
        setActivePath((current) =>
          current === target.path ? saved.path : current,
        )
        setFileDialog(null)
        setFileDialogPath('')
        setFilesRefresh((value) => value + 1)
      }
    } catch (error: unknown) {
      setFileActionError(errorMessage(error))
    } finally {
      setFileActionBusy(false)
    }
  }

  function requestDeleteActive() {
    if (!activeTab || activeDirty || fileActionBusy || pendingFolderDelete !== null) {
      return
    }
    setFileDialog(null)
    setFileActionError(null)
    setPendingDelete(activeTab.path)
  }

  async function confirmDeleteActive() {
    if (!pendingDelete || fileActionBusy) return
    const target = tabs.find((tab) => tab.path === pendingDelete)
    if (!target) {
      setPendingDelete(null)
      return
    }
    if (target.content !== target.savedContent) {
      setFileActionError('Save or discard unsaved changes before deleting.')
      setPendingDelete(null)
      return
    }
    setFileActionBusy(true)
    setFileActionError(null)
    try {
      await deleteFile(target.path, target.fileHash)
      // Other tabs may have been opened while the delete was in flight, so
      // close only the target with functional updates instead of applying a
      // tabs snapshot captured before the await.
      setTabs((previous) => previous.filter((tab) => tab.path !== target.path))
      setActivePath((current) => {
        if (current !== target.path) return current
        const remaining = tabs.filter((tab) => tab.path !== target.path)
        return remaining[0]?.path ?? null
      })
      setPendingDelete(null)
      setFilesRefresh((value) => value + 1)
    } catch (error: unknown) {
      setFileActionError(errorMessage(error))
    } finally {
      setFileActionBusy(false)
    }
  }

  const activeDirty =
    activeTab !== null && activeTab.content !== activeTab.savedContent
  const fileOperationsBusy =
    fileActionBusy || pendingDelete !== null || pendingFolderDelete !== null
  const fileDialogLabel = !fileDialog
    ? ''
    : fileDialog.mode === 'create-folder'
      ? 'New folder'
      : fileDialog.mode === 'rename-folder'
        ? `Rename folder ${fileDialog.path}`
        : fileDialog.mode === 'create'
          ? 'New file'
          : `Rename ${fileDialog.path}`
  const fileDialogPlaceholder =
    fileDialog?.mode === 'rename-folder'
      ? 'src/new-folder-name'
      : fileDialog?.mode === 'create-folder'
        ? 'src/new-folder'
        : fileDialog?.mode === 'rename'
          ? 'src/new-name.ts'
          : 'src/new-file.ts'
  const folderActionsDisabled =
    filesBusy ||
    fileActionBusy ||
    pendingDelete !== null ||
    pendingFolderDelete !== null

  const testCatalog = testWorkspace.catalog
  const testTotalCount =
    testCatalog?.items.filter((item) => item.kind === 'test').length ?? 0
  const selectedTestItem =
    testWorkspace.selectedTestId === null
      ? null
      : (testCatalog?.items.find(
          (item) => item.id === testWorkspace.selectedTestId,
        ) ?? null)
  const selectedTestRoot =
    testWorkspace.selectedTestId === null
      ? null
      : (testCatalog?.roots.find(
          (root) => root.id === testWorkspace.selectedTestId,
        ) ?? null)
  const canRunAll =
    testWorkspace.loadedOnce &&
    testCatalog !== null &&
    testTotalCount > 0 &&
    testCatalog.roots.some((root) =>
      root.profiles.some(
        (profile) => profile.kind === 'run' && profile.supported,
      ),
    )
  const canRunSelected = selectedTestItem
    ? selectedTestItem.kind !== 'provider' && selectedTestItem.runnable
    : selectedTestRoot !== null
  const canStop =
    testWorkspace.activeRuns > 0 || testWorkspace.activeWatches > 0

  function revealTest(itemId: string) {
    const location =
      testCatalog?.items.find((item) => item.id === itemId)?.location ??
      testWorkspace.labels[itemId]?.location ??
      null
    if (location?.file) {
      openLocation(location.file, location.line, location.column)
    }
  }

  const testActions: TestExplorerActions = {
    setFilters: testWorkspace.setFilters,
    selectTest: testWorkspace.selectTest,
    revealTest,
    runAll: () => {
      void testWorkspace.runAll()
    },
    runSelected: () => {
      void testWorkspace.runSelected()
    },
    rerunFailed: () => {
      void testWorkspace.rerunFailed()
    },
    stopAll: () => {
      void testWorkspace.stopAll()
    },
    refresh: () => {
      void testWorkspace.refresh()
    },
    profileAction: (rootId, scope, profileId) => {
      void testWorkspace.runScope(rootId, scope, profileId)
    },
    stopWatch: (watchId) => {
      void testWorkspace.stopWatch(watchId)
    },
    clearNotice: testWorkspace.clearNotice,
  }
  const editorPaneStyle = {
    '--editor-sidebar-width':
      sidebarView === 'tests' ? 'clamp(240px, 24vw, 280px)' : '190px',
  } as CSSProperties

  const fileDialogForm = fileDialog ? (
    <form
      className="editor-file-form"
      onSubmit={(event) => void submitFileDialog(event)}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault()
          cancelFileDialog()
        }
      }}
    >
      <label className="editor-file-form-label" htmlFor="editor-file-path">
        {fileDialogLabel}
      </label>
      <div className="editor-file-form-row">
        <input
          id="editor-file-path"
          className="editor-file-input"
          value={fileDialogPath}
          onChange={(event) => setFileDialogPath(event.target.value)}
          placeholder={fileDialogPlaceholder}
          spellCheck={false}
          autoFocus
        />
        <Button
          type="submit"
          size="sm"
          disabled={fileActionBusy}
          aria-busy={fileActionBusy}
        >
          {fileActionBusy ? (
            <LoaderCircle className="spin" size={13} aria-hidden="true" />
          ) : null}
          {fileDialog.mode === 'create' || fileDialog.mode === 'create-folder'
            ? 'Create'
            : 'Rename'}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={cancelFileDialog}
          disabled={fileActionBusy}
        >
          Cancel
        </Button>
      </div>
    </form>
  ) : null

  if (!projectRoot) {
    return (
      <section
        className={`editor-pane editor-pane-empty${zen ? ' is-zen' : ''}`}
        aria-label="File editor"
      >
        <div className="empty-state">
          <span className="empty-icon" aria-hidden="true">
            <FileCode2 size={18} />
          </span>
          <h3>No project open</h3>
          <p>Open a project to browse and edit its files.</p>
        </div>
      </section>
    )
  }

  return (
    <section
      className={`editor-pane${zen ? ' is-zen' : ''}${
        sidebarView === 'tests' ? ' has-tests-view' : ''
      }`}
      style={editorPaneStyle}
      aria-label="File editor"
    >
      <div className="editor-files" role="group" aria-label="Explorer and tests">
        <div
          className="editor-sidebar-tabs"
          role="tablist"
          aria-label="Editor sidebar views"
          aria-orientation="horizontal"
          onKeyDown={handleSidebarTabKeyDown}
        >
          <button
            ref={(element) => {
              sidebarTabRefs.current[0] = element
            }}
            type="button"
            role="tab"
            id="editor-sidebar-tab-explorer"
            aria-selected={sidebarView === 'explorer'}
            aria-controls="editor-sidebar-panel-explorer"
            tabIndex={sidebarView === 'explorer' ? 0 : -1}
            className={`editor-sidebar-tab${
              sidebarView === 'explorer' ? ' is-active' : ''
            }`}
            onClick={() => setSidebarView('explorer')}
          >
            Explorer
          </button>
          <button
            ref={(element) => {
              sidebarTabRefs.current[1] = element
            }}
            type="button"
            role="tab"
            id="editor-sidebar-tab-tests"
            aria-selected={sidebarView === 'tests'}
            aria-controls="editor-sidebar-panel-tests"
            tabIndex={sidebarView === 'tests' ? 0 : -1}
            className={`editor-sidebar-tab${
              sidebarView === 'tests' ? ' is-active' : ''
            }`}
            onClick={() => setSidebarView('tests')}
          >
            Tests
          </button>
        </div>
        <div
          className="editor-sidebar-panel"
          role="tabpanel"
          id="editor-sidebar-panel-explorer"
          aria-labelledby="editor-sidebar-tab-explorer"
          hidden={sidebarView !== 'explorer'}
        >
        <header className="editor-files-head">
          <div>
            <p className="pane-kicker">Workspace</p>
            <h3>Explorer</h3>
          </div>
          <div className="editor-files-actions">
            <span className="editor-file-count" aria-label="Editable files">
              {editableFiles.length}
            </span>
            <button
              type="button"
              className="editor-icon-button"
              aria-label="New file"
              title="New file"
              onClick={startCreateFile}
              disabled={
                filesBusy ||
                fileActionBusy ||
                pendingDelete !== null ||
                pendingFolderDelete !== null
              }
            >
              <FilePlus2 size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="editor-icon-button"
              aria-label="New folder"
              title="New folder"
              onClick={startCreateFolder}
              disabled={
                filesBusy ||
                fileActionBusy ||
                pendingDelete !== null ||
                pendingFolderDelete !== null
              }
            >
              <FolderPlus size={14} aria-hidden="true" />
            </button>
            <button
              ref={terminalToggleRef}
              type="button"
              className={`editor-icon-button${terminalPanelActive ? ' is-active' : ''}`}
              aria-label="Terminal"
              aria-pressed={terminalPanelActive}
              title={terminalPanelActive ? 'Hide terminal' : 'Show terminal'}
              onClick={() => {
                if (terminalPanelActive) {
                  setTerminalLayout({ ...terminalLayout, open: false })
                } else {
                  openPanelTab('terminal')
                }
              }}
            >
              <SquareTerminal size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="editor-icon-button"
              aria-label="Refresh files"
              title="Refresh files"
              onClick={() => setFilesRefresh((value) => value + 1)}
              disabled={filesBusy}
            >
              {filesBusy ? (
                <LoaderCircle
                  className="spin"
                  size={13}
                  aria-hidden="true"
                />
              ) : (
                <RefreshCw size={13} aria-hidden="true" />
              )}
            </button>
          </div>
        </header>
        {fileDialog && fileDialog.mode !== 'rename' ? fileDialogForm : null}
        <div className="editor-files-scroll" aria-busy={filesBusy}>
          {filesError ? (
            <div className="editor-files-state" role="alert">
              <CircleAlert size={15} aria-hidden="true" />
              <p>{filesError}</p>
            </div>
          ) : filesBusy && tree.length === 0 ? (
            <div className="editor-files-state" role="status">
              <LoaderCircle className="spin" size={15} aria-hidden="true" />
              <p>Indexing project…</p>
            </div>
          ) : tree.length === 0 ? (
            <div className="editor-files-state" role="status">
              <p>No visible project folders or editable text files were found.</p>
            </div>
          ) : (
            <ul className="editor-tree" aria-label="Project files">
              <TreeBranch
                entries={tree}
                level={0}
                expanded={expanded}
                activePath={activePath}
                onToggle={toggleDirectory}
                onOpen={(path, language) => void openFile(path, language)}
                onRenameFolder={startRenameFolder}
                onDeleteFolder={requestDeleteFolder}
                folderActionsDisabled={folderActionsDisabled}
              />
            </ul>
          )}
        </div>
        </div>
        <div
          className="editor-sidebar-panel"
          role="tabpanel"
          id="editor-sidebar-panel-tests"
          aria-labelledby="editor-sidebar-tab-tests"
          hidden={sidebarView !== 'tests'}
        >
          {testsOpened ? (
            <TestExplorer
              catalog={testWorkspace.catalog}
              tree={testWorkspace.tree}
              providers={testWorkspace.providers}
              catalogErrors={testWorkspace.catalogErrors}
              filters={testWorkspace.filters}
              selectedTestId={testWorkspace.selectedTestId}
              loading={testWorkspace.loading}
              loadedOnce={testWorkspace.loadedOnce}
              discoveryError={testWorkspace.discoveryError}
              actionError={testWorkspace.actionError}
              notice={testWorkspace.notice}
              profilesByRoot={testWorkspace.profilesByRoot}
              watches={testWorkspace.watches}
              activeRuns={testWorkspace.activeRuns}
              canRunAll={canRunAll}
              canRunSelected={canRunSelected}
              canRerunFailed={testWorkspace.canRerunFailed}
              rerunFailedReason={testWorkspace.rerunFailedReason}
              canStop={canStop}
              actions={testActions}
            />
          ) : null}
        </div>
      </div>

      <div className="editor-work">
      <section
        className={`editor-main${
          terminalLayout.open && !zen && terminalLayout.maximized
            ? ' is-hidden'
            : ''
        }`}
        aria-label="Editor"
      >
        {fileActionError ? (
          <div className="editor-error editor-file-error" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{fileActionError}</span>
          </div>
        ) : null}
        {fileDialog?.mode === 'rename' ? fileDialogForm : null}
        {pendingFolderDelete ? (
          <div className="editor-confirm" role="alert">
            <span>
              Delete folder {pendingFolderDelete} and everything inside it? This
              cannot be undone.
            </span>
            <div className="editor-confirm-actions">
              <Button
                type="button"
                variant="destructive"
                size="sm"
                disabled={fileActionBusy}
                onClick={() => void confirmDeleteFolder()}
              >
                {fileActionBusy ? (
                  <LoaderCircle className="spin" size={13} aria-hidden="true" />
                ) : (
                  <Trash2 size={13} aria-hidden="true" />
                )}
                Delete folder
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={fileActionBusy}
                onClick={() => setPendingFolderDelete(null)}
              >
                Cancel
              </Button>
            </div>
          </div>
        ) : null}
        {pendingDelete ? (
          <div className="editor-confirm" role="alert">
            <span>Delete {pendingDelete} from disk? This cannot be undone.</span>
            <div className="editor-confirm-actions">
              <Button
                type="button"
                variant="destructive"
                size="sm"
                disabled={fileActionBusy}
                onClick={() => void confirmDeleteActive()}
              >
                {fileActionBusy ? (
                  <LoaderCircle className="spin" size={13} aria-hidden="true" />
                ) : (
                  <Trash2 size={13} aria-hidden="true" />
                )}
                Delete file
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={fileActionBusy}
                onClick={() => setPendingDelete(null)}
              >
                Cancel
              </Button>
            </div>
          </div>
        ) : null}
        {pendingClose ? (
          <div className="editor-confirm" role="alert">
            <span>Discard unsaved changes in {pendingClose}?</span>
            <div className="editor-confirm-actions">
              <Button
                type="button"
                variant="destructive"
                size="sm"
                onClick={() => closeTab(pendingClose)}
              >
                Discard
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => setPendingClose(null)}
              >
                Keep editing
              </Button>
            </div>
          </div>
        ) : null}

        {tabs.length > 0 ? (
          <div className="editor-tabstrip" role="group" aria-label="Open files">
            {tabs.map((tab) => {
              const activeTabItem = tab.path === activePath
              const dirty = tab.content !== tab.savedContent
              return (
                <div
                  key={tab.path}
                  className={`editor-tab${activeTabItem ? ' is-active' : ''}${
                    dirty ? ' is-dirty' : ''
                  }`}
                >
                  <button
                    type="button"
                    className="editor-tab-label"
                    aria-label={`${tab.path}${dirty ? ' (unsaved)' : ''}`}
                    aria-current={activeTabItem ? 'true' : undefined}
                    title={tab.path}
                    onClick={() => setActivePath(tab.path)}
                  >
                    {dirty ? (
                      <span className="editor-dirty-dot" aria-hidden="true" />
                    ) : null}
                    <span className="editor-tab-name">{fileName(tab.path)}</span>
                  </button>
                  <button
                    type="button"
                    className="editor-tab-close"
                    aria-label={`Close ${tab.path}`}
                    title={`Close ${tab.path}`}
                    onClick={() => requestClose(tab.path)}
                  >
                    <X size={12} aria-hidden="true" />
                  </button>
                </div>
              )
            })}
          </div>
        ) : null}

        {activeTab ? (
          <>
            <div className="editor-toolbar">
              <span className="editor-current-path" title={activeTab.path}>
                {activeTab.path}
              </span>
              <span
                className={`editor-state${activeDirty ? ' is-dirty' : ''}`}
                role="status"
                aria-live="polite"
              >
                {activeTab.loading
                  ? 'Reading…'
                  : activeTab.saving
                    ? 'Saving…'
                    : activeDirty
                      ? 'Unsaved changes'
                      : 'Saved'}
              </span>
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="editor-save"
                disabled={
                  activeTab.loading ||
                  activeTab.saving ||
                  activeTab.loadError !== null ||
                  !activeDirty
                }
                aria-busy={activeTab.saving}
                onClick={() => void saveActiveTab()}
              >
                {activeTab.saving ? (
                  <LoaderCircle
                    className="spin"
                    size={13}
                    aria-hidden="true"
                  />
                ) : (
                  <Save size={13} aria-hidden="true" />
                )}
                Save
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Rename current file"
                title="Rename current file"
                disabled={
                  activeTab.loading ||
                  activeTab.saving ||
                  activeTab.loadError !== null ||
                  activeDirty ||
                  fileOperationsBusy
                }
                onClick={startRenameActive}
              >
                <PencilLine size={14} aria-hidden="true" />
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label="Delete current file"
                title="Delete current file from disk"
                disabled={
                  activeTab.loading ||
                  activeTab.saving ||
                  activeTab.loadError !== null ||
                  activeDirty ||
                  fileOperationsBusy
                }
                onClick={requestDeleteActive}
              >
                <Trash2 size={14} aria-hidden="true" />
              </Button>
            </div>
            {activeTab.diskChanged ? (
              <div className="editor-error is-warning" role="alert">
                <CircleAlert size={14} aria-hidden="true" />
                <span>
                  This file changed on disk while you have unsaved edits.
                </span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="editor-reload"
                  onClick={() => void reloadActiveTab()}
                >
                  Reload
                </Button>
              </div>
            ) : null}
            {activeTab.saveError ? (
              <div className="editor-error" role="alert">
                <CircleAlert size={14} aria-hidden="true" />
                <span>{activeTab.saveError}</span>
              </div>
            ) : null}
            <div className="editor-surface">
              {activeTab.loading ? (
                <div className="empty-state editor-empty" role="status">
                  <span className="empty-icon" aria-hidden="true">
                    <LoaderCircle className="spin" size={18} />
                  </span>
                  <h3>Reading {fileName(activeTab.path)}…</h3>
                  <p>{activeTab.path}</p>
                </div>
              ) : activeTab.loadError ? (
                <div className="empty-state editor-empty" role="alert">
                  <span className="empty-icon" aria-hidden="true">
                    <CircleAlert size={18} />
                  </span>
                  <h3>File could not be opened</h3>
                  <p>{activeTab.loadError}</p>
                </div>
              ) : (
                <Suspense
                  fallback={
                    <div className="empty-state editor-empty" role="status">
                      <span className="empty-icon" aria-hidden="true">
                        <LoaderCircle className="spin" size={18} />
                      </span>
                      <h3>Loading editor…</h3>
                      <p>{activeTab.path}</p>
                    </div>
                  }
                >
                  <CodeEditor
                    key={activeTab.path}
                    value={activeTab.content}
                    language={activeTab.language}
                    path={activeTab.path}
                    theme={theme}
                    ariaLabel={`Editing ${activeTab.path}`}
                    focusRequest={editorFocusRequest}
                    onChange={(value) => updateContent(activeTab.path, value)}
                    onSave={() => void saveActiveTab()}
                    onFocusRequestHandled={clearEditorFocusRequest}
                  />
                </Suspense>
              )}
            </div>
          </>
        ) : (
          <div className="empty-state editor-empty" role="status">
            <span className="empty-icon" aria-hidden="true">
              <FileCode2 size={18} />
            </span>
            <h3>No file open</h3>
            <p>
              Choose a file in the explorer to edit it. Saves write the UTF-8
              text to the project; unsaved tabs are marked.
            </p>
          </div>
        )}
      </section>
      <BottomPanel
        layout={{ ...terminalLayout, open: terminalLayout.open && !zen }}
        onLayoutChange={setTerminalLayout}
        ariaLabel="Bottom panel"
        focusReturnRef={terminalToggleRef}
        tabs={[
          {
            id: 'terminal',
            label: 'Terminal',
            content: (
              <TerminalWorkspace
                controller={terminalController}
                theme={theme}
                commands={terminalCommand}
                shellIntegration={terminalSettings.shellIntegration}
                onShellIntegrationChange={setShellIntegration}
              />
            ),
          },
          {
            id: 'test-results',
            label: 'Test Results',
            content: (
              <TestResultsPanel
                runs={testWorkspace.runs}
                selectedRun={testWorkspace.selectedRun}
                selectedRunId={testWorkspace.selectedRunId}
                selectedTestId={testWorkspace.selectedTestId}
                loadingRun={testWorkspace.selectedRun?.hydrate === 'info'}
                error={testWorkspace.resultsError}
                labelFor={testWorkspace.labelFor}
                onSelectRun={testWorkspace.selectRun}
                onSelectTest={testWorkspace.selectTest}
                onOpenLocation={openLocation}
                canRerunFailed={testWorkspace.canRerunFailed}
                rerunFailedReason={testWorkspace.rerunFailedReason}
                canStop={canStop}
                onRerunFailed={() => {
                  void testWorkspace.rerunFailed()
                }}
                onStop={() => {
                  void testWorkspace.stopAll()
                }}
              />
            ),
          },
        ]}
      />
      </div>
    </section>
  )
}

