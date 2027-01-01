import { Dialog } from '@base-ui/react/dialog'
import {
  CircleAlert,
  CircleCheck,
  CircleSlash,
  Database,
  LoaderCircle,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { Button } from '@/components/ui/button'
import { LanguageServersPanel } from './LanguageServersPanel'
import {
  cancelIndex,
  deleteIndex,
  getIndexReport,
  rebuildIndex,
  setIncludeExcluded,
} from '../api'
import type {
  FileReasonCode,
  FileState,
  IndexReport,
  IndexStage,
  IndexStatus,
  ProviderCapabilities,
  ProviderStatus,
  UcmOrigin,
} from '../types'

export type IndexDialogProps = {
  status: IndexStatus | null
  queryError?: string | null
  projectOpen: boolean
}

type BusyAction = 'rebuild' | 'cancel' | 'delete' | 'include' | null

const FILE_STATES: FileState[] = [
  'parsed',
  'indexed_text',
  'catalogued',
  'excluded',
  'error',
]

const FILE_STATE_LABELS: Record<FileState, string> = {
  parsed: 'Parsed',
  indexed_text: 'Indexed text',
  catalogued: 'Catalogued',
  excluded: 'Excluded',
  error: 'Error',
}

const FILE_REASONS: FileReasonCode[] = [
  'binary',
  'media',
  'archive',
  'oversized',
  'unsupported',
  'vcs_ignore',
  'vendor',
  'user_exclusion',
  'read_error',
  'decode_error',
  'parse_error',
]

const REASON_LABELS: Record<FileReasonCode, string> = {
  binary: 'Binary',
  media: 'Media',
  archive: 'Archive',
  oversized: 'Oversized',
  unsupported: 'Unsupported',
  vcs_ignore: 'VCS ignored',
  vendor: 'Vendor directory',
  user_exclusion: 'User excluded',
  read_error: 'Read error',
  decode_error: 'Decode error',
  parse_error: 'Parse error',
}

const STATE_LABELS: Record<IndexStatus['state'], string> = {
  idle: 'Not indexed',
  running: 'Indexing',
  ready: 'Ready',
  cancelled: 'Cancelled',
  error: 'Error',
}

const STAGE_LABELS: Record<IndexStage, string> = {
  discovering: 'Discovering files',
  extracting: 'Extracting facts',
  resolving: 'Resolving references',
  persisting: 'Writing index',
}

const ORIGIN_LABELS: Record<UcmOrigin, string> = {
  grammar: 'Grammar',
  lsp: 'LSP',
  text: 'Text',
  enrichment: 'Enrichment',
}

const CAPABILITIES: Array<{
  key: keyof ProviderCapabilities
  label: string
}> = [
  { key: 'structure', label: 'Structure' },
  { key: 'symbols', label: 'Symbols' },
  { key: 'references', label: 'References' },
  { key: 'calls', label: 'Calls' },
  { key: 'types', label: 'Types' },
  { key: 'docs', label: 'Docs' },
]

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected error.'
}

function indexTriggerLabel(
  status: IndexStatus | null,
  projectOpen: boolean,
): string {
  if (!projectOpen || !status || status.state === 'idle') return 'Index'
  if (status.state === 'running') {
    if (status.total > 0) {
      return `Indexing ${Math.min(status.completed, status.total)}/${status.total}`
    }
    if (status.stage) return `Indexing · ${STAGE_LABELS[status.stage]}`
    return 'Indexing'
  }
  if (status.state === 'ready') return 'Index ready'
  if (status.state === 'cancelled') return 'Index cancelled'
  return 'Index error'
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

function formatTimestamp(value: number | null): string | null {
  if (value === null) return null
  return new Date(value).toLocaleString()
}

function StateGlyph({ state }: { state: IndexStatus['state'] }) {
  if (state === 'running') {
    return <LoaderCircle size={14} aria-hidden="true" className="index-spin" />
  }
  if (state === 'ready') {
    return <CircleCheck size={14} aria-hidden="true" />
  }
  if (state === 'cancelled') {
    return <CircleSlash size={14} aria-hidden="true" />
  }
  if (state === 'error') {
    return <CircleAlert size={14} aria-hidden="true" />
  }
  return <Database size={14} aria-hidden="true" />
}

function ProviderCard({ provider }: { provider: ProviderStatus }) {
  return (
    <section className="index-provider" aria-label={`Provider ${provider.id}`}>
      <div className="index-provider-angle" aria-hidden="true" />
      <header className="index-provider-header">
        <div>
          <h4 className="index-provider-name">{provider.id}</h4>
          <p className="index-provider-version">
            <span>{provider.version}</span>
            <span aria-hidden="true">·</span>
            <span>{ORIGIN_LABELS[provider.origin]}</span>
          </p>
        </div>
        <div className="index-provider-facts">
          <span>{provider.nodes} nodes</span>
          <span>{provider.edges} edges</span>
        </div>
      </header>
      <p className="index-provider-languages">
        <span className="index-provider-caption">Languages</span>
        {provider.languages.length > 0 ? provider.languages.join(', ') : '—'}
      </p>
      <ul className="index-capability-list" aria-label="Provider capabilities">
        {CAPABILITIES.map(({ key, label }) => {
          const available = provider.capabilities[key]
          return (
            <li
              key={key}
              className={`index-capability${available ? ' is-available' : ''}`}
              aria-label={`${label}: ${available ? 'available' : 'unavailable'}`}
            >
              <span className="index-capability-dot" aria-hidden="true" />
              {label}
            </li>
          )
        })}
      </ul>
    </section>
  )
}

export function IndexDialog({
  status,
  queryError = null,
  projectOpen,
}: IndexDialogProps) {
  const [open, setOpen] = useState(false)
  const [loaded, setLoaded] = useState<{
    key: string
    report: IndexReport | null
    error: string | null
  } | null>(null)
  const [actionError, setActionError] = useState<string | null>(null)
  const [actionBusy, setActionBusy] = useState<BusyAction>(null)
  const [includeOverride, setIncludeOverride] = useState<{
    value: boolean
    base: boolean
  } | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [reloadToken, setReloadToken] = useState(0)

  const state = status?.state ?? 'idle'
  const triggerLabel = indexTriggerLabel(status, projectOpen)
  const reportKey = `${status?.indexedAtMs ?? 'none'}:${status?.state ?? 'none'}:${
    status?.includeExcluded ?? 'none'
  }`
  const requestKey = `${reportKey}:${reloadToken}`
  const report = loaded?.report ?? null
  const reportLoading = open && projectOpen && loaded?.key !== requestKey
  const reportError = loaded?.key === requestKey ? loaded.error : null

  useEffect(() => {
    if (!open || !projectOpen) return
    let active = true
    void getIndexReport()
      .then((next) => {
        if (!active) return
        setLoaded({ key: requestKey, report: next, error: null })
      })
      .catch((error) => {
        if (!active) return
        setLoaded((current) => ({
          key: requestKey,
          report: current?.report ?? null,
          error: errorMessage(error),
        }))
      })
    return () => {
      active = false
    }
  }, [open, projectOpen, requestKey])

  const stateCounts = useMemo(() => {
    const counts: Record<FileState, number> = {
      parsed: 0,
      indexed_text: 0,
      catalogued: 0,
      excluded: 0,
      error: 0,
    }
    for (const file of report?.files ?? []) counts[file.state] += 1
    return counts
  }, [report])

  const reasonCounts = useMemo(() => {
    const counts = new Map<FileReasonCode, number>()
    for (const file of report?.files ?? []) {
      if (file.reason) {
        counts.set(file.reason.code, (counts.get(file.reason.code) ?? 0) + 1)
      }
    }
    return FILE_REASONS.filter((code) => counts.has(code)).map((code) => [
      code,
      counts.get(code) ?? 0,
    ] as const)
  }, [report])

  const statusInclude = status?.includeExcluded ?? report?.includeExcluded ?? false
  const includeChecked =
    includeOverride !== null && includeOverride.base === statusInclude
      ? includeOverride.value
      : statusInclude
  const controlsDisabled = actionBusy !== null || !projectOpen
  const lastCommitted = formatTimestamp(status?.indexedAtMs ?? null)
  const reportIsEmpty =
    report !== null && report.indexedAtMs === null && report.files.length === 0
  const progressPercent =
    status && status.total > 0
      ? Math.min(100, Math.round((status.completed / status.total) * 100))
      : 0

  function handleOpenChange(next: boolean) {
    setOpen(next)
    if (next) {
      setLoaded(null)
    } else {
      setConfirmDelete(false)
      setActionError(null)
    }
  }

  async function runAction(
    kind: Exclude<BusyAction, null>,
    action: () => Promise<void>,
  ) {
    setActionBusy(kind)
    setActionError(null)
    try {
      await action()
    } catch (error) {
      setActionError(errorMessage(error))
    } finally {
      setActionBusy(null)
      setConfirmDelete(false)
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={handleOpenChange}>
      <Dialog.Trigger
        id="index-trigger"
        className="index-trigger"
        disabled={!projectOpen}
        aria-label={triggerLabel}
        aria-busy={state === 'running'}
        data-index-state={state}
        title={queryError ?? status?.error ?? triggerLabel}
      >
        <span className="index-trigger-icon" aria-hidden="true">
          <StateGlyph state={state} />
        </span>
        <span className="index-trigger-label">{triggerLabel}</span>
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Backdrop className="index-dialog-backdrop" />
        <Dialog.Popup className="index-dialog">
          <header className="index-dialog-header">
            <div>
              <p className="pane-kicker">Project index</p>
              <Dialog.Title className="index-dialog-title">Index report</Dialog.Title>
              <Dialog.Description className="index-dialog-description">
                {report?.root ?? status?.root ?? 'No project open'}
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close" title="Close">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>

          <div className="index-dialog-body">
            {queryError ? (
              <p className="index-banner is-warning" role="alert">
                <CircleAlert size={15} aria-hidden="true" />
                Index status polling failed: {queryError}
              </p>
            ) : null}
            {status?.error ? (
              <p className="index-banner is-error" role="alert">
                <CircleAlert size={15} aria-hidden="true" />
                {status.error}
              </p>
            ) : null}
            {status?.watcherError ? (
              <p className="index-banner is-warning" role="status">
                <CircleAlert size={15} aria-hidden="true" />
                File watcher unavailable: {status.watcherError}
              </p>
            ) : null}

            <section className="index-status" aria-label="Index status" aria-live="polite">
              <div className="index-status-row">
                <span
                  className={`index-status-badge is-${state}`}
                  data-state={state}
                >
                  {STATE_LABELS[state]}
                </span>
                {status?.stage ? (
                  <span className="index-status-meta">
                    {STAGE_LABELS[status.stage]}
                  </span>
                ) : null}
                {state === 'running' && status && status.total > 0 ? (
                  <span className="index-status-meta">
                    {Math.min(status.completed, status.total)}/{status.total}
                  </span>
                ) : null}
              </div>
              {state === 'running' ? (
                <div
                  className={`index-progress${status && status.total > 0 ? '' : ' is-indeterminate'}`}
                  role="progressbar"
                  aria-label="Index progress"
                  aria-valuemin={0}
                  aria-valuemax={status && status.total > 0 ? status.total : undefined}
                  aria-valuenow={
                    status && status.total > 0 ? status.completed : undefined
                  }
                  aria-valuetext={status?.stage ? STAGE_LABELS[status.stage] : 'Indexing'}
                >
                  <span
                    style={
                      status && status.total > 0
                        ? { width: `${progressPercent}%` }
                        : undefined
                    }
                  />
                </div>
              ) : null}
              {lastCommitted ? (
                <p className="index-status-meta">Last committed {lastCommitted}</p>
              ) : (
                <p className="index-status-meta">No committed index yet.</p>
              )}
            </section>

            <div
              className="index-controls"
              role="group"
              aria-label="Index controls"
            >
              <Button
                variant="secondary"
                size="sm"
                onClick={() => {
                  setConfirmDelete(false)
                  void runAction('rebuild', rebuildIndex)
                }}
                disabled={controlsDisabled}
              >
                <RefreshCw size={14} aria-hidden="true" />
                {actionBusy === 'rebuild' ? 'Rebuilding…' : 'Rebuild index'}
              </Button>
              {state === 'running' ? (
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() => {
                    setConfirmDelete(false)
                    void runAction('cancel', cancelIndex)
                  }}
                  disabled={controlsDisabled}
                >
                  <CircleSlash size={14} aria-hidden="true" />
                  {actionBusy === 'cancel' ? 'Cancelling…' : 'Cancel index'}
                </Button>
              ) : null}
              <label className="index-include">
                <input
                  type="checkbox"
                  checked={includeChecked}
                  disabled={controlsDisabled}
                  onChange={(event) => {
                    const next = event.target.checked
                    setIncludeOverride({ value: next, base: includeChecked })
                    setConfirmDelete(false)
                    void runAction('include', async () => {
                      try {
                        await setIncludeExcluded(next)
                      } catch (error) {
                        setIncludeOverride(null)
                        throw error
                      }
                    })
                  }}
                />
                <span>Include ignored files</span>
              </label>
              <div className="index-delete">
                {confirmDelete ? (
                  <>
                    <span className="index-delete-prompt" role="status">
                      Delete this project&apos;s index?
                    </span>
                    <Button
                      variant="destructive"
                      size="sm"
                      onClick={() => void runAction('delete', deleteIndex)}
                      disabled={controlsDisabled}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                      {actionBusy === 'delete' ? 'Deleting…' : 'Confirm delete'}
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setConfirmDelete(false)}
                      disabled={controlsDisabled}
                    >
                      Keep index
                    </Button>
                  </>
                ) : (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      setActionError(null)
                      setConfirmDelete(true)
                    }}
                    disabled={controlsDisabled}
                  >
                    <Trash2 size={14} aria-hidden="true" />
                    Delete index
                  </Button>
                )}
              </div>
            </div>

            {actionError ? (
              <p className="index-banner is-error" role="alert">
                <CircleAlert size={15} aria-hidden="true" />
                {actionError}
              </p>
            ) : null}

            <LanguageServersPanel
              active={open && projectOpen}
              revision={reportKey}
              projectRoot={report?.root ?? null}
            />

            <div className="index-report" aria-busy={reportLoading}>
              {reportError ? (
                <div className="index-banner is-error" role="alert">
                  <CircleAlert size={15} aria-hidden="true" />
                  <span>Could not load the index report: {reportError}</span>
                  <Button
                    variant="outline"
                    size="xs"
                    onClick={() => setReloadToken((value) => value + 1)}
                  >
                    Retry report
                  </Button>
                </div>
              ) : null}

              {reportLoading && !report ? (
                <div className="index-loading" role="status">
                  <LoaderCircle size={16} aria-hidden="true" className="index-spin" />
                  Loading index report…
                </div>
              ) : null}

              {!reportLoading && !report && !reportError ? (
                <div className="index-empty" role="status">
                  <h3>No committed index yet.</h3>
                  <p>The index report appears after the first scan finishes.</p>
                </div>
              ) : null}

              {report && reportIsEmpty ? (
                <div className="index-empty" role="status">
                  <h3>No committed index yet.</h3>
                  <p>The index report appears after the first scan finishes.</p>
                </div>
              ) : null}

              {report && !reportIsEmpty ? (
                <>
                  <section className="index-section" aria-label="Report summary">
                    <div className="index-section-heading">
                      <h3>Summary</h3>
                    </div>
                    <ul className="index-counts">
                      <li aria-label={`Files: ${report.files.length}`}>
                        <span>Files</span>
                        <strong>{report.files.length}</strong>
                      </li>
                      <li aria-label={`UCM nodes: ${report.ucmNodes}`}>
                        <span>UCM nodes</span>
                        <strong>{report.ucmNodes}</strong>
                      </li>
                      <li aria-label={`UCM edges: ${report.ucmEdges}`}>
                        <span>UCM edges</span>
                        <strong>{report.ucmEdges}</strong>
                      </li>
                    </ul>
                  </section>

                  <section className="index-section" aria-label="File counts">
                    <div className="index-section-heading">
                      <h3>File counts</h3>
                      <span>{report.files.length} files</span>
                    </div>
                    <ul className="index-counts">
                      {FILE_STATES.map((fileState) => (
                        <li
                          key={fileState}
                          aria-label={`${FILE_STATE_LABELS[fileState]}: ${
                            stateCounts[fileState]
                          }`}
                        >
                          <span>{FILE_STATE_LABELS[fileState]}</span>
                          <strong>{stateCounts[fileState]}</strong>
                        </li>
                      ))}
                    </ul>
                  </section>

                  {reasonCounts.length > 0 ? (
                    <section className="index-section" aria-label="File reasons">
                      <div className="index-section-heading">
                        <h3>Reasons</h3>
                      </div>
                      <ul className="index-reason-list">
                        {reasonCounts.map(([code, count]) => (
                          <li key={code} aria-label={`${REASON_LABELS[code]}: ${count}`}>
                            <span>{REASON_LABELS[code]}</span>
                            <strong>{count}</strong>
                          </li>
                        ))}
                      </ul>
                    </section>
                  ) : null}

                  <section className="index-section" aria-label="Providers">
                    <div className="index-section-heading">
                      <h3>Providers</h3>
                      <span>{report.providers.length}</span>
                    </div>
                    {report.providers.length > 0 ? (
                      <div className="index-provider-list">
                        {report.providers.map((provider) => (
                          <ProviderCard key={provider.id} provider={provider} />
                        ))}
                      </div>
                    ) : (
                      <p className="index-muted">No provider metadata.</p>
                    )}
                  </section>

                  {report.errors.length > 0 ? (
                    <section className="index-section" aria-label="Scan diagnostics">
                      <div className="index-section-heading">
                        <h3>Scan diagnostics</h3>
                        <span>{report.errors.length}</span>
                      </div>
                      <ul className="index-diagnostics">
                        {report.errors.map((error, index) => (
                          <li key={`${error.path ?? 'global'}-${index}`}>
                            <code>{error.path ?? 'global'}</code>
                            <span>{error.message}</span>
                          </li>
                        ))}
                      </ul>
                    </section>
                  ) : null}

                  <section className="index-section" aria-label="Files">
                    <div className="index-section-heading">
                      <h3>Files</h3>
                      <span>{report.files.length}</span>
                    </div>
                    {report.files.length === 0 ? (
                      <p className="index-empty">No files in the committed index.</p>
                    ) : (
                      <div className="index-table-scroll">
                        <table className="index-table" aria-label="Indexed files">
                          <thead>
                            <tr>
                              <th scope="col">File</th>
                              <th scope="col">State</th>
                              <th scope="col">Reason</th>
                              <th scope="col">Language</th>
                              <th scope="col">Size</th>
                              <th scope="col">Hash</th>
                            </tr>
                          </thead>
                          <tbody>
                            {report.files.map((file) => (
                              <tr key={file.relativePath}>
                                <td>
                                  <code className="index-file-path">
                                    {file.relativePath}
                                  </code>
                                </td>
                                <td>
                                  <span
                                    className={`index-file-state is-${file.state}`}
                                    data-state={file.state}
                                  >
                                    {FILE_STATE_LABELS[file.state]}
                                  </span>
                                </td>
                                <td>
                                  {file.reason ? (
                                    <>
                                      <span>
                                        {REASON_LABELS[file.reason.code]}
                                      </span>
                                      {file.reason.detail ? (
                                        <small>{file.reason.detail}</small>
                                      ) : null}
                                    </>
                                  ) : (
                                    '—'
                                  )}
                                </td>
                                <td>{file.language ?? '—'}</td>
                                <td>{formatBytes(file.size)}</td>
                                <td>
                                  {file.fileHash ? (
                                    <code
                                      className="index-file-hash"
                                      title={file.fileHash}
                                    >
                                      {file.fileHash}
                                    </code>
                                  ) : (
                                    '—'
                                  )}
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    )}
                  </section>
                </>
              ) : null}
            </div>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
