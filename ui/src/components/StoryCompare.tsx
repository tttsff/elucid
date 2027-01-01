import { Dialog } from '@base-ui/react/dialog'
import { GitCompareArrows, LoaderCircle, X } from 'lucide-react'
import { useEffect, useState } from 'react'
import { compareStories } from '../api'
import { useDialogFocusReturn } from '../focusReturn'
import type { Action, ComparedStep, StepRuns, StoryComparison, TimingChange } from '../types'
import { formatDuration, stageLabel, stepKindLabel } from './storyLabels'
import './story-checks.css'

export type StoryCompareProps = {
  actions: Action[]
  selectedAction: Action
  onOpenStep: (actionId: string, stepId: string) => void
}

type Pair = { before: string; after: string }
type Change = { tone: 'danger' | 'warning' | 'success' | 'info'; text: string }

/** The selected action and the closest run of the same action, oldest first. */
function defaultPair(actions: Action[], selected: Action): Pair {
  const others = actions.filter((action) => action.id !== selected.id)
  const sameLabel = others.filter((action) => action.label === selected.label)
  const candidates = sameLabel.length > 0 ? sameLabel : others
  const earlier = candidates
    .filter((action) => action.startedAtMs <= selected.startedAtMs)
    .sort((left, right) => right.startedAtMs - left.startedAtMs)[0]
  if (earlier) return { before: earlier.id, after: selected.id }
  const later = candidates.sort((left, right) => left.startedAtMs - right.startedAtMs)[0]
  return { before: selected.id, after: later?.id ?? selected.id }
}

function signed(value: number, unit: (absolute: number) => string): string {
  return `${value < 0 ? '−' : '+'}${unit(Math.abs(value))}`
}

function timingText(timing: TimingChange, deltaMs: number): Change[] {
  if (timing === 'unchanged') return []
  return [
    {
      tone: timing === 'slower' ? 'warning' : 'success',
      text: `${timing === 'slower' ? 'Slower' : 'Faster'} ${signed(deltaMs, formatDuration)}`,
    },
  ]
}

function changesFor(row: ComparedStep): Change[] {
  const { before, after } = row
  const changes: Change[] = []
  if (row.newErrors.length > 0) changes.push({ tone: 'danger', text: 'New error' })
  if (!after) changes.push({ tone: 'warning', text: 'Missing' })
  if (!before) changes.push({ tone: 'info', text: 'New step' })
  if (!before || !after) return changes
  if (after.errors.length > row.newErrors.length) {
    changes.push({ tone: 'danger', text: 'Still failing' })
  }
  if (row.goneErrors.length > 0) changes.push({ tone: 'success', text: 'Error gone' })
  changes.push(...timingText(row.timing, after.totalDurationMs - before.totalDurationMs))
  const runs = after.count - before.count
  if (runs !== 0) {
    const isQuery = row.kind === 'db_query'
    const one = Math.abs(runs) === 1
    const noun = isQuery ? (one ? 'query' : 'queries') : one ? 'run' : 'runs'
    changes.push({
      tone: !isQuery ? 'info' : runs > 0 ? 'warning' : 'success',
      text: signed(runs, (count) => `${count} ${noun}`),
    })
  }
  return changes
}

function actionOption(action: Action): string {
  const details = [new Date(action.startedAtMs).toLocaleString()]
  if (action.durationMs !== null) details.push(formatDuration(action.durationMs))
  if (action.status !== 'completed') details.push(action.status)
  return `${action.label} · ${details.join(' · ')}`
}

function errorText(error: unknown): string {
  if (typeof error === 'string') return error
  return error instanceof Error ? error.message : 'The Stories could not be compared.'
}

function RunsCell({
  side,
  runs,
  onOpen,
}: {
  side: 'Before' | 'After'
  runs: StepRuns | null
  onOpen: (stepId: string) => void
}) {
  if (!runs) return <td className="story-compare-absent">Not recorded</td>
  const place = runs.source ? `${runs.source.path}:${runs.source.startLine}` : 'Show step'
  return (
    <td>
      <span>
        {runs.count > 1 ? `×${runs.count} · ` : ''}
        {formatDuration(runs.totalDurationMs)}
      </span>
      {runs.errors.map((error) => (
        <span key={error} className="story-compare-error">
          {error}
        </span>
      ))}
      <button
        type="button"
        className="story-check-link"
        aria-label={`${side}: ${place}`}
        onClick={() => onOpen(runs.stepId)}
      >
        {place}
      </button>
    </td>
  )
}

function ComparisonResult({
  comparison,
  onOpenStep,
}: {
  comparison: StoryComparison
  onOpenStep: StoryCompareProps['onOpenStep']
}) {
  const [showAll, setShowAll] = useState(false)
  const { before, after, rows } = comparison
  const changed = rows.filter((row) => changesFor(row).length > 0)
  const newErrors = rows.reduce((total, row) => total + row.newErrors.length, 0)
  const missing = rows.filter((row) => !row.after).length
  const durations = [before.action.durationMs, after.action.durationMs]
  const [beforeMs, afterMs] = durations
  const totalTiming =
    beforeMs !== null && afterMs !== null
      ? (timingText(comparison.timing, afterMs - beforeMs)[0]?.text ?? 'No clear change')
      : 'Not finished'
  const shown = showAll ? rows : changed
  const notes = [
    before.action.label !== after.action.label
      ? 'These are different actions, so many steps can differ.'
      : null,
    before.action.status === 'running' || after.action.status === 'running'
      ? 'One Story is still running, so steps can be missing for now.'
      : null,
  ].filter((note) => note !== null)

  return (
    <>
      {notes.map((note) => (
        <p key={note} className="ai-warning">
          {note}
        </p>
      ))}
      <dl className="story-compare-summary">
        <div data-tone={newErrors > 0 ? 'danger' : undefined}>
          <dt>New errors</dt>
          <dd>{newErrors}</dd>
        </div>
        <div data-tone={missing > 0 ? 'warning' : undefined}>
          <dt>Missing steps</dt>
          <dd>{missing}</dd>
        </div>
        <div>
          <dt>Database queries</dt>
          <dd>
            {before.queries} → {after.queries}
          </dd>
        </div>
        <div>
          <dt>Total time</dt>
          <dd>
            {durations.map((ms) => (ms === null ? '–' : formatDuration(ms))).join(' → ')}
            <small>{totalTiming}</small>
          </dd>
        </div>
      </dl>
      <div className="story-filter-pills" role="group" aria-label="Filter compared steps">
        <button
          type="button"
          className={`story-filter-pill${showAll ? '' : ' is-active'}`}
          aria-pressed={!showAll}
          onClick={() => setShowAll(false)}
        >
          Changes ({changed.length})
        </button>
        <button
          type="button"
          className={`story-filter-pill${showAll ? ' is-active' : ''}`}
          aria-pressed={showAll}
          onClick={() => setShowAll(true)}
        >
          All steps ({rows.length})
        </button>
      </div>
      {shown.length === 0 ? (
        <p className="story-compare-empty" role="status">
          {rows.length === 0
            ? 'No steps were recorded in either Story.'
            : 'No clear differences between these Stories.'}
        </p>
      ) : (
        <table className="story-compare-table" aria-label="Compared steps">
          <thead>
            <tr>
              <th scope="col">Step</th>
              <th scope="col">Before</th>
              <th scope="col">After</th>
              <th scope="col">Change</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((row) => (
              <tr key={`${row.kind}:${row.before?.stepId}:${row.after?.stepId}`}>
                <th scope="row">
                  <span className="story-compare-kind">
                    {stageLabel[row.stage]} · {stepKindLabel[row.kind]}
                  </span>
                  <span className="story-compare-title">{row.title}</span>
                </th>
                <RunsCell
                  side="Before"
                  runs={row.before}
                  onOpen={(stepId) => onOpenStep(before.action.id, stepId)}
                />
                <RunsCell
                  side="After"
                  runs={row.after}
                  onOpen={(stepId) => onOpenStep(after.action.id, stepId)}
                />
                <td className="story-compare-changes">
                  {changesFor(row).map((change) => (
                    <span key={change.text} className="story-change" data-tone={change.tone}>
                      {change.text}
                    </span>
                  ))}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <p className="ai-muted">
        Each Story is a single run. A time difference is marked only when it is at least{' '}
        {comparison.timingMinDeltaMs} ms and {comparison.timingMinPercent}%. Run the action
        again to confirm it.
      </p>
    </>
  )
}

export function StoryCompare({ actions, selectedAction, onOpenStep }: StoryCompareProps) {
  const { popupRef, finalFocus } = useDialogFocusReturn()
  const [pair, setPair] = useState<Pair | null>(null)
  const [result, setResult] = useState<{
    pair: Pair
    comparison: StoryComparison | null
    error: string | null
  } | null>(null)
  const status = (id: string | undefined) => actions.find((action) => action.id === id)?.status
  const beforeStatus = status(pair?.before)
  const afterStatus = status(pair?.after)

  // A running Story gains steps, so compare again once its status changes.
  useEffect(() => {
    if (!pair || pair.before === pair.after) return
    let active = true
    void compareStories(pair.before, pair.after)
      .then((comparison) => {
        if (active) setResult({ pair, comparison, error: null })
      })
      .catch((error) => {
        if (active) setResult({ pair, comparison: null, error: errorText(error) })
      })
    return () => {
      active = false
    }
  }, [pair, beforeStatus, afterStatus])

  const current = result?.pair === pair ? result : null
  const picker = (side: keyof Pair, label: string) => (
    <label className="ai-field">
      <span>{label}</span>
      <select
        value={pair?.[side]}
        onChange={(event) => {
          const id = event.target.value
          setPair((value) => value && { ...value, [side]: id })
        }}
      >
        {actions.map((action) => (
          <option key={action.id} value={action.id}>
            {actionOption(action)}
          </option>
        ))}
      </select>
    </label>
  )

  return (
    <Dialog.Root
      open={pair !== null}
      onOpenChange={(open) => setPair(open ? defaultPair(actions, selectedAction) : null)}
    >
      <Dialog.Trigger
        className="ai-inline-button"
        title="Compare this Story with another run"
      >
        Compare
      </Dialog.Trigger>
      <Dialog.Portal>
        <Dialog.Backdrop className="ai-backdrop" />
        <Dialog.Popup
          ref={popupRef}
          finalFocus={finalFocus}
          className="palette data-dialog story-compare"
        >
          <header className="keymap-head">
            <div>
              <Dialog.Title className="keymap-title">
                <GitCompareArrows size={16} aria-hidden="true" /> Compare Stories
              </Dialog.Title>
              <Dialog.Description className="keymap-description">
                See what changed between two recorded runs. Nothing leaves your computer.
              </Dialog.Description>
            </div>
            <Dialog.Close className="palette-close" aria-label="Close Story comparison">
              <X size={14} aria-hidden="true" />
            </Dialog.Close>
          </header>
          <div className="data-scroll story-compare-body">
            <div className="ai-field-grid">
              {picker('before', 'Before')}
              {picker('after', 'After')}
            </div>
            {pair?.before === pair?.after ? (
              <p className="story-compare-empty" role="status">
                Choose two different Stories.
              </p>
            ) : !current ? (
              <p className="story-compare-empty" role="status">
                <LoaderCircle className="spin" size={14} aria-hidden="true" /> Comparing…
              </p>
            ) : current.comparison ? (
              <ComparisonResult
                comparison={current.comparison}
                onOpenStep={(actionId, stepId) => {
                  setPair(null)
                  onOpenStep(actionId, stepId)
                }}
              />
            ) : (
              <p className="ai-error" role="alert">
                {current.error ??
                  'One of these Stories is no longer stored. Choose another one.'}
              </p>
            )}
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  )
}
