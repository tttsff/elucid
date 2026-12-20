import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from 'react'
import {
  ChevronDown,
  ChevronRight,
  CircleAlert,
  FileCode2,
  FilePlus2,
  Folder,
  FolderOpen,
  LoaderCircle,
  PencilLine,
  RefreshCw,
  Save,
  SquareTerminal,
  Trash2,
  X,
} from 'lucide-react'
import { deleteFile, getIndexReport, readFile, renameFile, writeFile } from '../api'
import { detectLineEnding, fromLf, toLf, type LineEnding } from '../lineEndings'
import {
  buildFileTree,
  editableProjectFiles,
  parentDirectories,
  type FileTreeEntry,
} from '../fileTree'
import type { Theme } from '../theme'
import type { IndexReport } from '../types'
import { Button } from './ui/button'

const CodeEditor = lazy(() =>
  import('./CodeEditor').then((module) => ({ default: module.CodeEditor })),
)

const InteractiveTerminal = lazy(() =>
  import('./InteractiveTerminal').then((module) => ({
    default: module.InteractiveTerminal,
  })),
)

export type EditorPaneProps = {
  projectRoot: string | null
  indexRevision: number | null
  fileRevision?: number
  theme: Theme
  active: boolean
  onDirtyChange?: (dirtyTabs: number) => void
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

type FileDialog = { mode: 'create' } | { mode: 'rename'; path: string }

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The requested file operation failed.'
}

function fileName(path: string): string {
  return path.split('/').pop() ?? path
}

function TreeBranch({
  entries,
  level,
  expanded,
  activePath,
  onToggle,
  onOpen,
}: {
  entries: FileTreeEntry[]
  level: number
  expanded: Set<string>
  activePath: string | null
  onToggle: (path: string) => void
  onOpen: (path: string, language: string | null) => void
}) {
  return (
    <>
      {entries.map((entry) => {
        const indent = { paddingLeft: `${8 + level * 12}px` }
        if (entry.kind === 'dir') {
          const isExpanded = expanded.has(entry.path)
          return (
            <li key={entry.path}>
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
              {isExpanded && entry.children.length > 0 ? (
                <ul>
                  <TreeBranch
                    entries={entry.children}
                    level={level + 1}
                    expanded={expanded}
                    activePath={activePath}
                    onToggle={onToggle}
                    onOpen={onOpen}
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
  onDirtyChange,
}: EditorPaneProps) {
  const [report, setReport] = useState<IndexReport | null>(null)
  const [filesError, setFilesError] = useState<string | null>(null)
  const [filesLoading, setFilesLoading] = useState(false)
  const [filesRefresh, setFilesRefresh] = useState(0)
  const [tabs, setTabs] = useState<EditorTab[]>([])
  const [activePath, setActivePath] = useState<string | null>(null)
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set())
  const [pendingClose, setPendingClose] = useState<string | null>(null)
  const [terminalOpen, setTerminalOpen] = useState(false)
  const [fileDialog, setFileDialog] = useState<FileDialog | null>(null)
  const [fileDialogPath, setFileDialogPath] = useState('')
  const [fileActionBusy, setFileActionBusy] = useState(false)
  const [fileActionError, setFileActionError] = useState<string | null>(null)
  const [pendingDelete, setPendingDelete] = useState<string | null>(null)
  const tabsRef = useRef(tabs)
  const dirtyTabs = tabs.reduce(
    (count, tab) => count + (tab.content !== tab.savedContent ? 1 : 0),
    0,
  )

  useEffect(() => {
    onDirtyChange?.(dirtyTabs)
  }, [dirtyTabs, onDirtyChange])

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
  const tree = useMemo(() => buildFileTree(editableFiles), [editableFiles])
  const activeTab = tabs.find((tab) => tab.path === activePath) ?? null
  const filesBusy =
    filesLoading ||
    (active && projectRoot !== null && report === null && filesError === null)

  async function openFile(path: string, language: string | null) {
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

  function toggleDirectory(path: string) {
    setExpanded((previous) => {
      const next = new Set(previous)
      if (next.has(path)) next.delete(path)
      else next.add(path)
      return next
    })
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
    setFileActionError(null)
    setFileDialog({ mode: 'create' })
    setFileDialogPath('')
  }

  function startRenameActive() {
    if (!activeTab) return
    setPendingDelete(null)
    setFileActionError(null)
    setFileDialog({ mode: 'rename', path: activeTab.path })
    setFileDialogPath(activeTab.path)
  }

  async function submitFileDialog(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!fileDialog || fileActionBusy) return
    const nextPath = fileDialogPath.trim()
    if (!nextPath) {
      setFileActionError('Enter a relative file path.')
      return
    }
    if (fileDialog.mode === 'rename' && nextPath === fileDialog.path) {
      setFileActionError('Choose a different file path.')
      return
    }
    setFileActionBusy(true)
    setFileActionError(null)
    try {
      if (fileDialog.mode === 'create') {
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
    if (!activeTab || activeDirty || fileActionBusy) return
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
  const fileOperationsBusy = fileActionBusy || pendingDelete !== null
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
        {fileDialog.mode === 'create'
          ? 'New file'
          : `Rename ${fileDialog.path}`}
      </label>
      <div className="editor-file-form-row">
        <input
          id="editor-file-path"
          className="editor-file-input"
          value={fileDialogPath}
          onChange={(event) => setFileDialogPath(event.target.value)}
          placeholder={fileDialog.mode === 'create' ? 'src/new-file.ts' : 'src/new-name.ts'}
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
          {fileDialog.mode === 'create' ? 'Create' : 'Rename'}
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
      <section className="editor-pane editor-pane-empty" aria-label="File editor">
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
    <section className="editor-pane" aria-label="File editor">
      <div className="editor-files" role="group" aria-label="Explorer">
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
              disabled={filesBusy || fileActionBusy || pendingDelete !== null}
            >
              <FilePlus2 size={14} aria-hidden="true" />
            </button>
            <button
              type="button"
              className={`editor-icon-button${terminalOpen ? ' is-active' : ''}`}
              aria-label="Terminal"
              aria-pressed={terminalOpen}
              title={terminalOpen ? 'Hide terminal' : 'Show terminal'}
              onClick={() => setTerminalOpen((open) => !open)}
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
        {fileDialog?.mode === 'create' ? fileDialogForm : null}
        <div className="editor-files-scroll" aria-busy={filesBusy}>
          {filesError ? (
            <div className="editor-files-state" role="alert">
              <CircleAlert size={15} aria-hidden="true" />
              <p>{filesError}</p>
            </div>
          ) : filesBusy && editableFiles.length === 0 ? (
            <div className="editor-files-state" role="status">
              <LoaderCircle className="spin" size={15} aria-hidden="true" />
              <p>Indexing project…</p>
            </div>
          ) : editableFiles.length === 0 ? (
            <div className="editor-files-state" role="status">
              <p>No editable text files were found.</p>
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
              />
            </ul>
          )}
        </div>
      </div>

      <div className="editor-work">
      <section className="editor-main" aria-label="Editor">
        {fileActionError ? (
          <div className="editor-error editor-file-error" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{fileActionError}</span>
          </div>
        ) : null}
        {fileDialog?.mode === 'rename' ? fileDialogForm : null}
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
                    onChange={(value) => updateContent(activeTab.path, value)}
                    onSave={() => void saveActiveTab()}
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
      {terminalOpen ? (
        <section
          className="editor-terminal-drawer"
          aria-label="Terminal panel"
        >
          <Suspense
            fallback={
              <div className="editor-terminal-loading" role="status">
                <LoaderCircle className="spin" size={15} aria-hidden="true" />
                Loading terminal…
              </div>
            }
          >
            <InteractiveTerminal
              theme={theme}
              onClose={() => setTerminalOpen(false)}
            />
          </Suspense>
        </section>
      ) : null}
      </div>
    </section>
  )
}

