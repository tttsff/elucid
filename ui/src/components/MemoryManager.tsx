import {
  Download,
  Plus,
  Trash2,
  TriangleAlert,
  Upload,
} from 'lucide-react'
import {
  useEffect,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from 'react'
import {
  agentProfile,
  memoryClear,
  memoryCreate,
  memoryDelete,
  memoryEntries,
  memoryExport,
  memoryImport,
  memoryImportBatches,
  memoryImportPreview,
  memoryImportUndo,
  memoryOverview,
  memoryProposals,
  memoryReview,
  memorySearch,
  memorySetPinned,
  memoryUpdate,
  pickMemoryExportDestination,
  pickMemoryImportSource,
  setAgentProfile,
} from '../api'
import type {
  MemoryCategory,
  MemoryClear as MemoryClearScope,
  MemoryClearReport,
  MemoryEntryRecord,
  MemoryEntryView,
  MemoryExportResult,
  MemoryImportBatchView,
  MemoryImportEntryPreview,
  MemoryImportOptions,
  MemoryImportPreview,
  MemoryImportResult,
  MemoryImportUndoConflict,
  MemoryImportUndoOutcome,
  MemoryOverview,
  MemoryProposalRecord,
  MemoryReviewDecision,
  MemoryScope,
  MemoryScopeOverview,
  MemoryImportScopeEffect,
} from '../types'

export type MemoryManagerProps = {
  projectRoot?: string | null
  onDirtyChange?: (dirty: boolean) => void
  /** App-owned navigation seam for an entry's source session (Task 11). */
  onOpenSourceSession?: (sessionId: string) => void
}

const ENTRY_PAGE_SIZE = 20
const IMPORT_ENTRY_PAGE_SIZE = 20
const MEMORY_TITLE_MAX_CHARS = 200
const MEMORY_CONTENT_MAX_CHARS = 8_000
const MEMORY_TAGS_MAX = 20
const MEMORY_TAG_MAX_CHARS = 40
const MEMORY_SEARCH_QUERY_MAX_CHARS = 512
const MEMORY_SEARCH_LIMIT_MAX = 20
const PROFILE_MAX_CHARS_FALLBACK = 4_000

const PENDING_LABELS: Record<string, string> = {
  'profile-save': 'Saving profile…',
  'entry-save': 'Saving memory entry…',
  'entry-pin': 'Updating pin…',
  'entry-delete': 'Deleting memory entry…',
  'review-approve': 'Approving proposal…',
  'review-reject': 'Rejecting proposal…',
  'clear-profile': 'Clearing profile…',
  'clear-global': 'Clearing global memory…',
  'clear-project': 'Clearing this project’s memory…',
  'import-pick': 'Choosing import file…',
  'import-preview': 'Preparing import preview…',
  'import': 'Importing memory…',
  'export-pick': 'Choosing export destination…',
  'export': 'Exporting memory…',
  'batch-undo': 'Undoing import…',
}

type MemoryFormFields = {
  category: MemoryCategory
  title: string
  content: string
  tagsText: string
  pinned: boolean
}

type EntryFormFields = MemoryFormFields & {
  scope: MemoryScope
}

type EntryEditorState = EntryFormFields & {
  mode: 'create' | 'edit'
  id: string | null
  expectedContentHash: string | null
  initial: EntryFormFields
}

type ReviewFormFields = MemoryFormFields

type ReviewEditorState = ReviewFormFields & {
  proposalId: string
  initial: ReviewFormFields
}

type DraftValidation = {
  message: string
  titleInvalid: boolean
  contentInvalid: boolean
  tagsInvalid: boolean
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected memory error.'
}

function scalarCount(value: string): number {
  return Array.from(value).length
}

function formatBytes(value: number): string {
  if (!Number.isFinite(value)) return '0 B'
  if (value < 1024) return `${value} B`
  const units = ['KiB', 'MiB', 'GiB', 'TiB']
  let current = value / 1024
  let unit = 0
  while (current >= 1024 && unit < units.length - 1) {
    current /= 1024
    unit += 1
  }
  return `${current.toFixed(current >= 10 ? 1 : 2)} ${units[unit]}`
}

function formatTimestamp(value: number): string {
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return 'Unknown time'
  return date.toLocaleString()
}

function scopeLabel(scope: MemoryScope): string {
  return scope === 'global' ? 'Global' : 'This project'
}

function proposalScopeLabel(scope: MemoryScope): string {
  return scope === 'global' ? 'Global memory' : 'This project'
}

function categoryLabel(category: MemoryCategory): string {
  switch (category) {
    case 'preference':
      return 'Preference'
    case 'fact':
      return 'Fact'
    case 'lesson':
      return 'Lesson'
    case 'decision':
      return 'Decision'
  }
}

function originLabel(origin: string): string {
  if (origin === 'agent') return 'Agent proposal'
  if (origin === 'import') return 'Imported'
  return 'User-created'
}

function proposalActionLabel(action: string): string {
  if (action === 'add') return 'Add'
  if (action === 'update') return 'Update'
  return 'Remove'
}

function clearScopeLabel(scope: MemoryClearScope): string {
  if (scope === 'profile') return 'profile'
  if (scope === 'global') return 'global memory'
  return 'this project’s memory'
}

function projectMappingLabel(mapping: 'currentProject' | 'global'): string {
  return mapping === 'currentProject' ? 'Current project' : 'Global memory'
}

function undoConflictLabel(kind: MemoryImportUndoConflict['kind']): string {
  switch (kind) {
    case 'changed':
      return 'Entry changed since import'
    case 'deleted':
      return 'Entry deleted since import'
    case 'pinChanged':
      return 'Pin state changed since import'
    case 'profile':
      return 'Profile changed since import'
  }
}

function parseTags(value: string): string[] {
  return value
    .split(',')
    .map((tag) => tag.trim())
    .filter((tag) => tag.length > 0)
}

function fieldsEqual(
  left: MemoryFormFields,
  right: MemoryFormFields,
): boolean {
  return (
    left.category === right.category &&
    left.title === right.title &&
    left.content === right.content &&
    left.tagsText === right.tagsText &&
    left.pinned === right.pinned
  )
}

function entryFieldsEqual(
  left: EntryFormFields,
  right: EntryFormFields,
): boolean {
  return left.scope === right.scope && fieldsEqual(left, right)
}

function validateDraft(fields: MemoryFormFields): DraftValidation {
  const titleChars = scalarCount(fields.title)
  const contentChars = scalarCount(fields.content)
  const tags = parseTags(fields.tagsText)
  const messages: string[] = []
  let titleInvalid = false
  let contentInvalid = false
  let tagsInvalid = false
  if (titleChars === 0) {
    titleInvalid = true
    messages.push('Title is required.')
  } else if (titleChars > MEMORY_TITLE_MAX_CHARS) {
    titleInvalid = true
    messages.push(
      `Title is ${titleChars} characters; the limit is ${MEMORY_TITLE_MAX_CHARS}.`,
    )
  }
  if (contentChars === 0) {
    contentInvalid = true
    messages.push('Content is required.')
  } else if (contentChars > MEMORY_CONTENT_MAX_CHARS) {
    contentInvalid = true
    messages.push(
      `Content is ${contentChars} characters; the limit is ${MEMORY_CONTENT_MAX_CHARS}.`,
    )
  }
  if (tags.length > MEMORY_TAGS_MAX) {
    tagsInvalid = true
    messages.push(
      `There are ${tags.length} tags; the limit is ${MEMORY_TAGS_MAX}.`,
    )
  }
  const longTag = tags.find((tag) => scalarCount(tag) > MEMORY_TAG_MAX_CHARS)
  if (longTag) {
    tagsInvalid = true
    messages.push(
      `A tag is ${scalarCount(longTag)} characters; the limit is ${MEMORY_TAG_MAX_CHARS} per tag.`,
    )
  }
  return {
    message: messages.join(' '),
    titleInvalid,
    contentInvalid,
    tagsInvalid,
  }
}

function previewText(
  text: string,
  limit = 280,
): { text: string; truncated: boolean } {
  const characters = Array.from(text)
  if (characters.length <= limit) return { text, truncated: false }
  return { text: `${characters.slice(0, limit).join('')}…`, truncated: true }
}

function defaultImportOptions(projectRoot: string | null): MemoryImportOptions {
  return {
    projectMapping: projectRoot ? 'currentProject' : 'global',
    replaceProfile: false,
    preservePins: false,
  }
}

function emptyEntryEditor(projectRoot: string | null): EntryEditorState {
  const scope: MemoryScope = projectRoot ? 'project' : 'global'
  const fields: EntryFormFields = {
    scope,
    category: 'fact',
    title: '',
    content: '',
    tagsText: '',
    pinned: false,
  }
  return {
    mode: 'create',
    id: null,
    expectedContentHash: null,
    ...fields,
    initial: fields,
  }
}

function entryEditorFrom(entry: MemoryEntryRecord): EntryEditorState {
  const tagsText = entry.tags.join(', ')
  const fields: EntryFormFields = {
    scope: entry.scope,
    category: entry.category,
    title: entry.title,
    content: entry.content,
    tagsText,
    pinned: entry.pinned,
  }
  return {
    mode: 'edit',
    id: entry.id,
    expectedContentHash: entry.contentHash,
    ...fields,
    initial: fields,
  }
}

function targetMappingSummary(mapping: unknown): string {
  if (mapping === null || typeof mapping !== 'object') {
    return 'No target mapping recorded'
  }
  const record = mapping as Record<string, unknown>
  const parts: string[] = []
  if (record.projectMapping === 'currentProject') {
    parts.push('Project entries → current project')
  } else if (record.projectMapping === 'global') {
    parts.push('Project entries → global memory')
  } else if (typeof record.projectMapping === 'string') {
    parts.push(`Mapping: ${record.projectMapping}`)
  }
  if (typeof record.globalEntries === 'number') {
    parts.push(`${record.globalEntries} global entries`)
  }
  if (typeof record.projectEntries === 'number') {
    parts.push(`${record.projectEntries} project entries`)
  }
  if (record.sourceProject && typeof record.sourceProject === 'object') {
    const source = record.sourceProject as Record<string, unknown>
    if (typeof source.label === 'string' && source.label.length > 0) {
      parts.push(`Source project: ${source.label}`)
    }
  }
  return parts.length > 0 ? parts.join(' · ') : 'No target mapping recorded'
}

function batchTargetsProject(mapping: unknown): boolean {
  if (mapping === null || typeof mapping !== 'object') return true
  const record = mapping as Record<string, unknown>
  if (record.projectMapping === 'global') return false
  if (record.projectMapping === 'currentProject') return true
  if (typeof record.projectEntries === 'number') {
    return record.projectEntries > 0
  }
  return true
}

function MemoryWarnings({ projectRoot }: { projectRoot: string | null }) {
  return (
    <div
      className="skills-warnings"
      role="note"
      aria-label="Memory privacy and project binding"
    >
      <p>
        <TriangleAlert size={13} aria-hidden="true" />{' '}
        <strong>Egress:</strong> the global profile and pinned memory are sent to
        the selected model provider on every agent turn. If web access or the
        web/search tools are enabled, that context can also be sent through those
        tools. Recalled history and skills are separate context with their own
        warnings.
      </p>
      <p>
        <strong>Project binding:</strong>{' '}
        {projectRoot ? (
          <>
            project memory is bound to the canonical project path{' '}
            <code>{projectRoot}</code>. Renaming, moving or copying the project
            creates a different identity, so the old project memory does not
            appear automatically; Elucid does not relink it.
          </>
        ) : (
          'no project is open, so only global memory and the profile can be managed here.'
        )}{' '}
        This manager only ever shows global memory and the current project’s
        memory; it never reads another project’s entries.
      </p>
      <p>
        <strong>Read barrier:</strong> these limits apply to memory commands and
        the agent’s memory tools. Sessions can still contain memory or skill text
        that was already sent to a provider. Clearing memory is not a forensic
        wipe of SQLite pages, backups, exports or provider copies.
      </p>
      <p>
        <strong>Secret scanning:</strong> profile and memory saves are scanned
        before storage; a finding or scanner failure blocks the save and never
        displays the matched value. Memory export files are plaintext JSON and are
        rescanned before writing, but the file itself is not encrypted.
      </p>
    </div>
  )
}

function ScopeEffectSummary({
  label,
  effect,
}: {
  label: string
  effect: MemoryImportScopeEffect
}) {
  return (
    <div className="skills-subsection">
      <h5>{label}</h5>
      <dl className="skills-meta">
        <div>
          <dt>Entries</dt>
          <dd>
            {effect.entriesBefore} → {effect.entriesAfter} (limit{' '}
            {effect.entriesLimit})
          </dd>
        </div>
        <div>
          <dt>Text bytes</dt>
          <dd>
            {formatBytes(effect.textBytesBefore)} →{' '}
            {formatBytes(effect.textBytesAfter)} (limit{' '}
            {formatBytes(effect.textBytesLimit)})
          </dd>
        </div>
        <div>
          <dt>Pinned characters</dt>
          <dd>
            {effect.pinnedCharsBefore} → {effect.pinnedCharsAfter} (limit{' '}
            {effect.pinnedCharsLimit})
          </dd>
        </div>
      </dl>
    </div>
  )
}

function OverviewRow({
  label,
  scope,
}: {
  label: string
  scope: MemoryScopeOverview
}) {
  return (
    <>
      <div>
        <dt>{label} entries</dt>
        <dd>
          {scope.entries} / {scope.entriesLimit}
        </dd>
      </div>
      <div>
        <dt>{label} archive text</dt>
        <dd>
          {formatBytes(scope.textBytes)} / {formatBytes(scope.textBytesLimit)}
        </dd>
      </div>
      <div>
        <dt>{label} pinned characters</dt>
        <dd>
          {scope.pinnedChars} / {scope.pinnedCharsLimit} · {scope.pinned} pinned
        </dd>
      </div>
      <div>
        <dt>{label} pending proposals</dt>
        <dd>{scope.pending}</dd>
      </div>
    </>
  )
}

function ImportEntryRow({ entry }: { entry: MemoryImportEntryPreview }) {
  return (
    <li>
      <strong>{entry.title}</strong> · {categoryLabel(entry.category)} ·{' '}
      {proposalScopeLabel(entry.scope)} → {proposalScopeLabel(entry.target)} ·{' '}
      {entry.sourcePinned ? 'source pinned' : 'source unpinned'} ·{' '}
      {entry.pinnedApplied ? 'pin applied' : 'pin not applied'}
      {entry.duplicate ? (
        <>
          {' '}
          · <span className="skills-badge is-danger">Duplicate skipped</span>
          {entry.duplicateOf !== null ? (
            <> (matches entry #{entry.duplicateOf} in this file)</>
          ) : (
            <> (already present in the target)</>
          )}
        </>
      ) : null}
      {entry.tags.length > 0 ? <> · tags: {entry.tags.join(', ')}</> : null} ·{' '}
      <code>{entry.contentHash}</code>
    </li>
  )
}

function EntrySource({
  entry,
  onOpenSourceSession,
}: {
  entry: MemoryEntryView
  onOpenSourceSession?: (sessionId: string) => void
}) {
  if (!entry.sourceSessionId) {
    return <span className="ai-muted">No source session recorded.</span>
  }
  if (entry.sourceSessionAvailable === false) {
    return (
      <span className="ai-warning">
        Source session no longer available. The stored source label and id stay
        as metadata.
      </span>
    )
  }
  return (
    <>
      <code>{entry.sourceSessionId}</code>
      {entry.sourceLabel ? <> · {entry.sourceLabel}</> : null}
      {onOpenSourceSession ? (
        <>
          {' '}
          <button
            type="button"
            className="ai-small-button"
            onClick={() => onOpenSourceSession(entry.sourceSessionId ?? '')}
          >
            Open source session
          </button>
        </>
      ) : null}
    </>
  )
}

export function MemoryManager({
  projectRoot = null,
  onDirtyChange,
  onOpenSourceSession,
}: MemoryManagerProps) {
  const [profileLoaded, setProfileLoaded] = useState(false)
  const [profileBase, setProfileBase] = useState('')
  const [profileDraft, setProfileDraft] = useState('')
  const [overview, setOverview] = useState<MemoryOverview | null>(null)
  const [proposals, setProposals] = useState<MemoryProposalRecord[]>([])
  const [batches, setBatches] = useState<MemoryImportBatchView[]>([])
  const [entries, setEntries] = useState<MemoryEntryView[]>([])
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [entriesLoading, setEntriesLoading] = useState(true)
  const [entriesError, setEntriesError] = useState<string | null>(null)
  const [refreshKey, setRefreshKey] = useState(0)
  const [entriesKey, setEntriesKey] = useState(0)
  const [trackedProjectRoot, setTrackedProjectRoot] = useState(projectRoot)
  const [pending, setPending] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [errorSource, setErrorSource] = useState<
    'profile' | 'entry' | 'review' | 'search' | null
  >(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [scopeFilter, setScopeFilter] = useState<'all' | MemoryScope>('all')
  const [categoryFilter, setCategoryFilter] = useState<'all' | MemoryCategory>(
    'all',
  )
  const [pinnedFilter, setPinnedFilter] = useState<
    'all' | 'pinned' | 'unpinned'
  >('all')
  const [queryInput, setQueryInput] = useState('')
  const [submittedQuery, setSubmittedQuery] = useState('')
  const [visibleEntries, setVisibleEntries] = useState(ENTRY_PAGE_SIZE)
  const [entryEditor, setEntryEditor] = useState<EntryEditorState | null>(null)
  const [entryDiscardConfirm, setEntryDiscardConfirm] = useState(false)
  const [deleteConfirmId, setDeleteConfirmId] = useState<string | null>(null)
  const [clearTarget, setClearTarget] = useState<MemoryClearScope | null>(null)
  const [clearReport, setClearReport] = useState<MemoryClearReport | null>(null)
  const [proposalEditor, setProposalEditor] =
    useState<ReviewEditorState | null>(null)
  const [proposalDiscardConfirm, setProposalDiscardConfirm] = useState(false)
  const [importSource, setImportSource] = useState<{
    token: string
    label: string
  } | null>(null)
  const [importOptions, setImportOptions] = useState<MemoryImportOptions>(() =>
    defaultImportOptions(projectRoot),
  )
  const [importPreview, setImportPreview] =
    useState<MemoryImportPreview | null>(null)
  const [visibleImportEntries, setVisibleImportEntries] = useState(
    IMPORT_ENTRY_PAGE_SIZE,
  )
  const [importResult, setImportResult] = useState<MemoryImportResult | null>(
    null,
  )
  const [exportDestination, setExportDestination] = useState<{
    token: string
    label: string
  } | null>(null)
  const [exportResult, setExportResult] = useState<MemoryExportResult | null>(
    null,
  )
  const [undoBatchId, setUndoBatchId] = useState<string | null>(null)
  const [undoOutcome, setUndoOutcome] =
    useState<MemoryImportUndoOutcome | null>(null)

  const loadRequest = useRef(0)
  const entriesRequest = useRef(0)
  const managerRef = useRef<HTMLDivElement | null>(null)
  const managerAnchorRef = useRef<HTMLHeadingElement | null>(null)
  const errorSummaryRef = useRef<HTMLDivElement | null>(null)
  const lastManagerFocusRef = useRef<HTMLElement | null>(null)
  const clearConfirmRef = useRef<HTMLButtonElement | null>(null)
  const deleteConfirmRef = useRef<HTMLButtonElement | null>(null)
  const undoConfirmRef = useRef<HTMLButtonElement | null>(null)
  const profileTextareaRef = useRef<HTMLTextAreaElement | null>(null)
  const entryTitleRef = useRef<HTMLInputElement | null>(null)
  const proposalTitleRef = useRef<HTMLInputElement | null>(null)
  const importChooseButtonRef = useRef<HTMLButtonElement | null>(null)
  const importPreviewHeadingRef = useRef<HTMLHeadingElement | null>(null)
  const previewJustOpenedRef = useRef(false)
  const entryEditorReturnRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const proposalEditorReturnRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const deleteConfirmReturnRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const clearConfirmReturnRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const undoConfirmReturnRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const focusAfterActionRef = useRef<{
    element: HTMLElement | null
    projectRoot: string | null
  } | null>(null)
  const dirtyCallback = useRef(onDirtyChange)

  const managerHeadingId = useId()
  const errorSummaryId = useId()
  const profileId = useId()
  const profileCountId = useId()
  const profileErrorId = useId()
  const scopeFilterId = useId()
  const categoryFilterId = useId()
  const pinnedFilterId = useId()
  const searchId = useId()
  const searchCountId = useId()
  const entriesErrorId = useId()
  const entryScopeId = useId()
  const entryCategoryId = useId()
  const entryTitleId = useId()
  const entryContentId = useId()
  const entryTagsId = useId()
  const entryPinnedId = useId()
  const entryValidationId = useId()
  const reviewCategoryId = useId()
  const reviewTitleId = useId()
  const reviewContentId = useId()
  const reviewTagsId = useId()
  const reviewPinnedId = useId()
  const reviewValidationId = useId()
  const importMappingName = useId()
  const mappingCurrentId = useId()
  const mappingGlobalId = useId()
  const replaceProfileId = useId()
  const preservePinsId = useId()
  const importOptionsNoteId = useId()
  const redactedEditNoteBaseId = useId()

  // A project switch starts a fresh view and discards every transient token,
  // draft, preview and confirmation from the old project. Task 11's App guard
  // runs before this prop changes; this is the manager-side seam that ensures no
  // old-project memory, import token or form value survives.
  if (trackedProjectRoot !== projectRoot) {
    setTrackedProjectRoot(projectRoot)
    setLoading(true)
    setLoadError(null)
    setProfileLoaded(false)
    setProfileBase('')
    setProfileDraft('')
    setOverview(null)
    setProposals([])
    setBatches([])
    setEntries([])
    setEntriesLoading(true)
    setEntriesError(null)
    setError(null)
    setErrorSource(null)
    setNotice(null)
    setScopeFilter('all')
    setCategoryFilter('all')
    setPinnedFilter('all')
    setQueryInput('')
    setSubmittedQuery('')
    setVisibleEntries(ENTRY_PAGE_SIZE)
    setEntryEditor(null)
    setEntryDiscardConfirm(false)
    setDeleteConfirmId(null)
    setClearTarget(null)
    setClearReport(null)
    setProposalEditor(null)
    setProposalDiscardConfirm(false)
    setImportSource(null)
    setImportOptions(defaultImportOptions(projectRoot))
    setImportPreview(null)
    setVisibleImportEntries(IMPORT_ENTRY_PAGE_SIZE)
    setImportResult(null)
    setExportDestination(null)
    setExportResult(null)
    setUndoBatchId(null)
    setUndoOutcome(null)
  }

  const busy = pending !== null
  const profileLimit = overview?.profileLimitChars ?? PROFILE_MAX_CHARS_FALLBACK
  const profileChars = scalarCount(profileDraft)
  const profileDirty = profileLoaded && profileDraft !== profileBase
  const entryDirty =
    entryEditor !== null &&
    !entryFieldsEqual(entryEditor, entryEditor.initial)
  const proposalDirty =
    proposalEditor !== null &&
    !fieldsEqual(proposalEditor, proposalEditor.initial)
  const dirty = profileDirty || entryDirty || proposalDirty
  const entryEditorKey = entryEditor
    ? `${entryEditor.mode}:${entryEditor.id ?? 'new'}`
    : null
  const proposalEditorKey = proposalEditor ? proposalEditor.proposalId : null

  function focusAfterState(element: HTMLElement | null) {
    const disabled =
      element !== null &&
      'disabled' in element &&
      Boolean((element as HTMLElement & { disabled?: boolean }).disabled)
    if (element && element.isConnected && !disabled) {
      element.focus()
      return
    }
    managerAnchorRef.current?.focus()
  }

  const profileDirtyRef = useRef(profileDirty)

  useEffect(() => {
    profileDirtyRef.current = profileDirty
  }, [profileDirty])

  useEffect(() => {
    dirtyCallback.current = onDirtyChange
  })

  useEffect(() => {
    dirtyCallback.current?.(dirty)
  }, [dirty])

  useEffect(
    () => () => {
      dirtyCallback.current?.(false)
    },
    [],
  )

  // Focus targets from the previous project never apply to the new one.
  useEffect(() => {
    entryEditorReturnRef.current = null
    proposalEditorReturnRef.current = null
    deleteConfirmReturnRef.current = null
    clearConfirmReturnRef.current = null
    undoConfirmReturnRef.current = null
    focusAfterActionRef.current = null
    previewJustOpenedRef.current = false
  }, [projectRoot])

  useEffect(() => {
    let active = true
    const request = ++loadRequest.current
    void Promise.all([
      agentProfile(),
      memoryOverview(),
      memoryProposals(),
      memoryImportBatches(),
    ])
      .then(([profile, nextOverview, nextProposals, nextBatches]) => {
        if (!active || request !== loadRequest.current) return
        setProfileLoaded(true)
        setProfileBase(profile?.content ?? '')
        setProfileDraft((previous) =>
          profileDirtyRef.current ? previous : (profile?.content ?? ''),
        )
        setOverview(nextOverview)
        setProposals(nextProposals)
        setBatches(nextBatches)
        setLoadError(null)
        setLoading(false)
      })
      .catch((failure: unknown) => {
        if (!active || request !== loadRequest.current) return
        setLoadError(errorText(failure))
        setLoading(false)
      })
    return () => {
      active = false
    }
  }, [projectRoot, refreshKey])

  useEffect(() => {
    let active = true
    const request = ++entriesRequest.current
    // Without a project prop this manager must never ask for project memory,
    // even if the engine still reports a current project. The prop is the
    // App-owned binding; omitting it means "global scope only".
    const scopeArg =
      !projectRoot || scopeFilter === 'global'
        ? 'global'
        : scopeFilter === 'project'
          ? 'project'
          : null
    const query = submittedQuery.trim()
    const load = query
      ? memorySearch(query, scopeArg, null)
      : memoryEntries(scopeArg, null)
    void load
      .then((next) => {
        if (!active || request !== entriesRequest.current) return
        setEntries(next)
        setVisibleEntries(ENTRY_PAGE_SIZE)
        setEntriesLoading(false)
      })
      .catch((failure: unknown) => {
        if (!active || request !== entriesRequest.current) return
        // Never leave a previous scope/search result on screen as if it were
        // the answer to this failed request.
        setEntries([])
        setEntriesError(errorText(failure))
        setEntriesLoading(false)
      })
    return () => {
      active = false
    }
  }, [projectRoot, entriesKey, submittedQuery, scopeFilter])

  useEffect(() => {
    if (error && errorSource !== 'profile' && errorSource !== 'entry' && errorSource !== 'review') {
      errorSummaryRef.current?.focus()
    }
  }, [error, errorSource])

  useEffect(() => {
    if (clearTarget) {
      clearConfirmRef.current?.focus()
      return
    }
    const returnInfo = clearConfirmReturnRef.current
    if (!returnInfo) return
    clearConfirmReturnRef.current = null
    if (returnInfo.projectRoot !== projectRoot || error) return
    focusAfterState(returnInfo.element)
  }, [clearTarget, projectRoot, error])

  useEffect(() => {
    if (deleteConfirmId) {
      deleteConfirmRef.current?.focus()
      return
    }
    const returnInfo = deleteConfirmReturnRef.current
    if (!returnInfo) return
    deleteConfirmReturnRef.current = null
    if (returnInfo.projectRoot !== projectRoot || error) return
    focusAfterState(returnInfo.element)
  }, [deleteConfirmId, projectRoot, error])

  useEffect(() => {
    if (undoBatchId) {
      undoConfirmRef.current?.focus()
      return
    }
    const returnInfo = undoConfirmReturnRef.current
    if (!returnInfo) return
    undoConfirmReturnRef.current = null
    if (returnInfo.projectRoot !== projectRoot || error) return
    focusAfterState(returnInfo.element)
  }, [undoBatchId, projectRoot, error])

  useEffect(() => {
    if (pending !== null) return
    const request = focusAfterActionRef.current
    if (!request) return
    focusAfterActionRef.current = null
    if (request.projectRoot !== projectRoot) return
    const formError =
      errorSource === 'profile' ||
      errorSource === 'entry' ||
      errorSource === 'review'
    if (error && !formError) return
    focusAfterState(request.element)
  }, [pending, projectRoot, error, errorSource])

  useEffect(() => {
    if (entryEditorKey !== null) {
      entryTitleRef.current?.focus()
    }
  }, [entryEditorKey])

  useEffect(() => {
    if (entryEditorKey !== null) return
    const returnInfo = entryEditorReturnRef.current
    if (!returnInfo) return
    entryEditorReturnRef.current = null
    if (returnInfo.projectRoot !== projectRoot || error) return
    if (pending !== null) {
      focusAfterActionRef.current = returnInfo
      return
    }
    focusAfterState(returnInfo.element)
  }, [entryEditorKey, projectRoot, error, pending])

  useEffect(() => {
    if (proposalEditorKey !== null) {
      proposalTitleRef.current?.focus()
    }
  }, [proposalEditorKey])

  useEffect(() => {
    if (proposalEditorKey !== null) return
    const returnInfo = proposalEditorReturnRef.current
    if (!returnInfo) return
    proposalEditorReturnRef.current = null
    if (returnInfo.projectRoot !== projectRoot || error) return
    if (pending !== null) {
      focusAfterActionRef.current = returnInfo
      return
    }
    focusAfterState(returnInfo.element)
  }, [proposalEditorKey, projectRoot, error, pending])

  useEffect(() => {
    if (!importPreview || !previewJustOpenedRef.current) return
    previewJustOpenedRef.current = false
    importPreviewHeadingRef.current?.focus()
  }, [importPreview])

  useLayoutEffect(() => {
    const previous = lastManagerFocusRef.current
    const manager = managerRef.current
    if (!previous || !manager) return
    const active = document.activeElement
    const focusInManager = active instanceof Node && manager.contains(active)
    if (focusInManager) {
      if (!loading && previous.isConnected && manager.contains(previous)) {
        previous.focus()
      }
      return
    }
    const dialog = manager.closest('.skills-memory-dialog')
    if (
      active instanceof Node &&
      dialog !== null &&
      dialog.contains(active)
    ) {
      // Focus was deliberately moved to another dialog control (tab or close);
      // do not pull it back into the manager.
      return
    }
    if (loading) {
      managerAnchorRef.current?.focus()
      return
    }
    if (previous.isConnected && manager.contains(previous)) {
      previous.focus()
      return
    }
    managerAnchorRef.current?.focus()
  }, [loading, projectRoot])

  function clearActionState() {
    setError(null)
    setErrorSource(null)
    setNotice(null)
  }

  function beginEntriesRefresh() {
    setEntriesLoading(true)
    setEntriesError(null)
    setEntriesKey((previous) => previous + 1)
  }

  function reloadData() {
    setRefreshKey((previous) => previous + 1)
    beginEntriesRefresh()
  }

  const filteredEntries = useMemo(
    () =>
      entries.filter((entry) => {
        // The API is already scoped, but the UI enforces the same display
        // invariant so a foreign project row can never render if the engine
        // or a future caller returns one.
        const inScope =
          entry.scope === 'global' ||
          (projectRoot !== null && entry.projectRoot === projectRoot)
        return (
          inScope &&
          (categoryFilter === 'all' || entry.category === categoryFilter) &&
          (pinnedFilter === 'all' ||
            (pinnedFilter === 'pinned' ? entry.pinned : !entry.pinned))
        )
      }),
    [entries, projectRoot, categoryFilter, pinnedFilter],
  )
  const visibleEntryList = filteredEntries.slice(0, visibleEntries)
  const remainingEntries = filteredEntries.length - visibleEntryList.length
  const visibleImportEntryList =
    importPreview?.entries.slice(0, visibleImportEntries) ?? []
  const remainingImportEntries =
    (importPreview?.entries.length ?? 0) - visibleImportEntryList.length

  const profileError = errorSource === 'profile'
  const profileOverLimit = profileChars > profileLimit
  const profileLocalMessage = profileOverLimit
    ? `Profile is ${profileChars} characters; the limit is ${profileLimit}.`
    : profileDraft.length === 0 && profileBase.length > 0
      ? 'Saving an empty profile is disabled. Use Clear profile to remove the saved profile.'
      : null
  const profileDescription = [
    profileCountId,
    profileLocalMessage ? profileErrorId : null,
    profileError ? errorSummaryId : null,
  ]
    .filter((value): value is string => value !== null)
    .join(' ')

  const entryValidation = entryEditor
    ? validateDraft(entryEditor)
    : { message: '', titleInvalid: false, contentInvalid: false, tagsInvalid: false }
  const entryScopeInvalid =
    entryEditor !== null && entryEditor.scope === 'project' && !projectRoot
  const entryValidationVisible =
    entryEditor !== null &&
    (entryValidation.message.length > 0 || entryScopeInvalid) &&
    (entryDirty ||
      entryEditor.title.length > 0 ||
      entryEditor.content.length > 0 ||
      entryEditor.tagsText.length > 0 ||
      entryEditor.mode === 'edit')
  const entryValidationMessage = entryScopeInvalid
    ? 'Project memory requires an open project. Choose Global or open a project.'
    : entryValidation.message
  const entryDescription = [
    entryValidationVisible && entryValidationMessage ? entryValidationId : null,
    errorSource === 'entry' ? errorSummaryId : null,
  ]
    .filter((value): value is string => value !== null)
    .join(' ')

  const proposalValidation = proposalEditor
    ? validateDraft(proposalEditor)
    : { message: '', titleInvalid: false, contentInvalid: false, tagsInvalid: false }
  const proposalValidationVisible =
    proposalEditor !== null && (proposalDirty || proposalValidation.message.length > 0)
  const proposalDescription = [
    proposalValidationVisible && proposalValidation.message
      ? reviewValidationId
      : null,
    errorSource === 'review' ? errorSummaryId : null,
  ]
    .filter((value): value is string => value !== null)
    .join(' ')

  // The project prop is the App-owned binding. Without it this manager must
  // not display project counts, even if the engine still reports a current
  // project.
  const projectOverview = projectRoot ? (overview?.project ?? null) : null
  const pendingCount = overview
    ? projectRoot
      ? overview.pending
      : overview.global.pending
    : 0
  const visibleProposals = proposals.filter(
    (proposal) =>
      proposal.scope === 'global' ||
      (projectRoot !== null && proposal.projectRoot === projectRoot),
  )
  // Invariant: Task 11 must pass the same canonical projectRoot that the
  // engine binds its current project to. If the prop is absent while the
  // engine still reports a project, this manager defensively drops project
  // entries, proposals, counts and project-targeted import batches. The DTO
  // carries no target project root, so a batch whose target mapping targets a
  // project is withheld until that project is passed in.
  const visibleBatches = projectRoot
    ? batches
    : batches.filter((batch) => !batchTargetsProject(batch.targetMapping))

  const selectedProposal = proposalEditor
    ? (visibleProposals.find(
        (proposal) => proposal.id === proposalEditor.proposalId,
      ) ?? null)
    : null
  const selectedProposalTarget =
    selectedProposal?.targetId !== null && selectedProposal?.targetId !== undefined
      ? (entries.find((entry) => entry.id === selectedProposal.targetId) ?? null)
      : null
  const selectedProposalStale =
    selectedProposal?.baseHash !== null &&
    selectedProposal?.baseHash !== undefined &&
    selectedProposalTarget !== null &&
    selectedProposalTarget.contentHash !== selectedProposal.baseHash

  const mappingCurrentDisabled =
    busy || !projectRoot || importPreview !== null
  const mappingGlobalDisabled = busy || importPreview !== null
  const replaceProfileDisabled = busy || importPreview !== null
  const preservePinsDisabled = busy || importPreview !== null
  const importMappingValid =
    importOptions.projectMapping !== 'currentProject' || Boolean(projectRoot)

  function openClearConfirm(
    scope: MemoryClearScope,
    trigger: HTMLElement | null,
  ) {
    if (busy) return
    clearActionState()
    deleteConfirmReturnRef.current = null
    undoConfirmReturnRef.current = null
    setDeleteConfirmId(null)
    setUndoBatchId(null)
    clearConfirmReturnRef.current = { element: trigger, projectRoot }
    focusAfterActionRef.current = null
    setClearTarget((previous) => (previous === scope ? null : scope))
  }

  async function saveProfile(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy || !profileDirty || profileChars === 0 || profileOverLimit) return
    setPending('profile-save')
    clearActionState()
    focusAfterActionRef.current = {
      element: profileTextareaRef.current,
      projectRoot,
    }
    try {
      const saved = await setAgentProfile(profileDraft)
      setProfileBase(saved?.content ?? '')
      setProfileDraft(saved?.content ?? '')
      setNotice('Profile saved.')
      reloadData()
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource('profile')
    } finally {
      setPending(null)
    }
  }

  async function clearMemory(scope: MemoryClearScope) {
    if (busy) return
    setPending(
      scope === 'profile'
        ? 'clear-profile'
        : scope === 'global'
          ? 'clear-global'
          : 'clear-project',
    )
    clearActionState()
    clearConfirmReturnRef.current = null
    focusAfterActionRef.current = {
      element: scope === 'profile' ? profileTextareaRef.current : null,
      projectRoot,
    }
    try {
      const report = await memoryClear(scope)
      setClearTarget(null)
      setClearReport(report)
      if (scope === 'profile') {
        setProfileBase('')
        setProfileDraft('')
      }
      const changes: string[] = []
      if (report.profileCleared) changes.push('profile cleared')
      if (report.entries > 0) changes.push(`${report.entries} entries removed`)
      if (report.proposals > 0) {
        changes.push(`${report.proposals} pending proposals removed`)
      }
      if (report.importBatchItems > 0) {
        changes.push(`${report.importBatchItems} import items removed`)
      }
      if (report.importBatches > 0) {
        changes.push(`${report.importBatches} import batches removed`)
      }
      setNotice(
        `Cleared ${clearScopeLabel(scope)}${changes.length > 0 ? `: ${changes.join(', ')}` : ''}.`,
      )
      reloadData()
    } catch (failure) {
      setClearTarget(null)
      setError(errorText(failure))
      setErrorSource(null)
      reloadData()
    } finally {
      setPending(null)
    }
  }

  function openCreateEntry(trigger: HTMLElement | null) {
    if (busy || entryEditor) return
    clearActionState()
    deleteConfirmReturnRef.current = null
    setDeleteConfirmId(null)
    focusAfterActionRef.current = null
    entryEditorReturnRef.current = { element: trigger, projectRoot }
    setEntryEditor(emptyEntryEditor(projectRoot))
    setEntryDiscardConfirm(false)
  }

  function openEditEntry(
    entry: MemoryEntryView,
    trigger: HTMLElement | null,
  ) {
    if (busy || entryEditor || entry.redacted) return
    clearActionState()
    deleteConfirmReturnRef.current = null
    setDeleteConfirmId(null)
    focusAfterActionRef.current = null
    entryEditorReturnRef.current = { element: trigger, projectRoot }
    setEntryEditor(entryEditorFrom(entry))
    setEntryDiscardConfirm(false)
  }

  function closeEntryEditor() {
    setEntryEditor(null)
    setEntryDiscardConfirm(false)
    if (errorSource === 'entry') {
      setError(null)
      setErrorSource(null)
    }
  }

  function cancelEntryEditor() {
    if (!entryEditor) return
    if (entryDirty) {
      setEntryDiscardConfirm(true)
      return
    }
    closeEntryEditor()
  }

  async function saveEntry(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!entryEditor || busy) return
    if (entryValidation.message.length > 0 || entryScopeInvalid) return
    setPending('entry-save')
    clearActionState()
    focusAfterActionRef.current = null
    const tags = parseTags(entryEditor.tagsText)
    try {
      if (entryEditor.mode === 'create') {
        await memoryCreate({
          scope: entryEditor.scope,
          category: entryEditor.category,
          title: entryEditor.title,
          content: entryEditor.content,
          tags,
          pinned: entryEditor.pinned,
        })
        setNotice('Memory entry added.')
      } else if (entryEditor.id) {
        await memoryUpdate({
          id: entryEditor.id,
          expectedContentHash: entryEditor.expectedContentHash,
          category: entryEditor.category,
          title: entryEditor.title,
          content: entryEditor.content,
          tags,
          pinned: entryEditor.pinned,
        })
        setNotice('Memory entry updated.')
      }
      setEntryEditor(null)
      setEntryDiscardConfirm(false)
      reloadData()
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource('entry')
      focusAfterActionRef.current = {
        element: entryTitleRef.current,
        projectRoot,
      }
      reloadData()
    } finally {
      setPending(null)
    }
  }

  async function togglePin(
    entry: MemoryEntryView,
    trigger: HTMLElement | null,
  ) {
    if (busy || entryEditor) return
    setPending('entry-pin')
    clearActionState()
    focusAfterActionRef.current = { element: trigger, projectRoot }
    try {
      const updated = await memorySetPinned(entry.id, !entry.pinned)
      setNotice(
        updated.pinned
          ? 'Memory entry pinned. Pinned entries are always included in the agent snapshot.'
          : 'Memory entry unpinned. It stays in the archive but is no longer always included.',
      )
      reloadData()
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource(null)
    } finally {
      setPending(null)
    }
  }

  function openDeleteConfirm(
    entry: MemoryEntryView,
    trigger: HTMLElement | null,
  ) {
    if (busy || entryEditor) return
    clearActionState()
    clearConfirmReturnRef.current = null
    undoConfirmReturnRef.current = null
    setClearTarget(null)
    setUndoBatchId(null)
    deleteConfirmReturnRef.current = { element: trigger, projectRoot }
    focusAfterActionRef.current = null
    setDeleteConfirmId(entry.id)
  }

  async function confirmDeleteEntry(entry: MemoryEntryView) {
    if (busy) return
    setPending('entry-delete')
    clearActionState()
    deleteConfirmReturnRef.current = null
    focusAfterActionRef.current = { element: null, projectRoot }
    try {
      const report = await memoryDelete(entry.id)
      setDeleteConfirmId(null)
      setNotice(
        `Deleted memory entry${report.proposalsRemoved > 0 ? ` and ${report.proposalsRemoved} pending proposal(s) targeting it` : ''}.`,
      )
      reloadData()
    } catch (failure) {
      setDeleteConfirmId(null)
      setError(errorText(failure))
      setErrorSource(null)
      reloadData()
    } finally {
      setPending(null)
    }
  }

  function openProposalEditor(
    proposal: MemoryProposalRecord,
    trigger: HTMLElement | null,
  ) {
    if (busy || proposalEditor || proposal.action === 'remove') return
    clearActionState()
    focusAfterActionRef.current = null
    proposalEditorReturnRef.current = { element: trigger, projectRoot }
    const target = proposal.targetId
      ? (entries.find((entry) => entry.id === proposal.targetId) ?? null)
      : null
    // A display-redacted search result must never seed an approved edit: doing
    // so could persist the redacted copy over the stored entry. Only an
    // unredacted browse copy is safe to use as a fallback for partial proposal
    // fields; otherwise the user must enter the missing fields explicitly.
    const prefillTarget = target && !target.redacted ? target : null
    const fields: ReviewFormFields = {
      category: proposal.category ?? prefillTarget?.category ?? 'fact',
      title: proposal.title ?? prefillTarget?.title ?? '',
      content: proposal.content ?? prefillTarget?.content ?? '',
      tagsText: proposal.tags.join(', '),
      pinned: proposal.pinned ?? prefillTarget?.pinned ?? false,
    }
    setProposalEditor({ proposalId: proposal.id, ...fields, initial: fields })
    setProposalDiscardConfirm(false)
  }

  function closeProposalEditor() {
    setProposalEditor(null)
    setProposalDiscardConfirm(false)
    if (errorSource === 'review') {
      setError(null)
      setErrorSource(null)
    }
  }

  function cancelProposalEditor() {
    if (!proposalEditor) return
    if (proposalDirty) {
      setProposalDiscardConfirm(true)
      return
    }
    closeProposalEditor()
  }

  async function reviewProposal(
    proposal: MemoryProposalRecord,
    decisionAction: 'approve' | 'reject',
    edits: ReviewFormFields | null,
    trigger: HTMLElement | null = null,
  ) {
    if (busy) return
    if (decisionAction === 'approve' && edits && proposal.action !== 'remove') {
      const validation = validateDraft(edits)
      if (validation.message.length > 0) return
    }
    setPending(
      decisionAction === 'approve' ? 'review-approve' : 'review-reject',
    )
    clearActionState()
    focusAfterActionRef.current = edits
      ? null
      : { element: trigger, projectRoot }
    const decision: MemoryReviewDecision = {
      proposalId: proposal.id,
      action: decisionAction,
    }
    if (decisionAction === 'approve' && edits && proposal.action !== 'remove') {
      decision.category = edits.category
      decision.title = edits.title
      decision.content = edits.content
      decision.tags = parseTags(edits.tagsText)
      decision.pinned = edits.pinned
    }
    try {
      const outcome = await memoryReview(decision)
      if (proposalEditor?.proposalId === proposal.id) {
        setProposalEditor(null)
        setProposalDiscardConfirm(false)
      }
      if (decisionAction === 'reject') {
        setNotice('Memory proposal rejected and removed.')
      } else if (outcome.proposalAction === 'add') {
        setNotice(
          `Approved memory addition${outcome.entryId ? ` as entry ${outcome.entryId}` : ''}.`,
        )
      } else if (outcome.proposalAction === 'update') {
        setNotice(
          `Approved memory update${outcome.entryId ? ` for entry ${outcome.entryId}` : ''}.`,
        )
      } else {
        setNotice(
          `Approved memory removal${outcome.entryId ? ` of entry ${outcome.entryId}` : ''}.`,
        )
      }
      reloadData()
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource(edits ? 'review' : null)
      if (edits) {
        focusAfterActionRef.current = {
          element: proposalTitleRef.current,
          projectRoot,
        }
      }
      reloadData()
    } finally {
      setPending(null)
    }
  }

  async function chooseImportSource(trigger: HTMLElement | null) {
    if (busy) return
    setPending('import-pick')
    clearActionState()
    focusAfterActionRef.current = { element: trigger, projectRoot }
    try {
      const picked = await pickMemoryImportSource()
      if (!picked) return
      if (picked.purpose !== 'memory_import') {
        setError('The selected token is not a memory import selection. Choose the file again.')
        setErrorSource(null)
        return
      }
      setImportPreview(null)
      setImportResult(null)
      setImportSource({ token: picked.token, label: picked.label })
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource(null)
    } finally {
      setPending(null)
    }
  }

  async function previewImport() {
    if (!importSource || busy) return
    if (!importMappingValid) {
      setError('Project memory requires an open project. Map project entries to global memory or open a project.')
      setErrorSource(null)
      return
    }
    setPending('import-preview')
    clearActionState()
    focusAfterActionRef.current = null
    try {
      const preview = await memoryImportPreview(importSource.token, importOptions)
      setImportSource(null)
      setVisibleImportEntries(IMPORT_ENTRY_PAGE_SIZE)
      previewJustOpenedRef.current = true
      setImportPreview(preview)
      setImportResult(null)
      setNotice(
        preview.canImport
          ? 'Import preview ready.'
          : 'Import preview has blocking reasons; import is disabled.',
      )
    } catch (failure) {
      setImportSource(null)
      setImportPreview(null)
      setImportResult(null)
      setError(errorText(failure))
      setErrorSource(null)
    } finally {
      setPending(null)
    }
  }

  function discardImportPreview() {
    setImportPreview(null)
    setImportSource(null)
    setImportResult(null)
    previewJustOpenedRef.current = false
    setNotice('Import preview discarded. Choosing a file again creates a fresh preview.')
    importChooseButtonRef.current?.focus()
  }

  async function confirmImport() {
    if (!importPreview || busy || !importPreview.canImport) return
    setPending('import')
    clearActionState()
    focusAfterActionRef.current = { element: null, projectRoot }
    try {
      const result = await memoryImport(
        importPreview.reviewToken,
        importPreview.sourceDigest,
        importPreview.options,
      )
      setImportPreview(null)
      setImportResult(result)
      setNotice(
        `Imported ${result.importedEntries} memory entries; ${result.skippedDuplicates} duplicates skipped.`,
      )
      reloadData()
    } catch (failure) {
      // The engine consumes the review token on every attempt, so a failed
      // import discards the preview and requires a fresh source/preview.
      setImportPreview(null)
      setImportSource(null)
      setImportResult(null)
      setError(errorText(failure))
      setErrorSource(null)
      reloadData()
    } finally {
      setPending(null)
    }
  }

  async function chooseExportDestination(trigger: HTMLElement | null) {
    if (busy) return
    setPending('export-pick')
    clearActionState()
    focusAfterActionRef.current = { element: trigger, projectRoot }
    try {
      const picked = await pickMemoryExportDestination()
      if (!picked) return
      if (picked.purpose !== 'memory_export') {
        setError('The selected token is not a memory export destination. Choose a destination again.')
        setErrorSource(null)
        return
      }
      setExportDestination({ token: picked.token, label: picked.label })
      setExportResult(null)
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource(null)
    } finally {
      setPending(null)
    }
  }

  async function confirmExport() {
    if (!exportDestination || busy) return
    setPending('export')
    clearActionState()
    focusAfterActionRef.current = { element: null, projectRoot }
    try {
      const result = await memoryExport(exportDestination.token)
      setExportDestination(null)
      setExportResult(result)
      setNotice(
        `Exported ${result.entries} memory entries${result.profileIncluded ? ' and the profile' : ''}.`,
      )
    } catch (failure) {
      setExportDestination(null)
      setError(errorText(failure))
      setErrorSource(null)
    } finally {
      setPending(null)
    }
  }

  function openUndoConfirm(batchId: string, trigger: HTMLElement | null) {
    if (busy) return
    clearActionState()
    clearConfirmReturnRef.current = null
    deleteConfirmReturnRef.current = null
    setClearTarget(null)
    setDeleteConfirmId(null)
    undoConfirmReturnRef.current = { element: trigger, projectRoot }
    focusAfterActionRef.current = null
    setUndoBatchId((previous) => (previous === batchId ? null : batchId))
  }

  async function undoImport(batchId: string) {
    if (busy) return
    setPending('batch-undo')
    clearActionState()
    undoConfirmReturnRef.current = null
    focusAfterActionRef.current = { element: null, projectRoot }
    try {
      const outcome = await memoryImportUndo(batchId)
      setUndoBatchId(null)
      setUndoOutcome(outcome)
      setNotice(
        `Undid import: ${outcome.entriesRemoved} entries removed, ${outcome.conflicts.length} conflict(s).`,
      )
      reloadData()
    } catch (failure) {
      setUndoBatchId(null)
      setError(errorText(failure))
      setErrorSource(null)
      reloadData()
    } finally {
      setPending(null)
    }
  }

  function clearSearch() {
    setQueryInput('')
    setSubmittedQuery('')
    if (errorSource === 'search') {
      setError(null)
      setErrorSource(null)
    }
    beginEntriesRefresh()
  }

  function submitSearch(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()
    if (busy) return
    const trimmed = queryInput.trim()
    const queryChars = scalarCount(trimmed)
    if (queryChars > MEMORY_SEARCH_QUERY_MAX_CHARS) {
      setError(
        `Search query is ${queryChars} characters; the limit is ${MEMORY_SEARCH_QUERY_MAX_CHARS}.`,
      )
      setErrorSource('search')
      return
    }
    setError(null)
    setErrorSource(null)
    setNotice(null)
    setSubmittedQuery(trimmed)
    beginEntriesRefresh()
  }

  function setMapping(mapping: MemoryImportOptions['projectMapping']) {
    if (importPreview) return
    setImportOptions((previous) => ({ ...previous, projectMapping: mapping }))
  }


  return (
    <div
      ref={managerRef}
      className="skills-manager memory-manager"
      role="region"
      aria-labelledby={managerHeadingId}
      aria-describedby={error ? errorSummaryId : undefined}
      aria-busy={busy}
      onFocus={(event) => {
        if (event.target instanceof HTMLElement) {
          lastManagerFocusRef.current = event.target
        }
      }}
    >
      <h2
        ref={managerAnchorRef}
        id={managerHeadingId}
        className="skills-manager-heading"
        tabIndex={-1}
      >
        Memory manager
      </h2>
      {loading ? (
        <p className="ai-muted">Loading memory…</p>
      ) : loadError || !overview ? (
        <>
          <div className="skills-error-summary" role="alert">
            {loadError ?? 'The memory overview could not be loaded.'}
          </div>
          <button
            type="button"
            className="ai-small-button"
            onClick={() => {
              setLoading(true)
              setLoadError(null)
              setRefreshKey((previous) => previous + 1)
              beginEntriesRefresh()
            }}
          >
            Retry
          </button>
        </>
      ) : (
        <>
          {error ? (
            <div
              ref={errorSummaryRef}
              id={errorSummaryId}
              className="skills-error-summary"
              role="alert"
              tabIndex={-1}
            >
              <strong>Action failed:</strong> {error}
            </div>
          ) : null}
          <p
            className="ai-success skills-announcer"
            role="status"
            aria-live="polite"
          >
            {pending ? (PENDING_LABELS[pending] ?? 'Working…') : notice ?? ''}
          </p>

          <MemoryWarnings projectRoot={projectRoot} />

          <section className="skills-section" aria-label="Memory budgets and limits">
            <div className="ai-section-head">
              <h3>Budgets and limits</h3>
            </div>
            <dl className="skills-meta">
              <div>
                <dt>Profile characters</dt>
                <dd>
                  {overview.profileChars} / {overview.profileLimitChars}
                </dd>
              </div>
              <div>
                <dt>Pending proposals</dt>
                <dd>
                  {pendingCount} / {overview.pendingLimit}
                </dd>
              </div>
              <OverviewRow label="Global" scope={overview.global} />
              {projectOverview ? (
                <OverviewRow label="This project" scope={projectOverview} />
              ) : (
                <div>
                  <dt>This project</dt>
                  <dd>No project is open; only global memory is shown.</dd>
                </div>
              )}
            </dl>
            <p className="ai-muted">
              Entry limits: title 1–{MEMORY_TITLE_MAX_CHARS} characters, content 1–
              {MEMORY_CONTENT_MAX_CHARS} characters, at most {MEMORY_TAGS_MAX}{' '}
              tags of at most {MEMORY_TAG_MAX_CHARS} characters. All character
              counts are Unicode scalar values, not UTF-16 units or bytes. Search
              queries are limited to {MEMORY_SEARCH_QUERY_MAX_CHARS} characters and
              return at most {MEMORY_SEARCH_LIMIT_MAX} entries.
            </p>
          </section>

          <form
            className="skills-section"
            aria-label="Global profile"
            onSubmit={(event) => void saveProfile(event)}
          >
            <div className="ai-section-head">
              <h3>Global profile</h3>
            </div>
            <p className="ai-muted">
              One user-authored profile is included in every agent turn as
              untrusted context, not instructions. The agent cannot edit it. Only
              you or an explicitly previewed import can replace it.
            </p>
            <label className="ai-field" htmlFor={profileId}>
              <span>Global profile</span>
              <textarea
                ref={profileTextareaRef}
                id={profileId}
                className="skills-editor-textarea memory-profile-textarea"
                value={profileDraft}
                disabled={!profileLoaded || busy}
                spellCheck={false}
                autoComplete="off"
                aria-invalid={
                  profileOverLimit || profileError || undefined
                }
                aria-describedby={profileDescription}
                onChange={(event) => {
                  // Keep any current engine-error association while the draft
                  // is edited; a new action clears it with clearActionState.
                  setProfileDraft(event.target.value)
                }}
              />
            </label>
            <p id={profileCountId} className="ai-muted">
              {profileChars} / {profileLimit} Unicode characters
              {profileDirty ? ' · Unsaved changes' : ''}
            </p>
            {profileLocalMessage ? (
              <p id={profileErrorId} className="ai-error">
                {profileLocalMessage}
              </p>
            ) : null}
            {profileError ? (
              <p className="ai-muted">
                The engine rejected the save; the saved profile is unchanged.
                Fix the draft and save again.
              </p>
            ) : null}
            <div className="ai-row">
              <button
                type="submit"
                className="ai-primary-button"
                disabled={
                  busy ||
                  !profileLoaded ||
                  !profileDirty ||
                  profileChars === 0 ||
                  profileOverLimit
                }
              >
                Save profile
              </button>
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || !profileDirty}
                onClick={() => {
                  clearActionState()
                  setProfileDraft(profileBase)
                  profileTextareaRef.current?.focus()
                }}
              >
                Revert profile changes
              </button>
              <button
                type="button"
                className="ai-small-button is-danger"
                disabled={busy || overview.profileChars === 0}
                onClick={(event) =>
                  openClearConfirm('profile', event.currentTarget)
                }
              >
                Clear profile…
              </button>
            </div>
            {clearTarget === 'profile' ? (
              <div
                className="skills-confirm"
                role="group"
                aria-label="Confirm clear profile"
              >
                <p>
                  Clear the global profile? This removes the saved profile (
                  {overview.profileChars} characters) and any prior-profile
                  import-batch restore copies.
                  {profileDirty
                    ? ' Your unsaved profile draft will also be discarded.'
                    : ''}{' '}
                  Memory entries, sessions and other projects are not touched.
                  This cannot be undone.
                </p>
                <div className="ai-row">
                  <button
                    ref={clearConfirmRef}
                    type="button"
                    className="ai-small-button is-danger"
                    disabled={busy}
                    onClick={() => void clearMemory('profile')}
                  >
                    Confirm clear profile
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() => setClearTarget(null)}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            ) : null}
          </form>

          <section className="skills-section" aria-label="Memory entries">
            <div className="ai-section-head">
              <h3>Memory entries</h3>
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || entryEditor !== null}
                onClick={(event) => openCreateEntry(event.currentTarget)}
              >
                <Plus size={13} aria-hidden="true" /> Add memory entry
              </button>
            </div>
            <p className="ai-muted">
              This list shows global memory and this project’s memory only.
              Project entries are always bound to the current project; moving or
              renaming the project loses the old binding. The agent can read
              global and current-project memory, never another project’s memory.
            </p>

            <form
              className="memory-search"
              aria-label="Memory search form"
              onSubmit={submitSearch}
            >
              <label className="ai-field" htmlFor={searchId}>
                <span>Search memory</span>
                <input
                  id={searchId}
                  type="search"
                  value={queryInput}
                  disabled={busy}
                  aria-invalid={
                    (entriesError !== null && submittedQuery.length > 0) ||
                    (errorSource === 'search' ? true : undefined)
                  }
                  aria-describedby={[
                    searchCountId,
                    entriesError ? entriesErrorId : null,
                    errorSource === 'search' ? errorSummaryId : null,
                  ]
                    .filter((value): value is string => value !== null)
                    .join(' ')}
                  onChange={(event) => setQueryInput(event.target.value)}
                />
              </label>
              <p id={searchCountId} className="ai-muted">
                {scalarCount(queryInput.trim())} /{' '}
                {MEMORY_SEARCH_QUERY_MAX_CHARS} Unicode characters
              </p>
              <div className="ai-row">
                <button
                  type="submit"
                  className="ai-primary-button"
                  disabled={busy}
                >
                  Search
                </button>
                {queryInput.length > 0 || submittedQuery.length > 0 ? (
                  <button
                    type="button"
                    className="ai-small-button"
                    disabled={busy}
                    onClick={clearSearch}
                  >
                    Clear search
                  </button>
                ) : null}
              </div>
              <p className="ai-muted">
                Search is lexical, bounded and display-redacted. Browsing or
                searching here never updates last-used; only an agent memory
                search or a turn-injection snapshot updates it.
              </p>
            </form>

            <div className="memory-filters">
              <label className="ai-field" htmlFor={scopeFilterId}>
                <span>Filter by scope</span>
                <select
                  id={scopeFilterId}
                  value={scopeFilter}
                  disabled={busy}
                  onChange={(event) => {
                    setEntriesLoading(true)
                    setEntriesError(null)
                    setScopeFilter(event.target.value as 'all' | MemoryScope)
                  }}
                >
                  <option value="all">
                    {projectRoot
                      ? 'All scopes (global + this project)'
                      : 'All scopes (global)'}
                  </option>
                  <option value="global">Global</option>
                  <option value="project" disabled={!projectRoot}>
                    This project{projectRoot ? '' : ' (no project open)'}
                  </option>
                </select>
              </label>
              <label className="ai-field" htmlFor={categoryFilterId}>
                <span>Filter by category</span>
                <select
                  id={categoryFilterId}
                  value={categoryFilter}
                  disabled={busy}
                  onChange={(event) =>
                    setCategoryFilter(
                      event.target.value as 'all' | MemoryCategory,
                    )
                  }
                >
                  <option value="all">All categories</option>
                  <option value="preference">Preference</option>
                  <option value="fact">Fact</option>
                  <option value="lesson">Lesson</option>
                  <option value="decision">Decision</option>
                </select>
              </label>
              <label className="ai-field" htmlFor={pinnedFilterId}>
                <span>Filter by pinned</span>
                <select
                  id={pinnedFilterId}
                  value={pinnedFilter}
                  disabled={busy}
                  onChange={(event) =>
                    setPinnedFilter(
                      event.target.value as 'all' | 'pinned' | 'unpinned',
                    )
                  }
                >
                  <option value="all">Pinned and unpinned</option>
                  <option value="pinned">Pinned only</option>
                  <option value="unpinned">Unpinned only</option>
                </select>
              </label>
            </div>

            {entriesError ? (
              <div
                id={entriesErrorId}
                className="skills-error-summary"
                role="alert"
                tabIndex={-1}
              >
                {submittedQuery
                  ? 'Memory search failed: '
                  : 'Memory entries could not be loaded: '}
                {entriesError}
              </div>
            ) : null}
            {entriesError ? (
              <div className="ai-row">
                <button
                  type="button"
                  className="ai-small-button"
                  disabled={busy}
                  onClick={beginEntriesRefresh}
                >
                  {submittedQuery ? 'Retry search' : 'Retry entries'}
                </button>
              </div>
            ) : null}

            {entryEditor ? (
              <form
                className="skills-panel skills-editor"
                aria-label={
                  entryEditor.mode === 'create'
                    ? 'New memory entry'
                    : 'Edit memory entry'
                }
                onSubmit={(event) => void saveEntry(event)}
              >
                <div className="ai-section-head">
                  <h4>
                    {entryEditor.mode === 'create'
                      ? 'New memory entry'
                      : `Edit memory entry — ${entryEditor.title}`}
                  </h4>
                </div>
                <p className="ai-muted">
                  User-created entries become active immediately after this
                  save and are scanned first. Agent-proposed entries go through
                  the review queue instead. Saving never overwrites another
                  entry; use Edit on the entry you want to change.
                </p>
                {entryEditor.mode === 'edit' ? (
                  <p className="ai-muted">
                    Scope: {scopeLabel(entryEditor.scope)} (scope cannot be changed
                    for an existing entry). The update carries the loaded content
                    hash so an entry changed elsewhere is refused rather than
                    overwritten.
                  </p>
                ) : null}
                <div className="ai-field-grid">
                  <label className="ai-field" htmlFor={entryScopeId}>
                    <span>Entry scope</span>
                    <select
                      id={entryScopeId}
                      value={entryEditor.scope}
                      disabled={busy || entryEditor.mode === 'edit'}
                      onChange={(event) =>
                        setEntryEditor((previous) =>
                          previous
                            ? {
                                ...previous,
                                scope: event.target.value as MemoryScope,
                              }
                            : previous,
                        )
                      }
                    >
                      <option value="global">Global</option>
                      <option value="project" disabled={!projectRoot}>
                        This project{projectRoot ? '' : ' (no project open)'}
                      </option>
                    </select>
                  </label>
                  <label className="ai-field" htmlFor={entryCategoryId}>
                    <span>Entry category</span>
                    <select
                      id={entryCategoryId}
                      value={entryEditor.category}
                      disabled={busy}
                      onChange={(event) =>
                        setEntryEditor((previous) =>
                          previous
                            ? {
                                ...previous,
                                category: event.target.value as MemoryCategory,
                              }
                            : previous,
                        )
                      }
                    >
                      <option value="preference">Preference</option>
                      <option value="fact">Fact</option>
                      <option value="lesson">Lesson</option>
                      <option value="decision">Decision</option>
                    </select>
                  </label>
                </div>
                <label className="ai-field" htmlFor={entryTitleId}>
                  <span>Entry title</span>
                  <input
                    ref={entryTitleRef}
                    id={entryTitleId}
                    type="text"
                    value={entryEditor.title}
                    disabled={busy}
                    aria-invalid={
                      (entryValidationVisible && entryValidation.titleInvalid) ||
                      entryScopeInvalid ||
                      errorSource === 'entry' ||
                      undefined
                    }
                    aria-describedby={entryDescription || undefined}
                    onChange={(event) =>
                      setEntryEditor((previous) =>
                        previous
                          ? { ...previous, title: event.target.value }
                          : previous,
                      )
                    }
                  />
                </label>
                <p className="ai-muted">
                  Title: {scalarCount(entryEditor.title)} /{' '}
                  {MEMORY_TITLE_MAX_CHARS} Unicode characters
                </p>
                <label className="ai-field" htmlFor={entryContentId}>
                  <span>Entry content</span>
                  <textarea
                    id={entryContentId}
                    value={entryEditor.content}
                    disabled={busy}
                    aria-invalid={
                      (entryValidationVisible &&
                        entryValidation.contentInvalid) ||
                      errorSource === 'entry' ||
                      undefined
                    }
                    aria-describedby={entryDescription || undefined}
                    onChange={(event) =>
                      setEntryEditor((previous) =>
                        previous
                          ? { ...previous, content: event.target.value }
                          : previous,
                      )
                    }
                  />
                </label>
                <p className="ai-muted">
                  Content: {scalarCount(entryEditor.content)} /{' '}
                  {MEMORY_CONTENT_MAX_CHARS} Unicode characters
                </p>
                <label className="ai-field" htmlFor={entryTagsId}>
                  <span>Entry tags</span>
                  <input
                    id={entryTagsId}
                    type="text"
                    value={entryEditor.tagsText}
                    disabled={busy}
                    aria-invalid={
                      (entryValidationVisible && entryValidation.tagsInvalid) ||
                      errorSource === 'entry' ||
                      undefined
                    }
                    aria-describedby={entryDescription || undefined}
                    onChange={(event) =>
                      setEntryEditor((previous) =>
                        previous
                          ? { ...previous, tagsText: event.target.value }
                          : previous,
                      )
                    }
                  />
                </label>
                <p className="ai-muted">
                  Comma-separated tags: {parseTags(entryEditor.tagsText).length}{' '}
                  / {MEMORY_TAGS_MAX}; each tag at most{' '}
                  {MEMORY_TAG_MAX_CHARS} Unicode characters.
                </p>
                <label className="ai-check" htmlFor={entryPinnedId}>
                  <input
                    id={entryPinnedId}
                    type="checkbox"
                    checked={entryEditor.pinned}
                    disabled={busy}
                    onChange={(event) =>
                      setEntryEditor((previous) =>
                        previous
                          ? { ...previous, pinned: event.target.checked }
                          : previous,
                      )
                    }
                  />
                  <span>Pin this entry (always included in the agent snapshot)</span>
                </label>
                {entryValidationVisible && entryValidationMessage ? (
                  <p id={entryValidationId} className="ai-error">
                    {entryValidationMessage}
                  </p>
                ) : null}
                {entryDiscardConfirm ? (
                  <div
                    className="skills-confirm"
                    role="group"
                    aria-label="Discard unsaved memory entry changes"
                  >
                    <p>Discard unsaved memory entry changes?</p>
                    <div className="ai-row">
                      <button
                        type="button"
                        className="ai-small-button is-danger"
                        onClick={closeEntryEditor}
                      >
                        Discard changes
                      </button>
                      <button
                        type="button"
                        className="ai-small-button"
                        onClick={() => setEntryDiscardConfirm(false)}
                      >
                        Keep editing
                      </button>
                    </div>
                  </div>
                ) : null}
                <div className="ai-row">
                  <button
                    type="submit"
                    className="ai-primary-button"
                    disabled={
                      busy ||
                      entryValidation.message.length > 0 ||
                      entryScopeInvalid
                    }
                  >
                    Save memory entry
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    disabled={busy}
                    onClick={cancelEntryEditor}
                  >
                    Cancel
                  </button>
                </div>
              </form>
            ) : null}

            {submittedQuery && !entriesError ? (
              <p className="ai-muted">
                Search results for “{submittedQuery}” (display-redacted; last-used
                is not updated by this search).
              </p>
            ) : null}

            {entriesError ? null : entries.length === 0 && entriesLoading ? (
              <p className="ai-muted">Loading memory entries…</p>
            ) : !entriesLoading && filteredEntries.length === 0 ? (
              <p className="ai-muted skills-empty">
                {submittedQuery
                  ? 'No memory entries match this search.'
                  : 'No memory entries match this view yet. Add a memory entry to get started.'}
              </p>
            ) : (
              <>
                {entriesLoading ? (
                  <p className="ai-muted">Refreshing memory entries…</p>
                ) : (
                  <p className="ai-muted">
                    Showing {visibleEntryList.length} of{' '}
                    {filteredEntries.length} entries
                    {submittedQuery
                      ? `; search returns at most ${MEMORY_SEARCH_LIMIT_MAX}.`
                      : '.'}
                  </p>
                )}
                <div className="skills-candidates" aria-busy={entriesLoading}>
                  {visibleEntryList.map((entry) => {
                    const preview = previewText(entry.content)
                    const entryActionsDisabled = busy || entryEditor !== null
                    return (
                      <article
                        key={entry.id}
                        className="skills-candidate memory-entry"
                        aria-label={`${entry.title} (${scopeLabel(entry.scope)})`}
                      >
                        <div className="skills-candidate-head">
                          <h4>{entry.title}</h4>
                          <ul
                            className="skills-badges"
                            aria-label="Memory entry status"
                          >
                            <li className="skills-badge">
                              {entry.pinned
                                ? 'Pinned — always included'
                                : 'Unpinned — archive only'}
                            </li>
                            <li className="skills-badge">
                              {categoryLabel(entry.category)}
                            </li>
                            <li className="skills-badge">
                              {scopeLabel(entry.scope)}
                            </li>
                            {entry.redacted ? (
                              <li className="skills-badge">Display-redacted</li>
                            ) : null}
                          </ul>
                        </div>
                        <p className="memory-content-preview">{preview.text}</p>
                        {preview.truncated ? (
                          <p className="ai-muted">
                            {entry.redacted
                              ? `Content preview truncated at ${scalarCount(entry.content)} characters. Clear the search and browse the unredacted list to inspect the stored entry.`
                              : `Content preview truncated; edit the entry to read or change the full text (${scalarCount(entry.content)} Unicode characters).`}
                          </p>
                        ) : null}
                        {entry.redacted ? (
                          <p
                            id={`${redactedEditNoteBaseId}-${entry.id}`}
                            className="ai-muted"
                          >
                            This is a display-redacted search result. Clear the
                            search and edit the entry from the unredacted browse
                            list; a redacted search view is never used to
                            overwrite stored content.
                          </p>
                        ) : null}
                        <dl className="skills-meta">
                          <div>
                            <dt>Category</dt>
                            <dd>{categoryLabel(entry.category)}</dd>
                          </div>
                          <div>
                            <dt>Scope</dt>
                            <dd>
                              {scopeLabel(entry.scope)}
                              {entry.projectRoot ? (
                                <>
                                  {' '}
                                  · <code>{entry.projectRoot}</code>
                                </>
                              ) : null}
                            </dd>
                          </div>
                          <div>
                            <dt>Pinned</dt>
                            <dd>
                              {entry.pinned
                                ? 'Pinned: included in every turn snapshot'
                                : 'Not pinned: archive only'}
                            </dd>
                          </div>
                          <div>
                            <dt>Tags</dt>
                            <dd>
                              {entry.tags.length > 0
                                ? entry.tags.join(', ')
                                : 'No tags'}
                            </dd>
                          </div>
                          <div>
                            <dt>Origin</dt>
                            <dd>{originLabel(entry.origin)}</dd>
                          </div>
                          <div>
                            <dt>Source label</dt>
                            <dd>{entry.sourceLabel ?? 'None recorded'}</dd>
                          </div>
                          <div>
                            <dt>Source session</dt>
                            <dd>
                              <EntrySource
                                entry={entry}
                                onOpenSourceSession={onOpenSourceSession}
                              />
                            </dd>
                          </div>
                          <div>
                            <dt>Created</dt>
                            <dd>{formatTimestamp(entry.createdAtMs)}</dd>
                          </div>
                          <div>
                            <dt>Updated</dt>
                            <dd>{formatTimestamp(entry.updatedAtMs)}</dd>
                          </div>
                          <div>
                            <dt>Last used</dt>
                            <dd>
                              {entry.lastUsedAtMs !== null
                                ? formatTimestamp(entry.lastUsedAtMs)
                                : 'Never used'}
                            </dd>
                          </div>
                          <div>
                            <dt>Title characters</dt>
                            <dd>
                              {scalarCount(entry.title)} /{' '}
                              {MEMORY_TITLE_MAX_CHARS}
                            </dd>
                          </div>
                          <div>
                            <dt>Content characters</dt>
                            <dd>
                              {scalarCount(entry.content)} /{' '}
                              {MEMORY_CONTENT_MAX_CHARS}
                            </dd>
                          </div>
                          {entry.importBatchId ? (
                            <div>
                              <dt>Import batch</dt>
                              <dd>
                                <code>{entry.importBatchId}</code>
                              </dd>
                            </div>
                          ) : null}
                        </dl>
                        <div className="ai-row skills-actions">
                          <button
                            type="button"
                            className="ai-small-button"
                            disabled={
                              entryActionsDisabled ||
                              deleteConfirmId === entry.id
                            }
                            onClick={(event) =>
                              void togglePin(entry, event.currentTarget)
                            }
                          >
                            {entry.pinned ? 'Unpin' : 'Pin'}
                          </button>
                          <button
                            type="button"
                            className="ai-small-button"
                            disabled={
                              entryActionsDisabled ||
                              deleteConfirmId === entry.id ||
                              entry.redacted
                            }
                            aria-describedby={
                              entry.redacted
                                ? `${redactedEditNoteBaseId}-${entry.id}`
                                : undefined
                            }
                            onClick={(event) =>
                              openEditEntry(entry, event.currentTarget)
                            }
                          >
                            Edit
                          </button>
                          <button
                            type="button"
                            className="ai-small-button is-danger"
                            disabled={
                              entryActionsDisabled ||
                              deleteConfirmId === entry.id
                            }
                            onClick={(event) =>
                              openDeleteConfirm(entry, event.currentTarget)
                            }
                          >
                            <Trash2 size={13} aria-hidden="true" /> Delete
                            entry…
                          </button>
                        </div>
                        {deleteConfirmId === entry.id ? (
                          <div
                            className="skills-confirm"
                            role="group"
                            aria-label={`Confirm delete memory entry ${entry.title}`}
                          >
                            <p>
                              Delete this memory entry? Pending proposals
                              targeting it are removed too. The source session is
                              not deleted. This cannot be undone.
                            </p>
                            <div className="ai-row">
                              <button
                                ref={deleteConfirmRef}
                                type="button"
                                className="ai-small-button is-danger"
                                disabled={busy}
                                onClick={() => void confirmDeleteEntry(entry)}
                              >
                                Confirm delete entry
                              </button>
                              <button
                                type="button"
                                className="ai-small-button"
                                onClick={() => setDeleteConfirmId(null)}
                              >
                                Cancel
                              </button>
                            </div>
                          </div>
                        ) : null}
                      </article>
                    )
                  })}
                </div>
                {remainingEntries > 0 ? (
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() =>
                      setVisibleEntries(
                        (previous) => previous + ENTRY_PAGE_SIZE,
                      )
                    }
                  >
                    Show more memory entries ({remainingEntries} remaining)
                  </button>
                ) : null}
                {!onOpenSourceSession ? (
                  <p className="ai-muted">
                    Opening a source session is not available in this build;
                    source labels and unavailable states are shown here.
                  </p>
                ) : null}
              </>
            )}
          </section>

          <section className="skills-section" aria-label="Pending review">
            <div className="ai-section-head">
              <h3>Pending review ({pendingCount})</h3>
            </div>
            <p className="ai-muted">
              Agent-proposed memory writes wait here until you approve or reject
              them. Add, update and remove proposals show their scope, target,
              base hash and proposed fields. Approving rechecks the target base
              hash, content limits and the secret scan; a stale target or changed
              base is refused and reported. Rejecting deletes the proposal.
            </p>
            {pendingCount > visibleProposals.length ? (
              <p className="ai-muted">
                Showing {visibleProposals.length} of {pendingCount} pending
                proposals.
              </p>
            ) : null}
            {visibleProposals.length === 0 ? (
              <p className="ai-muted skills-empty">
                No pending memory proposals.
              </p>
            ) : (
              <div className="skills-candidates">
                {visibleProposals.map((proposal) => {
                  const target = proposal.targetId
                    ? (entries.find(
                        (entry) => entry.id === proposal.targetId,
                      ) ?? null)
                    : null
                  const staleBase =
                    proposal.baseHash !== null &&
                    target !== null &&
                    target.contentHash !== proposal.baseHash
                  const editing = proposalEditor?.proposalId === proposal.id
                  const reviewActionsDisabled =
                    busy || proposalEditor !== null
                  return (
                    <article
                      key={proposal.id}
                      className="skills-candidate"
                      aria-label={`${proposalActionLabel(proposal.action)} proposal: ${proposal.title ?? proposal.targetId ?? 'memory'}`}
                    >
                      <div className="skills-candidate-head">
                        <h4>
                          {proposalActionLabel(proposal.action)} proposal
                          {proposal.title ? ` — ${proposal.title}` : ''}
                        </h4>
                        <ul
                          className="skills-badges"
                          aria-label="Proposal status"
                        >
                          <li className="skills-badge">
                            {proposalActionLabel(proposal.action)}
                          </li>
                          <li className="skills-badge">
                            {proposalScopeLabel(proposal.scope)}
                          </li>
                          <li className="skills-badge">
                            {originLabel(proposal.origin)}
                          </li>
                          {staleBase ? (
                            <li className="skills-badge is-danger">
                              Stale base
                            </li>
                          ) : null}
                        </ul>
                      </div>
                      <dl className="skills-meta">
                        <div>
                          <dt>Target</dt>
                          <dd>
                            {proposal.targetId ? (
                              <code>{proposal.targetId}</code>
                            ) : (
                              'New entry'
                            )}
                          </dd>
                        </div>
                        <div>
                          <dt>Base hash</dt>
                          <dd>
                            {proposal.baseHash ? (
                              <code>{proposal.baseHash}</code>
                            ) : (
                              'Not applicable'
                            )}
                          </dd>
                        </div>
                        <div>
                          <dt>Proposed category</dt>
                          <dd>
                            {proposal.category
                              ? categoryLabel(proposal.category)
                              : 'Not proposed'}
                          </dd>
                        </div>
                        <div>
                          <dt>Proposed tags</dt>
                          <dd>
                            {proposal.tags.length > 0
                              ? proposal.tags.join(', ')
                              : 'No tags'}
                          </dd>
                        </div>
                        <div>
                          <dt>Proposed pinned state</dt>
                          <dd>
                            {proposal.pinned === null
                              ? 'Not proposed'
                              : proposal.pinned
                                ? 'Pinned'
                                : 'Not pinned'}
                          </dd>
                        </div>
                        <div>
                          <dt>Source</dt>
                          <dd>
                            {proposal.sourceLabel ?? 'No source label'}
                            {proposal.sourceSessionId ? (
                              <>
                                {' '}
                                · session <code>{proposal.sourceSessionId}</code>
                              </>
                            ) : null}
                          </dd>
                        </div>
                        <div>
                          <dt>Created</dt>
                          <dd>{formatTimestamp(proposal.createdAtMs)}</dd>
                        </div>
                        <div>
                          <dt>Expires</dt>
                          <dd>{formatTimestamp(proposal.expiresAtMs)}</dd>
                        </div>
                        {target ? (
                          <div>
                            <dt>Current target title</dt>
                            <dd>{target.title}</dd>
                          </div>
                        ) : proposal.targetId ? (
                          <div>
                            <dt>Current target</dt>
                            <dd>
                              Not found in the current filtered view; the engine
                              rechecks the target on approval.
                            </dd>
                          </div>
                        ) : null}
                      </dl>
                      {staleBase && proposal.baseHash && target ? (
                        <p className="ai-warning">
                          The target changed since this proposal was created
                          (current hash{' '}
                          <code>{target.contentHash}</code> differs from the base
                          hash). Approval will be refused until a fresh proposal
                          is made; reject this one or refresh it.
                        </p>
                      ) : null}
                      {proposal.action === 'remove' ? (
                        <p className="ai-muted">
                          This proposal removes the target entry. It has no
                          fields to edit; approve to remove it or reject it.
                        </p>
                      ) : (
                        <>
                          <div className="skills-subsection">
                            <h5>Proposed title</h5>
                            <p>
                              {proposal.title ?? 'No title proposed'}
                            </p>
                          </div>
                          <div className="skills-subsection">
                            <h5>Proposed content</h5>
                            <pre className="skills-skillmd">
                              {proposal.content ?? 'No content proposed'}
                            </pre>
                          </div>
                        </>
                      )}
                      {editing && proposalEditor ? (
                        <form
                          className="skills-panel skills-editor"
                          aria-label={`Edit and approve ${proposalActionLabel(proposal.action)} proposal`}
                          onSubmit={(event) => {
                            event.preventDefault()
                            void reviewProposal(
                              proposal,
                              'approve',
                              proposalEditor,
                            )
                          }}
                        >
                          <div className="ai-section-head">
                            <h5>Edit and approve proposal</h5>
                          </div>
                          {selectedProposalTarget?.redacted ? (
                            <p className="ai-muted">
                              The current target is a display-redacted search
                              result, so its content was not used to prefill this
                              form. Keep or enter the proposal’s own fields before
                              approving.
                            </p>
                          ) : null}
                          <div className="ai-field-grid">
                            <label className="ai-field" htmlFor={reviewCategoryId}>
                              <span>Proposal category</span>
                              <select
                                id={reviewCategoryId}
                                value={proposalEditor.category}
                                disabled={busy}
                                onChange={(event) =>
                                  setProposalEditor((previous) =>
                                    previous
                                      ? {
                                          ...previous,
                                          category: event.target
                                            .value as MemoryCategory,
                                        }
                                      : previous,
                                  )
                                }
                              >
                                <option value="preference">Preference</option>
                                <option value="fact">Fact</option>
                                <option value="lesson">Lesson</option>
                                <option value="decision">Decision</option>
                              </select>
                            </label>
                            <label className="ai-check" htmlFor={reviewPinnedId}>
                              <input
                                id={reviewPinnedId}
                                type="checkbox"
                                checked={proposalEditor.pinned}
                                disabled={busy}
                                onChange={(event) =>
                                  setProposalEditor((previous) =>
                                    previous
                                      ? {
                                          ...previous,
                                          pinned: event.target.checked,
                                        }
                                      : previous,
                                  )
                                }
                              />
                              <span>Pin the approved entry</span>
                            </label>
                          </div>
                          <label className="ai-field" htmlFor={reviewTitleId}>
                            <span>Proposal title</span>
                            <input
                              ref={proposalTitleRef}
                              id={reviewTitleId}
                              type="text"
                              value={proposalEditor.title}
                              disabled={busy}
                              aria-invalid={
                                (proposalValidationVisible &&
                                  proposalValidation.titleInvalid) ||
                                errorSource === 'review' ||
                                undefined
                              }
                              aria-describedby={proposalDescription || undefined}
                              onChange={(event) =>
                                setProposalEditor((previous) =>
                                  previous
                                    ? { ...previous, title: event.target.value }
                                    : previous,
                                )
                              }
                            />
                          </label>
                          <p className="ai-muted">
                            Title: {scalarCount(proposalEditor.title)} /{' '}
                            {MEMORY_TITLE_MAX_CHARS} Unicode characters
                          </p>
                          <label className="ai-field" htmlFor={reviewContentId}>
                            <span>Proposal content</span>
                            <textarea
                              id={reviewContentId}
                              value={proposalEditor.content}
                              disabled={busy}
                              aria-invalid={
                                (proposalValidationVisible &&
                                  proposalValidation.contentInvalid) ||
                                errorSource === 'review' ||
                                undefined
                              }
                              aria-describedby={proposalDescription || undefined}
                              onChange={(event) =>
                                setProposalEditor((previous) =>
                                  previous
                                    ? {
                                        ...previous,
                                        content: event.target.value,
                                      }
                                    : previous,
                                )
                              }
                            />
                          </label>
                          <p className="ai-muted">
                            Content: {scalarCount(proposalEditor.content)} /{' '}
                            {MEMORY_CONTENT_MAX_CHARS} Unicode characters
                          </p>
                          <label className="ai-field" htmlFor={reviewTagsId}>
                            <span>Proposal tags</span>
                            <input
                              id={reviewTagsId}
                              type="text"
                              value={proposalEditor.tagsText}
                              disabled={busy}
                              aria-invalid={
                                (proposalValidationVisible &&
                                  proposalValidation.tagsInvalid) ||
                                errorSource === 'review' ||
                                undefined
                              }
                              aria-describedby={proposalDescription || undefined}
                              onChange={(event) =>
                                setProposalEditor((previous) =>
                                  previous
                                    ? { ...previous, tagsText: event.target.value }
                                    : previous,
                                )
                              }
                            />
                          </label>
                          <p className="ai-muted">
                            Tags: {parseTags(proposalEditor.tagsText).length} /{' '}
                            {MEMORY_TAGS_MAX}; each at most {MEMORY_TAG_MAX_CHARS}{' '}
                            Unicode characters.
                          </p>
                          {proposalValidationVisible &&
                          proposalValidation.message ? (
                            <p id={reviewValidationId} className="ai-error">
                              {proposalValidation.message}
                            </p>
                          ) : null}
                          {selectedProposalStale ? (
                            <p className="ai-warning">
                              This proposal is stale against its target. Approval
                              will be refused; reject it or refresh the list.
                            </p>
                          ) : null}
                          {proposalDiscardConfirm ? (
                            <div
                              className="skills-confirm"
                              role="group"
                              aria-label="Discard unsaved proposal edits"
                            >
                              <p>Discard your edits to this proposal?</p>
                              <div className="ai-row">
                                <button
                                  type="button"
                                  className="ai-small-button is-danger"
                                  onClick={closeProposalEditor}
                                >
                                  Discard changes
                                </button>
                                <button
                                  type="button"
                                  className="ai-small-button"
                                  onClick={() => setProposalDiscardConfirm(false)}
                                >
                                  Keep editing
                                </button>
                              </div>
                            </div>
                          ) : null}
                          <div className="ai-row">
                            <button
                              type="submit"
                              className="ai-primary-button"
                              disabled={
                                busy ||
                                proposalValidation.message.length > 0
                              }
                            >
                              Approve edited proposal
                            </button>
                            <button
                              type="button"
                              className="ai-small-button"
                              disabled={busy}
                              onClick={cancelProposalEditor}
                            >
                              Cancel
                            </button>
                          </div>
                        </form>
                      ) : null}
                      <div className="ai-row skills-actions">
                        <button
                          type="button"
                          className="ai-primary-button"
                          disabled={reviewActionsDisabled}
                          onClick={(event) =>
                            void reviewProposal(
                              proposal,
                              'approve',
                              null,
                              event.currentTarget,
                            )
                          }
                        >
                          Approve
                        </button>
                        {proposal.action !== 'remove' ? (
                          <button
                            type="button"
                            className="ai-small-button"
                            disabled={reviewActionsDisabled}
                            onClick={(event) =>
                              openProposalEditor(proposal, event.currentTarget)
                            }
                          >
                            Edit &amp; approve
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="ai-small-button is-danger"
                          disabled={reviewActionsDisabled}
                          onClick={(event) =>
                            void reviewProposal(
                              proposal,
                              'reject',
                              null,
                              event.currentTarget,
                            )
                          }
                        >
                          Reject
                        </button>
                      </div>
                    </article>
                  )
                })}
              </div>
            )}
          </section>

          <section className="skills-section" aria-label="Clear memory">
            <div className="ai-section-head">
              <h3>Clear memory</h3>
            </div>
            <p className="ai-warning">
              Clearing is destructive and is refused while an agent turn is
              running. It cannot be undone. Clearing memory does not delete
              sessions, source sessions or other projects’ memory.
            </p>
            <p className="ai-muted">
              Global memory and this project’s memory are cleared separately.
              Clearing removes active entries, their FTS rows, pending proposals
              for that scope, and updates or removes affected import batches and
              items. Use the profile section above for the profile.
            </p>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button is-danger"
                disabled={busy}
                onClick={(event) =>
                  openClearConfirm('global', event.currentTarget)
                }
              >
                Clear global memory…
              </button>
              <button
                type="button"
                className="ai-small-button is-danger"
                disabled={busy || !projectRoot}
                onClick={(event) =>
                  openClearConfirm('project', event.currentTarget)
                }
              >
                Clear this project’s memory…
              </button>
            </div>
            {!projectRoot ? (
              <p className="ai-muted">
                No project is open; project memory cannot be cleared here.
              </p>
            ) : null}
            {clearTarget === 'global' ? (
              <div
                className="skills-confirm"
                role="group"
                aria-label="Confirm clear global memory"
              >
                <p>
                  Clear all global memory? This permanently removes{' '}
                  {overview.global.entries} global entries and{' '}
                  {overview.global.pending} pending global proposals. Import
                  batches whose effects disappear may also be removed. The
                  profile, this project’s memory and other projects are not
                  touched. This cannot be undone.
                </p>
                <div className="ai-row">
                  <button
                    ref={clearConfirmRef}
                    type="button"
                    className="ai-small-button is-danger"
                    disabled={busy}
                    onClick={() => void clearMemory('global')}
                  >
                    Confirm clear global memory
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() => setClearTarget(null)}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            ) : null}
            {clearTarget === 'project' ? (
              <div
                className="skills-confirm"
                role="group"
                aria-label="Confirm clear this project’s memory"
              >
                <p>
                  Clear memory for{' '}
                  <code>{projectRoot ?? 'the current project'}</code>? This
                  permanently removes {projectOverview?.entries ?? 0} project
                  entries and {projectOverview?.pending ?? 0} pending project
                  proposals. Import batches whose project effects disappear may
                  also be removed. Global memory, the profile and other projects
                  are not touched. This cannot be undone.
                </p>
                <div className="ai-row">
                  <button
                    ref={clearConfirmRef}
                    type="button"
                    className="ai-small-button is-danger"
                    disabled={busy}
                    onClick={() => void clearMemory('project')}
                  >
                    Confirm clear this project’s memory
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() => setClearTarget(null)}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            ) : null}
            {clearReport ? (
              <div
                className="skills-panel"
                role="group"
                aria-label="Last clear result"
              >
                <p className="ai-muted">
                  Last clear ({clearScopeLabel(clearReport.scope)}):{' '}
                  {clearReport.entries} entries removed ·{' '}
                  {clearReport.proposals} pending proposals removed ·{' '}
                  {clearReport.importBatchItems} import items removed ·{' '}
                  {clearReport.importBatches} import batches removed
                  {clearReport.profileCleared ? ' · profile cleared' : ''}.
                </p>
              </div>
            ) : null}
          </section>

          <section className="skills-section" aria-label="Import memory">
            <div className="ai-section-head">
              <h3>Import memory</h3>
            </div>
            <p className="ai-warning">
              Memory import files are plaintext JSON. Elucid accepts only its own
              versioned memory export, scans the file before applying it, and
              never overwrites existing entries, pins or the profile unless you
              explicitly opt into profile replacement. Duplicate entries are
              skipped in the target. Scanner findings, malformed files, unknown
              formats or versions and budgets that cannot fit are refused.
            </p>
            <p className="ai-muted">
              Project entries in the file can be mapped only to global memory or
              the current project. Import files are limited to 4 MiB and 1,000
              entries. Import batches are kept for undo for 90 days (at most 100
              live batches). Hermes memory is never read or imported.
            </p>
            <fieldset
              className="skills-destination"
              aria-describedby={importOptionsNoteId}
            >
              <legend>Import options</legend>
              <label className="ai-check" htmlFor={mappingCurrentId}>
                <input
                  id={mappingCurrentId}
                  type="radio"
                  name={importMappingName}
                  checked={importOptions.projectMapping === 'currentProject'}
                  disabled={mappingCurrentDisabled}
                  onChange={() => setMapping('currentProject')}
                />
                <span>
                  Map project entries to this project
                  {projectRoot ? ` (${projectRoot})` : ' (no project open)'}
                </span>
              </label>
              <label className="ai-check" htmlFor={mappingGlobalId}>
                <input
                  id={mappingGlobalId}
                  type="radio"
                  name={importMappingName}
                  checked={importOptions.projectMapping === 'global'}
                  disabled={mappingGlobalDisabled}
                  onChange={() => setMapping('global')}
                />
                <span>Map project entries to global memory</span>
              </label>
              <label className="ai-check" htmlFor={replaceProfileId}>
                <input
                  id={replaceProfileId}
                  type="checkbox"
                  checked={importOptions.replaceProfile}
                  disabled={replaceProfileDisabled}
                  onChange={(event) =>
                    setImportOptions((previous) => ({
                      ...previous,
                      replaceProfile: event.target.checked,
                    }))
                  }
                />
                <span>
                  Replace the current profile with the imported profile (preview
                  the diff first)
                </span>
              </label>
              <label className="ai-check" htmlFor={preservePinsId}>
                <input
                  id={preservePinsId}
                  type="checkbox"
                  checked={importOptions.preservePins}
                  disabled={preservePinsDisabled}
                  onChange={(event) =>
                    setImportOptions((previous) => ({
                      ...previous,
                      preservePins: event.target.checked,
                    }))
                  }
                />
                <span>
                  Preserve imported pins (only if the pinned budgets allow them)
                </span>
              </label>
              <p id={importOptionsNoteId} className="ai-muted">
                Options are fixed for a preview. After preview, choose the file
                again to change any option and build a fresh preview. The source
                selection token is one-use.
              </p>
            </fieldset>
            <div className="ai-row">
              <button
                ref={importChooseButtonRef}
                type="button"
                className="ai-small-button"
                disabled={busy}
                onClick={(event) =>
                  void chooseImportSource(event.currentTarget)
                }
              >
                <Upload size={13} aria-hidden="true" />{' '}
                {importPreview ? 'Choose another file…' : 'Choose import file…'}
              </button>
              {importPreview ? (
                <button
                  type="button"
                  className="ai-small-button"
                  disabled={busy}
                  onClick={discardImportPreview}
                >
                  Discard preview and change options
                </button>
              ) : null}
              {importSource && !importPreview ? (
                <button
                  type="button"
                  className="ai-primary-button"
                  disabled={busy || !importMappingValid}
                  onClick={() => void previewImport()}
                >
                  Preview import
                </button>
              ) : null}
            </div>
            {importSource ? (
              <p className="ai-muted">
                Selected source (native picker):{' '}
                <code>{importSource.label}</code>. Previewing consumes this
                selection token.
              </p>
            ) : null}
            {importPreview ? (
              <section
                className="skills-panel skills-import-preview"
                aria-label="Memory import preview"
              >
                <div className="ai-section-head">
                  <h4 ref={importPreviewHeadingRef} tabIndex={-1}>
                    Import preview
                  </h4>
                </div>
                <p>
                  Source: <code>{importPreview.sourceLabel}</code>
                </p>
                <p>
                  Format: <code>{importPreview.format}</code> version{' '}
                  {importPreview.version} · {importPreview.sourceBytes} bytes ·
                  exported {formatTimestamp(importPreview.exportedAtMs)}
                </p>
                <p>
                  Source digest: <code>{importPreview.sourceDigest}</code>
                </p>
                <p>
                  Fixed options: project entries →{' '}
                  {projectMappingLabel(importPreview.options.projectMapping)} ·
                  replace profile:{' '}
                  {importPreview.options.replaceProfile ? 'yes' : 'no'} ·
                  preserve pins:{' '}
                  {importPreview.options.preservePins ? 'yes' : 'no'}
                </p>
                <p>
                  Source project:{' '}
                  {importPreview.sourceProject ? (
                    <>
                      {importPreview.sourceProject.label} (
                      <code>{importPreview.sourceProject.root}</code>)
                    </>
                  ) : (
                    'not recorded'
                  )}
                </p>
                <p>
                  Current project:{' '}
                  {importPreview.currentProject ? (
                    <>
                      {importPreview.currentProject.label} (
                      <code>{importPreview.currentProject.root}</code>)
                    </>
                  ) : (
                    'no project open'
                  )}
                </p>
                <p>
                  Entries: {importPreview.entryCount} in file ·{' '}
                  {importPreview.importCount} to import ·{' '}
                  {importPreview.duplicateCount} duplicate(s) skipped ·{' '}
                  {importPreview.pinnedSourceCount} pinned in source ·{' '}
                  {importPreview.pinnedImportCount} pins to apply
                </p>
                <p>
                  Profile in file:{' '}
                  {importPreview.profilePresent ? 'yes' : 'no'} · replacement{' '}
                  {importPreview.profileReplacement ? 'requested' : 'not requested'}
                </p>
                {importPreview.profileDiff ? (
                  <div className="skills-subsection">
                    <h5>
                      Profile diff ({importPreview.profileDiff.currentChars} →{' '}
                      {importPreview.profileDiff.importedChars} characters
                      {importPreview.profileDiff.changed
                        ? ', changed'
                        : ', identical'}
                      )
                    </h5>
                    {importPreview.profileDiff.changed ? (
                      <ul className="memory-diff">
                        {importPreview.profileDiff.lines.map((line, index) => (
                          <li key={`${line.kind}-${index}`}>
                            <span className="skills-badge">
                              {line.kind === 'added'
                                ? 'Added'
                                : line.kind === 'removed'
                                  ? 'Removed'
                                  : 'Same'}
                            </span>{' '}
                            <span className="memory-diff-text">
                              {line.text.length > 0 ? line.text : ' '}
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : (
                      <p className="ai-muted">
                        The imported profile is identical to the current profile.
                      </p>
                    )}
                  </div>
                ) : (
                  <p className="ai-muted">
                    No profile diff is available
                    {importPreview.profileReplacement
                      ? ' because profile replacement is blocked.'
                      : '.'}
                  </p>
                )}
                <div className="skills-subsection">
                  <h5>Budget effects</h5>
                  <ScopeEffectSummary
                    label="Global"
                    effect={importPreview.effects.global}
                  />
                  {importPreview.effects.project ? (
                    <ScopeEffectSummary
                      label="This project"
                      effect={importPreview.effects.project}
                    />
                  ) : (
                    <p className="ai-muted">
                      No project target is involved (project entries map to
                      global memory or no project is open).
                    </p>
                  )}
                  <dl className="skills-meta">
                    <div>
                      <dt>App entries</dt>
                      <dd>
                        {importPreview.effects.appEntriesBefore} →{' '}
                        {importPreview.effects.appEntriesAfter} (limit{' '}
                        {importPreview.effects.appEntriesLimit})
                      </dd>
                    </div>
                    <div>
                      <dt>App text bytes</dt>
                      <dd>
                        {formatBytes(
                          importPreview.effects.appTextBytesBefore,
                        )}{' '}
                        →{' '}
                        {formatBytes(importPreview.effects.appTextBytesAfter)} ·
                        limit{' '}
                        {formatBytes(importPreview.effects.appTextBytesLimit)}
                      </dd>
                    </div>
                    <div>
                      <dt>Live import batches</dt>
                      <dd>
                        {importPreview.effects.liveBatches} /{' '}
                        {importPreview.effects.liveBatchLimit}
                      </dd>
                    </div>
                    <div>
                      <dt>Profile characters</dt>
                      <dd>
                        {importPreview.effects.profileCharsBefore} →{' '}
                        {importPreview.effects.profileCharsAfter}
                        {importPreview.effects.profileReplacement
                          ? ' · replacement'
                          : ''}
                      </dd>
                    </div>
                  </dl>
                </div>
                <div className="skills-subsection">
                  <h5>Preview entries</h5>
                  {importPreview.entries.length === 0 ? (
                    <p className="ai-muted">The file contains no entries.</p>
                  ) : (
                    <>
                      <ul className="skills-import-candidates">
                        {visibleImportEntryList.map((entry) => (
                          <ImportEntryRow key={entry.index} entry={entry} />
                        ))}
                      </ul>
                      {remainingImportEntries > 0 ? (
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() =>
                            setVisibleImportEntries(
                              (previous) => previous + IMPORT_ENTRY_PAGE_SIZE,
                            )
                          }
                        >
                          Show more import entries ({remainingImportEntries}{' '}
                          remaining)
                        </button>
                      ) : null}
                    </>
                  )}
                </div>
                {importPreview.warnings.length > 0 ? (
                  <ul className="skills-import-warnings">
                    {importPreview.warnings.map((warning, index) => (
                      <li key={`${warning}-${index}`} className="ai-warning">
                        {warning}
                      </li>
                    ))}
                  </ul>
                ) : null}
                {importPreview.blockingReasons.length > 0 ? (
                  <ul className="skills-import-blockers">
                    {importPreview.blockingReasons.map((reason, index) => (
                      <li key={`${reason}-${index}`} className="ai-error">
                        {reason}
                      </li>
                    ))}
                  </ul>
                ) : null}
                {!importPreview.canImport ||
                importPreview.blockingReasons.length > 0 ? (
                  <p className="ai-error">
                    Import is disabled until every blocking reason is resolved.
                    Choose a different file or options and preview again.
                  </p>
                ) : null}
                <p className="ai-muted">
                  Applying replaces nothing: duplicates are skipped, existing
                  entries are never overwritten and the profile is replaced only
                  with the explicit option above. A failed import discards this
                  preview and requires a fresh file selection and preview. The
                  review token expires at {formatTimestamp(importPreview.expiresAtMs)}.
                </p>
                <div className="ai-row">
                  <button
                    type="button"
                    className="ai-primary-button"
                    disabled={
                      busy ||
                      !importPreview.canImport ||
                      importPreview.blockingReasons.length > 0
                    }
                    onClick={() => void confirmImport()}
                  >
                    Import memory
                  </button>
                </div>
              </section>
            ) : null}
            {importResult ? (
              <section
                className="skills-panel"
                aria-label="Memory import result"
              >
                <h4>Memory import applied</h4>
                <p>
                  Imported entries: {importResult.importedEntries} · duplicates
                  skipped: {importResult.skippedDuplicates} · pins applied:{' '}
                  {importResult.pinnedEntries}
                </p>
                <p>
                  Profile replaced: {importResult.profileReplaced ? 'yes' : 'no'}{' '}
                  · previous profile present:{' '}
                  {importResult.profilePreviouslyPresent ? 'yes' : 'no'} · pins
                  applied: {importResult.pinsApplied ? 'yes' : 'no'}
                </p>
                <p>
                  Batch: <code>{importResult.batchId}</code> · source{' '}
                  <code>{importResult.sourceLabel}</code> · digest{' '}
                  <code>{importResult.sourceDigest}</code>
                </p>
                <p>
                  Target mapping: {importResult.targetMapping.projectMapping === 'currentProject'
                    ? 'project entries → current project'
                    : 'project entries → global memory'}{' '}
                  · {importResult.targetMapping.globalEntries} global entries ·{' '}
                  {importResult.targetMapping.projectEntries} project entries
                </p>
                <p>
                  Entry ids: {importResult.entryIds.length} · undo expires{' '}
                  {formatTimestamp(importResult.expiresAtMs)}
                </p>
                {importResult.warnings.length > 0 ? (
                  <ul className="skills-import-warnings">
                    {importResult.warnings.map((warning, index) => (
                      <li key={`${warning}-${index}`} className="ai-warning">
                        {warning}
                      </li>
                    ))}
                  </ul>
                ) : null}
              </section>
            ) : null}
          </section>

          <section className="skills-section" aria-label="Export memory">
            <div className="ai-section-head">
              <h3>Export memory</h3>
            </div>
            <p className="ai-warning">
              Exports are plaintext JSON. They contain the global profile,
              global memory and this project’s memory only. The complete payload
              is rescanned before writing and refused on a finding or scanner
              failure, but the file is not encrypted and the scan is heuristic.
            </p>
            <p className="ai-muted">
              No overwrite: Elucid refuses to write to an existing file. Choose
              a new file name at the native destination picker. Sessions,
              proposals, import history and other projects are never exported.
            </p>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button"
                disabled={busy}
                onClick={(event) =>
                  void chooseExportDestination(event.currentTarget)
                }
              >
                <Download size={13} aria-hidden="true" /> Choose export
                destination…
              </button>
            </div>
            {exportDestination ? (
              <section
                className="skills-panel skills-export"
                aria-label="Export confirmation"
              >
                <p>
                  Destination (native picker):{' '}
                  <code>{exportDestination.label}</code>
                </p>
                <p className="ai-warning">
                  This will write plaintext JSON to that destination. The file
                  will contain the profile, global memory and this project’s
                  memory. Elucid runs the secret scan before writing and refuses
                  findings or scanner failure; it never overwrites an existing
                  file.
                </p>
                <div className="ai-row">
                  <button
                    type="button"
                    className="ai-primary-button"
                    disabled={busy}
                    onClick={() => void confirmExport()}
                  >
                    Export memory
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    disabled={busy}
                    onClick={() => setExportDestination(null)}
                  >
                    Cancel
                  </button>
                </div>
              </section>
            ) : null}
            {exportResult ? (
              <section className="skills-panel" aria-label="Memory export result">
                <h4>Memory export complete</h4>
                <p>
                  Destination:{' '}
                  <code>{exportResult.destinationLabel}</code>
                </p>
                <p>
                  Format: <code>{exportResult.format}</code> version{' '}
                  {exportResult.version} · {exportResult.bytes} bytes ·{' '}
                  {exportResult.entries} entries ·{' '}
                  {exportResult.pinnedEntries} pinned · profile included:{' '}
                  {exportResult.profileIncluded ? 'yes' : 'no'} · exported{' '}
                  {formatTimestamp(exportResult.exportedAtMs)}
                </p>
                <p>
                  SHA-256: <code>{exportResult.sha256}</code>
                </p>
                {exportResult.warnings.length > 0 ? (
                  <ul className="skills-import-warnings">
                    {exportResult.warnings.map((warning, index) => (
                      <li key={`${warning}-${index}`} className="ai-warning">
                        {warning}
                      </li>
                    ))}
                  </ul>
                ) : null}
              </section>
            ) : null}
          </section>

          <section className="skills-section" aria-label="Import batches">
            <div className="ai-section-head">
              <h3>Import batches ({visibleBatches.length})</h3>
            </div>
            <p className="ai-muted">
              Undo removes only imported entries that are still unchanged and
              restores the prior profile only when the current profile still
              matches the post-import hash. Changed, deleted or re-pinned entries
              and a changed profile are reported as conflicts and left alone.
              Batches expire after 90 days. This is the memory import undo;
              skill imports have no batch undo.
            </p>
            {undoOutcome ? (
              <section
                className="skills-panel"
                aria-label="Memory import undo result"
              >
                <h4>
                  Undo result for batch <code>{undoOutcome.batchId}</code>
                </h4>
                <p>
                  Removed {undoOutcome.entriesRemoved} entries · changed{' '}
                  {undoOutcome.entriesChanged} · deleted{' '}
                  {undoOutcome.entriesDeleted} · pin changed{' '}
                  {undoOutcome.entriesPinChanged}
                </p>
                <p>
                  Profile restored: {undoOutcome.profileRestored ? 'yes' : 'no'}{' '}
                  · cleared: {undoOutcome.profileCleared ? 'yes' : 'no'} ·
                  conflict: {undoOutcome.profileConflict ? 'yes' : 'no'} ·
                  snapshot dropped:{' '}
                  {undoOutcome.profileSnapshotDropped ? 'yes' : 'no'}
                </p>
                <p>
                  Items removed: {undoOutcome.itemsRemoved} · remaining:{' '}
                  {undoOutcome.itemsRemaining} · batch deleted:{' '}
                  {undoOutcome.batchDeleted ? 'yes' : 'no'} · conflicts:{' '}
                  {undoOutcome.conflicts.length}
                </p>
                {undoOutcome.conflicts.length > 0 ? (
                  <ul className="skills-import-conflicts">
                    {undoOutcome.conflicts.map((conflict, index) => (
                      <li key={`${conflict.kind}-${conflict.entryId ?? 'profile'}-${index}`}>
                        <strong>{undoConflictLabel(conflict.kind)}</strong>
                        {conflict.title ? <> · {conflict.title}</> : null}
                        {conflict.entryId ? (
                          <>
                            {' '}
                            · <code>{conflict.entryId}</code>
                          </>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="ai-muted">No conflicts reported.</p>
                )}
              </section>
            ) : null}
            {visibleBatches.length === 0 ? (
              <p className="ai-muted skills-empty">
                No memory imports recorded. Import memory to create an undo
                batch.
              </p>
            ) : (
              <div className="skills-candidates">
                {visibleBatches.map((batch) => {
                  const confirmUndo = undoBatchId === batch.id
                  return (
                    <article
                      key={batch.id}
                      className="skills-candidate"
                      aria-label={`Memory import batch ${batch.id}`}
                    >
                      <div className="skills-candidate-head">
                        <h4>
                          Import batch {formatTimestamp(batch.importedAtMs)}
                        </h4>
                        <ul
                          className="skills-badges"
                          aria-label="Import batch status"
                        >
                          <li className="skills-badge">
                            {batch.status === 'applied' ? 'Applied' : 'Undone'}
                          </li>
                          <li className="skills-badge">
                            {batch.pinsApplied ? 'Pins applied' : 'Pins skipped'}
                          </li>
                          <li className="skills-badge">
                            {batch.profileReplaced
                              ? 'Profile replaced'
                              : 'Profile untouched'}
                          </li>
                          <li className="skills-badge">
                            {batch.profileRestoreAvailable
                              ? 'Profile restore available'
                              : 'Profile restore unavailable'}
                          </li>
                        </ul>
                      </div>
                      <dl className="skills-meta">
                        <div>
                          <dt>Source</dt>
                          <dd>
                            <code>{batch.sourceFormat}</code> version{' '}
                            {batch.sourceVersion}
                            {batch.sourceLabel ? (
                              <>
                                {' '}
                                · <code>{batch.sourceLabel}</code>
                              </>
                            ) : null}
                          </dd>
                        </div>
                        <div>
                          <dt>Source digest</dt>
                          <dd>
                            <code>{batch.sourceDigest}</code>
                          </dd>
                        </div>
                        <div>
                          <dt>Source project</dt>
                          <dd>
                            {batch.sourceProject ? (
                              <>
                                {batch.sourceProject.label} (
                                <code>{batch.sourceProject.root}</code>)
                              </>
                            ) : (
                              'Not recorded'
                            )}
                          </dd>
                        </div>
                        <div>
                          <dt>Target mapping</dt>
                          <dd>{targetMappingSummary(batch.targetMapping)}</dd>
                        </div>
                        <div>
                          <dt>Imported / expires</dt>
                          <dd>
                            {formatTimestamp(batch.importedAtMs)} /{' '}
                            {formatTimestamp(batch.expiresAtMs)}
                          </dd>
                        </div>
                        <div>
                          <dt>Entries</dt>
                          <dd>{batch.entryCount}</dd>
                        </div>
                        <div>
                          <dt>Profile restore</dt>
                          <dd>
                            {batch.profileRestoreAvailable
                              ? 'Available'
                              : 'Unavailable'}
                            {batch.profileReplaced
                              ? batch.profilePreviousPresent
                                ? ' · previous profile was non-empty'
                                : ' · previous profile was empty'
                              : ''}
                          </dd>
                        </div>
                      </dl>
                      {batch.status === 'applied' ? (
                        <>
                          <div className="ai-row skills-actions">
                            <button
                              type="button"
                              className="ai-small-button is-danger"
                              disabled={busy || confirmUndo}
                              onClick={(event) =>
                                openUndoConfirm(batch.id, event.currentTarget)
                              }
                            >
                              Undo import…
                            </button>
                          </div>
                          {confirmUndo ? (
                            <div
                              className="skills-confirm"
                              role="group"
                              aria-label={`Confirm undo import batch ${batch.id}`}
                            >
                              <p>
                                Undo this import? Only unchanged imported
                                entries are removed. The profile is restored only
                                if it still matches the post-import hash; a
                                changed, deleted or re-pinned entry or a changed
                                profile is reported as a conflict and left alone.
                                This cannot be undone.
                              </p>
                              <div className="ai-row">
                                <button
                                  ref={undoConfirmRef}
                                  type="button"
                                  className="ai-small-button is-danger"
                                  disabled={busy}
                                  onClick={() => void undoImport(batch.id)}
                                >
                                  Confirm undo import
                                </button>
                                <button
                                  type="button"
                                  className="ai-small-button"
                                  onClick={() => setUndoBatchId(null)}
                                >
                                  Cancel
                                </button>
                              </div>
                            </div>
                          ) : null}
                        </>
                      ) : (
                        <p className="ai-muted">
                          This batch was undone and cannot be undone again.
                        </p>
                      )}
                    </article>
                  )
                })}
              </div>
            )}
          </section>
        </>
      )}
    </div>
  )
}
