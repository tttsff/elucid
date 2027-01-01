import { Dialog } from '@base-ui/react/dialog'
import {
  CircleAlert,
  CircleCheck,
  Download,
  FolderOpen,
  LoaderCircle,
  Search,
  X,
} from 'lucide-react'
import {
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
} from 'react'
import { Button } from '@/components/ui/button'
import {
  getIndexReport,
  getSearchStatus,
  prepareSearchModel,
  replaceApply,
  replaceCancel,
  replacePrepare,
  replaceUndo,
  searchProject,
  useSearchModelDirectory as selectSearchModelDirectory,
  workspaceConfirmReplace,
  workspaceDirtyProbeResponse,
} from '../api'
import { editableProjectFiles } from '../fileTree'
import { useDialogFocusReturn } from '../focusReturn'
import type {
  ModelAssetState,
  ReplaceOutcome,
  ReplacePlan,
  SearchMode,
  SearchResponse,
  SearchResult,
  SearchStatus,
} from '../types'
import { ReplaceReview } from './ReplaceReview'
import { isImeKey } from '../imeComposition'

export type SearchOverlayProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
  projectOpen: boolean
  indexRevision: number | null
  onOpenSource: (path: string, line: number, fileHash?: string | null) => void
  onExplainSearch?: (query: string) => void
  mode?: SearchMode
  onModeChange?: (mode: SearchMode) => void
  dirtyPaths?: string[]
  onFilesChanged?: () => void
}

const POLL_MS = 500
const MAX_QUERY_CHARS = 4096

const MODES: Array<{ value: SearchMode; label: string }> = [
  { value: 'hybrid', label: 'Hybrid' },
  { value: 'literal', label: 'Literal' },
  { value: 'regex', label: 'Regex' },
]

const MODEL_STATE_LABELS: Record<ModelAssetState, string> = {
  missing: 'Not downloaded',
  downloading: 'Downloading',
  verifying: 'Verifying',
  ready: 'Ready',
  failed: 'Failed',
}

// Drop pinned 40-char revisions from display text; the full strings stay in the title.
function shortenModelPin(value: string): string {
  return value.replace(/@[0-9a-f]{40}/g, '').replace(/\s+/g, ' ').trim()
}

type ModelAction = 'prepare' | 'directory' | null

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function formatBytes(value: number): string {
  if (value < 1024) return `${value} B`
  const units = ['KB', 'MB', 'GB', 'TB']
  let size = value / 1024
  let unit = 0
  while (size >= 1024 && unit < units.length - 1) {
    size /= 1024
    unit += 1
  }
  return `${size.toFixed(size >= 10 ? 0 : 1)} ${units[unit]}`
}

function statusIsBusy(status: SearchStatus): boolean {
  return (
    status.model.state === 'downloading' ||
    status.model.state === 'verifying' ||
    status.embedding.running ||
    status.embedding.pending
  )
}

export function SearchOverlay({
  open,
  onOpenChange,
  projectOpen,
  indexRevision,
  onOpenSource,
  onExplainSearch,
  mode: controlledMode,
  onModeChange,
  dirtyPaths = [],
  onFilesChanged,
}: SearchOverlayProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const baseId = useId()
  const inputRef = useRef<HTMLInputElement>(null)
  const statusSequence = useRef(0)
  const appliedStatus = useRef(0)
  const searchSequence = useRef(0)
  const lastIndexRevision = useRef(indexRevision)
  const pollNowRef = useRef<() => void>(() => {})

  const [query, setQuery] = useState('')
  const [internalMode, setInternalMode] = useState<SearchMode>('hybrid')
  const mode = controlledMode ?? internalMode
  const setMode = (next: SearchMode) => {
    if (onModeChange) onModeChange(next)
    else setInternalMode(next)
  }
  const [response, setResponse] = useState<SearchResponse | null>(null)
  const [searching, setSearching] = useState(false)
  const [searchError, setSearchError] = useState<string | null>(null)
  const [hasSearched, setHasSearched] = useState(false)
  const [activeIndex, setActiveIndex] = useState<number | null>(null)

  const [status, setStatus] = useState<SearchStatus | null>(null)
  const [statusError, setStatusError] = useState<string | null>(null)
  const [statusReload, setStatusReload] = useState(0)
  const [modelBusy, setModelBusy] = useState<ModelAction>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [directory, setDirectory] = useState('')
  const modelBusyRef = useRef<ModelAction>(null)

  const [replaceText, setReplaceText] = useState('')
  const [replaceCase, setReplaceCase] = useState(false)
  const [replaceWord, setReplaceWord] = useState(false)
  const [replaceBusy, setReplaceBusy] = useState(false)
  const [replaceError, setReplaceError] = useState<string | null>(null)
  const [replacePlan, setReplacePlan] = useState<ReplacePlan | null>(null)
  const [replaceOutcome, setReplaceOutcome] = useState<ReplaceOutcome | null>(
    null,
  )
  const [replaceUndone, setReplaceUndone] = useState(false)

  const results = response?.results ?? []
  const activeResult = activeIndex === null ? null : (results[activeIndex] ?? null)
  const listboxId = `${baseId}-results`

  useEffect(() => {
    if (lastIndexRevision.current === indexRevision) return
    lastIndexRevision.current = indexRevision
    searchSequence.current += 1
    setSearching(false)
    setSearchError(null)
    setResponse(null)
    setHasSearched(false)
    setActiveIndex(null)
  }, [indexRevision])

  useEffect(() => {
    if (!open || activeIndex === null) return
    document
      .getElementById(`${baseId}-result-${activeIndex}`)
      ?.scrollIntoView?.({ block: 'nearest' })
  }, [activeIndex, baseId, open])

  useEffect(() => {
    modelBusyRef.current = modelBusy
  }, [modelBusy])

  useEffect(() => {
    setReplacePlan(null)
    setReplaceOutcome(null)
    setReplaceUndone(false)
    setReplaceError(null)
  }, [mode, query, replaceText, replaceCase, replaceWord])

  useEffect(() => {
    if (!open) return
    let active = true
    let timer: number | undefined
    let inFlight = false

    async function poll() {
      if (!active) return
      if (timer !== undefined) {
        window.clearTimeout(timer)
        timer = undefined
      }
      if (inFlight) return
      inFlight = true
      const request = ++statusSequence.current
      try {
        const next = await getSearchStatus()
        if (!active) return
        if (request >= appliedStatus.current) {
          appliedStatus.current = request
          setStatus(next)
          setStatusError(null)
        }
        if (active && (modelBusyRef.current !== null || statusIsBusy(next))) {
          timer = window.setTimeout(() => {
            void poll()
          }, POLL_MS)
        }
      } catch (error) {
        if (!active) return
        if (request >= appliedStatus.current) {
          setStatusError(errorMessage(error))
        }
      } finally {
        inFlight = false
      }
    }

    pollNowRef.current = () => {
      if (!active || inFlight) return
      if (timer !== undefined) window.clearTimeout(timer)
      timer = window.setTimeout(() => {
        void poll()
      }, 0)
    }

    void poll()
    return () => {
      active = false
      if (timer !== undefined) window.clearTimeout(timer)
      pollNowRef.current = () => {}
    }
  }, [open, indexRevision, statusReload])

  useEffect(() => {
    if (!open || modelBusy === null) return
    pollNowRef.current()
  }, [modelBusy, open])

  function applyStatus(next: SearchStatus) {
    const request = ++statusSequence.current
    appliedStatus.current = request
    setStatus(next)
    setStatusError(null)
  }

  async function handlePrepare() {
    if (modelBusy !== null) return
    setModelBusy('prepare')
    setActionError(null)
    try {
      applyStatus(await prepareSearchModel())
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setModelBusy(null)
    }
  }

  async function handleUseDirectory(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (modelBusy !== null) return
    const path = directory.trim()
    if (!path) {
      setActionError('Enter a model directory first.')
      return
    }
    setModelBusy('directory')
    setActionError(null)
    try {
      applyStatus(await selectSearchModelDirectory(path))
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setModelBusy(null)
    }
  }

  function handleOpenChange(next: boolean) {
    if (!next) {
      searchSequence.current += 1
      setSearching(false)
      setSearchError(null)
      setResponse(null)
      setHasSearched(false)
      setActiveIndex(null)
      setActionError(null)
      setReplacePlan(null)
      setReplaceOutcome(null)
      setReplaceUndone(false)
      setReplaceError(null)
    }
    onOpenChange(next)
  }

  function submitSearch() {
    if (!projectOpen) return
    const text = query.trim()
    if (!text) {
      setSearchError('Enter a query to search.')
      setHasSearched(false)
      return
    }
    const request = ++searchSequence.current
    setSearching(true)
    setSearchError(null)
    setResponse(null)
    setHasSearched(true)
    setActiveIndex(null)
    void searchProject({ query: text, mode })
      .then((next) => {
        if (request !== searchSequence.current) return
        setResponse(next)
        setSearching(false)
      })
      .catch((error) => {
        if (request !== searchSequence.current) return
        setSearchError(errorMessage(error))
        setSearching(false)
      })
  }

  function handleSearchSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    submitSearch()
  }

  function handleQueryKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (results.length === 0 || isImeKey(event)) return
    if (event.key === 'ArrowDown') {
      event.preventDefault()
      setActiveIndex((current) =>
        current === null ? 0 : Math.min(current + 1, results.length - 1),
      )
    } else if (event.key === 'ArrowUp') {
      event.preventDefault()
      setActiveIndex((current) =>
        current === null ? results.length - 1 : Math.max(current - 1, 0),
      )
    } else if (event.key === 'Enter' && activeResult) {
      event.preventDefault()
      openResult(activeResult)
    }
  }

  async function prepareReplace() {
    const text = query.trim()
    if (!projectOpen || mode !== 'literal' || text.length === 0) return
    if (replaceBusy) return
    setReplaceBusy(true)
    setReplaceError(null)
    setReplaceOutcome(null)
    setReplaceUndone(false)
    setReplacePlan(null)
    try {
      const report = await getIndexReport()
      const paths = editableProjectFiles(report.files).map(
        (file) => file.relativePath,
      )
      if (paths.length === 0) {
        setReplaceError('No editable files are available to replace.')
        return
      }
      const plan = await replacePrepare({
        paths,
        query: {
          query: text,
          caseSensitive: replaceCase,
          wholeWord: replaceWord,
        },
        replacement: replaceText,
      })
      setReplacePlan(plan)
    } catch (error) {
      setReplaceError(errorMessage(error))
    } finally {
      setReplaceBusy(false)
    }
  }

  async function applyReplace() {
    if (!replacePlan || replaceBusy) return
    const plan = replacePlan
    setReplaceBusy(true)
    setReplaceError(null)
    try {
      const commit = await replaceApply(plan.id)
      const dirty = dirtyPaths.filter((path) => commit.probe.paths.includes(path))
      await workspaceDirtyProbeResponse({
        requestId: commit.probe.requestId,
        generation: commit.probe.generation,
        dirtyPaths: dirty,
      })
      if (dirty.length > 0) {
        await replaceCancel(commit.applyId)
        setReplaceError(
          `Save or close unsaved changes before replacing: ${dirty.join(', ')}`,
        )
        return
      }
      const outcome = await workspaceConfirmReplace(
        commit.applyId,
        commit.probe.generation,
        [],
      )
      setReplaceOutcome(outcome)
      onFilesChanged?.()
    } catch (error) {
      setReplaceError(errorMessage(error))
    } finally {
      setReplaceBusy(false)
    }
  }

  async function undoReplace() {
    if (!replacePlan || replaceBusy) return
    setReplaceBusy(true)
    setReplaceError(null)
    try {
      await replaceUndo(replacePlan.id)
      setReplaceOutcome(null)
      setReplaceUndone(true)
      onFilesChanged?.()
    } catch (error) {
      setReplaceError(errorMessage(error))
    } finally {
      setReplaceBusy(false)
    }
  }

  function cancelReplace() {
    setReplacePlan(null)
    setReplaceOutcome(null)
    setReplaceUndone(false)
    setReplaceError(null)
  }

  function handleReplaceKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (isImeKey(event)) return
    if (event.key === 'Enter') {
      event.preventDefault()
      void prepareReplace()
    }
  }

  function openResult(result: SearchResult) {
    onOpenSource(result.path, result.startLine, result.fileHash)
    handleOpenChange(false)
  }

  const model = status?.model ?? null
  const canDownload = model?.state === 'missing' || model?.state === 'failed'
  const statusBusy =
    status !== null &&
    (modelBusy !== null ||
      status.model.state === 'downloading' ||
      status.model.state === 'verifying' ||
      status.embedding.running ||
      status.embedding.pending)

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="index-dialog-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="index-dialog search-dialog"
          initialFocus={inputRef}
        >
          <header className="index-dialog-header">
            <div>
              <p className="pane-kicker">Search</p>
              <Dialog.Title className="index-dialog-title">
                Search project
              </Dialog.Title>
              <Dialog.Description className="index-dialog-description">
                {projectOpen
                  ? 'Find code by meaning, identifier, quoted literal or regular expression.'
                  : 'Open a project to search the index.'}
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close" title="Close">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="search-dialog-body">
            <section className="search-main" aria-label="Search">
              <form
                className="search-form"
                role="search"
                aria-label="Code search"
                onSubmit={handleSearchSubmit}
              >
                <div className="search-input-row">
                  <Search size={17} aria-hidden="true" className="search-input-icon" />
                  <input
                    ref={inputRef}
                    id={`${baseId}-query`}
                    className="search-input"
                    type="search"
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                    onKeyDown={handleQueryKeyDown}
                    placeholder="Ask a question, identifier, or /regex…/"
                    aria-label="Search query"
                    aria-controls={results.length > 0 ? listboxId : undefined}
                    aria-activedescendant={
                      activeIndex === null
                        ? undefined
                        : `${baseId}-result-${activeIndex}`
                    }
                    autoComplete="off"
                    spellCheck={false}
                    maxLength={MAX_QUERY_CHARS}
                    disabled={!projectOpen}
                  />
                  <Button
                    type="submit"
                    size="sm"
                    className="search-submit"
                    disabled={!projectOpen || query.trim().length === 0}
                  >
                    {searching ? 'Searching…' : 'Search'}
                  </Button>
                </div>
                <div className="search-modes" role="group" aria-label="Search mode">
                  {MODES.map((option) => (
                    <button
                      key={option.value}
                      type="button"
                      className="search-mode"
                      aria-pressed={mode === option.value}
                      disabled={!projectOpen}
                      onClick={() => setMode(option.value)}
                    >
                      {option.label}
                    </button>
                  ))}
                  <span className="search-mode-hint" aria-hidden="true">
                    ↑ ↓ select · Enter open · Esc close
                  </span>
                </div>
              </form>

              {mode === 'literal' ? (
                <div className="search-replace" aria-label="Literal replace">
                  <div className="search-replace-row">
                    <input
                      className="search-replace-input"
                      type="text"
                      value={replaceText}
                      onChange={(event) => setReplaceText(event.target.value)}
                      onKeyDown={handleReplaceKeyDown}
                      placeholder="Replace matches with…"
                      aria-label="Replace with"
                      autoComplete="off"
                      spellCheck={false}
                      maxLength={MAX_QUERY_CHARS}
                      disabled={!projectOpen}
                    />
                    <label className="search-replace-option">
                      <input
                        type="checkbox"
                        checked={replaceCase}
                        onChange={(event) => setReplaceCase(event.target.checked)}
                        disabled={!projectOpen}
                      />
                      Match case
                    </label>
                    <label className="search-replace-option">
                      <input
                        type="checkbox"
                        checked={replaceWord}
                        onChange={(event) => setReplaceWord(event.target.checked)}
                        disabled={!projectOpen}
                      />
                      Whole word
                    </label>
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      className="search-replace-submit"
                      disabled={
                        !projectOpen ||
                        query.trim().length === 0 ||
                        replaceBusy
                      }
                      onClick={() => void prepareReplace()}
                    >
                      Review replace…
                    </Button>
                  </div>
                  {replacePlan ? (
                    <ReplaceReview
                      plan={replacePlan}
                      busy={replaceBusy}
                      onApply={() => void applyReplace()}
                      onUndo={() => void undoReplace()}
                      onCancel={cancelReplace}
                      outcome={replaceOutcome}
                      undone={replaceUndone}
                      error={replaceError}
                    />
                  ) : replaceError ? (
                    <p className="search-banner is-error" role="alert">
                      <CircleAlert size={15} aria-hidden="true" />
                      {replaceError}
                    </p>
                  ) : null}
                </div>
              ) : null}

              {!projectOpen ? (
                <p className="search-banner is-warning" role="status">
                  <CircleAlert size={15} aria-hidden="true" />
                  Open a project before searching.
                </p>
              ) : null}

              {searchError ? (
                <p className="search-banner is-error" role="alert">
                  <CircleAlert size={15} aria-hidden="true" />
                  {searchError}
                </p>
              ) : null}

              {searching ? (
                <div className="search-loading" role="status">
                  <LoaderCircle
                    size={16}
                    aria-hidden="true"
                    className="index-spin"
                  />
                  Searching the committed index…
                </div>
              ) : null}

              {response && response.warnings.length > 0 ? (
                <ul className="search-warnings" aria-label="Search warnings">
                  {response.warnings.map((warning) => (
                    <li key={warning}>{warning}</li>
                  ))}
                </ul>
              ) : null}

              {!searching && hasSearched && response && results.length === 0 ? (
                <div className="search-empty" role="status">
                  <h3>No code matched “{response.query}”.</h3>
                  <p>Try a shorter query, another mode, or a literal identifier.</p>
                </div>
              ) : null}

              {!searching && !hasSearched ? (
                <div className="search-empty" role="status">
                  <h3>Search the project</h3>
                  <p>
                    Meaning-based hybrid search and exact literal/regex search run
                    against the last committed index.
                  </p>
                </div>
              ) : null}

              {!searching && response && results.length > 0 ? (
                <div className="search-results-region">
                  <div className="search-count-row">
                    <p className="search-count" role="status">
                      {results.length} {results.length === 1 ? 'result' : 'results'} ·{' '}
                      {response.effectiveMode === 'literal'
                        ? 'literal search'
                        : response.effectiveMode === 'regex'
                          ? 'regex search'
                          : response.semanticUsed
                            ? 'hybrid ranking'
                            : 'lexical ranking'}
                    </p>
                    {onExplainSearch ? (
                      <button
                        type="button"
                        className="ai-inline-button"
                        onClick={() => onExplainSearch(response.query)}
                        title="Explain the top results with AI over the same query"
                      >
                        Explain results
                      </button>
                    ) : null}
                  </div>
                  <ul
                    id={listboxId}
                    className="search-results"
                    role="listbox"
                    aria-label="Search results"
                  >
                    {results.map((result, index) => (
                      <li
                        key={result.chunkId}
                        id={`${baseId}-result-${index}`}
                        className={`search-result${activeIndex === index ? ' is-active' : ''}`}
                        role="option"
                        aria-selected={activeIndex === index}
                        onClick={() => openResult(result)}
                        onMouseEnter={() => setActiveIndex(index)}
                      >
                        <div className="search-result-head">
                          <span className="search-result-path">
                            {result.path}:{result.startLine}
                          </span>
                          <span className="search-result-kind">{result.kind}</span>
                          {result.language ? (
                            <span className="search-result-language">
                              {result.language}
                            </span>
                          ) : null}
                          {result.origin ? (
                            <span className="search-result-provenance">
                              {result.origin}
                            </span>
                          ) : null}
                          {result.confidence ? (
                            <span className="search-result-provenance">
                              {result.confidence}
                            </span>
                          ) : null}
                          {result.exact ? (
                            <span className="search-result-exact">Exact</span>
                          ) : null}
                        </div>
                        <div className="search-result-symbol">
                          {result.qualifiedName ?? result.symbol ?? result.title}
                        </div>
                        <div className="search-result-snippet">{result.snippet}</div>
                        <div className="search-result-signals">
                          {result.matchedBy.map((signal) => (
                            <span key={signal}>{signal}</span>
                          ))}
                        </div>
                      </li>
                    ))}
                  </ul>
                </div>
              ) : null}
            </section>

            <aside className="search-side" aria-label="Search model">
              <div className="search-side-head">
                <p className="pane-kicker">On-device model</p>
                <h3>EmbeddingGemma 2</h3>
              </div>

              {statusError ? (
                <div className="search-banner is-error" role="alert">
                  <CircleAlert size={15} aria-hidden="true" />
                  <span>Search status failed: {statusError}</span>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => setStatusReload((value) => value + 1)}
                  >
                    Retry status
                  </Button>
                </div>
              ) : null}

              {model ? (
                <>
                  <div className="search-model-state">
                    <span
                      className={`search-model-badge is-${model.state}`}
                      data-state={model.state}
                    >
                      {model.state === 'ready' ? (
                        <CircleCheck size={14} aria-hidden="true" />
                      ) : model.state === 'downloading' ||
                        model.state === 'verifying' ? (
                        <LoaderCircle
                          size={14}
                          aria-hidden="true"
                          className="index-spin"
                        />
                      ) : (
                        <Download size={14} aria-hidden="true" />
                      )}
                      {MODEL_STATE_LABELS[model.state]}
                    </span>
                    {status ? (
                      <span className="search-model-loaded">
                        {status.modelLoaded ? 'Loaded' : 'Loads on demand'}
                      </span>
                    ) : null}
                  </div>

                  {status?.message ? (
                    <p className="search-model-message">{status.message}</p>
                  ) : null}

                  {status ? (
                    <div className="search-coverage">
                      <p>
                        <strong>{status.embeddedChunks}</strong> / {status.chunks}{' '}
                        chunks embedded
                      </p>
                      {status.embedding.running || status.embedding.pending ? (
                        <p className="search-coverage-job" role="status">
                          {status.embedding.running ? 'Embedding chunks' : 'Queued'}
                          {status.embedding.total > 0
                            ? ` · ${Math.min(status.embedding.embedded, status.embedding.total)}/${status.embedding.total}`
                            : ''}
                        </p>
                      ) : null}
                      {status.embedding.error ? (
                        <p className="search-banner is-error" role="alert">
                          <CircleAlert size={15} aria-hidden="true" />
                          {status.embedding.error}
                        </p>
                      ) : null}
                    </div>
                  ) : null}

                  {model.state === 'downloading' || model.state === 'verifying' ? (
                    <div className="search-model-progress" aria-live="polite">
                      <div
                        className="search-progress"
                        role="progressbar"
                        aria-label="Model download progress"
                        aria-valuemin={0}
                        aria-valuemax={model.totalBytes}
                        aria-valuenow={Math.min(
                          model.bytesDownloaded,
                          model.totalBytes,
                        )}
                      >
                        <span
                          style={{
                            width: `${model.totalBytes > 0 ? Math.min(100, Math.round((model.bytesDownloaded / model.totalBytes) * 100)) : 0}%`,
                          }}
                        />
                      </div>
                      <span>
                        {formatBytes(model.bytesDownloaded)} /{' '}
                        {formatBytes(model.totalBytes)}
                      </span>
                    </div>
                  ) : null}

                  {model.state === 'failed' && model.error ? (
                    <p className="search-banner is-error" role="alert">
                      <CircleAlert size={15} aria-hidden="true" />
                      {model.error}
                    </p>
                  ) : null}

                  {canDownload ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      onClick={() => void handlePrepare()}
                      disabled={statusBusy}
                    >
                      <Download size={14} aria-hidden="true" />
                      {modelBusy === 'prepare'
                        ? 'Preparing model…'
                        : model.state === 'failed'
                          ? 'Retry download'
                          : 'Download model'}
                    </Button>
                  ) : null}

                  <form
                    className="search-directory"
                    onSubmit={(event) => void handleUseDirectory(event)}
                  >
                    <label htmlFor={`${baseId}-directory`}>Model directory</label>
                    <div className="search-directory-row">
                      <input
                        id={`${baseId}-directory`}
                        value={directory}
                        onChange={(event) => setDirectory(event.target.value)}
                        placeholder="/path/to/model"
                        aria-label="Model directory"
                        autoComplete="off"
                        spellCheck={false}
                      />
                      <Button
                        type="submit"
                        variant="outline"
                        size="sm"
                        disabled={
                          modelBusy !== null || directory.trim().length === 0
                        }
                      >
                        <FolderOpen size={14} aria-hidden="true" />
                        {modelBusy === 'directory'
                          ? 'Verifying…'
                          : 'Use directory'}
                      </Button>
                    </div>
                  </form>

                  {actionError ? (
                    <p className="search-banner is-error" role="alert">
                      <CircleAlert size={15} aria-hidden="true" />
                      {actionError}
                    </p>
                  ) : null}

                  <div className="search-model-attribution">
                    <p className="search-model-id">{model.model.id}</p>
                    <p title={model.model.source}>
                      {model.model.license} · {shortenModelPin(model.model.source)}
                    </p>
                    <p className="search-model-version" title={model.model.version}>
                      {shortenModelPin(model.model.version)}
                    </p>
                  </div>
                </>
              ) : statusError ? null : (
                <p className="search-model-loading" role="status">
                  <LoaderCircle
                    size={15}
                    aria-hidden="true"
                    className="index-spin"
                  />
                  Loading search status…
                </p>
              )}
            </aside>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
