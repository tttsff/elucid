import { FolderOpen, LoaderCircle, Minimize2,
  Pin, MousePointerClick } from 'lucide-react'
import { useEffect, useMemo, useState } from 'react'
import { readPayload } from '../api'
import { PaneCollapseButton } from './PaneChrome'
import { StoryCompare } from './StoryCompare'
import { StoryExportDialog } from './StoryExportDialog'
import { StoryQueryWarnings } from './StoryQueryWarnings'
import { formatDuration, stageLabel, stepKindLabel } from './storyLabels'
import type {
  Action,
  ActionKind,
  ActionStatus,
  AiTarget,
  Payload,
  StepKind,
  Story,
  StoryTarget,
} from '../types'

export type StoryPaneProps = {
  actions: Action[]
  selectedActionId: string | null
  story: Story | null
  selectedStepId: string | null
  error?: string | null
  onSelectAction: (actionId: string) => void
  onSelectStep: (stepId: string) => void
  onExplain?: (target: AiTarget) => void
  onCreateTest?: (actionId: string) => void
  onSendToAgent?: (target: StoryTarget) => void
  pinnedActionIds?: ReadonlySet<string>
  onTogglePin?: (actionId: string, pinned: boolean) => void
  projectOpen?: boolean
  projectRoot?: string | null
  onFocusProject?: () => void
  onCollapse?: () => void
  collapseDisabled?: boolean
  hidden?: boolean
}

const actionKindLabel: Record<ActionKind, string> = {
  ui: 'UI',
  inbound_request: 'Inbound request',
  command: 'Command',
  background: 'Background',
  other: 'Other',
}

const actionStatusLabel: Record<ActionStatus, string> = {
  running: 'Running',
  completed: 'Completed',
  failed: 'Failed',
}

const BACKEND_STEP_KINDS: StepKind[] = [
  'http_server',
  'method',
  'db_query',
  'cache',
  'queue_publish',
  'queue_consume',
  'cloud_call',
  'process',
  'error',
  'other',
]

export function StoryPane({
  actions,
  selectedActionId,
  story,
  selectedStepId,
  error,
  onSelectAction,
  onSelectStep,
  onExplain,
  onCreateTest,
  onSendToAgent,
  pinnedActionIds,
  onTogglePin,
  projectOpen = true,
  projectRoot = null,
  onFocusProject,
  onCollapse,
  collapseDisabled = false,
  hidden = false,
}: StoryPaneProps) {
  const [actionFilter, setActionFilter] = useState('')
  const [statusFilter, setStatusFilter] = useState<'all' | 'error' | 'pinned'>('all')
  const [exportOpen, setExportOpen] = useState(false)
  const filteredActions = useMemo(() => {
    const q = actionFilter.trim().toLowerCase()
    return actions.filter((action) => {
      if (statusFilter === 'error' && action.status !== 'failed') return false
      if (statusFilter === 'pinned' && !pinnedActionIds?.has(action.id)) return false
      if (!q) return true
      return (
        action.label.toLowerCase().includes(q) ||
        action.kind.toLowerCase().includes(q) ||
        action.status.toLowerCase().includes(q)
      )
    })
  }, [actions, actionFilter, statusFilter, pinnedActionIds])
  const errorCount = useMemo(
    () => actions.filter((action) => action.status === 'failed').length,
    [actions],
  )
  const pinnedCount = useMemo(
    () => (pinnedActionIds ? actions.filter((action) => pinnedActionIds.has(action.id)).length : 0),
    [actions, pinnedActionIds],
  )
  const selectedAction =
    actions.find((action) => action.id === selectedActionId) ?? null
  const selectedStoryStep =
    selectedStepId !== null && story !== null
      ? (story.steps.find((item) => item.step.id === selectedStepId) ?? null)
      : null
  const selectedStep = selectedStoryStep?.step ?? null
  const selectedValues = selectedStep?.values ?? []
  const reactComponent =
    typeof selectedStep?.attributes['react.component'] === 'string'
      ? selectedStep.attributes['react.component']
      : null
  const reactHandler =
    typeof selectedStep?.attributes['react.handler'] === 'string'
      ? selectedStep.attributes['react.handler']
      : null
  const reactStack =
    typeof selectedStep?.attributes['react.stack'] === 'string'
      ? selectedStep.attributes['react.stack']
      : null
  const selectedValueHashes = selectedValues
    .filter((value) => !value.binary && value.hash)
    .map((value) => value.hash)
    .join('|')
  const [payloads, setPayloads] = useState<Record<string, Payload | null>>({})
  useEffect(() => {
    if (!selectedValueHashes) return
    let active = true
    const hashes = selectedValueHashes.split('|').filter(Boolean)
    void Promise.all(
      hashes.map(async (hash) => {
        try {
          return [hash, await readPayload(hash)] as const
        } catch {
          return [hash, null] as const
        }
      }),
    ).then((entries) => {
      if (!active) return
      setPayloads((current) => {
        const next = { ...current }
        for (const [hash, payload] of entries) next[hash] = payload
        return next
      })
    })
    return () => {
      active = false
    }
  }, [selectedValueHashes])
  const selectedHasBackendTrace =
    selectedStep !== null &&
    story !== null &&
    story.steps.some(
      (item) =>
        item.step.traceId === selectedStep.traceId &&
        BACKEND_STEP_KINDS.includes(item.step.kind),
    )

  return (
    <section className="pane story-pane" aria-label="Story" hidden={hidden}>
      <header className="pane-header">
        <div>
          <p className="pane-kicker">Observed</p>
          <h2 className="pane-title">Story</h2>
        </div>
        <div className="pane-header-actions">
          <span className="pane-count">
            {actions.length} {actions.length === 1 ? 'action' : 'actions'}
          </span>
          {projectOpen ? (
            <button
              type="button"
              className="story-export-button"
              onClick={() => setExportOpen(true)}
            >
              Other agents
            </button>
          ) : null}
          {onCollapse ? (
            <PaneCollapseButton
              label="Observed Story"
              icon={<Minimize2 size={14} aria-hidden="true" />}
              onCollapse={onCollapse}
              disabled={collapseDisabled}
            />
          ) : null}
        </div>
      </header>

      <div className="story-scroll">
        {error ? (
          <p className="inline-error" role="alert">
            {error}
          </p>
        ) : null}

        {!projectOpen && actions.length === 0 ? (
          <div className="empty-state welcome-state">
            <span className="empty-icon" aria-hidden="true">
              <FolderOpen size={18} />
            </span>
            <h3>Open a project to begin</h3>
            <p>
              Elucid follows a real UI action through the network, backend code, data
              and external calls — beside the source it came from. Nothing runs until
              you confirm a plan.
            </p>
            <ol className="welcome-steps">
              <li>Choose a local project folder.</li>
              <li>Review and confirm the detected run plan, or start a command manually.</li>
              <li>Open the preview, click a control, and inspect the observed Story.</li>
              <li>Select a step to explain it with AI — only after you consent for remote providers.</li>
            </ol>
            {onFocusProject ? (
              <button
                type="button"
                className="ai-primary-button"
                onClick={onFocusProject}
              >
                Choose a project folder
              </button>
            ) : null}
            <p className="welcome-hint">
              Keyboard: <kbd>?</kbd> shortcuts · <kbd>Space f</kbd> or{' '}
              <kbd>Mod+K</kbd> search · <kbd>Space a</kbd> AI
            </p>
          </div>
        ) : actions.length === 0 ? (
          <div className="empty-state">
            <span className="empty-icon" aria-hidden="true">
              <MousePointerClick size={18} />
            </span>
            <h3>No actions yet</h3>
            <p>
              Start a session, open the preview, and click something. Elucid will
              follow the request here.
            </p>
          </div>
        ) : (
          <>
            <div className="story-section">
              <div className="story-section-label story-section-label-row">
                <span>Actions</span>
                {actions.length > 1 ? (
                  <div className="story-filter-pills" role="group" aria-label="Filter actions">
                    <button
                      type="button"
                      className={`story-filter-pill${statusFilter === 'all' ? ' is-active' : ''}`}
                      onClick={() => setStatusFilter('all')}
                    >
                      All
                    </button>
                    {errorCount > 0 ? (
                      <button
                        type="button"
                        className={`story-filter-pill is-error${statusFilter === 'error' ? ' is-active' : ''}`}
                        onClick={() => setStatusFilter((c) => (c === 'error' ? 'all' : 'error'))}
                      >
                        Errors ({errorCount})
                      </button>
                    ) : null}
                    {pinnedCount > 0 ? (
                      <button
                        type="button"
                        className={`story-filter-pill${statusFilter === 'pinned' ? ' is-active' : ''}`}
                        onClick={() => setStatusFilter((c) => (c === 'pinned' ? 'all' : 'pinned'))}
                      >
                        Pinned ({pinnedCount})
                      </button>
                    ) : null}
                  </div>
                ) : null}
              </div>
              {actions.length > 3 ? (
                <div className="story-filter-bar">
                  <input
                    type="search"
                    value={actionFilter}
                    onChange={(event) => setActionFilter(event.target.value)}
                    placeholder="Filter actions…"
                    aria-label="Filter observed actions"
                  />
                </div>
              ) : null}
              <ul className="action-list" aria-label="Actions">
                {filteredActions.map((action) => {
                  const selected = action.id === selectedActionId
                  return (
                    <li key={action.id}>
                      <button
                        type="button"
                        className="action-row"
                        data-action-id={action.id}
                        data-status={action.status}
                        aria-pressed={selected}
                        onClick={() => onSelectAction(action.id)}
                      >
                        <span className="action-dot" aria-hidden="true" />
                        <span className="action-label">{action.label}</span>
                        <span className="action-meta">
                          <span className="action-kind">
                            {actionKindLabel[action.kind]}
                          </span>
                          <span className="action-status">
                            {actionStatusLabel[action.status]}
                          </span>
                          {action.durationMs !== null ? (
                            <span>{formatDuration(action.durationMs)}</span>
                          ) : null}
                        </span>
                      </button>
                    </li>
                  )
                })}
              </ul>
            </div>

            <div className="story-section steps-section">
              <div className="story-section-label story-section-label-row">
                <span>
                  {selectedAction
                    ? `Steps · ${selectedAction.label}`
                    : 'Steps'}
                </span>
                <div className="story-section-actions">
                  {selectedAction && actions.length > 1 ? (
                    <StoryCompare
                      actions={actions}
                      selectedAction={selectedAction}
                      onOpenStep={(actionId, stepId) => {
                        onSelectAction(actionId)
                        onSelectStep(stepId)
                      }}
                    />
                  ) : null}
                  {selectedAction && onTogglePin ? (
                    <button
                      type="button"
                      className={`ai-inline-button${pinnedActionIds?.has(selectedAction.id) ? ' is-pinned' : ''}`}
                      aria-pressed={pinnedActionIds?.has(selectedAction.id) ?? false}
                      onClick={() =>
                        onTogglePin(
                          selectedAction.id,
                          !(pinnedActionIds?.has(selectedAction.id) ?? false),
                        )
                      }
                      title={
                        pinnedActionIds?.has(selectedAction.id)
                          ? 'Unpin action (retention may clean it up)'
                          : 'Pin action so retention cleanup keeps it'
                      }
                    >
                      <Pin size={12} aria-hidden="true" />{' '}
                      {pinnedActionIds?.has(selectedAction.id) ? 'Pinned' : 'Pin'}
                    </button>
                  ) : null}
                  {selectedAction && onExplain ? (
                    <button
                      type="button"
                      className="ai-inline-button"
                      onClick={() =>
                        onExplain({ kind: 'action', actionId: selectedAction.id })
                      }
                      title="Explain this action with AI"
                    >
                      Explain action
                    </button>
                  ) : null}
                  {selectedAction && onCreateTest ? (
                    <button
                      type="button"
                      className="ai-inline-button"
                      onClick={() => onCreateTest(selectedAction.id)}
                      title="Create a test from this Story"
                    >
                      Create test
                    </button>
                  ) : null}
                  {selectedAction && onSendToAgent ? (
                    <button
                      type="button"
                      className="ai-inline-button"
                      onClick={() =>
                        onSendToAgent({
                          kind: 'action',
                          actionId: selectedAction.id,
                        })
                      }
                      title="Add this Story to your next agent message"
                    >
                      Send to agent
                    </button>
                  ) : null}
                </div>
              </div>

              {selectedAction && story ? (
                <StoryQueryWarnings
                  key={projectRoot}
                  story={story}
                  projectRoot={projectRoot}
                  onSelectStep={onSelectStep}
                />
              ) : null}

              {!selectedAction ? (
                <div className="empty-state compact">
                  Select an action to inspect its tree.
                </div>
              ) : !story ? (
                <div className="empty-state compact" role="status">
                  <LoaderCircle className="spin" size={16} aria-hidden="true" />
                  <span>Reading story…</span>
                </div>
              ) : story.steps.length === 0 ? (
                <div className="empty-state compact" role="status">
                  No steps recorded for this action yet.
                </div>
              ) : (
                <ul className="step-list" aria-label="Story steps">
                  {story.steps.map((storyStep) => {
                    const step = storyStep.step
                    const location = step.source ?? step.callSite
                    const selected = step.id === selectedStepId
                    const inferredLinks =
                      step.links?.filter((link) => link.provenance === 'inferred') ?? []
                    return (
                      <li key={step.id}>
                        <button
                          type="button"
                          className="story-step"
                          data-stage={step.stage}
                          data-depth={storyStep.depth}
                          data-step-id={step.id}
                          aria-pressed={selected}
                          onClick={() => onSelectStep(step.id)}
                          style={{
                            paddingLeft: `${12 + storyStep.depth * 18}px`,
                          }}
                        >
                          <span className="step-rail" aria-hidden="true" />
                          <span className="step-content">
                            <span className="step-meta">
                              <span className="stage-label">
                                {stageLabel[step.stage]}
                              </span>
                              <span className="kind-label">
                                {stepKindLabel[step.kind]}
                              </span>
                              {inferredLinks.length > 0 ? (
                                <span
                                  className="link-label"
                                  title={inferredLinks
                                    .map((link) => link.reason)
                                    .filter(Boolean)
                                    .join('; ')}
                                >
                                  inferred link
                                </span>
                              ) : null}
                              <span>{formatDuration(step.durationMs)}</span>
                            </span>
                            <span className="step-title">{storyStep.title}</span>
                            <span className="step-provenance">
                              <span>{`observed · ${step.sourceResolution}`}</span>
                              {location ? (
                                <span className="step-location">
                                  {`${location.path}:${location.startLine}`}
                                </span>
                              ) : null}
                            </span>
                          </span>
                        </button>
                      </li>
                    )
                  })}
                </ul>
              )}

              {selectedStep ? (
                <section className="step-detail" aria-label="Selected step detail">
                  <div className="step-detail-header">
                    <span className="story-section-label">Selected step</span>
                    <span className="step-detail-resolution">
                      Source: {selectedStep.sourceResolution}
                    </span>
                    {selectedStep.source?.ucmNodeId ? (
                      <span className="step-detail-ucm">UCM linked</span>
                    ) : null}
                    {selectedActionId && onExplain ? (
                      <button
                        type="button"
                        className="ai-inline-button"
                        onClick={() =>
                          onExplain({
                            kind: 'step',
                            actionId: selectedActionId,
                            stepId: selectedStep.id,
                          })
                        }
                        title="Explain this step with AI"
                      >
                        Explain step
                      </button>
                    ) : null}
                    {selectedActionId && onSendToAgent ? (
                      <button
                        type="button"
                        className="ai-inline-button"
                        onClick={() =>
                          onSendToAgent({
                            kind: 'step',
                            actionId: selectedActionId,
                            stepId: selectedStep.id,
                          })
                        }
                        title="Add this step to your next agent message"
                      >
                        Send step to agent
                      </button>
                    ) : null}
                  </div>
                  <h3 className="step-detail-title">
                    {selectedStoryStep?.title ?? selectedStep.name}
                  </h3>
                  {selectedStep.kind === 'http_client' && !selectedHasBackendTrace ? (
                    <p className="step-detail-note">
                      No backend trace observed in this trace.
                    </p>
                  ) : null}
                  {reactComponent || reactHandler ? (
                    <div className="step-detail-section">
                      <h4>React</h4>
                      {reactComponent ? (
                        <p className="react-detail">
                          Component: <code>{reactComponent}</code>
                        </p>
                      ) : null}
                      {reactHandler ? (
                        <p className="react-detail">
                          Handler: <code>{reactHandler}</code>
                        </p>
                      ) : null}
                      {reactStack ? (
                        <p className="react-stack">Stack: {reactStack}</p>
                      ) : null}
                    </div>
                  ) : null}
                  {selectedStep.links && selectedStep.links.length > 0 ? (
                    <div className="step-detail-section">
                      <h4>Links</h4>
                      <ul className="step-detail-links">
                        {selectedStep.links.map((link) => (
                          <li key={`${link.traceId}:${link.spanId}`}>
                            <span className="link-provenance">{link.provenance}</span>
                            <span>
                              {link.traceId.slice(0, 8)}/{link.spanId}
                            </span>
                            {link.reason ? <span>{link.reason}</span> : null}
                            {link.confidence !== null ? (
                              <span>confidence {link.confidence}</span>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : null}
                  {selectedStep.frames.length > 0 ? (
                    <div className="step-detail-section">
                      <h4>Frames</h4>
                      <ul className="step-detail-frames">
                        {selectedStep.frames
                          .filter((frame) => frame.isApplication)
                          .map((frame, index) => (
                            <li key={`${frame.file}:${frame.line}:${index}`}>
                              <span>{frame.function ?? '<anonymous>'}</span>
                              <span>
                                {frame.file}:{frame.line}:{frame.column}
                              </span>
                            </li>
                          ))}
                      </ul>
                      {selectedStep.frames.some((frame) => !frame.isApplication) ? (
                        <details className="library-frames">
                          <summary>
                            {selectedStep.frames.filter((frame) => !frame.isApplication).length}{' '}
                            library frames
                          </summary>
                          <ul className="step-detail-frames">
                            {selectedStep.frames
                              .filter((frame) => !frame.isApplication)
                              .map((frame, index) => (
                                <li key={`${frame.file}:${frame.line}:${index}`}>
                                  <span>{frame.function ?? '<anonymous>'}</span>
                                  <span>
                                    {frame.file}:{frame.line}:{frame.column}
                                  </span>
                                </li>
                              ))}
                          </ul>
                        </details>
                      ) : null}
                    </div>
                  ) : null}
                  {selectedValues.length > 0 ? (
                    <div className="step-detail-section">
                      <h4>Values</h4>
                      <ul className="step-values">
                        {selectedValues.map((value) => {
                          const payload = value.hash ? payloads[value.hash] : undefined
                          const text =
                            payload && !value.binary
                              ? new TextDecoder().decode(
                                  new Uint8Array(payload.content),
                                )
                              : null
                          return (
                            <li
                              key={`${value.label ?? value.mediaType ?? 'value'}:${value.hash}:${value.size}`}
                            >
                              <div className="value-head">
                                <span>{value.label ?? 'value'}</span>
                                <span>
                                  {value.mediaType ?? 'unknown media'} ·{' '}
                                  {value.size} bytes
                                </span>
                                {value.redaction !== 'clean' ? (
                                  <span className="value-redaction">
                                    {value.redaction}
                                  </span>
                                ) : null}
                                {value.truncated ? (
                                  <span className="value-truncated">
                                    truncated
                                  </span>
                                ) : null}
                              </div>
                              {value.binary ? (
                                <p className="value-note">
                                  Binary content is metadata-only.
                                </p>
                              ) : text !== null ? (
                                <pre>{text}</pre>
                              ) : (
                                <p className="value-note">
                                  {payload === undefined
                                    ? 'Loading payload…'
                                    : 'Payload unavailable.'}
                                </p>
                              )}
                            </li>
                          )
                        })}
                      </ul>
                    </div>
                  ) : null}
                  {selectedStep.rawEvidence ? (
                    <details className="raw-evidence">
                      <summary>
                        Raw evidence
                        {selectedStep.rawEvidence.truncated ? (
                          <span className="raw-truncated">truncated</span>
                        ) : null}
                      </summary>
                      <p className="raw-meta">
                        {selectedStep.rawEvidence.source} ·{' '}
                        {selectedStep.rawEvidence.receivedAtMs}
                      </p>
                      <pre>{JSON.stringify(selectedStep.rawEvidence.payload, null, 2)}</pre>
                    </details>
                  ) : (
                    <p className="step-detail-note">Raw evidence was not recorded.</p>
                  )}
                </section>
              ) : null}
            </div>
          </>
        )}
      </div>
      <StoryExportDialog open={exportOpen} onOpenChange={setExportOpen} />
    </section>
  )
}
