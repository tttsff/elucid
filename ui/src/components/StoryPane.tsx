import { LoaderCircle, MousePointerClick } from 'lucide-react'
import type { Action, ActionKind, ActionStatus, Stage, StepKind, Story } from '../types'

export type StoryPaneProps = {
  actions: Action[]
  selectedActionId: string | null
  story: Story | null
  selectedStepId: string | null
  error?: string | null
  onSelectAction: (actionId: string) => void
  onSelectStep: (stepId: string) => void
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

const stepKindLabel: Record<StepKind, string> = {
  ui_event: 'UI event',
  http_client: 'HTTP client',
  http_server: 'HTTP server',
  method: 'Method',
  db_query: 'DB query',
  process: 'Process',
  web_socket: 'WebSocket',
  navigation: 'Navigation',
  console: 'Console',
  cache: 'Cache',
  queue_publish: 'Queue publish',
  queue_consume: 'Queue consume',
  cloud_call: 'Cloud call',
  log: 'Log',
  error: 'Error',
  other: 'Other',
}

const stageLabel: Record<Stage, string> = {
  ui: 'UI',
  network: 'Network',
  backend: 'Backend',
  data: 'Data',
  external: 'External',
  cloud: 'Cloud',
  process: 'Process',
  unknown: 'Unknown',
}

function formatDuration(durationMs: number): string {
  if (durationMs < 1000) return `${durationMs} ms`
  if (durationMs < 60_000) {
    return `${(durationMs / 1000).toFixed(durationMs % 1000 === 0 ? 0 : 1)} s`
  }
  const minutes = Math.floor(durationMs / 60_000)
  const seconds = Math.round((durationMs % 60_000) / 1000)
  return `${minutes}m ${seconds}s`
}

export function StoryPane({
  actions,
  selectedActionId,
  story,
  selectedStepId,
  error,
  onSelectAction,
  onSelectStep,
}: StoryPaneProps) {
  const selectedAction =
    actions.find((action) => action.id === selectedActionId) ?? null

  return (
    <section className="pane story-pane" aria-label="Story">
      <header className="pane-header">
        <div>
          <p className="pane-kicker">Observed</p>
          <h2 className="pane-title">Story</h2>
        </div>
        <span className="pane-count">
          {actions.length} {actions.length === 1 ? 'action' : 'actions'}
        </span>
      </header>

      <div className="story-scroll">
        {error ? (
          <p className="inline-error" role="alert">
            {error}
          </p>
        ) : null}

        {actions.length === 0 ? (
          <div className="empty-state">
            <span className="empty-icon" aria-hidden="true">
              <MousePointerClick size={18} />
            </span>
            <h3>No actions yet</h3>
            <p>
              Start a session, open the preview, and click something. Engine will
              follow the request here.
            </p>
          </div>
        ) : (
          <>
            <div className="story-section">
              <div className="story-section-label">Actions</div>
              <ul className="action-list" aria-label="Actions">
                {actions.map((action) => {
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
              <div className="story-section-label">
                {selectedAction
                  ? `Steps · ${selectedAction.label}`
                  : 'Steps'}
              </div>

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
            </div>
          </>
        )}
      </div>
    </section>
  )
}
