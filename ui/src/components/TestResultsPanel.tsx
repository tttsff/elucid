import { useEffect, useId, useMemo, useRef, useState } from 'react'
import {
  Circle,
  CircleAlert,
  CircleCheck,
  CircleMinus,
  CircleStop,
  CircleX,
  Clock,
  LoaderCircle,
  TriangleAlert,
} from 'lucide-react'
import type {
  TestCoverageSummary,
  TestLocation,
  TestResult,
  TestRunRequest,
  TestRunStatus,
  TestRunSummary,
} from '../types'
import {
  TEST_OUTPUT_DISPLAY_LIMIT,
  TEST_OUTPUT_DISPLAY_MARKER,
  TEST_RECENT_RUN_LIMIT,
  type TestRunView,
} from '../testing/types'
import { TEST_STATUS_LABELS, TestStatusGlyph } from './TestTree'
import { Button } from './ui/button'

export type TestResultsPanelProps = {
  runs: TestRunView[]
  selectedRun: TestRunView | null
  selectedRunId: string | null
  selectedTestId: string | null
  loadingRun: boolean
  error: string | null
  labelFor: (itemId: string) => string
  onSelectRun: (runId: string) => void
  onSelectTest: (itemId: string) => void
  onOpenLocation: (
    path: string,
    line: number | null,
    column: number | null,
  ) => void
  canRerunFailed?: boolean
  rerunFailedReason?: string | null
  canStop?: boolean
  onRerunFailed?: () => void
  onStop?: () => void
}

const ANSI_PATTERN = new RegExp(
  `[${String.fromCharCode(0x1b)}${String.fromCharCode(0x9b)}][[\\]()#;?]*(?:[0-9]{1,4}(?:;[0-9]{0,4})*)?[0-9A-PRZcf-nqry=><]`,
  'g',
)

// oxlint-disable-next-line react/only-export-components
export function stripTestAnsi(text: string): string {
  return text.replace(ANSI_PATTERN, '')
}

// oxlint-disable-next-line react/only-export-components
export function isSafeTestSourcePath(path: string): boolean {
  if (!path || path.includes('\0')) return false
  if (path.startsWith('/') || path.startsWith('\\')) return false
  if (/^[A-Za-z]:/.test(path)) return false
  return !path
    .split(/[\\/]+/)
    .some((segment) => segment === '..')
}

function formatTestDuration(durationMs: number | null): string | null {
  if (
    durationMs === null ||
    !Number.isFinite(durationMs) ||
    durationMs < 0
  ) {
    return null
  }
  if (durationMs < 1000) return `${Math.round(durationMs)} ms`
  if (durationMs < 60_000) return `${(durationMs / 1000).toFixed(1)} s`
  const minutes = Math.floor(durationMs / 60_000)
  const seconds = Math.floor((durationMs % 60_000) / 1000)
  return `${minutes} m ${seconds} s`
}

function testRunStatusLabel(status: TestRunStatus): string {
  switch (status) {
    case 'queued':
      return 'Queued'
    case 'running':
      return 'Running'
    case 'cancelling':
      return 'Stopping'
    case 'passed':
      return 'Passed'
    case 'failed':
      return 'Failed'
    case 'noTests':
      return 'No tests ran'
    case 'incomplete':
      return 'Incomplete'
    case 'cancelled':
      return 'Stopped'
    case 'errored':
      return 'Error'
  }
}

function runStatusClass(status: TestRunStatus): string {
  switch (status) {
    case 'passed':
      return 'is-success'
    case 'failed':
    case 'errored':
      return 'is-danger'
    case 'noTests':
    case 'incomplete':
    case 'cancelled':
      return 'is-warning'
    default:
      return 'is-info'
  }
}

function RunStatusGlyph({ status }: { status: TestRunStatus }) {
  switch (status) {
    case 'queued':
      return <Clock size={15} aria-hidden="true" />
    case 'running':
    case 'cancelling':
      return <LoaderCircle size={15} className="spin" aria-hidden="true" />
    case 'passed':
      return <CircleCheck size={15} aria-hidden="true" />
    case 'failed':
      return <CircleX size={15} aria-hidden="true" />
    case 'noTests':
      return <CircleMinus size={15} aria-hidden="true" />
    case 'incomplete':
      return <CircleAlert size={15} aria-hidden="true" />
    case 'cancelled':
      return <CircleStop size={15} aria-hidden="true" />
    case 'errored':
      return <TriangleAlert size={15} aria-hidden="true" />
  }
}

function isActiveRun(run: TestRunView): boolean {
  return (
    run.info.state === 'queued' ||
    run.info.state === 'running' ||
    run.info.state === 'cancelling'
  )
}

function boundedRecentRuns(runs: TestRunView[]): TestRunView[] {
  const active = runs.filter((run) => isActiveRun(run))
  const finished = runs
    .filter((run) => !isActiveRun(run))
    .sort((a, b) => b.info.startSequence - a.info.startSequence)
    .slice(0, TEST_RECENT_RUN_LIMIT)
  const kept = [...active, ...finished].sort(
    (a, b) => b.info.startSequence - a.info.startSequence,
  )
  return kept
}

function bpsPercent(bps: number | null): string {
  if (bps === null || !Number.isFinite(bps)) return '—'
  return `${(bps / 100).toFixed(1)}%`
}

function runCounts(summary: TestRunSummary): string {
  const parts: string[] = []
  if (summary.failed > 0) parts.push(`${summary.failed} failed`)
  if (summary.errored > 0) {
    parts.push(`${summary.errored} error${summary.errored === 1 ? '' : 's'}`)
  }
  if (summary.passed > 0) parts.push(`${summary.passed} passed`)
  if (summary.skipped > 0) parts.push(`${summary.skipped} skipped`)
  if (summary.cancelled > 0) parts.push(`${summary.cancelled} stopped`)
  parts.push(`${summary.total} test${summary.total === 1 ? '' : 's'}`)
  return parts.join(' · ')
}

function resultCounts(results: TestResult[]): string {
  if (results.length === 0) return ''
  const counts: Record<string, number> = {}
  for (const result of results) {
    counts[result.status] = (counts[result.status] ?? 0) + 1
  }
  const parts: string[] = []
  if (counts.failed) parts.push(`${counts.failed} failed`)
  if (counts.errored) {
    parts.push(`${counts.errored} error${counts.errored === 1 ? '' : 's'}`)
  }
  if (counts.passed) parts.push(`${counts.passed} passed`)
  if (counts.skipped) parts.push(`${counts.skipped} skipped`)
  if (counts.cancelled) parts.push(`${counts.cancelled} stopped`)
  if (counts.queued) parts.push(`${counts.queued} queued`)
  if (counts.running) parts.push(`${counts.running} running`)
  if (counts.notRun) parts.push(`${counts.notRun} not run`)
  return `${parts.join(' · ')} · ${results.length} test${
    results.length === 1 ? '' : 's'
  }`
}

function scopeSummary(
  request: TestRunRequest,
  labelFor: (itemId: string) => string,
): string {
  const { scope } = request
  switch (scope.type) {
    case 'all':
      return 'All tests'
    case 'file':
      return `File ${scope.file}`
    case 'items':
      return scope.itemIds.length === 1
        ? labelFor(scope.itemIds[0])
        : `${scope.itemIds.length} selected tests`
    case 'failed':
      return `${scope.itemIds.length} failed test${
        scope.itemIds.length === 1 ? '' : 's'
      }`
  }
}

function locationLabel(location: TestLocation): string {
  const line = location.line && location.line > 0 ? location.line : null
  const column =
    line !== null && location.column && location.column > 0
      ? location.column
      : null
  if (line === null) return location.file
  return column === null
    ? `${location.file}:${line}`
    : `${location.file}:${line}:${column}`
}

function validatedLocation(
  location: TestLocation | null,
): { location: TestLocation; line: number | null; column: number | null } | null {
  if (!location || !isSafeTestSourcePath(location.file)) return null
  const line = location.line && location.line > 0 ? location.line : null
  const column =
    line !== null && location.column && location.column > 0
      ? location.column
      : null
  return { location, line, column }
}

function firstLine(text: string): string {
  const line = stripTestAnsi(text).split(/\r?\n/)[0] ?? ''
  return line.length > 140 ? `${line.slice(0, 137)}…` : line
}

function boundedResultText(text: string): string {
  if (text.length <= TEST_OUTPUT_DISPLAY_LIMIT) return text
  let start = text.length - TEST_OUTPUT_DISPLAY_LIMIT
  const code = text.charCodeAt(start)
  const before = text.charCodeAt(start - 1)
  if (
    code >= 0xdc00 &&
    code <= 0xdfff &&
    before >= 0xd800 &&
    before <= 0xdbff
  ) {
    start += 1
  }
  return TEST_OUTPUT_DISPLAY_MARKER + text.slice(start)
}

function CoverageMeter({
  label,
  bps,
}: {
  label: string
  bps: number | null
}) {
  const percent = bpsPercent(bps)
  const numeric =
    bps === null || !Number.isFinite(bps)
      ? undefined
      : Math.min(100, Math.max(0, bps / 100))
  return (
    <div className="test-coverage-row">
      <span className="test-coverage-label">{label}</span>
      <div
        className="test-coverage-meter"
        role="progressbar"
        aria-label={`${label} coverage`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={numeric}
        aria-valuetext={percent}
      >
        <span
          className="test-coverage-fill"
          aria-hidden="true"
          style={{ width: `${numeric ?? 0}%` }}
        />
      </div>
      <span className="test-coverage-value">
        {percent}
        <span className="test-coverage-detail"> · — covered / — total</span>
      </span>
    </div>
  )
}

function CoverageSummary({ coverage }: { coverage: TestCoverageSummary }) {
  return (
    <div className="test-coverage">
      <CoverageMeter label="Statements" bps={coverage.statementsBps} />
      <CoverageMeter label="Lines" bps={coverage.linesBps} />
      <CoverageMeter label="Branches" bps={coverage.branchesBps} />
      <CoverageMeter label="Functions" bps={coverage.functionsBps} />
    </div>
  )
}

function OutputRegion({
  summary,
  text,
  label,
  emptyText,
}: {
  summary: string
  text: string
  label: string
  emptyText: string
}) {
  const preRef = useRef<HTMLPreElement | null>(null)
  const [atBottom, setAtBottom] = useState(true)

  useEffect(() => {
    const pre = preRef.current
    if (!pre || !atBottom) return
    pre.scrollTop = pre.scrollHeight
  }, [atBottom, text])

  function handleScroll() {
    const pre = preRef.current
    if (!pre) return
    const remaining =
      pre.scrollHeight - pre.scrollTop - pre.clientHeight
    setAtBottom(remaining <= 4)
  }

  function jumpToLatest() {
    const pre = preRef.current
    if (!pre) return
    pre.scrollTop = pre.scrollHeight
    setAtBottom(true)
  }

  return (
    <details className="test-output">
      <summary>{summary}</summary>
      {text ? (
        <>
          {!atBottom ? (
            <div className="test-output-jump">
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={jumpToLatest}
              >
                Jump to latest
              </Button>
            </div>
          ) : null}
          <pre
            ref={preRef}
            tabIndex={0}
            aria-label={label}
            className="test-output-pre"
            onScroll={handleScroll}
          >
            {stripTestAnsi(text)}
          </pre>
        </>
      ) : (
        <p className="test-results-muted">{emptyText}</p>
      )}
    </details>
  )
}

export function TestResultsPanel({
  runs,
  selectedRun,
  selectedRunId,
  selectedTestId,
  loadingRun,
  error,
  labelFor,
  onSelectRun,
  onSelectTest,
  onOpenLocation,
  canRerunFailed = false,
  rerunFailedReason = null,
  canStop = false,
  onRerunFailed,
  onStop,
}: TestResultsPanelProps) {
  const recentId = useId()
  const rerunReasonId = useId()
  const recentRuns = useMemo(() => boundedRecentRuns(runs), [runs])
  const displayRun =
    selectedRun ??
    recentRuns.find((run) => run.info.runId === selectedRunId) ??
    recentRuns[0] ??
    null
  const displayRunId = displayRun?.info.runId ?? selectedRunId ?? ''
  const selectedResult = useMemo<TestResult | null>(() => {
    if (!displayRun || selectedTestId === null) return null
    return (
      displayRun.results.find(
        (result) => result.itemId === selectedTestId,
      ) ?? null
    )
  }, [displayRun, selectedTestId])
  const failures = displayRun
    ? displayRun.results.filter(
        (result) =>
          result.status === 'failed' || result.status === 'errored',
      )
    : []
  const showLoading = loadingRun
  const showCoverage = displayRun?.profileKind === 'coverage'
  const isActive = displayRun ? isActiveRun(displayRun) : false
  const [now, setNow] = useState(() => Date.now())

  useEffect(() => {
    if (!isActive) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [isActive, displayRun?.info.runId])

  if (!displayRun) {
    if (showLoading || (selectedRunId !== null && error === null)) {
      return (
        <section className="test-results" aria-label="Test Results">
          <div className="test-results-empty" role="status">
            <LoaderCircle className="spin" size={16} aria-hidden="true" />
            <h4>Loading run results…</h4>
          </div>
        </section>
      )
    }
    return (
      <section className="test-results" aria-label="Test Results">
        {error ? (
          <div className="test-results-error" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{error}</span>
            {selectedRunId ? (
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={() => onSelectRun(selectedRunId)}
              >
                Retry
              </Button>
            ) : null}
          </div>
        ) : null}
        {recentRuns.length === 0 ? (
          <div className="test-results-empty" role="status">
            <Circle size={16} aria-hidden="true" />
            <h4>No test runs yet</h4>
            <p>Start tests from the Tests view to see their results here.</p>
          </div>
        ) : (
          <div className="test-results-empty" role="status">
            <h4>No test run selected</h4>
          </div>
        )}
      </section>
    )
  }

  const run = displayRun.info
  const duration =
    run.durationMs ??
    (run.endedAtMs !== null
      ? run.endedAtMs - run.startedAtMs
      : isActive
        ? Math.max(0, now - run.startedAtMs)
        : null)
  const durationText = formatTestDuration(duration)
  const showProgress = isActive
  const progress = displayRun.progress
  const runErrors = [
    ...new Set(
      [run.resultError, run.error].filter(
        (value): value is string => value !== null,
      ),
    ),
  ]
  const showReportError = run.resultError !== null
  const sourceLocation = selectedResult?.location ?? null
  const sourceValid = validatedLocation(sourceLocation)

  return (
    <section className="test-results" aria-label="Test Results">
      <header className="test-results-head">
        <label className="test-results-recent" htmlFor={recentId}>
          <span className="test-results-recent-label">Recent runs</span>
          <select
            id={recentId}
            className="test-filter-select"
            value={displayRunId}
            onChange={(event) => onSelectRun(event.target.value)}
          >
            {recentRuns.map((candidate) => (
              <option key={candidate.info.runId} value={candidate.info.runId}>
                {candidate.info.label} —{' '}
                {testRunStatusLabel(candidate.info.state)}
              </option>
            ))}
          </select>
        </label>
        <div className="test-results-actions">
          {onRerunFailed ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!canRerunFailed}
              aria-describedby={
                rerunFailedReason ? rerunReasonId : undefined
              }
              title={rerunFailedReason ?? 'Rerun failed tests'}
              onClick={onRerunFailed}
            >
              Rerun Failed
            </Button>
          ) : null}
          {onStop ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={!canStop}
              title="Stop test runs and watches"
              onClick={onStop}
            >
              Stop
            </Button>
          ) : null}
        </div>
        {onRerunFailed && rerunFailedReason ? (
          <p id={rerunReasonId} className="test-results-reason">
            {rerunFailedReason}
          </p>
        ) : null}
      </header>

      {error ? (
        <div className="test-results-error" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{error}</span>
          {selectedRunId ? (
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => onSelectRun(selectedRunId)}
            >
              Retry
            </Button>
          ) : null}
        </div>
      ) : null}

      <div className="test-results-body">
        <header className="test-results-summary">
          <div className="test-results-summary-title">
            <span
              className={`test-run-status ${runStatusClass(run.state)}`}
              title={testRunStatusLabel(run.state)}
            >
              <RunStatusGlyph status={run.state} />
              <span>{testRunStatusLabel(run.state)}</span>
            </span>
            <h4>{run.label}</h4>
            {run.watchId ? (
              <span className="test-results-badge">Watch run</span>
            ) : null}
          </div>
          <p className="test-results-meta">
            Profile: {displayRun.profileKind ?? run.request.profileId} · Scope:{' '}
            {scopeSummary(run.request, labelFor)}
            {durationText ? ` · ${durationText}` : ''}
            {' · '}
            <time dateTime={new Date(run.startedAtMs).toISOString()}>
              {new Date(run.startedAtMs).toLocaleString()}
            </time>
          </p>
          {run.summary ? (
            <p className="test-results-counts">{runCounts(run.summary)}</p>
          ) : displayRun.results.length > 0 ? (
            <p className="test-results-counts">
              Results so far: {resultCounts(displayRun.results)}
            </p>
          ) : (
            <p className="test-results-counts">No results yet.</p>
          )}
          {showProgress ? (
            <div className="test-results-progress">
              <div
                className="test-progress-meter"
                role="progressbar"
                aria-label="Test run progress"
                aria-valuemin={0}
                aria-valuemax={
                  progress && progress.totalCommands > 0
                    ? progress.totalCommands
                    : undefined
                }
                aria-valuenow={
                  progress && progress.totalCommands > 0
                    ? Math.min(
                        progress.completedCommands,
                        progress.totalCommands,
                      )
                    : undefined
                }
                aria-valuetext={
                  progress
                    ? `${progress.completedCommands} of ${progress.totalCommands} commands`
                    : 'Running'
                }
              >
                <span
                  className="test-progress-fill"
                  aria-hidden="true"
                  style={{
                    width:
                      progress && progress.totalCommands > 0
                        ? `${Math.min(
                            100,
                            (progress.completedCommands /
                              progress.totalCommands) *
                              100,
                          )}%`
                        : '0%',
                  }}
                />
              </div>
              <span>
                {progress
                  ? `${progress.message || progress.phase} · ${
                      progress.completedCommands
                    } of ${progress.totalCommands} commands`
                  : 'Running'}
              </span>
            </div>
          ) : null}
        </header>

        {runErrors.map((runError) => (
          <div
            key={runError}
            className="test-results-error"
            role="alert"
          >
            <CircleAlert size={14} aria-hidden="true" />
            <span>
              <strong>
                {showReportError && runError === run.resultError
                  ? 'Report error'
                  : 'Run error'}
                :
              </strong>{' '}
              {stripTestAnsi(runError)}
            </span>
          </div>
        ))}
        {displayRun.incompleteReason ? (
          <p className="test-results-warning">
            Incomplete: {stripTestAnsi(displayRun.incompleteReason)}
          </p>
        ) : null}
        {displayRun.evidenceError ? (
          <p className="test-results-warning">
            Evidence: {stripTestAnsi(displayRun.evidenceError)}
          </p>
        ) : null}
        {displayRun.terminationErrors.length > 0 ? (
          <div className="test-results-warning">
            Process termination:
            <ul>
              {displayRun.terminationErrors.map((terminationError) => (
                <li key={terminationError}>
                  {stripTestAnsi(terminationError)}
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        {run.resultsTruncated ? (
          <p className="test-results-warning">
            Test results were truncated by the test service.
          </p>
        ) : null}
        {run.outputTruncated || displayRun.output.truncated ? (
          <p className="test-results-warning">
            Output was truncated by the test service.
          </p>
        ) : null}
        {displayRun.displayTruncated.stdout ||
        displayRun.displayTruncated.stderr ? (
          <p className="test-results-warning">
            Earlier output was truncated for display.
          </p>
        ) : null}

        {showLoading ? (
          <div className="test-results-loading" role="status">
            <LoaderCircle className="spin" size={14} aria-hidden="true" />
            Loading run results…
          </div>
        ) : (
          <>
            {failures.length > 0 ? (
              <section
                className="test-results-failures"
                aria-label="Failing test results"
              >
                <h5>Failures ({failures.length})</h5>
                <ul>
                  {failures.map((result) => {
                    const label = labelFor(result.itemId)
                    const validLocation = validatedLocation(result.location)
                    return (
                      <li key={result.itemId} className="test-failure">
                        <button
                          type="button"
                          className={`test-failure-select${
                            selectedTestId === result.itemId
                              ? ' is-selected'
                              : ''
                          }`}
                          aria-pressed={selectedTestId === result.itemId}
                          onClick={() => onSelectTest(result.itemId)}
                        >
                          <span
                            className={`test-failure-status test-failure-status--${result.status}`}
                          >
                            <TestStatusGlyph status={result.status} />
                          </span>
                          <span className="test-failure-label">{label}</span>
                          {result.failureMessage ? (
                            <span className="test-failure-excerpt">
                              {firstLine(result.failureMessage)}
                            </span>
                          ) : null}
                        </button>
                        {validLocation ? (
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            className="test-source-link"
                            aria-label={`Open ${validLocation.location.file}${
                              validLocation.line !== null
                                ? ` at line ${validLocation.line}`
                                : ''
                            }`}
                            onClick={() =>
                              onOpenLocation(
                                validLocation.location.file,
                                validLocation.line,
                                validLocation.column,
                              )
                            }
                          >
                            {locationLabel(validLocation.location)}
                          </Button>
                        ) : null}
                      </li>
                    )
                  })}
                </ul>
              </section>
            ) : null}

            {selectedTestId !== null ? (
              <section
                className="test-result-detail"
                aria-label="Selected test result"
              >
                <h5>Selected test: {labelFor(selectedTestId)}</h5>
                {selectedResult ? (
                  <>
                    <p className="test-result-detail-status">
                      {TEST_STATUS_LABELS[selectedResult.status]}
                      {selectedResult.durationMs !== null
                        ? ` · ${formatTestDuration(
                            selectedResult.durationMs,
                          )}`
                        : ''}
                    </p>
                    {sourceValid ? (
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        className="test-source-link"
                        aria-label={`Open ${sourceValid.location.file}${
                          sourceValid.line !== null
                            ? ` at line ${sourceValid.line}`
                            : ''
                        }`}
                        onClick={() =>
                          onOpenLocation(
                            sourceValid.location.file,
                            sourceValid.line,
                            sourceValid.column,
                          )
                        }
                      >
                        {locationLabel(sourceValid.location)}
                      </Button>
                    ) : null}
                    {selectedResult.failureMessage ? (
                      <div className="test-result-block">
                        <h6>Failure message</h6>
                        <pre
                          tabIndex={0}
                          aria-label="Failure message"
                          className="test-result-pre"
                        >
                          {boundedResultText(
                            stripTestAnsi(selectedResult.failureMessage),
                          )}
                        </pre>
                      </div>
                    ) : null}
                    {selectedResult.expected !== null ? (
                      <div className="test-result-block">
                        <h6>Expected</h6>
                        <pre
                          tabIndex={0}
                          aria-label="Expected"
                          className="test-result-pre"
                        >
                          {boundedResultText(
                            stripTestAnsi(selectedResult.expected),
                          )}
                        </pre>
                      </div>
                    ) : null}
                    {selectedResult.actual !== null ? (
                      <div className="test-result-block">
                        <h6>Actual</h6>
                        <pre
                          tabIndex={0}
                          aria-label="Actual"
                          className="test-result-pre"
                        >
                          {boundedResultText(
                            stripTestAnsi(selectedResult.actual),
                          )}
                        </pre>
                      </div>
                    ) : null}
                    {selectedResult.output ? (
                      <details className="test-output">
                        <summary>Test output</summary>
                        <pre
                          tabIndex={0}
                          aria-label="Test output"
                          className="test-output-pre"
                        >
                          {boundedResultText(
                            stripTestAnsi(selectedResult.output),
                          )}
                        </pre>
                      </details>
                    ) : null}
                    {!selectedResult.failureMessage &&
                    selectedResult.expected === null &&
                    selectedResult.actual === null &&
                    !selectedResult.output ? (
                      <p className="test-results-muted">
                        No failure detail was reported for this result.
                      </p>
                    ) : null}
                  </>
                ) : (
                  <p className="test-results-muted">
                    No result for this test in this run.
                  </p>
                )}
              </section>
            ) : null}

            <section
              className="test-results-outputs"
              aria-label="Test run output"
            >
              <OutputRegion
                summary={`Standard output${
                  displayRun.displayTruncated.stdout ? ' (truncated)' : ''
                }`}
                text={displayRun.output.stdout}
                label="Standard output"
                emptyText="No standard output was captured."
              />
              <OutputRegion
                summary={`Standard error${
                  displayRun.displayTruncated.stderr ? ' (truncated)' : ''
                }`}
                text={displayRun.output.stderr}
                label="Standard error"
                emptyText="No standard error was captured."
              />
            </section>

            {showCoverage ? (
              <section
                className="test-results-coverage"
                aria-label="Coverage"
              >
                <h5>Coverage</h5>
                {run.coverage ? (
                  <CoverageSummary coverage={run.coverage} />
                ) : (
                  <p className="test-results-muted">
                    No coverage summary was reported.
                  </p>
                )}
                {run.coverageError ? (
                  <div className="test-results-error" role="alert">
                    <CircleAlert size={14} aria-hidden="true" />
                    <span>
                      <strong>Coverage error:</strong>{' '}
                      {stripTestAnsi(run.coverageError)}
                    </span>
                  </div>
                ) : null}
              </section>
            ) : null}
          </>
        )}
      </div>
    </section>
  )
}
