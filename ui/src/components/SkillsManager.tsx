import {
  ChevronDown,
  ChevronRight,
  Download,
  File,
  FileText,
  Folder,
  FolderOpen,
  Plus,
  RefreshCw,
  Trash2,
  TriangleAlert,
  Upload,
} from 'lucide-react'
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from 'react'
import {
  pickSkillExportDestination,
  pickSkillImportSource,
  pickSkillRoot,
  skillCreate,
  skillDelete,
  skillDetail,
  skillExport,
  skillImport,
  skillImportPreview,
  skillPreview,
  skillReload,
  skillRootsUpdate,
  skillSetEnabled,
  skillsOverview,
  skillsSetMaster,
  skillTrustCurrent,
  skillUpdate,
  skillReveal,
} from '../api'
import type {
  SkillCandidate,
  SkillDetail,
  SkillExportResult,
  SkillFinding,
  SkillImportDestination,
  SkillImportPreview,
  SkillOperationLogEntry,
  SkillPreview,
  SkillResourceNode,
  SkillRiskSummary,
  SkillRootRecord,
  SkillRootScope,
  SkillRootSuggestion,
  SkillScope,
  SkillsOverview,
  SkillTrustCurrentEntry,
} from '../types'

export type SkillsManagerProps = {
  projectRoot?: string | null
  onDirtyChange?: (dirty: boolean) => void
}

const CANDIDATE_PAGE_SIZE = 12
const RESOURCE_PAGE_SIZE = 20
const LOG_PAGE_SIZE = 20
// Visible progress text for actions that can take more than a frame. The
// pending state disables controls; this label tells sighted and assistive
// users what is actually happening instead of leaving the dialog quiet.
const PENDING_LABELS: Record<string, string> = {
  master: 'Updating agent skills…',
  reload: 'Reloading skills…',
  'load-skill': 'Loading SKILL.md…',
  'save-skill': 'Saving SKILL.md…',
  'enable-skill': 'Pinning skill…',
  'disable-skill': 'Disabling skill…',
  'delete-skill': 'Deleting skill…',
  'root-add': 'Adding root…',
  'root-remove': 'Removing root…',
  trust: 'Trusting current skills…',
  'import-preview': 'Preparing import preview…',
  import: 'Importing skills…',
  'export-preview': 'Preparing export preview…',
  export: 'Exporting files…',
  reveal: 'Opening skill folder…',
}

const NEW_SKILL_TEMPLATE = `---
name: my-skill
description: What this skill does and when to use it.
---

# My skill

Describe the instructions for the model.
`

type EditorState = {
  mode: 'create' | 'edit'
  key: string | null
  name: string
  userManaged: boolean
  content: string
  initialContent: string
  expectedManifestDigest: string | null
  enable: boolean
  initialEnable: boolean
}

type ExportState = {
  key: string
  name: string
  reviewToken: string
  destinationLabel: string
  result: SkillExportResult
  acknowledge: boolean
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected skill error.'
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

function scopeLabel(scope: SkillScope): string {
  switch (scope) {
    case 'project_native':
      return 'Project native'
    case 'project_cross_client':
      return 'Project cross-client'
    case 'project_optional':
      return 'Project optional root'
    case 'user_native':
      return 'User native'
    case 'user_cross_client':
      return 'User cross-client'
    case 'user_optional':
      return 'User optional root'
    case 'bundled':
      return 'Bundled'
  }
}

function candidateStatusLabel(status: SkillCandidate['status']): string {
  switch (status) {
    case 'active':
      return 'Active winner'
    case 'shadowed':
      return 'Shadowed'
    case 'disabled':
      return 'Disabled'
    case 'needs_review':
      return 'Needs review'
    case 'hard_failure':
      return 'Hard failure'
    case 'unexposed':
      return 'Not exposed'
  }
}

// Bundled skills are trusted by the package itself: trust-current validates
// them but never adds an individual pin. The UI must say which entries are
// which when it summarises a trust action.
function isBundledCandidate(
  overview: SkillsOverview | null,
  key: string,
): boolean {
  return (
    overview?.candidates.some(
      (candidate) => candidate.key === key && candidate.scope === 'bundled',
    ) ?? false
  )
}

function resourceKindLabel(kind: SkillResourceNode['kind']): string {
  switch (kind) {
    case 'text':
      return 'text'
    case 'binary':
      return 'binary (list only)'
    case 'too_large':
      return 'too large (list only)'
    case 'unreadable':
      return 'unreadable'
    case 'directory':
      return 'folder'
  }
}

function SkillWarnings() {
  return (
    <div className="skills-warnings" role="note" aria-label="Skill safety notes">
      <p>
        <TriangleAlert size={13} aria-hidden="true" /> <strong>Egress:</strong>{' '}
        enabled skills, profile and pinned memory, and recalled history become agent
        context and can be sent to the selected model provider. If web access is
        enabled, web/search tools can also send them.
      </p>
      <p>
        <strong>Read barrier:</strong> disabling or deleting a skill does not hide
        project skill files. Project file tools can still read{' '}
        <code>.agents/skills</code> and <code>.engine/skills</code> as untrusted
        project content.
      </p>
      <p>
        <strong>Project binding:</strong> optional project roots are bound to the
        current canonical project root. Moving or copying the project requires
        re-adding them. User-global roots apply to every project. Removing a root
        revokes its trust pins; re-adding starts with its skills disabled.
      </p>
      <p>
        <strong>Scripts:</strong> scripts are content until an approved command runs
        them; they are never executed by discovery, import, activation or this
        manager. <code>allowed-tools</code> and invocation hints are informational only
        and grant nothing.
      </p>
    </div>
  )
}

function FindingList({ findings }: { findings: SkillFinding[] }) {
  if (findings.length === 0) {
    return <p className="ai-muted">No findings.</p>
  }
  return (
    <ul className="skills-findings">
      {findings.map((finding, index) => (
        <li
          key={`${finding.code}-${finding.path ?? 'skill'}-${index}`}
          className={`skills-finding is-${finding.severity}`}
        >
          <strong>{finding.severity}</strong> <span>{finding.kind}</span>{' '}
          <code>{finding.code}</code> <span>{finding.message}</span>
          {finding.path ? (
            <span className="ai-muted">
              {' '}
              — {finding.path}
              {finding.line !== null ? `:${finding.line}` : ''}
              {finding.column !== null ? `:${finding.column}` : ''}
            </span>
          ) : null}
        </li>
      ))}
    </ul>
  )
}

function RiskList({ risks }: { risks: SkillRiskSummary }) {
  const groups: Array<{ label: string; values: string[] }> = [
    { label: 'Scripts (never run automatically)', values: risks.scripts },
    { label: 'External URLs', values: risks.externalUrls },
    { label: 'Commands', values: risks.commands },
    { label: 'Tool references', values: risks.toolReferences },
    { label: 'Unknown extensions (preserved)', values: risks.unknownExtensions },
    { label: 'Invocation restrictions', values: risks.invocationRestrictions },
    { label: 'allowed-tools', values: risks.allowedTools },
  ]
  const populated = groups.filter((group) => group.values.length > 0)
  if (
    populated.length === 0 &&
    risks.secretFindingCount === 0 &&
    risks.binaryAssets === 0
  ) {
    return <p className="ai-muted">No risk indicators recorded.</p>
  }
  return (
    <ul className="skills-risks">
      {populated.map((group) => (
        <li key={group.label}>
          <strong>{group.label}:</strong>{' '}
          {group.values.map((value, index) => (
            <span key={`${value}-${index}`}>
              {index > 0 ? ', ' : ''}
              <code>{value}</code>
            </span>
          ))}
        </li>
      ))}
      {risks.secretFindingCount > 0 ? (
        <li>
          <strong>Secret findings:</strong> {risks.secretFindingCount}
        </li>
      ) : null}
      {risks.binaryAssets > 0 ? (
        <li>
          <strong>Binary assets (list only, never scanned as text):</strong>{' '}
          {risks.binaryAssets}
        </li>
      ) : null}
    </ul>
  )
}

function ResourceTree({
  nodes,
  label,
}: {
  nodes: SkillResourceNode[]
  label: string
}) {
  const [visible, setVisible] = useState(RESOURCE_PAGE_SIZE)
  if (nodes.length === 0) {
    return <p className="ai-muted">No resources.</p>
  }
  const shown = nodes.slice(0, visible)
  return (
    <ul className="skills-resource-tree" aria-label={label}>
      {shown.map((node, index) => (
        <ResourceNodeView key={`${node.path}-${index}`} node={node} />
      ))}
      {nodes.length > visible ? (
        <li>
          <button
            type="button"
            className="ai-small-button"
            onClick={() => setVisible((previous) => previous + RESOURCE_PAGE_SIZE)}
          >
            Show {Math.min(RESOURCE_PAGE_SIZE, nodes.length - visible)} more resources
          </button>
        </li>
      ) : null}
    </ul>
  )
}

function ResourceNodeView({ node }: { node: SkillResourceNode }) {
  const [expanded, setExpanded] = useState(false)
  if (node.kind === 'directory') {
    return (
      <li>
        <button
          type="button"
          className="skills-tree-toggle"
          aria-expanded={expanded}
          onClick={() => setExpanded((previous) => !previous)}
        >
          {expanded ? (
            <ChevronDown size={12} aria-hidden="true" />
          ) : (
            <ChevronRight size={12} aria-hidden="true" />
          )}
          {expanded ? (
            <FolderOpen size={12} aria-hidden="true" />
          ) : (
            <Folder size={12} aria-hidden="true" />
          )}
          <span>{node.name || node.path}</span>
          <span className="ai-muted">({node.children.length} items)</span>
        </button>
        {expanded ? (
          <ResourceTree
            nodes={node.children}
            label={`${node.name || node.path} contents`}
          />
        ) : null}
      </li>
    )
  }
  return (
    <li className="skills-resource-file">
      {node.kind === 'text' ? (
        <FileText size={12} aria-hidden="true" />
      ) : (
        <File size={12} aria-hidden="true" />
      )}
      <span>{node.name || node.path}</span>
      <span className="ai-muted">
        {resourceKindLabel(node.kind)}
        {node.size !== null ? ` · ${formatBytes(node.size)}` : ''}
      </span>
    </li>
  )
}

function OperationLog({ entries }: { entries: SkillOperationLogEntry[] }) {
  const [open, setOpen] = useState(false)
  const [visible, setVisible] = useState(LOG_PAGE_SIZE)
  return (
    <section className="skills-log" aria-label="Operation log">
      <button
        type="button"
        className="ai-small-button"
        aria-expanded={open}
        onClick={() => setOpen((previous) => !previous)}
      >
        Operation log ({entries.length})
      </button>
      {open ? (
        entries.length === 0 ? (
          <p className="ai-muted">No operations recorded.</p>
        ) : (
          <ul className="skills-log-list">
            {entries.slice(0, visible).map((entry, index) => (
              <li key={`${entry.atMs}-${index}`}>
                <span className="ai-muted">{formatTimestamp(entry.atMs)}</span>{' '}
                <strong>{entry.action}</strong>{' '}
                <span>{entry.outcome}</span> <span>{entry.summary}</span>
                {entry.key ? <code>{entry.key}</code> : null}
              </li>
            ))}
            {entries.length > visible ? (
              <li>
                <button
                  type="button"
                  className="ai-small-button"
                  onClick={() =>
                    setVisible((previous) => previous + LOG_PAGE_SIZE)
                  }
                >
                  Show more log entries
                </button>
              </li>
            ) : null}
          </ul>
        )
      ) : null}
    </section>
  )
}

export function SkillsManager({
  projectRoot = null,
  onDirtyChange,
}: SkillsManagerProps) {
  const [overview, setOverview] = useState<SkillsOverview | null>(null)
  const [loading, setLoading] = useState(true)
  const [loadError, setLoadError] = useState<string | null>(null)
  const [loadAttempt, setLoadAttempt] = useState(0)
  const [trackedProjectRoot, setTrackedProjectRoot] = useState(projectRoot)
  const [pending, setPending] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [errorSource, setErrorSource] = useState<'editor' | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [visibleCandidates, setVisibleCandidates] = useState(CANDIDATE_PAGE_SIZE)
  const [editor, setEditor] = useState<EditorState | null>(null)
  const [confirmDiscard, setConfirmDiscard] = useState(false)
  const [detailKey, setDetailKey] = useState<string | null>(null)
  const [detail, setDetail] = useState<SkillDetail | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)
  const [previewKey, setPreviewKey] = useState<string | null>(null)
  const [preview, setPreview] = useState<SkillPreview | null>(null)
  const [previewLoading, setPreviewLoading] = useState(false)
  const [deleteKey, setDeleteKey] = useState<string | null>(null)
  const [removeRootId, setRemoveRootId] = useState<string | null>(null)
  const [trustEntries, setTrustEntries] = useState<SkillTrustCurrentEntry[] | null>(
    null,
  )
  const [importOpen, setImportOpen] = useState(false)
  const [importPreview, setImportPreview] = useState<SkillImportPreview | null>(null)
  const [importDestination, setImportDestination] =
    useState<SkillImportDestination>('user')
  const [exportState, setExportState] = useState<ExportState | null>(null)

  const previewRequest = useRef(0)
  const detailRequest = useRef(0)
  const rootRemoveConfirmRef = useRef<HTMLButtonElement | null>(null)
  const managerRef = useRef<HTMLDivElement | null>(null)
  const managerAnchorRef = useRef<HTMLHeadingElement | null>(null)
  const errorSummaryRef = useRef<HTMLDivElement | null>(null)
  const lastManagerFocusRef = useRef<HTMLElement | null>(null)
  const masterId = useId()
  const masterHelpId = useId()
  const managerHeadingId = useId()
  const errorSummaryId = useId()
  const importDestinationName = useId()
  const editorContentId = useId()
  const editorEnableId = useId()

  // A project switch starts a fresh overview and discards every transient
  // panel, draft and one-use token tied to the previous project. The App-level
  // close/switch guard (Task 11) runs before this prop changes; this is the
  // manager-side seam that guarantees nothing from the old project survives.
  if (trackedProjectRoot !== projectRoot) {
    setTrackedProjectRoot(projectRoot)
    setLoading(true)
    setLoadError(null)
    setEditor(null)
    setConfirmDiscard(false)
    setErrorSource(null)
    setPreviewKey(null)
    setPreview(null)
    setPreviewLoading(false)
    setDetailKey(null)
    setDetail(null)
    setDetailLoading(false)
    setDeleteKey(null)
    setRemoveRootId(null)
    setImportOpen(false)
    setImportPreview(null)
    setImportDestination('user')
    setExportState(null)
    setTrustEntries(null)
    setError(null)
    setNotice(null)
    setVisibleCandidates(CANDIDATE_PAGE_SIZE)
  }

  useEffect(() => {
    let active = true
    void skillsOverview()
      .then((next) => {
        if (!active) return
        setOverview(next)
        setLoading(false)
      })
      .catch((failure: unknown) => {
        if (!active) return
        setLoadError(errorText(failure))
        setLoading(false)
      })
    return () => {
      active = false
    }
  }, [projectRoot, loadAttempt])

  const busy = pending !== null
  const currentProject = projectRoot ?? overview?.projectRoot ?? null
  const editorDirty =
    editor !== null &&
    (editor.content !== editor.initialContent ||
      editor.enable !== editor.initialEnable)

  useEffect(() => {
    onDirtyChange?.(editorDirty)
  }, [editorDirty, onDirtyChange])

  useEffect(
    () => () => {
      onDirtyChange?.(false)
    },
    [onDirtyChange],
  )

  useEffect(() => {
    if (removeRootId) rootRemoveConfirmRef.current?.focus()
  }, [removeRootId])

  useEffect(() => {
    // Invalidate preview/detail requests from a previous project.
    previewRequest.current += 1
    detailRequest.current += 1
  }, [projectRoot])

  useLayoutEffect(() => {
    const previous = lastManagerFocusRef.current
    const manager = managerRef.current
    if (!previous || !manager) return
    const active = document.activeElement
    const focusInManager = active instanceof Node && manager.contains(active)
    if (focusInManager) {
      if (
        !loading &&
        previous.isConnected &&
        manager.contains(previous)
      ) {
        // The focused control survived the project switch; keep it focused.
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
      // Focus was deliberately moved to another dialog control (tabs or the
      // close button); do not pull it back into the manager.
      return
    }
    if (loading) {
      // The old controls are gone while the new project loads. The manager
      // heading is always mounted, so it is the stable focus anchor.
      managerAnchorRef.current?.focus()
      return
    }
    if (previous.isConnected && manager.contains(previous)) {
      previous.focus()
      return
    }
    managerAnchorRef.current?.focus()
  }, [loading, projectRoot])

  useEffect(() => {
    // Non-editor action failures put focus on the summary so the alert is
    // announced and the user lands on the failure description. Editor save
    // failures keep using aria-invalid + aria-describedby on the textarea.
    if (!error || errorSource === 'editor') return
    errorSummaryRef.current?.focus()
  }, [error, errorSource])

  const trustable = (overview?.candidates ?? []).filter(
    (candidate) =>
      candidate.loadable &&
      !candidate.hardFailure &&
      !candidate.secretFindings &&
      candidate.manifestDigest !== null,
  )

  function clearActionState() {
    setError(null)
    setErrorSource(null)
    setNotice(null)
  }

  async function toggleMaster(enabled: boolean) {
    if (busy) return
    setPending('master')
    clearActionState()
    try {
      const next = await skillsSetMaster(enabled)
      setOverview(next)
      setNotice(
        enabled
          ? 'Agent skills enabled.'
          : 'Agent skills disabled. Existing files and trust pins remain.',
      )
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function reload() {
    if (busy) return
    setPending('reload')
    clearActionState()
    try {
      const next = await skillReload()
      setOverview(next)
      setVisibleCandidates(CANDIDATE_PAGE_SIZE)
      setPreviewKey(null)
      setPreview(null)
      setPreviewLoading(false)
      setDetailKey(null)
      setDetail(null)
      setDetailLoading(false)
      setDeleteKey(null)
      setTrustEntries(null)
      setRemoveRootId(null)
      setImportOpen(false)
      setImportPreview(null)
      setExportState(null)
      setNotice('Reloaded skills from disk.')
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  function openCreate() {
    if (busy || editor) return
    clearActionState()
    setPreviewKey(null)
    setPreview(null)
    setDetailKey(null)
    setDetail(null)
    setEditor({
      mode: 'create',
      key: null,
      name: 'new skill',
      userManaged: true,
      content: NEW_SKILL_TEMPLATE,
      initialContent: NEW_SKILL_TEMPLATE,
      expectedManifestDigest: null,
      enable: false,
      initialEnable: false,
    })
    setConfirmDiscard(false)
  }

  async function openEdit(candidate: SkillCandidate) {
    if (busy || editor) return
    setPending('load-skill')
    clearActionState()
    try {
      const next = await skillDetail(candidate.key)
      const userManaged = candidate.scope === 'user_native'
      setEditor({
        mode: 'edit',
        key: candidate.key,
        name: candidate.name,
        userManaged,
        content: next.skillMd,
        initialContent: next.skillMd,
        expectedManifestDigest: next.manifest.digest,
        enable: userManaged && candidate.enabled,
        initialEnable: userManaged && candidate.enabled,
      })
      setPreviewKey(null)
      setPreview(null)
      setDetailKey(null)
      setDetail(null)
      setConfirmDiscard(false)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  function closeEditor() {
    setEditor(null)
    setConfirmDiscard(false)
    setError(null)
    setErrorSource(null)
  }

  function requestCloseEditor() {
    if (editorDirty) {
      setConfirmDiscard(true)
      return
    }
    closeEditor()
  }

  async function saveEditor() {
    if (!editor || busy) return
    const enable = editor.enable && editor.userManaged
    if (editor.mode === 'edit' && !editor.expectedManifestDigest) {
      setError('Reload the skill and review its digest before saving.')
      setErrorSource('editor')
      return
    }
    setPending('save-skill')
    clearActionState()
    try {
      const next =
        editor.mode === 'create'
          ? await skillCreate({
              scope: 'user',
              content: editor.content,
              enable,
            })
          : await skillUpdate({
              key: editor.key ?? '',
              content: editor.content,
              expectedManifestDigest: editor.expectedManifestDigest ?? '',
              enable,
            })
      setOverview(next)
      setEditor(null)
      setConfirmDiscard(false)
      if (editor.mode === 'create') {
        setNotice(
          enable
            ? 'Saved new SKILL.md and enabled it.'
            : 'Saved new SKILL.md. Review it before enabling.',
        )
      } else {
        setNotice(
          enable
            ? 'Saved and enabled the new SKILL.md digest.'
            : 'Saved SKILL.md. Review the new digest before enabling.',
        )
      }
    } catch (failure) {
      setError(errorText(failure))
      setErrorSource('editor')
    } finally {
      setPending(null)
    }
  }

  async function toggleDetail(candidate: SkillCandidate) {
    if (detailKey === candidate.key) {
      setDetailKey(null)
      setDetail(null)
      setDetailLoading(false)
      return
    }
    setDetailKey(candidate.key)
    setDetail(null)
    setDetailLoading(true)
    setPreviewKey(null)
    setPreview(null)
    setPreviewLoading(false)
    clearActionState()
    const requestId = ++detailRequest.current
    try {
      const next = await skillDetail(candidate.key)
      if (requestId !== detailRequest.current) return
      setDetail(next)
    } catch (failure) {
      if (requestId !== detailRequest.current) return
      setDetailKey(null)
      setError(errorText(failure))
    } finally {
      if (requestId === detailRequest.current) {
        setDetailLoading(false)
      }
    }
  }

  async function openPreview(candidate: SkillCandidate) {
    setPreviewKey(candidate.key)
    setPreview(null)
    setPreviewLoading(true)
    setDetailKey(null)
    setDetail(null)
    setDetailLoading(false)
    clearActionState()
    const requestId = ++previewRequest.current
    try {
      const next = await skillPreview(candidate.key)
      if (requestId !== previewRequest.current) return
      setPreview(next)
    } catch (failure) {
      if (requestId !== previewRequest.current) return
      setPreviewKey(null)
      setError(errorText(failure))
    } finally {
      if (requestId === previewRequest.current) {
        setPreviewLoading(false)
      }
    }
  }

  async function enablePreviewed() {
    if (!preview || !overview || busy) return
    if (!preview.enableable || preview.deliveryLimitExceeded) {
      return
    }
    const wasEnabled =
      overview.candidates.find((candidate) => candidate.key === preview.key)
        ?.enabled === true
    setPending('enable-skill')
    clearActionState()
    try {
      const next = await skillSetEnabled({
        key: preview.key,
        enabled: true,
        expectedManifestDigest: preview.manifestDigest,
      })
      setOverview(next)
      setPreviewKey(null)
      setPreview(null)
      setNotice(
        wasEnabled
          ? `Re-pinned ${preview.name} with digest ${preview.manifestDigest.slice(0, 12)}…`
          : `Enabled ${preview.name} with digest ${preview.manifestDigest.slice(0, 12)}…`,
      )
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function disableSkill(candidate: SkillCandidate) {
    if (busy) return
    setPending('disable-skill')
    clearActionState()
    try {
      const next = await skillSetEnabled({
        key: candidate.key,
        enabled: false,
        expectedManifestDigest: candidate.manifestDigest,
      })
      setOverview(next)
      if (previewKey === candidate.key) {
        setPreviewKey(null)
        setPreview(null)
      }
      setNotice(`Disabled ${candidate.name}.`)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function confirmDelete(candidate: SkillCandidate) {
    if (busy) return
    setPending('delete-skill')
    clearActionState()
    try {
      const next = await skillDelete({
        key: candidate.key,
        expectedManifestDigest: candidate.manifestDigest,
      })
      setOverview(next)
      setDeleteKey(null)
      if (previewKey === candidate.key) {
        setPreviewKey(null)
        setPreview(null)
      }
      if (detailKey === candidate.key) {
        setDetailKey(null)
        setDetail(null)
      }
      setNotice(`Deleted ${candidate.name}.`)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function addRoot(scope: SkillRootScope) {
    if (busy) return
    if (scope === 'project' && !currentProject) return
    setPending('root-add')
    clearActionState()
    try {
      const selection = await pickSkillRoot(scope)
      if (!selection) return
      const next = await skillRootsUpdate({
        action: 'add',
        scope,
        selectionToken: selection.token,
      })
      setOverview(next)
      setNotice(
        `Added read-only ${
          scope === 'project' ? 'project' : 'user-global'
        } root ${selection.label}. Its skills start disabled.`,
      )
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function addSuggestedRoot(item: SkillRootSuggestion) {
    if (busy) return
    if (item.scope === 'project' && !currentProject) return
    setPending('root-add')
    clearActionState()
    try {
      const next = await skillRootsUpdate({
        action: 'add',
        scope: item.scope,
        suggestionId: item.id,
      })
      setOverview(next)
      setNotice(`Added read-only root ${item.label}. Its skills start disabled.`)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function removeRoot(root: SkillRootRecord) {
    if (busy) return
    setPending('root-remove')
    clearActionState()
    try {
      const next = await skillRootsUpdate({
        action: 'remove',
        rootId: root.id,
      })
      setOverview(next)
      setRemoveRootId(null)
      setNotice(`Removed root ${root.label}. Its trust pins were revoked.`)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  function openTrustConfirm() {
    if (!overview || trustable.length === 0) return
    clearActionState()
    setTrustEntries(
      trustable.map((candidate) => ({
        key: candidate.key,
        manifestDigest: candidate.manifestDigest ?? '',
      })),
    )
  }

  async function confirmTrust() {
    if (!trustEntries || busy) return
    setPending('trust')
    clearActionState()
    try {
      const next = await skillTrustCurrent(trustEntries)
      setOverview(next)
      const count = trustEntries.length
      const bundledCount = trustEntries.filter((entry) =>
        isBundledCandidate(overview, entry.key),
      ).length
      const pinnedCount = count - bundledCount
      const preferenceNote = pinnedCount > 0
        ? " Enablement follows each non-bundled skill's stored preference."
        : ''
      setTrustEntries(null)
      setNotice(
        bundledCount > 0
          ? `Trusted ${count} current skill${
              count === 1 ? '' : 's'
            }. ${
              pinnedCount > 0
                ? `${pinnedCount} digest${
                    pinnedCount === 1 ? '' : 's'
                  } pinned; `
                : ''
            }${bundledCount} bundled entr${
              bundledCount === 1 ? 'y' : 'ies'
            } validated under package trust and ${
              bundledCount === 1 ? 'is' : 'are'
            } not individually pinned.${preferenceNote}`
          : `Trusted and pinned ${count} current skill${
              count === 1 ? '' : 's'
            }.${preferenceNote}`,
      )
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  function selectImportDestination(next: SkillImportDestination) {
    if (next === importDestination) return
    setImportDestination(next)
    if (importOpen || importPreview) {
      setImportOpen(false)
      setImportPreview(null)
      clearActionState()
      setNotice(
        'Destination changed. The staged preview and its review token were discarded; choose the folder again.',
      )
    }
  }

  async function startImport() {
    if (busy) return
    setPending('import-preview')
    clearActionState()
    try {
      const selection = await pickSkillImportSource()
      if (!selection) return
      const next = await skillImportPreview({
        sourceToken: selection.token,
        destination: importDestination,
      })
      setImportPreview(next)
      setImportOpen(true)
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function confirmImport() {
    if (!importPreview || !importOpen || busy) return
    if (
      !importPreview.canImport ||
      importPreview.blockingReasons.length > 0 ||
      importPreview.occupiedDestination ||
      importPreview.conflicts.length > 0
    ) {
      return
    }
    setPending('import')
    clearActionState()
    try {
      const next = await skillImport({
        reviewToken: importPreview.reviewToken,
        expectedDigest: importPreview.manifestDigest,
        destination: importPreview.destination,
      })
      const count = importPreview.candidates.length
      setOverview(next)
      setImportOpen(false)
      setImportPreview(null)
      setNotice(
        `Imported ${count} skill${count === 1 ? '' : 's'} as disabled. Review each skill and enable it separately.`,
      )
    } catch (failure) {
      setImportOpen(false)
      setImportPreview(null)
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function startExport(candidate: SkillCandidate) {
    if (busy) return
    setPending('export-preview')
    clearActionState()
    setExportState(null)
    try {
      const selection = await pickSkillExportDestination()
      if (!selection) return
      const result = await skillExport({
        key: candidate.key,
        destinationToken: selection.token,
        acknowledge: false,
      })
      // Under the frozen contract the acknowledge:false call is always a
      // review preflight that returns a token. Anything else is a contract
      // violation; do not invent a success state for it.
      if (!result.reviewToken) {
        setExportState(null)
        setError(
          'The engine did not return an export review token. No files were copied; start the export again.',
        )
        return
      }
      setExportState({
        key: candidate.key,
        name: candidate.name,
        reviewToken: result.reviewToken,
        destinationLabel: result.destinationLabel || selection.label,
        result,
        acknowledge: false,
      })
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function confirmExport() {
    if (!exportState || busy) return
    setPending('export')
    clearActionState()
    try {
      const result = await skillExport({
        key: exportState.key,
        reviewToken: exportState.reviewToken,
        acknowledge: true,
      })
      setExportState(null)
      if (result.status !== 'exported') {
        setError(
          result.message ||
            'The export is still awaiting acknowledgement. No files were copied; start the export again.',
        )
        return
      }
      setNotice(
        `Exported ${result.exportedFiles} files (${formatBytes(
          result.exportedBytes,
        )}) to ${result.destinationLabel}.`,
      )
    } catch (failure) {
      setExportState(null)
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function revealSkill(key: string) {
    if (busy) return
    setPending('reveal')
    clearActionState()
    try {
      await skillReveal(key)
      setNotice('Opened the skill folder in the file manager.')
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setPending(null)
    }
  }

  async function copyPath(path: string) {
    clearActionState()
    if (!navigator.clipboard?.writeText) {
      setError('Clipboard access is unavailable in this environment.')
      return
    }
    try {
      await navigator.clipboard.writeText(path)
      setNotice('Copied the skill base path.')
    } catch (failure) {
      setError(errorText(failure))
    }
  }

  function renderRootSection(
    scope: SkillRootScope,
    title: string,
    sectionLabel: string,
    addLabel: string,
  ) {
    if (!overview) return null
    const roots = overview.roots.filter((root) => root.scope === scope)
    const suggestions = overview.rootSuggestions.filter(
      (item) => item.scope === scope,
    )
    const needsProject = scope === 'project' && !currentProject
    return (
      <section
        key={scope}
        className="skills-section skills-root-section"
        aria-label={sectionLabel}
      >
        <div className="ai-section-head">
          <h3>{title}</h3>
        </div>
        <p className="ai-muted">
          {scope === 'project' ? (
            currentProject ? (
              <>
                Bound to the current canonical project{' '}
                <code>{currentProject}</code>.
              </>
            ) : (
              'No project is open. Open a project to add project-bound roots.'
            )
          ) : (
            'User-global roots apply to every project.'
          )}
        </p>
        <div className="ai-row">
          <button
            type="button"
            className="ai-small-button"
            disabled={busy || needsProject}
            onClick={() => void addRoot(scope)}
          >
            <Plus size={13} aria-hidden="true" /> {addLabel}
          </button>
        </div>
        {roots.length === 0 ? (
          <p className="ai-muted">No roots in this scope.</p>
        ) : (
          <ul className="skills-roots">
            {roots.map((root) => (
              <li key={root.id}>
                <section
                  className="skills-root"
                  aria-label={`${root.label} root`}
                >
                  <div className="skills-root-head">
                    <h4>{root.label}</h4>
                    <span className="skills-badge">
                      {root.scope === 'project'
                        ? 'Bound to this project'
                        : 'Every project'}
                    </span>
                    <span className="skills-badge">
                      {root.optional ? 'Optional' : 'Default (synthesized)'}
                    </span>
                    <span className="skills-badge">
                      {root.readOnly ? 'Read-only' : 'Manager-writable'}
                    </span>
                    {root.available ? null : (
                      <span className="skills-badge is-danger">Unavailable</span>
                    )}
                  </div>
                  <p>
                    <code>{root.path}</code>
                  </p>
                  <p className="ai-muted">
                    {root.scope === 'project'
                      ? `Bound to ${root.projectRoot ?? 'unknown project'}`
                      : 'Applies to every project'}{' '}
                    · {root.skillCount} skill(s) · {root.trustedSkillCount}{' '}
                    trusted
                  </p>
                  {root.kind === 'project_cross_client' ||
                  root.path === '.agents/skills' ? (
                    <p className="ai-muted">
                      Import destination for this project. Skills in this root
                      are read-only in the manager; manager writes go through
                      import only.
                    </p>
                  ) : null}
                  {root.error ? (
                    <p className="ai-error" role="alert">
                      {root.error}
                    </p>
                  ) : null}
                  {root.optional ? (
                    removeRootId === root.id ? (
                      <div
                        className="skills-confirm"
                        role="group"
                        aria-label="Confirm root removal"
                      >
                        <p>
                          Remove <strong>{root.label}</strong>?{' '}
                          {root.trustedSkillCount} skill(s) lose trust and pins.
                          Re-adding it starts with its skills disabled. Files are
                          not deleted.
                        </p>
                        <div className="ai-row">
                          <button
                            ref={rootRemoveConfirmRef}
                            type="button"
                            className="ai-small-button is-danger"
                            disabled={busy}
                            onClick={() => void removeRoot(root)}
                          >
                            Confirm remove root
                          </button>
                          <button
                            type="button"
                            className="ai-small-button"
                            onClick={() => setRemoveRootId(null)}
                          >
                            Cancel
                          </button>
                        </div>
                      </div>
                    ) : (
                      <button
                        type="button"
                        className="ai-small-button"
                        disabled={busy}
                        onClick={() => setRemoveRootId(root.id)}
                      >
                        <Trash2 size={13} aria-hidden="true" /> Remove root…
                      </button>
                    )
                  ) : (
                    <p className="ai-muted">
                      Default roots cannot be removed here.
                    </p>
                  )}
                </section>
              </li>
            ))}
          </ul>
        )}
        <div className="skills-suggestions">
          <h4>Suggested roots</h4>
          {suggestions.length === 0 ? (
            <p className="ai-muted">No suggested roots.</p>
          ) : (
            <ul>
              {suggestions.map((item) => (
                <li key={item.id}>
                  <span>
                    <strong>{item.label}</strong> <code>{item.path}</code>{' '}
                    {item.added ? (
                      <span className="ai-muted">Added</span>
                    ) : item.available ? null : (
                      <span className="ai-muted">
                        Unavailable in this project
                      </span>
                    )}
                  </span>{' '}
                  <button
                    type="button"
                    className="ai-small-button"
                    disabled={
                      busy || item.added || !item.available || needsProject
                    }
                    onClick={() => void addSuggestedRoot(item)}
                  >
                    Add suggested root
                  </button>
                </li>
              ))}
            </ul>
          )}
        </div>
      </section>
    )
  }

  function renderCandidateCard(candidate: SkillCandidate) {
    if (!overview) return null
    const cardPreview = previewKey === candidate.key ? preview : null
    const cardDetail = detailKey === candidate.key ? detail : null
    const previewIsOpen = previewKey === candidate.key
    const detailIsOpen = detailKey === candidate.key
    const cardsBusy = busy
    const userManaged = candidate.scope === 'user_native'
    const cannotEnable = candidate.hardFailure || candidate.secretFindings
    const enableAllowed =
      cardPreview !== null &&
      cardPreview.enableable &&
      !cardPreview.deliveryLimitExceeded
    const badges: string[] = [candidateStatusLabel(candidate.status)]
    if (candidate.secretFindings) badges.push('Secret findings')
    if (cannotEnable || candidate.readOnly) {
      badges.push(cannotEnable ? 'Read-only' : 'Read-only source')
    }
    if (candidate.enabled && candidate.status !== 'active') {
      badges.push('Enabled')
    }
    if (
      !candidate.enabled &&
      candidate.loadable &&
      candidate.status !== 'disabled'
    ) {
      badges.push('Disabled')
    }
    if (!candidate.loadable && !candidate.hardFailure) {
      badges.push('Not loadable')
    }
    if (!candidate.specValid && candidate.status !== 'hard_failure') {
      badges.push('Not spec-valid')
    }
    if (candidate.needsReview && candidate.status !== 'needs_review') {
      badges.push('Needs review')
    }
    if (candidate.trusted) {
      badges.push('Trusted')
    } else if (!candidate.hardFailure) {
      badges.push('Not trusted')
    }
    if (candidate.pinned) badges.push('Pinned digest')
    if (candidate.deliveryLimitExceeded) badges.push('Delivery limit exceeded')
    if (candidate.shadowed && candidate.status !== 'shadowed') {
      badges.push(`Shadowed by ${candidate.shadowedByKey ?? 'another skill'}`)
    }
    if (overview.master) {
      badges.push(
        !cannotEnable && candidate.modelExposed
          ? 'In model catalog'
          : 'Not in model catalog',
      )
      badges.push(
        !cannotEnable && candidate.userSelectable
          ? 'In user picker'
          : 'Not in user picker',
      )
    }
    return (
      <article
        key={candidate.key}
        className="skills-candidate"
        aria-label={`${candidate.name} (${candidate.key})`}
      >
        <div className="skills-candidate-head">
          <h4>{candidate.name}</h4>
          <ul className="skills-badges" aria-label="Candidate status">
            {badges.map((badge) => (
              <li key={badge} className="skills-badge">
                {badge}
              </li>
            ))}
          </ul>
        </div>

        <dl className="skills-meta">
          <div>
            <dt>Key</dt>
            <dd>
              <code>{candidate.key}</code>
            </dd>
          </div>
          <div>
            <dt>Scope</dt>
            <dd>{scopeLabel(candidate.scope)}</dd>
          </div>
          <div>
            <dt>Source</dt>
            <dd>
              {candidate.source}
              {candidate.relativePath ? (
                <>
                  {' '}
                  · <code>{candidate.relativePath}</code>
                </>
              ) : null}
            </dd>
          </div>
          <div>
            <dt>Base directory</dt>
            <dd>
              <code>{candidate.baseDirectory}</code>
            </dd>
          </div>
          <div>
            <dt>Manifest digest</dt>
            <dd>
              <code>{candidate.manifestDigest ?? 'Not available'}</code>
            </dd>
          </div>
          <div>
            <dt>Body digest</dt>
            <dd>
              <code>{candidate.bodyDigest ?? 'Not available'}</code>
            </dd>
          </div>
          <div>
            <dt>License</dt>
            <dd>{candidate.license ?? 'Not declared'}</dd>
          </div>
          <div>
            <dt>Compatibility</dt>
            <dd>{candidate.compatibility ?? 'Not declared'}</dd>
          </div>
          <div>
            <dt>Description</dt>
            <dd>
              {candidate.description || 'No description.'}{' '}
              <span className="ai-muted">
                ({scalarCount(candidate.description)} Unicode characters)
              </span>
            </dd>
          </div>
          <div>
            <dt>Invocation</dt>
            <dd>
              Model:{' '}
              {candidate.invocation.modelInvocable ? 'allowed' : 'hidden'} ·
              User:{' '}
              {candidate.invocation.userInvocable ? 'allowed' : 'hidden'}
            </dd>
          </div>
          <div>
            <dt>Allowed-tools and invocation metadata</dt>
            <dd>Informational — not permissions</dd>
          </div>
        </dl>

        <div className="skills-subsection">
          <h5>Findings</h5>
          <FindingList findings={candidate.findings} />
        </div>
        <div className="skills-subsection">
          <h5>Risk indicators</h5>
          <RiskList risks={candidate.risks} />
        </div>
        <div className="skills-subsection">
          <h5>Resources ({candidate.resourceCount})</h5>
          <ResourceTree
            nodes={candidate.resources}
            label={`Resource tree for ${candidate.name}`}
          />
        </div>

        <div className="ai-row skills-actions">
          <button
            type="button"
            className="ai-small-button"
            disabled={detailIsOpen && detailLoading}
            onClick={() => void toggleDetail(candidate)}
          >
            <FileText size={13} aria-hidden="true" /> View SKILL.md
          </button>
          {candidate.loadable && !cannotEnable ? (
            <button
              type="button"
              className="ai-small-button"
              disabled={cardsBusy}
              onClick={() => void openPreview(candidate)}
            >
              Review skill
            </button>
          ) : null}
          {candidate.enabled && !candidate.hardFailure ? (
            <button
              type="button"
              className="ai-small-button"
              disabled={cardsBusy}
              onClick={() => void disableSkill(candidate)}
            >
              Disable skill
            </button>
          ) : null}
          {userManaged && !cannotEnable ? (
            <button
              type="button"
              className="ai-small-button"
              disabled={cardsBusy || editor !== null}
              onClick={() => void openEdit(candidate)}
            >
              Edit SKILL.md
            </button>
          ) : null}
          {userManaged ? (
            <button
              type="button"
              className="ai-small-button is-danger"
              disabled={cardsBusy}
              onClick={() => setDeleteKey(candidate.key)}
            >
              <Trash2 size={13} aria-hidden="true" /> Delete skill…
            </button>
          ) : null}
          {userManaged ||
          (candidate.loadable && !cannotEnable && candidate.manifestDigest) ? (
            <button
              type="button"
              className="ai-small-button"
              disabled={cardsBusy}
              onClick={() => void startExport(candidate)}
            >
              <Download size={13} aria-hidden="true" /> Export folder…
            </button>
          ) : null}
        </div>

        {deleteKey === candidate.key ? (
          <div
            className="skills-confirm"
            role="group"
            aria-label="Confirm skill deletion"
          >
            <p>
              Delete <strong>{candidate.name}</strong> from user skills? Transcripts
              already containing this skill keep their copy. Existing exports keep their
              own copies. This cannot be undone.
            </p>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button is-danger"
                disabled={cardsBusy}
                onClick={() => void confirmDelete(candidate)}
              >
                Confirm delete skill
              </button>
              <button
                type="button"
                className="ai-small-button"
                onClick={() => setDeleteKey(null)}
              >
                Cancel delete
              </button>
            </div>
          </div>
        ) : null}

        {previewIsOpen && previewLoading ? (
          <p className="ai-muted" role="status">
            Loading preview…
          </p>
        ) : null}
        {previewIsOpen && cardPreview ? (
          <section
            className="skills-panel skills-preview"
            aria-label={`Preview of ${candidate.name}`}
          >
            <div className="ai-section-head">
              <h5>Preview of {candidate.name}</h5>
              <button
                type="button"
                className="ai-small-button"
                onClick={() => {
                  setPreviewKey(null)
                  setPreview(null)
                }}
              >
                Close preview
              </button>
            </div>
            <dl className="skills-meta">
              <div>
                <dt>Manifest digest</dt>
                <dd>
                  <code>{cardPreview.manifestDigest}</code>
                </dd>
              </div>
              <div>
                <dt>Body digest</dt>
                <dd>
                  <code>{cardPreview.bodyDigest}</code>
                </dd>
              </div>
              <div>
                <dt>Base directory</dt>
                <dd>
                  <code>{cardPreview.baseDirectory}</code>
                </dd>
              </div>
              <div>
                <dt>Scope</dt>
                <dd>{scopeLabel(cardPreview.scope)}</dd>
              </div>
              <div>
                <dt>Spec / load status</dt>
                <dd>
                  {cardPreview.specValid ? 'Spec-valid' : 'Not spec-valid'} ·{' '}
                  {cardPreview.loadable ? 'loadable' : 'not loadable'} ·{' '}
                  {cardPreview.enableable ? 'enableable' : 'not enableable'}
                </dd>
              </div>
              <div>
                <dt>Body</dt>
                <dd>
                  {cardPreview.bodyCharacters} Unicode characters
                  {cardPreview.envelopeCharacters !== null
                    ? ` · assembled envelope ${cardPreview.envelopeCharacters}`
                    : ''}
                </dd>
              </div>
            </dl>
            {cardPreview.deliveryLimitExceeded ? (
              <p className="ai-warning">
                The assembled delivery envelope exceeds the limit for this base
                path. This skill cannot be enabled or activated until that is
                resolved.
              </p>
            ) : null}
            <div className="skills-subsection">
              <h5>Findings</h5>
              <FindingList findings={cardPreview.findings} />
            </div>
            <div className="skills-subsection">
              <h5>Risk indicators</h5>
              <RiskList risks={cardPreview.risks} />
            </div>
            <details className="skills-manifest">
              <summary>
                Manifest files ({cardPreview.manifest.files.length})
              </summary>
              <ul>
                {cardPreview.manifest.files.map((file) => (
                  <li key={file.path}>
                    <code>{file.path}</code> · {file.kind} ·{' '}
                    {formatBytes(file.size)} · <code>{file.sha256}</code>
                  </li>
                ))}
              </ul>
            </details>
            {!overview.master ? (
              <p className="ai-warning">
                Agent skills are off, so enabling or pinning this skill will not
                expose it. The pin is kept and the skill becomes available when
                the master switch is on.
              </p>
            ) : null}
            <div className="ai-row">
              <button
                type="button"
                className="ai-primary-button"
                disabled={!enableAllowed || cardsBusy}
                onClick={() => void enablePreviewed()}
              >
                {candidate.enabled
                  ? 'Re-pin with this digest'
                  : 'Enable skill'}
              </button>
            </div>
          </section>
        ) : null}

        {detailIsOpen && detailLoading ? (
          <p className="ai-muted" role="status">
            Loading SKILL.md…
          </p>
        ) : null}
        {detailIsOpen && cardDetail ? (
          <section
            className="skills-panel skills-detail"
            aria-label={`SKILL.md for ${candidate.name}`}
          >
            <div className="ai-section-head">
              <h5>SKILL.md for {candidate.name}</h5>
              <button
                type="button"
                className="ai-small-button"
                onClick={() => {
                  setDetailKey(null)
                  setDetail(null)
                }}
              >
                Close SKILL.md
              </button>
            </div>
            {candidate.hardFailure ? (
              <p className="ai-warning">
                Read-only diagnosis. This candidate cannot be loaded, enabled or
                selected.
              </p>
            ) : null}
            <pre className="skills-skillmd" tabIndex={0}>
              {cardDetail.skillMd}
            </pre>
            <dl className="skills-meta">
              <div>
                <dt>Manifest digest</dt>
                <dd>
                  <code>{cardDetail.manifest.digest}</code>
                </dd>
              </div>
              <div>
                <dt>Base directory</dt>
                <dd>
                  <code>{candidate.baseDirectory}</code>
                </dd>
              </div>
              <div>
                <dt>Body</dt>
                <dd>{cardDetail.bodyCharacters} Unicode characters</dd>
              </div>
            </dl>
            <div className="skills-subsection">
              <h5>Findings</h5>
              <FindingList findings={cardDetail.findings} />
            </div>
            <details className="skills-manifest">
              <summary>
                Manifest files ({cardDetail.manifest.files.length})
              </summary>
              <ul>
                {cardDetail.manifest.files.map((file) => (
                  <li key={file.path}>
                    <code>{file.path}</code> · {file.kind} ·{' '}
                    {formatBytes(file.size)} · <code>{file.sha256}</code>
                  </li>
                ))}
              </ul>
            </details>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button"
                disabled={cardsBusy}
                onClick={() => void revealSkill(candidate.key)}
              >
                Reveal in folder
              </button>
              <button
                type="button"
                className="ai-small-button"
                onClick={() => void copyPath(candidate.baseDirectory)}
              >
                Copy path
              </button>
            </div>
          </section>
        ) : null}
      </article>
    )
  }

  const candidateList = overview?.candidates ?? []
  const shownCandidates = candidateList.slice(0, visibleCandidates)
  const remainingCandidates = candidateList.length - shownCandidates.length
  const importDisabled =
    busy ||
    !importPreview ||
    !importPreview.canImport ||
    importPreview.blockingReasons.length > 0 ||
    importPreview.occupiedDestination ||
    importPreview.conflicts.length > 0
  const exportNeedsAcknowledgement =
    exportState !== null &&
    (exportState.result.requiresAcknowledgement ||
      exportState.result.findings.length > 0 ||
      exportState.result.binaryCount > 0)

  return (
    <div
      ref={managerRef}
      className="skills-manager"
      role="region"
      aria-labelledby={managerHeadingId}
      aria-describedby={
        error && errorSource !== 'editor' ? errorSummaryId : undefined
      }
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
        Skills manager
      </h2>
      {loading ? (
        <p className="ai-muted" role="status">
          Loading skills…
        </p>
      ) : loadError || !overview ? (
        <>
          <div className="skills-error-summary" role="alert">
            {loadError ?? 'The skills overview could not be loaded.'}
          </div>
          <button
            type="button"
            className="ai-small-button"
            onClick={() => {
              setLoading(true)
              setLoadError(null)
              setLoadAttempt((previous) => previous + 1)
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

          <SkillWarnings />

          {overview.warnings.length > 0 ? (
            <details className="skills-engine-notes">
              <summary>
                <TriangleAlert size={12} aria-hidden="true" />
                More safety notes ({overview.warnings.length})
              </summary>
              <ul className="skills-engine-warnings">
                {overview.warnings.map((warning, index) => (
                  <li key={`${warning}-${index}`}>{warning}</li>
                ))}
              </ul>
            </details>
          ) : null}

          <section className="skills-section" aria-label="Master switch">
            <div className="skills-master">
              <input
                id={masterId}
                type="checkbox"
                checked={overview.master}
                disabled={busy}
                aria-describedby={masterHelpId}
                onChange={(event) => void toggleMaster(event.target.checked)}
              />
              <div>
                <label htmlFor={masterId}>
                  <strong>Agent skills</strong>
                </label>
                <p id={masterHelpId} className="ai-muted">
                  This switch only controls model catalog, skill tool and user
                  picker exposure. When off, files, roots, enable/pin, trust and
                  existing pins remain available.
                </p>
              </div>
            </div>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || editor !== null}
                onClick={openCreate}
              >
                <Plus size={13} aria-hidden="true" /> New SKILL.md
              </button>
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || editor !== null}
                onClick={() => void reload()}
              >
                <RefreshCw size={13} aria-hidden="true" /> Reload skills
              </button>
            </div>
          </section>

          {editor ? (
            <section
              className="skills-section skills-editor"
              aria-label={editor.mode === 'create' ? 'New skill editor' : 'Edit skill'}
            >
              <div className="ai-section-head">
                <h3>
                  {editor.mode === 'create'
                    ? 'New SKILL.md'
                    : `Edit SKILL.md — ${editor.name}`}
                </h3>
              </div>
              <p className="ai-muted">
                Destination: User skills (app data). Only user-managed app-data
                skills can be created or edited here; project .agents and .engine
                skills are read-only in the manager.
              </p>
              <label className="ai-field" htmlFor={editorContentId}>
                <span>SKILL.md content</span>
                <textarea
                  id={editorContentId}
                  className="skills-editor-textarea"
                  value={editor.content}
                  disabled={busy}
                  spellCheck={false}
                  autoComplete="off"
                  autoCapitalize="off"
                  aria-invalid={errorSource === 'editor' || undefined}
                  aria-describedby={
                    errorSource === 'editor' ? errorSummaryId : undefined
                  }
                  onChange={(event) => {
                    // Keep the editor error association while the failure is
                    // still displayed. Clearing errorSource here would make
                    // the focus effect treat the still-visible save error as
                    // a new non-editor error and pull focus to the summary.
                    setEditor((previous) =>
                      previous
                        ? { ...previous, content: event.target.value }
                        : previous,
                    )
                  }}
                />
              </label>
              <p className="ai-muted">
                Raw SKILL.md: {scalarCount(editor.content)} Unicode characters
              </p>
              <label className="ai-check" htmlFor={editorEnableId}>
                <input
                  id={editorEnableId}
                  type="checkbox"
                  checked={editor.enable}
                  disabled={busy || !editor.userManaged}
                  onChange={(event) => {
                    // See the textarea above: editor failures keep their
                    // aria-invalid/aria-describedby association until a new
                    // action starts or the editor closes.
                    setEditor((previous) =>
                      previous
                        ? { ...previous, enable: event.target.checked }
                        : previous,
                    )
                  }}
                />
                <span>Enable and pin this saved skill</span>
              </label>
              {!editor.userManaged ? (
                <p className="ai-muted">
                  Only user-managed app-data skills can be enabled from this save.
                </p>
              ) : null}
              {confirmDiscard ? (
                <div
                  className="skills-confirm"
                  role="group"
                  aria-label="Discard unsaved SKILL.md changes"
                >
                  <p>Discard unsaved SKILL.md changes?</p>
                  <div className="ai-row">
                    <button
                      type="button"
                      className="ai-small-button is-danger"
                      onClick={closeEditor}
                    >
                      Discard changes
                    </button>
                    <button
                      type="button"
                      className="ai-small-button"
                      onClick={() => setConfirmDiscard(false)}
                    >
                      Keep editing
                    </button>
                  </div>
                </div>
              ) : null}
              <div className="ai-row">
                <button
                  type="button"
                  className="ai-primary-button"
                  disabled={
                    busy ||
                    (editor.mode === 'edit' &&
                      !editor.expectedManifestDigest)
                  }
                  onClick={() => void saveEditor()}
                >
                  {editor.mode === 'create'
                    ? 'Save as new skill'
                    : 'Save SKILL.md'}
                </button>
                <button
                  type="button"
                  className="ai-small-button"
                  disabled={busy}
                  onClick={requestCloseEditor}
                >
                  Cancel
                </button>
              </div>
            </section>
          ) : null}

          <section className="skills-section" aria-label="Agent exposure">
            <div className="ai-section-head">
              <h3>Agent exposure</h3>
            </div>
            {overview.master ? (
              <>
                <p>
                  Model skill tool:{' '}
                  {overview.modelCatalog.length > 0
                    ? 'available'
                    : 'unavailable (empty catalog)'}
                </p>
                <p>
                  Model catalog: {overview.modelCatalog.length} skill(s) · User
                  picker: {overview.userChoices.length} choice(s)
                </p>
                {overview.modelCatalog.length > 0 ? (
                  <ul className="skills-exposure-list" aria-label="Model catalog">
                    {overview.modelCatalog.map((entry) => (
                      <li key={entry.key}>
                        <strong>{entry.name}</strong> <code>{entry.key}</code>
                        {entry.descriptionTruncated ? (
                          <span className="ai-muted"> · description shortened</span>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="ai-muted">
                    No skill is exposed to the model: enable a model-exposed skill
                    to create the catalog and skill tool.
                  </p>
                )}
                {overview.userChoices.length > 0 ? (
                  <ul className="skills-exposure-list" aria-label="User picker">
                    {overview.userChoices.map((entry) => (
                      <li key={entry.key}>
                        <strong>{entry.name}</strong> <code>{entry.key}</code>
                      </li>
                    ))}
                  </ul>
                ) : (
                  <p className="ai-muted">
                    No user-selectable skills. The picker stays empty until an
                    enabled skill allows user invocation.
                  </p>
                )}
                <p className="ai-muted">
                  Catalog limits: {overview.limits.maxCatalogSkills} skills /{' '}
                  {overview.limits.maxCatalogCharacters} characters. Body limit:{' '}
                  {overview.limits.maxBodyCharacters} characters. Activation
                  envelope limit: {overview.limits.maxEnvelopeCharacters}{' '}
                  characters.
                </p>
              </>
            ) : (
              <p className="ai-warning">
                Agent skills are off. The model skill catalog, skill tool and user
                picker are unavailable, but enable/pin and trust operations remain
                available below.
              </p>
            )}
          </section>

          <div className="skills-root-sections">
            {renderRootSection(
              'project',
              'This project',
              'Project roots',
              'Add project root…',
            )}
            {renderRootSection(
              'user',
              'User-global',
              'User-global roots',
              'Add user root…',
            )}
          </div>

          <section className="skills-section" aria-label="Import skills">
            <div className="ai-section-head">
              <h3>Import a skill folder</h3>
            </div>
            <p className="ai-muted">
              Folder-only import of one skill or a root with nested skill folders.
              Nothing is executed, installed or fetched. Re-importing to an
              occupied destination is refused; Elucid never overwrites an existing
              skill.
            </p>
            <p className="ai-muted">
              Skill imports have no batch undo. To reverse an import, delete the
              imported user-managed skill here, or remove project .agents files
              through the project root.
            </p>
            <fieldset className="skills-destination">
              <legend>Import destination</legend>
              <label className="ai-check">
                <input
                  type="radio"
                  name={importDestinationName}
                  checked={importDestination === 'user'}
                  disabled={busy}
                  onChange={() => selectImportDestination('user')}
                />
                <span>User skills (app data)</span>
              </label>
              <label className="ai-check">
                <input
                  type="radio"
                  name={importDestinationName}
                  checked={importDestination === 'project'}
                  disabled={busy || !currentProject}
                  onChange={() => selectImportDestination('project')}
                />
                <span>This project (.agents/skills)</span>
              </label>
              <p className="ai-muted">
                Choose the destination before previewing. Project .agents skills
                are an import destination only and stay read-only in the manager.
                Changing the destination after preview discards it and requires a
                fresh folder selection.
              </p>
            </fieldset>
            <div className="ai-row">
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || importOpen}
                onClick={() => void startImport()}
              >
                <Upload size={13} aria-hidden="true" /> Import folder…
              </button>
            </div>
            {importOpen && importPreview ? (
              <section
                className="skills-panel skills-import-preview"
                aria-label="Import preview"
              >
                <div className="ai-section-head">
                  <h4>Import preview</h4>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() => {
                      setImportOpen(false)
                      setImportPreview(null)
                    }}
                  >
                    Cancel import
                  </button>
                </div>
                <p>
                  Source: <code>{importPreview.sourceLabel}</code>
                </p>
                <p>
                  Source digest: <code>{importPreview.sourceDigest}</code>
                </p>
                <p>
                  Staged manifest digest:{' '}
                  <code>{importPreview.manifestDigest}</code>
                </p>
                <p>
                  Destination:{' '}
                  {importPreview.destination === 'project'
                    ? 'This project (.agents/skills)'
                    : 'User skills (app data)'}{' '}
                  · fixed for this preview
                </p>
                {importPreview.nestedLayouts.length > 0 ? (
                  <p className="ai-muted">
                    Nested layouts found: {importPreview.nestedLayouts.join(', ')}
                  </p>
                ) : null}
                {importPreview.occupiedDestination ? (
                  <p className="ai-warning">
                    The selected destination is occupied. Elucid never overwrites;
                    import is disabled. Change the destination to discard this
                    preview and choose the folder again.
                  </p>
                ) : null}
                {importPreview.conflicts.length > 0 ? (
                  <ul className="skills-import-conflicts">
                    {importPreview.conflicts.map((conflict, index) => (
                      <li key={`${conflict.path}-${index}`}>
                        <strong>{conflict.name}</strong> at{' '}
                        <code>{conflict.path}</code>: {conflict.reason}
                        {conflict.existingKey ? (
                          <>
                            {' '}
                            (existing key <code>{conflict.existingKey}</code>)
                          </>
                        ) : null}
                      </li>
                    ))}
                  </ul>
                ) : null}
                <div className="skills-subsection">
                  <h4>Staged skills</h4>
                  <ul className="skills-import-candidates">
                    {importPreview.candidates.map((candidate, index) => (
                      <li key={`${candidate.relativePath}-${index}`}>
                        <strong>{candidate.name}</strong>{' '}
                        <code>{candidate.relativePath}</code> · digest{' '}
                        <code>{candidate.manifestDigest}</code> ·{' '}
                        {candidate.specValid ? 'spec-valid' : 'not spec-valid'} ·{' '}
                        {candidate.loadable ? 'loadable' : 'not loadable'}
                        {candidate.findings.length > 0 ? (
                          <FindingList findings={candidate.findings} />
                        ) : null}
                      </li>
                    ))}
                  </ul>
                </div>
                <div className="skills-subsection">
                  <h4>Findings</h4>
                  <FindingList findings={importPreview.findings} />
                </div>
                <div className="skills-subsection">
                  <h4>Staged resources ({importPreview.resourceCount})</h4>
                  <ResourceTree
                    nodes={importPreview.resources}
                    label="Import resource tree"
                  />
                  {importPreview.binaryCount > 0 ? (
                    <p className="ai-muted">
                      {importPreview.binaryCount} binary asset(s) are listed only.
                    </p>
                  ) : null}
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
                <p className="ai-muted">
                  Imported skills always start disabled. Enabling is a separate,
                  digest-bound review for each skill.
                </p>
                <div className="ai-row">
                  <button
                    type="button"
                    className="ai-primary-button"
                    disabled={busy || importDisabled}
                    onClick={() => void confirmImport()}
                  >
                    Import as disabled
                  </button>
                </div>
              </section>
            ) : null}
          </section>

          <section className="skills-section" aria-label="Skills">
            <div className="ai-section-head">
              <h3>Skills ({overview.candidates.length})</h3>
              <button
                type="button"
                className="ai-small-button"
                disabled={busy || trustable.length === 0}
                onClick={openTrustConfirm}
              >
                Trust current skills ({trustable.length})
              </button>
            </div>
            <p className="ai-muted">
              Only user-managed app-data skills can be created, edited, saved or
              deleted here. Project .agents and .engine skills, optional roots,
              user cross-client roots and bundled skills are read-only in the
              manager. Project .agents/skills is an import destination only.
            </p>
            <p className="ai-muted">
              Hard-failure and secret-finding candidates cannot be enabled or
              selected. User-managed ones can still be exported or deleted.
            </p>
            {trustEntries ? (
              <section
                className="skills-panel skills-trust"
                aria-label="Trust current skills"
              >
                <h4>Trust current skills</h4>
                <p>
                  Trust {trustEntries.length} displayed skill(s)? These are the
                  exact digests shown now.
                </p>
                <p className="ai-muted">
                  Non-bundled entries are pinned to the exact digests shown;
                  bundled entries validate under package trust and are not
                  individually pinned.
                </p>
                <p className="ai-muted">
                  Enablement follows each non-bundled skill&apos;s stored
                  preference: a skill that was previously enabled and is awaiting
                  review becomes enabled again when its new manifest is trusted,
                  while a skill without an enabled preference stays disabled.
                </p>
                <p className="ai-muted">
                  The operation is all-or-nothing: if any entry changed, nothing
                  is pinned or trusted.
                </p>
                <ul className="skills-trust-list">
                  {trustEntries.map((entry) => (
                    <li key={entry.key}>
                      <code>{entry.key}</code> · <code>{entry.manifestDigest}</code>
                      {isBundledCandidate(overview, entry.key) ? (
                        <> · bundled (package trust, not individually pinned)</>
                      ) : null}
                    </li>
                  ))}
                </ul>
                <div className="ai-row">
                  <button
                    type="button"
                    className="ai-primary-button"
                    disabled={busy}
                    onClick={() => void confirmTrust()}
                  >
                    Confirm trust current skills
                  </button>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() => setTrustEntries(null)}
                  >
                    Cancel trust
                  </button>
                </div>
              </section>
            ) : null}
            {overview.candidates.length === 0 ? (
              <div className="skills-empty">
                <p className="ai-muted">
                  No skills found. Add a root, import a skill folder, or create a
                  user-managed SKILL.md to get started.
                </p>
              </div>
            ) : (
              <>
                <div className="skills-candidates">
                  {shownCandidates.map((candidate) =>
                    renderCandidateCard(candidate),
                  )}
                </div>
                {remainingCandidates > 0 ? (
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={() =>
                      setVisibleCandidates(
                        (previous) => previous + CANDIDATE_PAGE_SIZE,
                      )
                    }
                  >
                    Show more skills ({remainingCandidates})
                  </button>
                ) : null}
              </>
            )}
          </section>

          {exportState ? (
            <section
              className="skills-panel skills-export"
              aria-label={`Export preview for ${exportState.name}`}
            >
              <div className="ai-section-head">
                <h4>Export preview for {exportState.name}</h4>
                <button
                  type="button"
                  className="ai-small-button"
                  onClick={() => setExportState(null)}
                >
                  Cancel export
                </button>
              </div>
              <p>
                Destination: <code>{exportState.destinationLabel}</code>
              </p>
              <p className="ai-muted">
                Export is a read-only folder copy. It copies every regular file
                byte-for-byte; findings are not removed or modified, and binary
                assets are not text-scanned. Elucid never overwrites existing files
                at the destination; if the destination already contains files,
                choose another folder.
              </p>
              <div className="skills-subsection">
                <h4>Findings</h4>
                <FindingList findings={exportState.result.findings} />
              </div>
              {exportState.result.binaryCount > 0 ? (
                <div className="skills-subsection">
                  <h4>Unscanned binary assets ({exportState.result.binaryCount})</h4>
                  <ul className="skills-export-binaries">
                    {exportState.result.binaryAssets.map((path) => (
                      <li key={path}>
                        <code>{path}</code>
                      </li>
                    ))}
                  </ul>
                </div>
              ) : null}
              {exportNeedsAcknowledgement ? (
                <label className="ai-check">
                  <input
                    type="checkbox"
                    checked={exportState.acknowledge}
                    disabled={busy}
                    onChange={(event) =>
                      setExportState((previous) =>
                        previous
                          ? { ...previous, acknowledge: event.target.checked }
                          : previous,
                      )
                    }
                  />
                  <span>
                    I understand this export may contain secrets or unscanned
                    binaries.
                  </span>
                </label>
              ) : null}
              <div className="ai-row">
                <button
                  type="button"
                  className="ai-primary-button"
                  disabled={
                    busy ||
                    (exportNeedsAcknowledgement && !exportState.acknowledge)
                  }
                  onClick={() => void confirmExport()}
                >
                  Copy files now
                </button>
              </div>
            </section>
          ) : null}

          <OperationLog entries={overview.operationLog} />
          <p className="ai-muted">
            The operation log is bounded and value-free; secret values are never
            logged.
          </p>
        </>
      )}
    </div>
  )
}
