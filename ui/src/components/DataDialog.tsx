import { Dialog } from '@base-ui/react/dialog'
import { Database, Download, RefreshCw, Trash2, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import {
  agentDataUsage,
  deleteAllAgentData,
  deleteAllAgentMemory,
  deleteAllEvidence,
  getDiagnostics,
  getEvidenceUsage,
  getRetentionPolicy,
  localDataStatus,
  purgeRawCheckpoints,
  pruneEvidence,
  setRetentionPolicy,
  workspacePreferences,
  workspaceSetPreferences,
} from '../api'
import type {
  AgentDataUsage,
  AgentDeleteCounts,
  Diagnostics,
  EvidenceUsage,
  PruneReport,
  RetentionPolicy,
  LocalDataStatus,
  WorkspacePreferences,
} from '../types'
import { useDialogFocusReturn } from '../focusReturn'
import { confirmAction } from '../confirm'

export type DataDialogProps = {
  open: boolean
  onOpenChange: (open: boolean) => void
}

function bytes(value: number): string {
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

const AGENT_USAGE_ROWS: Array<[keyof AgentDataUsage, string]> = [
  ['actions', 'Actions'],
  ['steps', 'Steps'],
  ['payloads', 'Payloads'],
  ['runSessions', 'Run sessions'],
  ['answers', 'AI answers'],
  ['agentSessions', 'Agent sessions'],
  ['agentMessages', 'Agent messages'],
  ['agentFileChanges', 'Agent file changes'],
  ['memoryProfiles', 'Memory profiles'],
  ['memoryEntries', 'Memory entries'],
  ['memoryProposals', 'Memory proposals'],
  ['importBatches', 'Import batches'],
  ['importBatchItems', 'Import batch items'],
  ['memoryIndexRows', 'Memory index rows'],
  ['sessionIndexRows', 'Session index rows'],
  ['skillPreferences', 'Skill preferences'],
  ['skillPins', 'Skill pins'],
  ['skillRoots', 'Skill roots'],
  ['stagedPreviews', 'Staged previews'],
  ['stagedTokens', 'Staged tokens'],
]

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The engine reported an unexpected data error.'
}

export function DataDialog({ open, onOpenChange }: DataDialogProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [policy, setPolicy] = useState<RetentionPolicy | null>(null)
  const [days, setDays] = useState('30')
  const [maxGiB, setMaxGiB] = useState('2')
  const [usage, setUsage] = useState<EvidenceUsage | null>(null)
  const [diagnostics, setDiagnostics] = useState<Diagnostics | null>(null)
  const [agentUsage, setAgentUsage] = useState<AgentDataUsage | null>(null)
  const [agentWipe, setAgentWipe] = useState<'memory' | 'data' | null>(null)
  const [agentDeleteReport, setAgentDeleteReport] =
    useState<AgentDeleteCounts | null>(null)
  const [report, setReport] = useState<PruneReport | null>(null)
  const [confirmDelete, setConfirmDelete] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [workspacePrefs, setWorkspacePrefs] = useState<WorkspacePreferences | null>(null)
  const [localData, setLocalData] = useState<LocalDataStatus | null>(null)

  async function updateWorkspacePreference(
    key: keyof WorkspacePreferences,
    value: boolean,
  ) {
    if (!workspacePrefs) return
    const next = { ...workspacePrefs, [key]: value }
    setBusy(true)
    try {
      await workspaceSetPreferences(next)
      setWorkspacePrefs(next)
      setError(null)
    } catch (cause) {
      setError(errorText(cause))
    } finally {
      setBusy(false)
    }
  }

  async function reload() {
    try {
      const [nextPolicy, nextUsage, nextDiagnostics, nextAgentUsage, nextWorkspacePreferences, nextLocalData] =
        await Promise.all([
          getRetentionPolicy(),
          getEvidenceUsage(),
          getDiagnostics(),
          agentDataUsage(),
          workspacePreferences(),
          localDataStatus(),
        ])
      setPolicy(nextPolicy)
      setDays(String(nextPolicy.days))
      setMaxGiB(String(Number((nextPolicy.maxBytes / 1024 ** 3).toFixed(2))))
      setUsage(nextUsage)
      setDiagnostics(nextDiagnostics)
      setAgentUsage(nextAgentUsage)
      setWorkspacePrefs(nextWorkspacePreferences)
      setLocalData(nextLocalData)
      setError(null)
    } catch (failure) {
      setError(errorText(failure))
    }
  }

  useEffect(() => {
    if (!open) return
    let active = true
    Promise.all([
      getRetentionPolicy(),
      getEvidenceUsage(),
      getDiagnostics(),
      agentDataUsage(),
      workspacePreferences(),
      localDataStatus(),
    ])
      .then(([nextPolicy, nextUsage, nextDiagnostics, nextAgentUsage, nextWorkspacePreferences, nextLocalData]) => {
        if (!active) return
        setPolicy(nextPolicy)
        setDays(String(nextPolicy.days))
        setMaxGiB(String(Number((nextPolicy.maxBytes / 1024 ** 3).toFixed(2))))
        setUsage(nextUsage)
        setDiagnostics(nextDiagnostics)
        setAgentUsage(nextAgentUsage)
        setWorkspacePrefs(nextWorkspacePreferences)
        setLocalData(nextLocalData)
        setError(null)
      })
      .catch((failure) => {
        if (active) setError(errorText(failure))
      })
    return () => {
      active = false
    }
  }, [open])

  async function purgeCheckpoints() {
    if (!(await confirmAction('Purge all raw file checkpoint content? This cannot be undone.'))) return
    setBusy(true)
    try {
      await purgeRawCheckpoints()
      await reload()
      setError(null)
    } catch (cause) {
      setError(errorText(cause))
    } finally {
      setBusy(false)
    }
  }

  async function savePolicy() {
    const parsedDays = Number(days)
    const parsedGiB = Number(maxGiB)
    if (!Number.isInteger(parsedDays) || parsedDays < 1 || parsedDays > 3650) {
      setError('Retention days must be a whole number between 1 and 3650.')
      return
    }
    if (!Number.isFinite(parsedGiB) || parsedGiB < 0.0625) {
      setError('The evidence cap must be at least 0.0625 GiB (64 MiB).')
      return
    }
    setBusy(true)
    try {
      const next = await setRetentionPolicy({
        days: parsedDays,
        maxBytes: Math.round(parsedGiB * 1024 ** 3),
      })
      setPolicy(next)
      setError(null)
      await reload()
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setBusy(false)
    }
  }

  async function pruneNow() {
    setBusy(true)
    setError(null)
    try {
      const next = await pruneEvidence()
      setReport(next)
      await reload()
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setBusy(false)
    }
  }

  async function removeAll() {
    setBusy(true)
    setError(null)
    try {
      await deleteAllEvidence(true)
      setConfirmDelete(false)
      setReport(null)
      await reload()
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setBusy(false)
    }
  }

  async function wipeAgentData(kind: 'memory' | 'data') {
    setBusy(true)
    setError(null)
    try {
      const counts =
        kind === 'memory' ? await deleteAllAgentMemory() : await deleteAllAgentData()
      setAgentDeleteReport(counts)
      setAgentWipe(null)
      await reload()
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setBusy(false)
    }
  }

  function downloadDiagnostics() {
    if (!diagnostics) return
    const blob = new Blob([JSON.stringify(diagnostics, null, 2)], {
      type: 'application/json',
    })
    const url = URL.createObjectURL(blob)
    const anchor = document.createElement('a')
    anchor.href = url
    anchor.download = 'engine-diagnostics.json'
    anchor.style.display = 'none'
    document.body.appendChild(anchor)
    anchor.click()
    window.setTimeout(() => {
      anchor.remove()
      URL.revokeObjectURL(url)
    }, 0)
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog"
          aria-label="Data and diagnostics"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <Database size={16} aria-hidden="true" /> Data &amp; diagnostics
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                Evidence, payloads, AI answers and agent history are local. Live project/index
                data and source files are not removed by evidence pruning. Deleting evidence is
                immediate and cannot be undone.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close data and diagnostics">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="data-scroll">
            {policy && usage ? (
              <div className="data-grid">
                <section className="data-card">
                  <h3>Retention</h3>
                  <div className="ai-field-grid">
                    <label className="ai-field">
                      <span>Days</span>
                      <input
                        type="number"
                        min={1}
                        max={3650}
                        value={days}
                        onChange={(event) => setDays(event.target.value)}
                      />
                    </label>
                    <label className="ai-field">
                      <span>Evidence cap (GiB)</span>
                      <input
                        type="number"
                        min={0.0625}
                        step={0.25}
                        value={maxGiB}
                        onChange={(event) => setMaxGiB(event.target.value)}
                      />
                    </label>
                  </div>
                  <p className="ai-muted">
                    Default: 30 days or 2 GiB of evidence, whichever comes first. Pinned
                    actions are protected from pruning.
                  </p>
                  <div className="ai-row">
                    <button
                      type="button"
                      className="ai-primary-button"
                      onClick={() => void savePolicy()}
                      disabled={busy}
                    >
                      Save policy
                    </button>
                  </div>
                </section>
                <section className="data-card">
                  <h3>Current local data</h3>
                  <dl className="data-usage">
                    <div>
                      <dt>Actions / steps</dt>
                      <dd>{usage.actions} / {usage.steps}</dd>
                    </div>
                    <div>
                      <dt>Payloads</dt>
                      <dd>{usage.payloads} · {bytes(usage.payloadBytes)}</dd>
                    </div>
                    <div>
                      <dt>AI answers</dt>
                      <dd>{usage.answers}</dd>
                    </div>
                    <div>
                      <dt>Agent sessions / messages</dt>
                      <dd>
                        {usage.agentSessions} / {usage.agentMessages}
                      </dd>
                    </div>
                    <div>
                      <dt>File checkpoints</dt>
                      <dd>{usage.agentFileChanges}</dd>
                    </div>
                    <div>
                      <dt>Evidence &amp; history</dt>
                      <dd>{bytes(usage.evidenceBytes)}</dd>
                    </div>
                    <div>
                      <dt>Database</dt>
                      <dd>{bytes(usage.databaseBytes)}</dd>
                    </div>
                  </dl>
                  <div className="ai-row">
                    <button
                      type="button"
                      className="ai-small-button"
                      onClick={() => void pruneNow()}
                      disabled={busy}
                    >
                      <RefreshCw size={13} aria-hidden="true" /> Prune now
                    </button>
                    {confirmDelete ? (
                      <>
                        <button
                          type="button"
                          className="ai-small-button is-danger"
                          onClick={() => void removeAll()}
                          disabled={busy}
                        >
                          Confirm delete evidence
                        </button>
                        <button
                          type="button"
                          className="ai-small-button"
                          onClick={() => setConfirmDelete(false)}
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="ai-small-button is-danger"
                        onClick={() => setConfirmDelete(true)}
                        disabled={busy}
                      >
                        <Trash2 size={13} aria-hidden="true" /> Delete all evidence and history
                        (including pinned)
                      </button>
                    )}
                  </div>
                </section>
              </div>
            ) : null}
            {agentUsage ? (
              <section className="data-card agent-data-card">
                <h3>Agent data</h3>
                <fieldset disabled={busy || !workspacePrefs}>
                  <legend>Workspace retention</legend>
                  <label>
                    <input
                      type="checkbox"
                      checked={workspacePrefs?.rememberWorkspace ?? true}
                      onChange={(event) =>
                        void updateWorkspacePreference('rememberWorkspace', event.target.checked)
                      }
                    />
                    Remember workspace
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={workspacePrefs?.rememberTerminalHistory ?? false}
                      onChange={(event) =>
                        void updateWorkspacePreference(
                          'rememberTerminalHistory',
                          event.target.checked,
                        )
                      }
                    />
                    Remember terminal history
                  </label>
                  <label>
                    <input
                      type="checkbox"
                      checked={workspacePrefs?.keepRawFileCheckpoints ?? false}
                      onChange={(event) =>
                        void updateWorkspacePreference(
                          'keepRawFileCheckpoints',
                          event.target.checked,
                        )
                      }
                    />
                    Keep raw file checkpoints
                  </label>
                </fieldset>
                {localData ? (
                  <div className="raw-checkpoint-status">
                    <p>
                      Raw checkpoints: {localData.rawCheckpointCount} (
                      {localData.rawCheckpointBytes} bytes)
                    </p>
                    <button
                      type="button"
                      disabled={busy || localData.rawCheckpointCount === 0}
                      onClick={() => void purgeCheckpoints()}
                    >
                      Purge raw checkpoints
                    </button>
                  </div>
                ) : null}
                <p className="ai-muted">
                  Counts only; no other-project memory or session content is shown here.
                </p>
                <dl className="data-usage">
                  {AGENT_USAGE_ROWS.map(([key, label]) => (
                    <div key={key}>
                      <dt>{label}</dt>
                      <dd>{agentUsage[key]}</dd>
                    </div>
                  ))}
                </dl>
                <div className="ai-row">
                  <button
                    type="button"
                    className="ai-small-button is-danger"
                    disabled={busy}
                    onClick={() => setAgentWipe('memory')}
                  >
                    Delete all agent memory
                  </button>
                  <button
                    type="button"
                    className="ai-small-button is-danger"
                    disabled={busy}
                    onClick={() => setAgentWipe('data')}
                  >
                    Delete all agent data
                  </button>
                </div>
                {agentWipe ? (
                  <div className="agent-wipe-confirm" role="alertdialog" aria-label={`Confirm ${agentWipe === 'memory' ? 'agent memory' : 'agent data'} deletion`}>
                    <h4>
                      {agentWipe === 'memory'
                        ? 'Delete all agent memory?'
                        : 'Delete all agent data?'}
                    </h4>
                    <p>
                      {agentWipe === 'memory'
                        ? 'This removes profiles, entries, proposals and import batches in every project. Sessions, evidence and skill preferences remain.'
                        : 'This is broader than Delete all evidence and Delete all agent memory. It removes every category listed below, including agent sessions, memory, skill preferences/pins and staged previews/tokens.'}
                    </p>
                    <ul>
                      {AGENT_USAGE_ROWS.map(([key, label]) => (
                        <li key={key}>
                          {label}: {agentUsage[key]}
                        </li>
                      ))}
                    </ul>
                    <p>
                      Skill files and roots, optional-root records, app settings,
                      exports/backups and provider/web copies are preserved.
                    </p>
                    <div className="ai-row">
                      <button
                        type="button"
                        className="ai-small-button is-danger"
                        disabled={busy}
                        onClick={() => void wipeAgentData(agentWipe)}
                      >
                        Confirm {agentWipe === 'memory' ? 'memory' : 'full agent-data'} wipe
                      </button>
                      <button
                        type="button"
                        className="ai-small-button"
                        disabled={busy}
                        onClick={() => setAgentWipe(null)}
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                ) : null}
                {agentDeleteReport ? (
                  <pre className="ai-preview-context" aria-label="Agent deletion counts">
                    {JSON.stringify(agentDeleteReport, null, 2)}
                  </pre>
                ) : null}
              </section>
            ) : null}
            {report ? (
              <p className="ai-success" role="status">
                Pruned {report.actions} actions, {report.steps} steps, {report.payloads}{' '}
                payloads, {report.answers} AI answers and {report.agentSessions} agent
                sessions; freed {bytes(report.freedBytes)}.
              </p>
            ) : null}
            {error ? (
              <p className="ai-error" role="alert">
                {error}
              </p>
            ) : null}
            {diagnostics ? (
              <section className="data-card">
                <div className="ai-section-head">
                  <h3>Diagnostics</h3>
                  <button
                    type="button"
                    className="ai-small-button"
                    onClick={downloadDiagnostics}
                  >
                    <Download size={13} aria-hidden="true" /> Export JSON
                  </button>
                </div>
                <p className="ai-muted">
                  Contains versions, provider endpoints/models and counts. It excludes API
                  keys, tokens, captured values, source content and evidence payloads.
                </p>
                <pre className="ai-preview-context data-diagnostics">
                  {JSON.stringify(diagnostics, null, 2)}
                </pre>
              </section>
            ) : null}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
