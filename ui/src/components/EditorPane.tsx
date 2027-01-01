import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useSyncExternalStore,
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
  FlaskConical,
  Folder,
  FolderOpen,
  FolderPlus,
  LoaderCircle,
  PanelBottom,
  PencilLine,
  RefreshCw,
  Replace,
  Save,
  Settings2,
  SquareTerminal,
  Trash2,
  WandSparkles,
  Wrench,
  X,
} from 'lucide-react'
import {
  gitGutter,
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
import {
  fileScopeFallbackRoots,
  useTestWorkspace,
} from '../testing/testWorkspace'
import type { TestRunView, TestWatchView } from '../testing/types'
import type { Theme } from '../theme'
import { editorLspClient } from '../lspClient'
import { ProblemsPanel, type ProblemItem } from './ProblemsPanel'
import { SymbolQuickOpen } from './SymbolQuickOpen'
import { EditorSettingsDialog } from './EditorSettingsDialog'
import { useInlineCompletion } from '../editor/useInlineCompletion'
import { GoToLineDialog } from './GoToLineDialog'
import { isMarkdownPath } from './markdownPaths'
import { confirmAction } from '../confirm'
import { parseGitGutterDiff, type GitGutterMark } from '../editor/gitGutterDiff'
import { ImageView } from './ImageView'
import { GitChangesView } from './GitChangesView'
import type { DocumentLock } from '../documentOperations'
import { CommandRegistry } from '../workspace/commands'
import { DecorationLaneRegistry } from '../workspace/decorationLanes'
import {
  SIDEBAR_STORAGE_KEY_V1,
  SIDEBAR_STORAGE_KEY_V2,
  SidebarRegistry,
  SidebarStorageOwner,
} from '../workspace/sidebarViews'
import { testDecorationLane } from '../editor/lanes/testLane'
import { EditorWorkspaceService } from '../workspace/editorWorkspace'
import { WorkspaceSession } from '../workspace/session'
import { WorkspaceTabs } from './WorkspaceTabs'
import { WorkspaceUiStateService } from '../workspace/uiState'
import { LspWorkspaceController } from '../lsp/controller'
import { normalizeNavigationLocations } from '../lsp/navigation'
import type { TestEditorDecoration } from './testDecorations'
import {
  loadEditorSettings,
  resetEditorSettings,
  saveEditorSettings,
  type EditorSettings,
} from '../editorSettings'
import type {
  IndexReport,
  TestCatalog,
  TestItem,
  TestProfile,
  TestRoot,
  TestRunStatus,
  TestScope,
  TestWatchState,
} from '../types'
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
import {
  testFileTargets,
  testItemsAtLine,
} from './testDecorations'
import { DebugPanel } from '../debug/DebugPanel'
import { createDebugExtension } from '../debug/breakpointExtension'
import { bindDebugProject, startDebug } from '../debug/store'

const CodeEditor = lazy(() =>
  import('./CodeEditor').then((module) => ({ default: module.CodeEditor })),
)

const MarkdownPreview = lazy(() =>
  import('./MarkdownPreview').then((module) => ({ default: module.MarkdownPreview })),
)

export type EditorOpenRequest = {
  path: string
  language: string | null
  token: number
  line?: number | null
  column?: number | null
}

const BOTTOM_PANEL_TAB_IDS = ['terminal', 'test-results', 'problems', 'debug']

export const EDITOR_SIDEBAR_STORAGE_KEY = SIDEBAR_STORAGE_KEY_V2
export const LEGACY_EDITOR_SIDEBAR_STORAGE_KEY = SIDEBAR_STORAGE_KEY_V1

const sidebarStorageOwner = new SidebarStorageOwner()

export type EditorSidebarView = 'explorer' | 'tests' | 'git'

function loadEditorSidebarView(): EditorSidebarView {
  try {
    return sidebarStorageOwner.read()
  } catch {
    return 'explorer'
  }
}

function saveEditorSidebarView(view: EditorSidebarView): void {
  try {
    sidebarStorageOwner.write(view)
  } catch {
    // The view still applies for this session when storage fails.
  }
}

export type EditorTerminalSummary = {
  open: number
  live: number
}

export type TestCommandRequest = {
  id:
    | 'show'
    | 'runAll'
    | 'runFile'
    | 'rerunFailed'
    | 'stop'
    | 'runAtCursor'
  token: number
}

export type EditorTestSummary = {
  activeRuns: number
  activeWatches: number
  activeFilePath: string | null
  catalogLoaded: boolean
  activeFileTestCount: number
  activeFileFallbackLabel: string | null
  cursorTestCount: number
  canRerunFailed: boolean
  rerunFailedCount: number
}

type TestRevealState = {
  path: string
  line: number
  column?: number
  token: number
}

type TestActionProfileKind = 'run' | 'watch' | 'coverage'

type PendingTestActionInput =
  | { kind: 'runAll' }
  | { kind: 'file'; profileKind: TestActionProfileKind; file: string }
  | {
      kind: 'cursor'
      profileKind: TestActionProfileKind
      file: string
      line: number
    }
  | { kind: 'selectCursor'; file: string; line: number }

type PendingTestAction = PendingTestActionInput & { token: number }

type TestTargetGroup = {
  root: TestRoot
  items: TestItem[]
  profile: TestProfile
}

type TestTargetResolution =
  | { ok: true; groups: TestTargetGroup[] }
  | { ok: false; reason: string }

type EditorTestActionMenuItem = {
  key: string
  label: string
  reason?: string | null
  disabled?: boolean
  onSelect?: () => void
}

function positiveLineNumber(value: unknown): value is number {
  return (
    typeof value === 'number' &&
    Number.isFinite(value) &&
    Number.isInteger(value) &&
    value > 0
  )
}

function positiveColumnNumber(value: unknown): number | undefined {
  return typeof value === 'number' &&
    Number.isFinite(value) &&
    Number.isInteger(value) &&
    value > 0
    ? value
    : undefined
}

function profileKindTitle(kind: TestActionProfileKind): string {
  return kind === 'watch' ? 'Watch' : kind === 'coverage' ? 'Coverage' : 'Run'
}

function defaultProfileForKind(
  root: TestRoot,
  kind: TestActionProfileKind,
): { profile: TestProfile | null; reason: string | null } {
  const candidates = root.profiles.filter((profile) => profile.kind === kind)
  const supported = candidates.find((profile) => profile.supported) ?? null
  if (supported) return { profile: supported, reason: null }
  if (candidates.length > 0) {
    const first = candidates[0]
    return {
      profile: null,
      reason: first.reason ?? `${first.label} is not supported for this root.`,
    }
  }
  return {
    profile: null,
    reason:
      kind === 'coverage'
        ? 'Coverage is not available for this root.'
        : `No ${profileKindTitle(kind)} profile is available for this root.`,
  }
}

function fallbackLabelForRoots(
  roots: TestRoot[],
  providers: { providerId: string; label: string }[],
): string | null {
  if (roots.length === 0) return null
  const labels: string[] = []
  for (const root of roots) {
    const label =
      providers.find((provider) => provider.providerId === root.providerId)
        ?.label ?? root.providerId
    if (!labels.includes(label)) labels.push(label)
  }
  return `${labels.join(' / ')} owning-target fallback`
}

function resolveTestTargets(
  catalog: TestCatalog,
  targets: TestItem[],
  kind: TestActionProfileKind,
  messages: { empty: string; nonRunnable: string },
): TestTargetResolution {
  if (targets.length === 0) {
    return { ok: false, reason: messages.empty }
  }
  const runnable = targets.filter((item) => item.runnable)
  if (runnable.length === 0) {
    return { ok: false, reason: messages.nonRunnable }
  }
  const grouped = new Map<string, TestItem[]>()
  for (const item of runnable) {
    const items = grouped.get(item.rootId)
    if (items) items.push(item)
    else grouped.set(item.rootId, [item])
  }
  const groups: TestTargetGroup[] = []
  for (const [rootId, items] of grouped) {
    const root = catalog.roots.find((candidate) => candidate.id === rootId)
    if (!root) {
      return {
        ok: false,
        reason: 'The test root is no longer in the catalog. Refresh tests.',
      }
    }
    const found = defaultProfileForKind(root, kind)
    if (!found.profile) {
      return {
        ok: false,
        reason: found.reason ?? 'No runnable test profile is available.',
      }
    }
    groups.push({ root, items, profile: found.profile })
  }
  return { ok: true, groups }
}

function countFailedResults(runs: TestRunView[]): number {
  const finished = runs.filter(
    (run) =>
      run.info.state !== 'queued' &&
      run.info.state !== 'running' &&
      run.info.state !== 'cancelling',
  )
  if (finished.length === 0) return 0
  const newest = finished.reduce((latest, run) =>
    run.info.startSequence > latest.info.startSequence ? run : latest,
  )
  return newest.results.filter(
    (result) => result.status === 'failed' || result.status === 'errored',
  ).length
}

function isActiveRunStatus(state: TestRunStatus): boolean {
  return state === 'queued' || state === 'running' || state === 'cancelling'
}

function runTerminalAnnouncement(run: TestRunView): string {
  const label = run.info.label
  switch (run.info.state) {
    case 'passed':
      return `Test run passed: ${label}.`
    case 'failed':
      return `Test run failed: ${label}.`
    case 'noTests':
      return `Test run found no tests: ${label}.`
    case 'incomplete':
      return `Test run incomplete: ${label}.`
    case 'cancelled':
      return `Test run stopped: ${label}.`
    case 'errored':
      return `Test run error: ${label}.`
    default:
      return `Test run finished: ${label}.`
  }
}

function watchStateAnnouncement(watch: TestWatchView): string | null {
  if (watch.state === 'error') {
    return `Test watch error: ${watch.info.label}${
      watch.error ? `: ${watch.error}` : ''
    }.`
  }
  if (watch.state === 'stopped') {
    return `Test watch stopped: ${watch.info.label}.`
  }
  return null
}

function describeTestActivity(
  activeRuns: number,
  activeWatches: number,
): string {
  const parts: string[] = []
  if (activeRuns > 0) {
    parts.push(
      `${activeRuns} active test run${activeRuns === 1 ? '' : 's'}`,
    )
  }
  if (activeWatches > 0) {
    parts.push(
      `${activeWatches} active test watch${activeWatches === 1 ? '' : 'es'}`,
    )
  }
  return parts.join(', ')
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
  testCommand?: TestCommandRequest | null
  onTestActivityChange?: (summary: EditorTestSummary) => void
  workspaceService?: EditorWorkspaceService
  uiState?: WorkspaceUiStateService
  session?: WorkspaceSession
  onQuickOpen?: () => void
  quickOpenShortcut?: string
  onDirtyPathsChange?: (paths: string[]) => void
  onActiveLocationChange?: (location: { path: string; line: number } | null) => void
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

function EditorTestActionsMenu({
  items,
  onOpen,
}: {
  items: EditorTestActionMenuItem[]
  onOpen?: () => void
}) {
  const [open, setOpen] = useState(false)
  const wrapRef = useRef<HTMLSpanElement | null>(null)
  const menuRef = useRef<HTMLDivElement | null>(null)
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([])
  const lastItemsKeyRef = useRef<string | null>(null)
  const itemsKey = items
    .map((item) => `${item.key}:${item.disabled ? 'd' : 'e'}:${item.label}`)
    .join('|')
  const enabledIndexes = items
    .map((item, index) => (item.disabled ? -1 : index))
    .filter((index) => index >= 0)

  function focusTrigger() {
    wrapRef.current?.querySelector<HTMLButtonElement>('button')?.focus()
  }

  function close(returnFocus: boolean) {
    setOpen(false)
    if (returnFocus) focusTrigger()
  }

  useEffect(() => {
    if (!open) return
    const first = enabledIndexes[0]
    if (first !== undefined) itemRefs.current[first]?.focus()
    else menuRef.current?.focus()
    // Focus the first usable item when the menu opens.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [open])

  useEffect(() => {
    if (!open) {
      lastItemsKeyRef.current = null
      return
    }
    if (lastItemsKeyRef.current === null) {
      lastItemsKeyRef.current = itemsKey
      return
    }
    if (lastItemsKeyRef.current === itemsKey) return
    lastItemsKeyRef.current = itemsKey
    const active = document.activeElement
    const activeIsMenuItem =
      active instanceof HTMLElement &&
      active.getAttribute('role') === 'menuitem' &&
      Boolean(menuRef.current?.contains(active))
    if (activeIsMenuItem) return
    const first = enabledIndexes[0]
    if (first !== undefined) itemRefs.current[first]?.focus()
    else menuRef.current?.focus()
    // Async catalog updates replace the initial "Discovering tests…" row.
    // oxlint-disable-next-line react-hooks/exhaustive-deps
  }, [itemsKey, open])

  useEffect(() => {
    if (!open) return
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target
      if (!(target instanceof Node)) return
      if (wrapRef.current?.contains(target)) return
      setOpen(false)
    }
    document.addEventListener('pointerdown', handlePointerDown)
    return () => document.removeEventListener('pointerdown', handlePointerDown)
  }, [open])

  function handleKeyDown(event: ReactKeyboardEvent<HTMLDivElement>) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (enabledIndexes.length === 0) return
      const current = itemRefs.current.findIndex(
        (item) => item === document.activeElement,
      )
      if (current < 0) {
        const edge =
          event.key === 'ArrowDown'
            ? enabledIndexes[0]
            : enabledIndexes[enabledIndexes.length - 1]
        itemRefs.current[edge]?.focus()
        return
      }
      const next =
        event.key === 'ArrowDown'
          ? (enabledIndexes.find((index) => index > current) ??
            enabledIndexes[0])
          : ([...enabledIndexes].reverse().find((index) => index < current) ??
            enabledIndexes[enabledIndexes.length - 1])
      itemRefs.current[next]?.focus()
    } else if (event.key === 'Home') {
      event.preventDefault()
      const first = enabledIndexes[0]
      if (first !== undefined) itemRefs.current[first]?.focus()
    } else if (event.key === 'End') {
      event.preventDefault()
      const last = enabledIndexes[enabledIndexes.length - 1]
      if (last !== undefined) itemRefs.current[last]?.focus()
    } else if (event.key === 'Escape') {
      event.preventDefault()
      close(true)
    } else if (event.key === 'Tab') {
      close(true)
    }
  }

  return (
    <span className="editor-test-actions" ref={wrapRef}>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        className="editor-test-actions-trigger"
        aria-label="Test actions"
        aria-haspopup="menu"
        aria-expanded={open}
        title="Test actions at cursor and file"
        onClick={() => {
          const next = !open
          if (next) onOpen?.()
          setOpen(next)
        }}
      >
        <FlaskConical size={13} aria-hidden="true" />
        <span className="editor-action-label">Test actions</span>
      </Button>
      {open ? (
        <div
          ref={menuRef}
          className="test-menu editor-test-actions-menu"
          role="menu"
          aria-label="Test actions at cursor and file"
          tabIndex={-1}
          onKeyDown={handleKeyDown}
        >
          {items.length === 0 ? (
            <button
              type="button"
              role="menuitem"
              className="test-menu-item is-disabled"
              aria-disabled="true"
              tabIndex={-1}
            >
              <span className="test-menu-item-label">
                No test actions are available.
              </span>
            </button>
          ) : (
            items.map((item, index) => (
              <button
                key={item.key}
                ref={(element) => {
                  itemRefs.current[index] = element
                }}
                type="button"
                role="menuitem"
                className={`test-menu-item${
                  item.disabled ? ' is-disabled' : ''
                }`}
                aria-disabled={item.disabled ? 'true' : undefined}
                tabIndex={-1}
                onClick={() => {
                  if (item.disabled) return
                  item.onSelect?.()
                  close(true)
                }}
              >
                <span className="test-menu-item-label">{item.label}</span>
                {item.disabled && item.reason ? (
                  <span className="test-menu-item-reason">
                    {item.reason}
                  </span>
                ) : null}
              </button>
            ))
          )}
        </div>
      ) : null}
    </span>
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
  testCommand = null,
  onTestActivityChange,
  workspaceService: providedWorkspaceService,
  uiState: providedUiState,
  session,
  onQuickOpen,
  quickOpenShortcut,
  onDirtyPathsChange,
  onActiveLocationChange,
}: EditorPaneProps) {
  const [sessionRevision, setSessionRevision] = useState(0)
  useEffect(() => session?.subscribe(() => setSessionRevision((value) => value + 1)), [session])

  const [report, setReport] = useState<IndexReport | null>(null)
  const [filesError, setFilesError] = useState<string | null>(null)
  const [filesLoading, setFilesLoading] = useState(false)
  const [filesRefresh, setFilesRefresh] = useState(0)
  const [tabs, setTabs] = useState<EditorTab[]>([])
  const [activePath, setActivePath] = useState<string | null>(null)
  const [pendingClose, setPendingClose] = useState<string | null>(null)
  const [fileDialog, setFileDialog] = useState<FileDialog | null>(null)
  const [fileDialogPath, setFileDialogPath] = useState('')
  const [fileActionBusy, setFileActionBusy] = useState(false)
  const [fileActionError, setFileActionError] = useState<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<string | null>(null)
  const [pendingFolderDelete, setPendingFolderDelete] = useState<string | null>(null)
  const [cursorLine, setCursorLine] = useState(1)
  const [markdownPreview, setMarkdownPreview] = useState(false)
  const [markdownError, setMarkdownError] = useState<string | null>(null)
  const [gitGutterMarks, setGitGutterMarks] = useState<GitGutterMark[]>([])
  const gutterVersionRef = useRef(new Map<string, number>())
  const [revealRequest, setRevealRequest] = useState<TestRevealState | null>(
    null,
  )
  const [localTestNotice, setLocalTestNotice] = useState<string | null>(null)
  const [staleTestPaths, setStaleTestPaths] = useState<Set<string>>(
    () => new Set(),
  )
  const [dismissedStalePaths, setDismissedStalePaths] = useState<Set<string>>(
    () => new Set(),
  )
  const [pendingTestAction, setPendingTestAction] =
    useState<PendingTestAction | null>(null)
  const [testAnnouncement, setTestAnnouncement] = useState('')
  const [lspRevision, setLspRevision] = useState(0)
  const [symbolOpen, setSymbolOpen] = useState(false)
  const [editorSettings, setEditorSettings] = useState<EditorSettings>(
    loadEditorSettings,
  )
  const [editorSettingsOpen, setEditorSettingsOpen] = useState(false)
  const [goToLineOpen, setGoToLineOpen] = useState(false)
  const [multiCursorNotice, setMultiCursorNotice] = useState<string | null>(null)
  const sidebarRegistry = useMemo(() => {
    const registry = new SidebarRegistry()
    registry.register({ id: 'explorer', label: 'Explorer', order: 10 })
    registry.register({ id: 'tests', label: 'Tests', order: 20 })
    registry.register({ id: 'git', label: 'Changes', order: 30 })
    return registry
  }, [])
  const commandRegistry = useMemo(() => new CommandRegistry(), [])
  const decorationLanes = useMemo(() => {
    const registry = new DecorationLaneRegistry<TestEditorDecoration>()
    registry.register(testDecorationLane)
    return registry
  }, [])
  const workspaceService = useMemo(
    () => providedWorkspaceService ?? new EditorWorkspaceService(),
    [providedWorkspaceService],
  )
  const fallbackUiState = useMemo(() => new WorkspaceUiStateService(), [])
  const uiState = providedUiState ?? fallbackUiState
  const expanded = useSyncExternalStore(
    uiState.subscribe,
    uiState.getExpandedFolders,
  )
  useEffect(() => {
    uiState.setExpandedFolders(new Set())
  }, [uiState, projectRoot])

  const writeLocksRef = useRef(workspaceService.locks)
  const savingPathsRef = useRef(new Set<string>())
  const lspController = useMemo(
    () => new LspWorkspaceController(workspaceService, editorLspClient),
    [workspaceService],
  )
  const [lockReason, setLockReason] = useState<string | null>(null)
  useEffect(
    () => () => {
      for (const document of workspaceService.getOpenTextDocuments()) {
        workspaceService.closeDocument(document.handle)
      }
    },
    [workspaceService],
  )

  const revealTokenRef = useRef(0)
  const problemCursorRef = useRef(0)
  const editorFocusTokenRef = useRef(0)
  const testActionTokenRef = useRef(0)
  const processedTestActionTokenRef = useRef<number | null>(null)
  const handledTestCommandTokenRef = useRef(0)
  const discoveryLoadingRef = useRef(false)
  const previousRunStatesRef = useRef(new Map<string, TestRunStatus>())
  const previousWatchStatesRef = useRef(new Map<string, TestWatchState>())
  const announcedWatchStartsRef = useRef(new Set<string>())
  const silentRunIdsRef = useRef(new Set<string>())
  const onTestActivityChangeRef = useRef(onTestActivityChange)
  const { settings: terminalSettings, setShellIntegration, setScrollback } =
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
  const [gitOpened, setGitOpened] = useState(
    () => loadEditorSidebarView() === 'git',
  )
  const sidebarTabRefs = useRef<Array<HTMLButtonElement | null>>([])
  const terminalToggleRef = useRef<HTMLButtonElement | null>(null)
  const panelToggleRef = useRef<HTMLButtonElement | null>(null)
  const {
    layout: terminalLayout,
    setLayout: setTerminalLayout,
    toggle: toggleTerminalPanel,
    openTab: openPanelTab,
  } = useBottomPanelLayout(BOTTOM_PANEL_TAB_IDS)
  const terminalPanelActive =
    terminalLayout.open && terminalLayout.activeTab === 'terminal'
  const resolvedTestClient = testClient ?? tauriTestClient
  useEffect(() => {
    void bindDebugProject(projectRoot ?? '')
  }, [projectRoot])
  const testWorkspace = useTestWorkspace({
    client: resolvedTestClient,
    projectRoot: projectRoot ?? '',
    onDebug: (request) => {
      openPanelTab('debug')
      void startDebug({ kind: 'test', request })
    },
    onRunStarted: (info, cause) => {
      if (cause === 'user') {
        openPanelTab('test-results')
        setTestAnnouncement(`Test run started: ${info.label}.`)
      } else if (isActiveRunStatus(info.state)) {
        silentRunIdsRef.current.add(info.runId)
      }
      previousRunStatesRef.current.set(info.runId, info.state)
    },
  })
  const {
    discover: discoverTests,
    loadedOnce: testCatalogLoaded,
    loading: testDiscoveryLoading,
    runAll: runAllTests,
    runFile: runFileTests,
    runScope: runTestScope,
    rerunFailed: rerunFailedTests,
    stopAll: stopAllTests,
    selectTest: selectTestItem,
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
    if (sidebarView === 'git') setGitOpened(true)
  }, [sidebarView])
  useEffect(() => {
    sidebarRegistry.activate(sidebarView)
  }, [sidebarRegistry, sidebarView])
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
  useEffect(() => {
    setCursorLine(1)
    setMarkdownPreview(false)
    setMarkdownError(null)
  }, [activePath])

  useEffect(() => {
    onTestActivityChangeRef.current = onTestActivityChange
  }, [onTestActivityChange])
  const tabsRef = useRef(tabs)
  const editorFocusRequestRef = useRef<{ path: string; token: number } | null>(null)
  const dirtyTabs = tabs.reduce(
    (count, tab) => count + (tab.content !== tab.savedContent ? 1 : 0),
    0,
  )

  useEffect(() => {
    onDirtyChange?.(dirtyTabs)
  }, [dirtyTabs, onDirtyChange])

  const dirtyPathsKey = tabs
    .filter((tab) => tab.content !== tab.savedContent)
    .map((tab) => tab.path)
    .sort()
    .join('\n')
  useEffect(() => {
    onDirtyPathsChange?.(
      dirtyPathsKey.length > 0 ? dirtyPathsKey.split('\n') : [],
    )
  }, [dirtyPathsKey, onDirtyPathsChange])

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
          if (source.fileHash !== watchedTab.fileHash) {
            markTestsStale(watchedTab.path)
          }
          const normalized = toLf(source.content)
          const document = workspaceService.getDocument(watchedTab.path)
          if (
            document &&
            !document.dirty &&
            !document.saving &&
            document.fileHash === watchedTab.fileHash &&
            document.fileHash !== source.fileHash
          ) {
            await workspaceService.setSavedContent(watchedTab.path, {
              content: normalized,
              fileHash: source.fileHash,
              lineEnding: detectLineEnding(source.content),
            })
          }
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
  }, [projectRoot, fileRevision, indexRevision, workspaceService])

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
  const activeEditorPath = activeTab?.path ?? null
  useEffect(() => {
    onActiveLocationChange?.(
      activeEditorPath ? { path: activeEditorPath, line: cursorLine } : null,
    )
  }, [activeEditorPath, cursorLine, onActiveLocationChange])

  // A commit moves HEAD, so the gutter marks must be read again.
  const [gitCommitRevision, setGitCommitRevision] = useState(0)
  const cleanSavedHash =
    activeTab !== null && activeTab.content === activeTab.savedContent
      ? activeTab.fileHash
      : null
  useEffect(() => {
    let cancelled = false
    const path = activeTab?.path ?? null
    if (!path || !projectRoot || !cleanSavedHash) {
      setGitGutterMarks([])
      return
    }
    const versions = gutterVersionRef.current
    const version = (versions.get(path) ?? 0) + 1
    versions.set(path, version)
    void gitGutter(path, version, cleanSavedHash)
      .then((view) => {
        if (cancelled) return
        if (view.suppressed || view.output.code !== 0) {
          setGitGutterMarks([])
          return
        }
        setGitGutterMarks(parseGitGutterDiff(view.output.stdout))
      })
      .catch(() => {
        if (!cancelled) setGitGutterMarks([])
      })
    return () => {
      cancelled = true
    }
  }, [activeTab?.path, cleanSavedHash, projectRoot, fileRevision, gitCommitRevision])

  useEffect(() => {
    lspController.start()
    return () => lspController.dispose()
  }, [lspController])

  useEffect(() => {
    if (!projectRoot) return
    editorLspClient.setProjectRoot(projectRoot)
    return editorLspClient.subscribe(() => setLspRevision((value) => value + 1))
  }, [projectRoot])


  const lastOpenRequestRef = useRef<number | null>(null)
  const openFileRef = useRef(openFile)
  openFileRef.current = openFile
  const updateContentRef = useRef(updateContent)
  updateContentRef.current = updateContent
  const saveTabRef = useRef(saveTab)
  saveTabRef.current = saveTab

  // lspRevision invalidates cached lookups from the external LSP store.
  const activeCompletion = useMemo(
    () =>
      activeTab && lspRevision >= 0
        ? editorLspClient.latestCompletion(activeTab.path)
        : undefined,
    [activeTab, lspRevision],
  )

  const requestCompletion = useCallback(
    (position: { line: number; character: number }) => {
      if (!activeTab || !editorSettings.completion) return
      const serverId = editorLspClient.readyServers()[0]
      if (!serverId) return
      void editorLspClient
        .requestCompletion(serverId, activeTab.path, position)
        .catch(() => undefined)
    },
    [activeTab, editorSettings.completion],
  )

  const applyCompletion = useCallback(
    async (token: number, index: number) => {
      if (!activeTab) return
      const completion = editorLspClient.completion(token)
      if (!completion) return
      try {
        if (!completion.resolved) {
          await editorLspClient.resolveCompletion(token, index)
        }
        const text = await editorLspClient.applyCompletion(token)
        updateContentRef.current(activeTab.path, text)
      } catch (error) {
        setFileActionError(errorMessage(error))
      }
    },
    [activeTab],
  )

  const requestNavigation = useCallback(
    async (
      method: 'textDocument/definition' | 'textDocument/references',
      position: { line: number; character: number },
    ) => {
      if (!activeTab) return
      const serverId = editorLspClient.readyServers()[0]
      if (!serverId) return
      try {
        const response = await editorLspClient.requestLsp<unknown>(
          serverId,
          method,
          {
            textDocument: { uri: editorLspClient.uriForPath(activeTab.path) },
            position,
          },
        )
        const location = normalizeNavigationLocations(response)[0]
        if (!location) return
        const path = editorLspClient.pathForUri(location.uri)
        if (!path) return
        revealTokenRef.current += 1
        setRevealRequest({
          path,
          line: location.line + 1,
          column: location.character + 1,
          token: revealTokenRef.current,
        })
        if (path !== activeTab.path) void openFileRef.current(path, null)
      } catch (error) {
        setFileActionError(errorMessage(error))
      }
    },
    [activeTab],
  )

  const requestMultiCursorCompletion = useCallback(
    (positions: Array<{ line: number; character: number }>) => {
      const [primary] = positions
      if (!primary) return
      setMultiCursorNotice(
        positions.length > 1
          ? `${positions.length} cursors; LSP completion uses the primary selection`
          : null,
      )
      requestCompletion(primary)
    },
    [requestCompletion],
  )

  const activeLspDiagnostics = useMemo(
    () =>
      activeTab && lspRevision >= 0
        ? editorLspClient.diagnosticsFor(activeTab.path)
        : [],
    [activeTab, lspRevision],
  )
  // A failed auto-save is not retried for the same text: a conflict stays a
  // conflict until the user edits, saves or reloads.
  const failedAutoSavesRef = useRef(new Map<string, string>())
  useEffect(() => {
    if (!editorSettings.autoSave) return
    const due = tabs.filter(
      (tab) =>
        !tab.loading &&
        !tab.saving &&
        tab.content !== tab.savedContent &&
        failedAutoSavesRef.current.get(tab.path) !== tab.content,
    )
    if (due.length === 0) return
    const timer = setTimeout(() => {
      for (const tab of due) {
        void saveTabRef.current(tab).then((saved) => {
          if (saved) failedAutoSavesRef.current.delete(tab.path)
          else failedAutoSavesRef.current.set(tab.path, tab.content)
        })
      }
    }, 750)
    return () => clearTimeout(timer)
  }, [tabs, editorSettings.autoSave])

  const activeTabPath = activeTab?.path ?? null

  const inlineCompletion = useInlineCompletion({
    enabled: editorSettings.inlineCompletion,
    lspCompletionOpen: Boolean(activeCompletion?.items.length),
  })
  const inlineEditRef = useRef(inlineCompletion.onEdit)
  inlineEditRef.current = inlineCompletion.onEdit
  const activeInlinePath = activeTab?.path ?? null
  const activeTabLanguage = activeTab?.language ?? null
  const handleInlineEdit = useCallback(
    (edit: { doc: string; head: number }) => {
      if (!activeInlinePath) return
      inlineEditRef.current({
        path: activeInlinePath,
        language: activeTabLanguage,
        ...edit,
      })
    },
    [activeInlinePath, activeTabLanguage],
  )
  const dismissInlineSuggestion = inlineCompletion.dismiss
  useEffect(() => {
    dismissInlineSuggestion()
  }, [activeInlinePath, activeCompletion, dismissInlineSuggestion])
  const activeInlineSuggestion =
    inlineCompletion.suggestion &&
    inlineCompletion.suggestion.path === activeInlinePath &&
    inlineCompletion.suggestion.doc === activeTab?.content
      ? inlineCompletion.suggestion
      : null
  useEffect(
    () =>
      writeLocksRef.current.subscribe(() => {
        setLockReason(activeTabPath ? writeLocksRef.current.reason(activeTabPath) : null)
      }),
    [activeTabPath],
  )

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
    const next = new Set(uiState.getExpandedFolders())
    parentDirectories(path).forEach((directory) => next.add(directory))
    uiState.setExpandedFolders(next)
    if (tabs.some((tab) => tab.path === path)) {
      workspaceService.activateDocument(path)
      return
    }
    workspaceService.openDocument({ path, languageId: language ?? undefined })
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
      await workspaceService.setSavedContent(path, {
        content: normalized,
        fileHash: source.fileHash,
        lineEnding: detectLineEnding(source.content),
      })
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

  const openLocation = useCallback(
    (path: string, line: number | null, column: number | null) => {
      if (!projectRoot || !isSafeTestSourcePath(path)) return
      void openFileRef.current(path, null)
      if (positiveLineNumber(line)) {
        revealTokenRef.current += 1
        const next: TestRevealState = {
          path,
          line,
          token: revealTokenRef.current,
        }
        const columnNumber = positiveColumnNumber(column)
        if (columnNumber !== undefined) next.column = columnNumber
        setRevealRequest(next)
      } else {
        // A file without a known line opens without a reveal but explicit
        // source navigation still focuses the editor.
        setRevealRequest((current) =>
          current && current.path === path ? null : current,
        )
        editorFocusTokenRef.current += 1
        editorFocusRequestRef.current = {
          path,
          token: editorFocusTokenRef.current,
        }
      }
    },
    [projectRoot],
  )
  const clearEditorFocusRequest = useCallback(() => {
    editorFocusRequestRef.current = null
  }, [])
  const clearRevealRequest = useCallback(() => {
    setRevealRequest(null)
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
    if (positiveLineNumber(openRequest.line)) {
      revealTokenRef.current += 1
      const next: TestRevealState = {
        path: openRequest.path,
        line: openRequest.line,
        token: revealTokenRef.current,
      }
      const columnNumber = positiveColumnNumber(openRequest.column)
      if (columnNumber !== undefined) next.column = columnNumber
      setRevealRequest(next)
    } else {
      setRevealRequest((current) =>
        current && current.path === openRequest.path ? null : current,
      )
    }
  }, [active, openRequest])

  function toggleDirectory(path: string) {
    uiState.toggleExpandedFolder(path)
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
    const views = sidebarRegistry.availableViews().map((view) => view.id)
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
      writeLocksRef.current.lose(path)
      workspaceService.closeDocument(path)
      setTabs(next)
      if (activePath === path) {
        const replacement = next[Math.min(index, Math.max(0, next.length - 1))]
        setActivePath(replacement?.path ?? null)
      }
      if (pendingClose === path) setPendingClose(null)
    },
    [activePath, pendingClose, tabs, workspaceService],
  )

  function requestClose(path: string) {
    const tab = tabs.find((candidate) => candidate.path === path)
    if (tab?.saving) {
      setPendingClose(path)
      return
    }
    if (tab && tab.content !== tab.savedContent) {
      setPendingClose(path)
      return
    }
    closeTab(path)
  }

  function markTestsStale(path: string) {
    setStaleTestPaths((previous) => {
      if (previous.has(path)) return previous
      const next = new Set(previous)
      next.add(path)
      return next
    })
    setDismissedStalePaths((previous) => {
      if (!previous.has(path)) return previous
      const next = new Set(previous)
      next.delete(path)
      return next
    })
  }

  function updateContent(path: string, content: string) {
    workspaceService.updateContent(path, content)
    setTabs((previous) =>
      previous.map((tab) => (tab.path === path ? { ...tab, content } : tab)),
    )
    markTestsStale(path)
  }

  async function renameActiveTab() {
    if (!activeTab) return
    const serverId = editorLspClient.readyServers()[0]
    if (!serverId) return
    const currentName = fileName(activeTab.path)
    const newName = window.prompt('New file name', currentName)
    if (!newName || newName === currentName) return
    const line = Math.max(0, cursorLine - 1)
    setFileActionError(null)
    let lock: DocumentLock | undefined
    try {
      lock = writeLocksRef.current.acquire(activeTab.path, 'rename')
      const updated = await editorLspClient.renameDocument(
        serverId,
        activeTab.path,
        { line, character: 0 },
        newName,
      )
      setTabs((previous) =>
        previous.map((tab) =>
          updated[tab.path]
            ? { ...tab, content: updated[tab.path] }
            : tab,
        ),
      )
    } catch (error) {
      setFileActionError(errorMessage(error))
    } finally {
      if (lock) writeLocksRef.current.release(lock.token)
    }
  }

  async function formatActiveTab(): Promise<void> {
    if (activeTab) await formatTab(activeTab.path)
  }

  async function formatTab(path: string): Promise<string | undefined> {
    const serverId = editorLspClient.readyServers()[0]
    if (!serverId) return undefined
    setFileActionError(null)
    let lock: DocumentLock | undefined
    try {
      lock = writeLocksRef.current.acquire(path, 'format')
      const text = await editorLspClient.formatDocument(
        serverId,
        path,
        () => workspaceService.getDocument(path)?.content,
      )
      updateContent(path, text)
      return text
    } catch (error) {
      setFileActionError(errorMessage(error))
      return undefined
    } finally {
      if (lock) writeLocksRef.current.release(lock.token)
    }
  }

  async function quickFixActiveTab() {
    if (!activeTab) return
    const serverId = editorLspClient.readyServers()[0]
    if (!serverId) return
    const line = Math.max(0, cursorLine - 1)
    const text = activeTab.content.split('\n')[line] ?? ''
    setFileActionError(null)
    try {
      await editorLspClient.quickFix(
        serverId,
        activeTab.path,
        {
          start: { line, character: 0 },
          end: { line, character: text.length },
        },
        activeLspDiagnostics,
      )
    } catch (error) {
      setFileActionError(errorMessage(error))
    }
  }

  async function saveActiveTab() {
    if (activeTab) await saveTab(activeTab)
  }

  /** Resolves to false when the text could not be written. */
  async function saveTab(target: EditorTab): Promise<boolean> {
    if (target.loading || target.saving || savingPathsRef.current.has(target.path)) {
      return true
    }
    if (target.content === target.savedContent) return true
    savingPathsRef.current.add(target.path)
    try {
      return await writeTab(target)
    } finally {
      savingPathsRef.current.delete(target.path)
    }
  }

  async function writeTab(target: EditorTab): Promise<boolean> {
    if (editorSettings.formatOnSave) {
      await formatTab(target.path)
    }
    setTabs((previous) =>
      previous.map((tab) =>
        tab.path === target.path
          ? { ...tab, saving: true, saveError: null }
          : tab,
      ),
    )
    try {
      const saved = await workspaceService.saveDocument(
        target.path,
        async ({ content: serviceContent, expectedHash }) => {
          const result = await writeFile({
            path: target.path,
            content: fromLf(serviceContent, target.lineEnding),
            expectedHash,
            create: false,
          })
          return { fileHash: result.fileHash }
        },
      )
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === target.path
            ? {
                ...tab,
                savedContent: saved.content,
                fileHash: saved.fileHash,
                saving: false,
                diskChanged: false,
              }
            : tab,
        ),
      )
      markTestsStale(target.path)
      return true
    } catch (error: unknown) {
      setTabs((previous) =>
        previous.map((tab) =>
          tab.path === target.path
            ? { ...tab, saving: false, saveError: errorMessage(error) }
            : tab,
        ),
      )
      return false
    }
  }

  async function reloadActiveTab() {
    if (!activeTab || activeTab.loading || activeTab.saving) return
    if (
      activeTab.content !== activeTab.savedContent &&
      !(await confirmAction(
        `Reload ${activeTab.path} from disk and discard your unsaved changes?`,
      ))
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
      await workspaceService.setSavedContent(path, {
        content: normalized,
        fileHash: source.fileHash,
        lineEnding: detectLineEnding(source.content),
      })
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
      markTestsStale(path)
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
      for (const document of workspaceService.getOpenTextDocuments()) {
        if (isWithinFolder(document.path, folder)) {
          workspaceService.closeDocument(document.handle)
        }
      }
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
        const next = new Set(uiState.getExpandedFolders())
        parentDirectories(saved.path).forEach((directory) =>
          next.add(directory),
        )
        next.add(saved.path)
        uiState.setExpandedFolders(next)
        setFilesRefresh((value) => value + 1)
      } else if (fileDialog.mode === 'rename-folder') {
        const from = fileDialog.path
        const saved = await renameFolder(from, nextPath)
        for (const document of workspaceService.getOpenTextDocuments()) {
          workspaceService.renameDocument(
            document.handle,
            replaceFolderPrefix(document.path, from, saved.path),
          )
        }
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
        const next = new Set<string>()
        for (const directory of uiState.getExpandedFolders()) {
          next.add(replaceFolderPrefix(directory, from, saved.path))
        }
        parentDirectories(saved.path).forEach((directory) =>
          next.add(directory),
        )
        next.add(saved.path)
        uiState.setExpandedFolders(next)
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
        workspaceService.renameDocument(target.path, saved.path)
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
      workspaceService.closeDocument(target.path)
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
    testCatalog.roots.length > 0 &&
    testCatalog.roots.some((root) =>
      root.profiles.some(
        (profile) => profile.kind === 'run' && profile.supported,
      ),
    )
  const selectedRunRootId =
    selectedTestItem?.rootId ?? selectedTestRoot?.id ?? null
  const selectedRootSupportsRun =
    selectedRunRootId === null
      ? false
      : (testCatalog?.roots
          .find((root) => root.id === selectedRunRootId)
          ?.profiles.some(
            (profile) => profile.kind === 'run' && profile.supported,
          ) ?? false)
  const selectedRunnable = selectedTestItem
    ? selectedTestItem.kind !== 'provider' && selectedTestItem.runnable
    : selectedTestRoot !== null
  const canRunSelected = selectedRunnable && selectedRootSupportsRun
  const activeTestRuns = testWorkspace.activeRuns
  const activeTestWatches = testWorkspace.activeWatches
  const activeTestActivity = activeTestRuns + activeTestWatches
  const activeTestDescription = describeTestActivity(
    activeTestRuns,
    activeTestWatches,
  )
  const canStop = activeTestActivity > 0

  function revealTest(itemId: string) {
    const location =
      testCatalog?.items.find((item) => item.id === itemId)?.location ??
      testWorkspace.labels[itemId]?.location ??
      null
    if (location?.file) {
      openLocation(location.file, location.line, location.column)
    }
  }

  function queueTestAction(action: PendingTestActionInput) {
    setLocalTestNotice(null)
    testActionTokenRef.current += 1
    setPendingTestAction({
      ...action,
      token: testActionTokenRef.current,
    })
  }

  function openTestFailure(itemId: string) {
    const owner = testWorkspace.owners[itemId]
    if (owner) testWorkspace.selectRun(owner.runId)
    selectTestItem(itemId)
    openPanelTab('test-results')
  }

  function handleTestCommand(id: TestCommandRequest['id']) {
    setLocalTestNotice(null)
    const file = activeTab?.path ?? null
    const editableView =
      activeTab !== null &&
      !activeTab.loading &&
      activeTab.loadError === null
    switch (id) {
      case 'show':
        if (sidebarView !== 'tests') setSidebarView('tests')
        if (!testCatalogLoaded && !testDiscoveryLoading) {
          void discoverTests()
        }
        return
      case 'runAll':
        queueTestAction({ kind: 'runAll' })
        return
      case 'runFile':
        if (!file) {
          setLocalTestNotice('Open a file to run its tests.')
          setSidebarView('tests')
          return
        }
        queueTestAction({
          kind: 'file',
          profileKind: 'run',
          file,
        })
        return
      case 'runAtCursor':
        if (!file) {
          setLocalTestNotice('Open a file to run tests at the cursor.')
          setSidebarView('tests')
          return
        }
        if (!editableView) {
          setLocalTestNotice('No test at this line.')
          setSidebarView('tests')
          return
        }
        queueTestAction({
          kind: 'cursor',
          profileKind: 'run',
          file,
          line: cursorLine,
        })
        return
      case 'rerunFailed':
        if (!testWorkspace.canRerunFailed) {
          setLocalTestNotice(
            testWorkspace.rerunFailedReason ??
              'No failed tests are available to rerun.',
          )
          setSidebarView('tests')
          return
        }
        void rerunFailedTests()
        return
      case 'stop':
        void stopAllTests()
        return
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
    showResults: () => {
      openPanelTab('test-results')
    },
    profileAction: (rootId, scope, profileId) => {
      void testWorkspace.runScope(rootId, scope, profileId)
    },
    stopWatch: (watchId) => {
      void testWorkspace.stopWatch(watchId)
    },
    clearNotice: () => {
      setLocalTestNotice(null)
      testWorkspace.clearNotice()
    },
  }
  const editorPaneStyle = {
    '--editor-sidebar-width':
      sidebarView === 'tests'
        ? 'clamp(240px, 24vw, 280px)'
        : sidebarView === 'git'
          ? 'clamp(260px, 26vw, 340px)'
          : 'clamp(220px, 21vw, 260px)',
  } as CSSProperties

  const allProblemItems = useMemo(
    () =>
      lspRevision < 0
        ? []
        : tabs
        .flatMap((tab) =>
          editorLspClient
            .diagnosticsFor(tab.path)
            .map((diagnostic) => ({ path: tab.path, diagnostic })),
        )
        .sort((left, right) =>
          left.path.localeCompare(right.path) ||
          (left.diagnostic.range?.start.line ?? 0) -
            (right.diagnostic.range?.start.line ?? 0) ||
          (left.diagnostic.range?.start.character ?? 0) -
            (right.diagnostic.range?.start.character ?? 0),
        ),
    [tabs, lspRevision],
  )

  const revealProblem = useCallback(
    (item: ProblemItem) => {
      const line = (item.diagnostic.range?.start.line ?? 0) + 1
      const column = (item.diagnostic.range?.start.character ?? 0) + 1
      revealTokenRef.current += 1
      setRevealRequest({
        path: item.path,
        line,
        column,
        token: revealTokenRef.current,
      })
      void openFileRef.current(item.path, null)
    },
    [],
  )

  useEffect(() => {
    if (problemCursorRef.current >= allProblemItems.length) {
      problemCursorRef.current = 0
    }
  }, [allProblemItems.length])

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (
        (event.ctrlKey || event.metaKey) &&
        !event.shiftKey &&
        event.key.toLowerCase() === 'k' &&
        document.activeElement?.closest('.cm-editor')
      ) {
        if (event.defaultPrevented || document.querySelector('[role="dialog"]')) {
          return
        }
        event.preventDefault()
        window.dispatchEvent(new Event('elucid:project-search'))
        return
      }
      if (
        (event.ctrlKey || event.metaKey) &&
        !event.shiftKey &&
        event.key.toLowerCase() === 'g'
      ) {
        if (
          event.defaultPrevented ||
          document.querySelector('[role="dialog"]') ||
          document.querySelector('.cm-search, .cm-panels')
        ) {
          return
        }
        event.preventDefault()
        setGoToLineOpen(true)
        return
      }
      if (
        (event.ctrlKey || event.metaKey) &&
        event.shiftKey &&
        event.key.toLowerCase() === 'p'
      ) {
        event.preventDefault()
        setSymbolOpen(true)
        return
      }
      if (
        event.key !== 'F8' ||
        event.defaultPrevented ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        document.querySelector('[role="dialog"]') ||
        allProblemItems.length === 0
      ) {
        return
      }
      event.preventDefault()
      const direction = event.shiftKey ? -1 : 1
      const item =
        allProblemItems[
          (problemCursorRef.current + direction + allProblemItems.length) %
            allProblemItems.length
        ]
      problemCursorRef.current =
        (problemCursorRef.current + direction + allProblemItems.length) %
        allProblemItems.length
      revealProblem(item)
    }
    window.addEventListener('keydown', handleKeyDown)
    return () => window.removeEventListener('keydown', handleKeyDown)
  }, [allProblemItems, revealProblem])

  const activeTestFile = activeTab?.path ?? null
  const editorReady =
    activeTab !== null && !activeTab.loading && activeTab.loadError === null
  const activeFileDirty =
    activeTab !== null && activeTab.content !== activeTab.savedContent

  const editorProfilesByRoot = useMemo(() => {
    const profiles: Record<string, TestProfile[]> = {}
    for (const root of testWorkspace.catalog?.roots ?? []) {
      profiles[root.id] = root.profiles
    }
    return profiles
  }, [testWorkspace.catalog])

  const activeTestDecorations = useMemo(
    () =>
      decorationLanes.compose({
        catalog: testWorkspace.catalog,
        owners: testWorkspace.owners,
        file: activeTestFile,
        profilesByRoot: editorProfilesByRoot,
      }),
    [
      decorationLanes,
      testWorkspace.catalog,
      testWorkspace.owners,
      activeTestFile,
      editorProfilesByRoot,
    ],
  )

  const activeReveal = useMemo(() => {
    if (!revealRequest || activeTestFile !== revealRequest.path) return null
    return revealRequest.column !== undefined
      ? {
          line: revealRequest.line,
          column: revealRequest.column,
          token: revealRequest.token,
        }
      : { line: revealRequest.line, token: revealRequest.token }
  }, [revealRequest, activeTestFile])

  const previousActiveTestFileRef = useRef<string | null>(null)
  useEffect(() => {
    const previous = previousActiveTestFileRef.current
    previousActiveTestFileRef.current = activeTestFile
    if (!revealRequest) return
    if (activeTestFile === revealRequest.path) return
    if (activeTestFile === previous) return
    // A reveal is path-keyed but not token-bound to navigation. If the active
    // file moved elsewhere before the reveal was handled, drop it instead of
    // firing it later when the old path is reopened.
    // oxlint-disable-next-line react/set-state-in-effect -- clear a reveal interrupted by navigation
    setRevealRequest(null)
  }, [activeTestFile, revealRequest])

  const activeFileTargets = useMemo(
    () => testFileTargets(testWorkspace.catalog, activeTestFile),
    [testWorkspace.catalog, activeTestFile],
  )
  const activeFileTestCount = activeFileTargets.filter(
    (item) => item.runnable,
  ).length
  const activeFileFallbackRoots = useMemo(
    () =>
      projectRoot && activeTestFile
        ? fileScopeFallbackRoots(
            testWorkspace.catalog,
            testWorkspace.providers,
            projectRoot,
            activeTestFile,
          )
        : [],
    [
      activeTestFile,
      projectRoot,
      testWorkspace.catalog,
      testWorkspace.providers,
    ],
  )
  const activeFileFallbackLabel = fallbackLabelForRoots(
    activeFileFallbackRoots,
    testWorkspace.providers,
  )
  const cursorTargets = useMemo(
    () =>
      editorReady && activeTestFile
        ? testItemsAtLine(
            testWorkspace.catalog,
            activeTestFile,
            cursorLine,
          )
        : [],
    [editorReady, activeTestFile, cursorLine, testWorkspace.catalog],
  )
  const cursorTestCount = cursorTargets.filter((item) => item.runnable).length
  const rerunFailedCount = useMemo(
    () => countFailedResults(testWorkspace.runs),
    [testWorkspace.runs],
  )
  const editorTestSummary = useMemo<EditorTestSummary>(
    () => ({
      activeRuns: testWorkspace.activeRuns,
      activeWatches: testWorkspace.activeWatches,
      activeFilePath: activeTestFile,
      catalogLoaded: testCatalogLoaded,
      activeFileTestCount,
      activeFileFallbackLabel,
      cursorTestCount,
      canRerunFailed: testWorkspace.canRerunFailed,
      rerunFailedCount,
    }),
    [
      testWorkspace.activeRuns,
      testWorkspace.activeWatches,
      activeTestFile,
      testCatalogLoaded,
      activeFileTestCount,
      activeFileFallbackLabel,
      cursorTestCount,
      testWorkspace.canRerunFailed,
      rerunFailedCount,
    ],
  )

  useEffect(() => {
    onTestActivityChangeRef.current?.(editorTestSummary)
  }, [editorTestSummary])

  useEffect(() => {
    const wasLoading = discoveryLoadingRef.current
    discoveryLoadingRef.current = testDiscoveryLoading
    if (wasLoading && !testDiscoveryLoading) {
      if (testWorkspace.discoveryError) {
        setTestAnnouncement(
          `Test discovery failed: ${testWorkspace.discoveryError}.`,
        )
      } else if (testWorkspace.catalog) {
        setTestAnnouncement(
          `Tests discovered: ${testTotalCount} test${
            testTotalCount === 1 ? '' : 's'
          }.`,
        )
      }
      if (
        testWorkspace.catalog !== null &&
        testWorkspace.discoveryError === null
      ) {
        setStaleTestPaths((previous) =>
          previous.size === 0 ? previous : new Set(),
        )
        setDismissedStalePaths((previous) =>
          previous.size === 0 ? previous : new Set(),
        )
      }
    }
  }, [
    testDiscoveryLoading,
    testTotalCount,
    testWorkspace.catalog,
    testWorkspace.discoveryError,
  ])

  useEffect(() => {
    const messages: string[] = []
    const previousRuns = previousRunStatesRef.current
    const currentRunIds = new Set<string>()
    for (const run of testWorkspace.runs) {
      const id = run.info.runId
      currentRunIds.add(id)
      const state = run.info.state
      const old = previousRuns.get(id)
      previousRuns.set(id, state)
      if (old === undefined || old === state) continue
      if (state === 'cancelling' && old !== 'cancelling') {
        messages.push(`Stopping test run: ${run.info.label}.`)
        continue
      }
      if (isActiveRunStatus(old) && !isActiveRunStatus(state)) {
        if (silentRunIdsRef.current.has(id)) {
          silentRunIdsRef.current.delete(id)
          continue
        }
        messages.push(runTerminalAnnouncement(run))
      }
    }
    for (const id of [...previousRuns.keys()]) {
      if (!currentRunIds.has(id)) previousRuns.delete(id)
    }
    for (const id of [...silentRunIdsRef.current]) {
      if (!currentRunIds.has(id)) silentRunIdsRef.current.delete(id)
    }

    const previousWatches = previousWatchStatesRef.current
    const currentWatchIds = new Set<string>()
    for (const watch of testWorkspace.watches) {
      const id = watch.info.watchId
      currentWatchIds.add(id)
      const state = watch.state
      const old = previousWatches.get(id)
      previousWatches.set(id, state)
      if (state === 'watching' && !announcedWatchStartsRef.current.has(id)) {
        announcedWatchStartsRef.current.add(id)
        messages.push(`Test watch started: ${watch.info.label}.`)
        continue
      }
      if (old === undefined) {
        const message = watchStateAnnouncement(watch)
        if (message) messages.push(message)
        continue
      }
      if (old === state) continue
      const message = watchStateAnnouncement(watch)
      if (message) messages.push(message)
    }
    for (const id of [...previousWatches.keys()]) {
      if (!currentWatchIds.has(id)) previousWatches.delete(id)
    }
    if (messages.length > 0) setTestAnnouncement(messages.join(' '))
  }, [testWorkspace.runs, testWorkspace.watches])

  const handleTestCommandRef = useRef(handleTestCommand)
  useEffect(() => {
    handleTestCommandRef.current = handleTestCommand
  })
  useEffect(() => {
    const labels: Record<TestCommandRequest['id'], string> = {
      show: 'Show Tests',
      runAll: 'Run all tests',
      runFile: 'Run tests in the active file',
      rerunFailed: 'Rerun failed tests',
      stop: 'Stop test runs and watches',
      runAtCursor: 'Run test at cursor',
    }
    const disposers = (Object.keys(labels) as TestCommandRequest['id'][]).map(
      (id) =>
        commandRegistry.register({
          id: `test.${id}`,
          label: labels[id],
          run: () => handleTestCommandRef.current(id),
        }),
    )
    return () => disposers.forEach((dispose) => dispose())
  }, [commandRegistry])

  useEffect(() => {
    if (!testCommand) return
    if (testCommand.token === handledTestCommandTokenRef.current) return
    handledTestCommandTokenRef.current = testCommand.token
    void commandRegistry.execute(`test.${testCommand.id}`)
  }, [commandRegistry, testCommand])

  useEffect(() => {
    if (!pendingTestAction) return
    if (!projectRoot) {
      setPendingTestAction(null)
      return
    }
    if (!testCatalogLoaded) {
      if (!testDiscoveryLoading) void discoverTests()
      return
    }
    if (processedTestActionTokenRef.current === pendingTestAction.token) {
      return
    }
    processedTestActionTokenRef.current = pendingTestAction.token
    const action = pendingTestAction
    setPendingTestAction(null)
    const catalog = testWorkspace.catalog
    if (!catalog) {
      setLocalTestNotice(
        'Tests are not available yet. Refresh the test catalog.',
      )
      setSidebarView('tests')
      return
    }
    if (action.kind === 'runAll') {
      const hasRunnableRoot = catalog.roots.some((root) =>
        root.profiles.some(
          (profile) => profile.kind === 'run' && profile.supported,
        ),
      )
      if (!hasRunnableRoot) {
        setLocalTestNotice(
          catalog.roots.length === 0
            ? 'No tests were found in this project.'
            : 'No runnable test profile is available.',
        )
        setSidebarView('tests')
        return
      }
      void runAllTests()
      return
    }
    if (action.kind === 'selectCursor') {
      const targets = testItemsAtLine(catalog, action.file, action.line)
      if (targets.length === 0) {
        setLocalTestNotice('No test at this line.')
        setSidebarView('tests')
        return
      }
      selectTestItem(targets[0].id)
      setSidebarView('tests')
      return
    }
    const isCursor = action.kind === 'cursor'
    const targets = isCursor
      ? testItemsAtLine(catalog, action.file, action.line)
      : testFileTargets(catalog, action.file)
    const fallbackRoots =
      !isCursor && action.profileKind === 'run' && projectRoot
        ? fileScopeFallbackRoots(
            catalog,
            testWorkspace.providers,
            projectRoot,
            action.file,
          )
        : []
    const resolution = resolveTestTargets(
      catalog,
      targets,
      action.profileKind,
      {
        empty: isCursor
          ? 'No test at this line.'
          : 'No runnable test in this file.',
        nonRunnable: isCursor
          ? 'This test can only run as part of its configured command.'
          : 'No runnable test in this file. These tests can only run as part of their configured command.',
      },
    )
    if (!resolution.ok) {
      const useFileFallback =
        !isCursor &&
        action.profileKind === 'run' &&
        !targets.some((item) => item.runnable) &&
        fallbackRoots.length > 0
      if (!useFileFallback) {
        setLocalTestNotice(resolution.reason)
        setSidebarView('tests')
        return
      }
      void runFileTests(action.file)
      return
    }
    if (!isCursor && action.profileKind === 'run') {
      void runFileTests(action.file)
      return
    }
    for (const group of resolution.groups) {
      const scope: TestScope = isCursor
        ? {
            type: 'items',
            rootId: group.root.id,
            itemIds: group.items.map((item) => item.id),
          }
        : { type: 'file', rootId: group.root.id, file: action.file }
      void runTestScope(group.root.id, scope, group.profile.id)
    }
  }, [
    pendingTestAction,
    projectRoot,
    testCatalogLoaded,
    testDiscoveryLoading,
    testWorkspace.catalog,
    testWorkspace.providers,
    discoverTests,
    runAllTests,
    runFileTests,
    runTestScope,
    selectTestItem,
  ])

  function buildEditorTestActionMenuItems(): EditorTestActionMenuItem[] {
    if (!testCatalogLoaded) {
      return [
        {
          key: 'discovering',
          label: 'Discovering tests…',
          disabled: true,
        },
      ]
    }
    const catalog = testWorkspace.catalog
    if (!catalog) {
      return [
        {
          key: 'unavailable',
          label: 'Tests are not available',
          disabled: true,
          reason:
            testWorkspace.discoveryError ??
            'Refresh tests from the Tests view.',
        },
      ]
    }
    if (!activeTestFile) {
      return [{ key: 'no-file', label: 'No active file', disabled: true }]
    }
    const cursorMessages = {
      empty: 'No test at this line.',
      nonRunnable:
        'This test can only run as part of its configured command.',
    }
    const fileMessages = {
      empty: 'No runnable test in this file.',
      nonRunnable:
        'No runnable test in this file. These tests can only run as part of their configured command.',
    }
    const items: EditorTestActionMenuItem[] = []
    const hasRunnableFileTargets = activeFileTargets.some(
      (item) => item.runnable,
    )
    const profileKinds: TestActionProfileKind[] = [
      'run',
      'watch',
      'coverage',
    ]
    for (const kind of profileKinds) {
      const resolution = resolveTestTargets(
        catalog,
        cursorTargets,
        kind,
        cursorMessages,
      )
      items.push({
        key: `cursor:${kind}`,
        label: `${profileKindTitle(kind)} test at cursor`,
        disabled: !resolution.ok,
        reason: resolution.ok ? null : resolution.reason,
        onSelect: () =>
          queueTestAction({
            kind: 'cursor',
            profileKind: kind,
            file: activeTestFile,
            line: cursorLine,
          }),
      })
    }
    items.push({
      key: 'reveal-cursor',
      label: 'Select test in Tests',
      disabled: cursorTargets.length === 0,
      reason:
        cursorTargets.length === 0 ? 'No test at this line.' : null,
      onSelect: () =>
        queueTestAction({
          kind: 'selectCursor',
          file: activeTestFile,
          line: cursorLine,
        }),
    })
    for (const kind of profileKinds) {
      const resolution = resolveTestTargets(
        catalog,
        activeFileTargets,
        kind,
        fileMessages,
      )
      const fallbackAvailable =
        kind === 'run' &&
        !hasRunnableFileTargets &&
        activeFileFallbackRoots.length > 0
      const enabled = resolution.ok || fallbackAvailable
      items.push({
        key: `file:${kind}`,
        label:
          fallbackAvailable && activeFileFallbackLabel
            ? `${profileKindTitle(kind)} tests in this file (${activeFileFallbackLabel})`
            : `${profileKindTitle(kind)} tests in this file`,
        disabled: !enabled,
        reason: enabled ? null : resolution.reason,
        onSelect: () =>
          queueTestAction({
            kind: 'file',
            profileKind: kind,
            file: activeTestFile,
          }),
      })
    }
    return items
  }
  const editorTestActionMenuItems = buildEditorTestActionMenuItems()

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
        <div className="editor-sidebar-tabbar">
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
              aria-describedby={
                activeTestActivity > 0
                  ? 'editor-sidebar-tests-activity'
                  : undefined
              }
              tabIndex={sidebarView === 'tests' ? 0 : -1}
              className={`editor-sidebar-tab${
                sidebarView === 'tests' ? ' is-active' : ''
              }`}
              onClick={() => setSidebarView('tests')}
            >
              Tests
              {activeTestActivity > 0 ? (
                <span
                  className="editor-sidebar-activity"
                  aria-hidden="true"
                >
                  <LoaderCircle
                    className="spin"
                    size={12}
                    aria-hidden="true"
                  />
                  {activeTestActivity}
                </span>
              ) : null}
            </button>
            <button
              ref={(element) => {
                sidebarTabRefs.current[2] = element
              }}
              type="button"
              role="tab"
              id="editor-sidebar-tab-git"
              aria-selected={sidebarView === 'git'}
              aria-controls="editor-sidebar-panel-git"
              tabIndex={sidebarView === 'git' ? 0 : -1}
              className={`editor-sidebar-tab${
                sidebarView === 'git' ? ' is-active' : ''
              }`}
              onClick={() => setSidebarView('git')}
            >
              Changes
            </button>
          </div>
          <button
            ref={panelToggleRef}
            type="button"
            className={`editor-icon-button editor-sidebar-panel-toggle${
              terminalLayout.open ? ' is-active' : ''
            }`}
            aria-label="Toggle bottom panel"
            aria-pressed={terminalLayout.open}
            title={
              terminalLayout.open
                ? 'Hide bottom panel'
                : 'Show bottom panel'
            }
            onClick={toggleTerminalPanel}
          >
            <PanelBottom size={14} aria-hidden="true" />
          </button>
          {activeTestActivity > 0 ? (
            <span
              id="editor-sidebar-tests-activity"
              className="visually-hidden"
            >
              {activeTestDescription}
            </span>
          ) : null}
        </div>
        <div
          className="editor-sidebar-panel"
          role="tabpanel"
          id="editor-sidebar-panel-explorer"
          aria-labelledby="editor-sidebar-tab-explorer"
          hidden={sidebarView !== 'explorer'}
        >
        <header className="editor-files-head">
          <span className="editor-file-count" aria-label="Editable files">
            {editableFiles.length} files
          </span>
          <div className="editor-files-actions">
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
              notice={localTestNotice ?? testWorkspace.notice}
              profilesByRoot={editorProfilesByRoot}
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
        <div
          className="editor-sidebar-panel"
          role="tabpanel"
          id="editor-sidebar-panel-git"
          aria-labelledby="editor-sidebar-tab-git"
          hidden={sidebarView !== 'git'}
        >
          {gitOpened ? (
            <GitChangesView
              active={active && sidebarView === 'git'}
              activePath={activePath}
              refreshKey={fileRevision + gitCommitRevision}
              onCommitted={() => setGitCommitRevision((value) => value + 1)}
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

        {session ? (
          <WorkspaceTabs
            key={sessionRevision}
            state={session.getState()}
            onOpen={(tabId) => {
              session.activate(tabId)
              const descriptor = session.getState().tabs.find((tab) => tab.tabId === tabId)
              if (descriptor?.kind === 'text') setActivePath(descriptor.path)
            }}
            onClose={(tabId) => {
              const descriptor = session.getState().tabs.find((tab) => tab.tabId === tabId)
              session.close(tabId)
              if (descriptor?.kind === 'text') {
                setTabs((previous) => previous.filter((tab) => tab.path !== descriptor.path))
                if (activePath === descriptor.path) setActivePath(null)
              }
            }}
            onMove={(tabId, direction) => session.move(tabId, direction)}
            onReopen={() => session.reopenClosed()}
          />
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
              {lockReason ? (
                <span role="status" className="editor-lock-reason">
                  Write locked: {lockReason}
                </span>
              ) : null}
              {isMarkdownPath(activeTab.path) ? (
                <div
                  className="editor-view-toggle"
                  role="group"
                  aria-label="Markdown view"
                >
                  <button
                    type="button"
                    className="editor-view-toggle-button"
                    aria-pressed={!markdownPreview}
                    onClick={() => setMarkdownPreview(false)}
                  >
                    Edit
                  </button>
                  <button
                    type="button"
                    className="editor-view-toggle-button"
                    aria-pressed={markdownPreview}
                    onClick={() => setMarkdownPreview(true)}
                  >
                    Preview
                  </button>
                </div>
              ) : null}
              <Button
                type="button"
                variant="ghost"
                size="sm"
                title="Editor settings"
                onClick={() => setEditorSettingsOpen(true)}
              >
                <Settings2 size={13} aria-hidden="true" />
                <span className="editor-action-label">Editor settings</span>
              </Button>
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
                title="Save"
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
                <span className="editor-action-label">Save</span>
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={
                  activeTab.loading ||
                  editorLspClient.readyServers().length === 0
                }
                title="Rename symbol"
                onClick={() => void renameActiveTab()}
              >
                <Replace size={13} aria-hidden="true" />
                <span className="editor-action-label">Rename symbol</span>
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={
                  activeTab.loading ||
                  editorLspClient.readyServers().length === 0
                }
                title="Format"
                onClick={() => void formatActiveTab()}
              >
                <WandSparkles size={13} aria-hidden="true" />
                <span className="editor-action-label">Format</span>
              </Button>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={
                  activeTab.loading ||
                  editorLspClient.readyServers().length === 0
                }
                title="Quick fix"
                onClick={() => void quickFixActiveTab()}
              >
                <Wrench size={13} aria-hidden="true" />
                <span className="editor-action-label">Quick fix</span>
              </Button>
              <EditorTestActionsMenu
                items={editorTestActionMenuItems}
                onOpen={() => {
                  if (!testCatalogLoaded && !testDiscoveryLoading) {
                    void discoverTests()
                  }
                }}
              />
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
            {sidebarView !== 'tests' && testWorkspace.actionError ? (
              <div className="editor-error" role="alert">
                <CircleAlert size={14} aria-hidden="true" />
                <span>{testWorkspace.actionError}</span>
              </div>
            ) : null}
            {activeTestDecorations.length > 0 &&
            (staleTestPaths.has(activeTab.path) || activeFileDirty) &&
            !dismissedStalePaths.has(activeTab.path) ? (
              <div className="editor-stale-tests" role="status">
                <CircleAlert size={14} aria-hidden="true" />
                <span>Tests may be out of date —</span>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="editor-stale-refresh"
                  onClick={() => void testWorkspace.refresh()}
                >
                  {testDiscoveryLoading ? (
                    <LoaderCircle
                      className="spin"
                      size={13}
                      aria-hidden="true"
                    />
                  ) : (
                    <RefreshCw size={13} aria-hidden="true" />
                  )}
                  Refresh
                </Button>
                <button
                  type="button"
                  className="editor-icon-button"
                  aria-label="Dismiss stale test marker warning"
                  title="Dismiss"
                  onClick={() => {
                    setDismissedStalePaths((previous) => {
                      const next = new Set(previous)
                      next.add(activeTab.path)
                      return next
                    })
                  }}
                >
                  <X size={13} aria-hidden="true" />
                </button>
              </div>
            ) : null}
            {inlineCompletion.notice ? (
              <div className="editor-inline-suggestion-notice" role="status">
                <CircleAlert size={14} aria-hidden="true" />
                <span>{inlineCompletion.notice}</span>
                <button
                  type="button"
                  className="editor-icon-button"
                  aria-label="Dismiss inline suggestion message"
                  title="Dismiss"
                  onClick={inlineCompletion.dismissNotice}
                >
                  <X size={13} aria-hidden="true" />
                </button>
              </div>
            ) : null}
            <div className="editor-surface">
              {activeTab.loading ? (
                <div className="empty-state editor-empty" role="status">
                  <span className="empty-icon" aria-hidden="true">
                    <LoaderCircle className="spin" size={18} />
                  </span>
                  <h3>Reading {fileName(activeTab.path)}…</h3>
                  <p className="empty-path">{activeTab.path}</p>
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
                      <p className="empty-path">{activeTab.path}</p>
                    </div>
                  }
                >
                  {isMarkdownPath(activeTab.path) && markdownPreview ? (
                    <div className="markdown-preview-host">
                      {markdownError ? (
                        <p className="editor-markdown-error" role="alert">
                          {markdownError}
                        </p>
                      ) : null}
                      <MarkdownPreview
                        content={activeTab.content}
                        basePath={activeTab.path}
                        onOpenProjectLink={(path) => {
                          void openFile(path, null)
                        }}
                        renderProjectImage={(path) => (
                          <ImageView path={path} onError={setMarkdownError} />
                        )}
                        onError={setMarkdownError}
                      />
                    </div>
                  ) : (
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
                    testDecorations={activeTestDecorations}
                    gitGutter={gitGutterMarks}
                    diagnostics={activeLspDiagnostics}
                    onCompletionRequest={requestCompletion}
                    inlineCompletion={editorSettings.inlineCompletion}
                    inlineSuggestion={activeInlineSuggestion}
                    onInlineEdit={handleInlineEdit}
                    onMultiCursorCompletionRequest={requestMultiCursorCompletion}
                    onDefinitionRequest={(position) =>
                      void requestNavigation('textDocument/definition', position)
                    }
                    onReferencesRequest={(position) =>
                      void requestNavigation('textDocument/references', position)
                    }
                    onRunTest={(itemId, profileId) => {
                      void testWorkspace.runItem(itemId, profileId)
                    }}
                    onCursorLineChange={setCursorLine}
                    reveal={activeReveal}
                    onOpenTest={openTestFailure}
                    onRevealHandled={clearRevealRequest}
                    extraExtensions={createDebugExtension(activeTab.path)}
                  />
                  )}
                </Suspense>
              )}
                {activeCompletion && activeCompletion.items.length > 0 ? (
                  <div
                    className="completion-picker"
                    role="listbox"
                    aria-label="Completion items"
                  >
                    {activeCompletion.items.map((item, index) => (
                      <button
                        type="button"
                        role="option"
                        aria-selected="false"
                        disabled={item.disabled}
                        title={item.reason}
                        key={`${item.label}-${index}`}
                        onClick={() =>
                          void applyCompletion(
                            activeCompletion.token,
                            index,
                          )
                        }
                      >
                        {item.label}
                        {item.reason ? ` — ${item.reason}` : ''}
                      </button>
                    ))}
                  </div>
                ) : null}
            </div>
          </>
        ) : (
          <div className="empty-state editor-empty" role="status">
            <span className="empty-icon" aria-hidden="true">
              <FileCode2 size={18} />
            </span>
            <h3>No file open</h3>
            <p>
              Choose a file in the explorer to edit it, or jump straight to one
              by name. Saves write the UTF-8 text to the project; unsaved tabs
              are marked.
            </p>
            {onQuickOpen ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                className="editor-empty-action"
                onClick={onQuickOpen}
              >
                Quick open files
                {quickOpenShortcut ? <kbd>{quickOpenShortcut}</kbd> : null}
              </Button>
            ) : null}
          </div>
        )}
      </section>
      <GoToLineDialog
        key={goToLineOpen ? 'open' : 'closed'}
        open={goToLineOpen}
        onClose={() => setGoToLineOpen(false)}
        onReveal={(line, column) => {
          if (!activeTab) return
          revealTokenRef.current += 1
          setRevealRequest({
            path: activeTab.path,
            line,
            column,
            token: revealTokenRef.current,
          })
        }}
      />
      <EditorSettingsDialog
        open={editorSettingsOpen}
        onOpenChange={setEditorSettingsOpen}
        settings={editorSettings}
        onChange={(next) => {
          setEditorSettings(next)
          saveEditorSettings(next)
        }}
        onReset={() => setEditorSettings(resetEditorSettings())}
      />
      {symbolOpen && projectRoot && editorLspClient.readyServers()[0] ? (
        <SymbolQuickOpen
          projectRoot={projectRoot}
          serverId={editorLspClient.readyServers()[0]}
          onClose={() => setSymbolOpen(false)}
          onReveal={(path, line, column) => {
            revealTokenRef.current += 1
            setRevealRequest({
              path,
              line,
              column,
              token: revealTokenRef.current,
            })
            void openFile(path, null)
          }}
        />
      ) : null}
      <BottomPanel
        layout={{ ...terminalLayout, open: terminalLayout.open && !zen }}
        onLayoutChange={setTerminalLayout}
        ariaLabel="Bottom panel"
        focusReturnRef={panelToggleRef}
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
                scrollback={terminalSettings.scrollback}
                onScrollbackChange={setScrollback}
                loadHistoryPreferences
                projectRoot={projectRoot ?? ''}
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
          {
            id: 'problems',
            label: 'Problems',
            content: (
              <ProblemsPanel
                items={allProblemItems}
                onReveal={revealProblem}
              />
            ),
          },
          {
            id: 'debug',
            label: 'Debug',
            content: (
              <DebugPanel
                filePath={activeTab?.path ?? null}
                unsaved={Boolean(
                  activeTab && activeTab.content !== activeTab.savedContent,
                )}
                onOpenLocation={openLocation}
              />
            ),
          },
        ]}
      />
      </div>
      {multiCursorNotice ? (
        <div className="visually-hidden" role="status" aria-live="polite">
          {multiCursorNotice}
        </div>
      ) : null}
      <div
        className="visually-hidden"
        role="status"
        aria-label="Test activity"
        aria-live="polite"
        aria-atomic="true"
      >
        {testAnnouncement}
      </div>
    </section>
  )
}

