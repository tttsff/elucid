import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import type {
  TestResult,
  TestRunInfo,
  TestRunRequest,
} from '../types'
import type { TestRunView } from '../testing/types'
import {
  isSafeTestSourcePath,
  stripTestAnsi,
  TestResultsPanel,
  type TestResultsPanelProps,
} from './TestResultsPanel'

const PROJECT = '/repo'

function request(overrides: Partial<TestRunRequest> = {}): TestRunRequest {
  return {
    providerId: 'vitest',
    rootId: 'vitest:root',
    profileId: 'Run',
    scope: { type: 'all' },
    ...overrides,
  }
}

function runInfo(overrides: Partial<TestRunInfo> = {}): TestRunInfo {
  return {
    runId: 'run_1',
    startSequence: 1,
    projectRoot: PROJECT,
    request: request(),
    label: 'Tests: Vitest · all',
    watchId: null,
    actionId: 'action_1',
    state: 'passed',
    startedAtMs: 1_000,
    endedAtMs: 1_400,
    durationMs: 400,
    summary: {
      total: 2,
      passed: 2,
      failed: 0,
      skipped: 0,
      cancelled: 0,
      errored: 0,
      durationMs: 400,
    },
    coverage: null,
    coverageError: null,
    resultError: null,
    error: null,
    outputTruncated: false,
    resultsTruncated: false,
    ...overrides,
  }
}

type RunOverrides = {
  info?: Partial<TestRunInfo>
  view?: Partial<Omit<TestRunView, 'info'>>
}

function run(overrides: RunOverrides = {}): TestRunView {
  return {
    info: runInfo(overrides.info),
    profileKind: 'run',
    results: [],
    output: { stdout: '', stderr: '', truncated: false },
    displayTruncated: { stdout: false, stderr: false },
    outputGaps: { stdout: false, stderr: false },
    progress: null,
    incompleteReason: null,
    evidenceError: null,
    terminationErrors: [],
    unresolvedItemIds: [],
    hydrate: 'record',
    live: false,
    ...overrides.view,
  }
}

function result(
  itemId: string,
  overrides: Partial<TestResult> = {},
): TestResult {
  return {
    itemId,
    parentId: null,
    suiteIds: [],
    status: 'failed',
    durationMs: 12,
    failureMessage: 'Expected 2 but received 3',
    expected: '2',
    actual: '3',
    location: { file: 'src/args.test.ts', line: 42, column: 3 },
    output: null,
    ...overrides,
  }
}

function renderPanel(
  overrides: Partial<TestResultsPanelProps> = {},
): TestResultsPanelProps & { onSelectRun: ReturnType<typeof vi.fn> } {
  const onSelectRun = vi.fn()
  const props: TestResultsPanelProps = {
    runs: [],
    selectedRun: null,
    selectedRunId: null,
    selectedTestId: null,
    loadingRun: false,
    error: null,
    labelFor: (itemId) => itemId,
    onSelectRun,
    onSelectTest: vi.fn(),
    onOpenLocation: vi.fn(),
    ...overrides,
  }
  render(<TestResultsPanel {...props} />)
  return { ...props, onSelectRun }
}

describe('TestResultsPanel', () => {
  it('shows the empty state without a run or a preview session', () => {
    renderPanel()
    expect(
      screen.getByRole('heading', { name: 'No test runs yet' }),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Start tests from the Tests view to see their results here.'),
    ).toBeInTheDocument()
  })

  it('shows the selected run summary, counts, status and failure details', () => {
    const failure = result('test-adds')
    const selectedRun = run({
      info: {
        state: 'failed',
        summary: {
          total: 1,
          passed: 0,
          failed: 1,
          skipped: 0,
          cancelled: 0,
          errored: 0,
          durationMs: 400,
        },
      },
      view: { results: [failure] },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: (itemId) =>
        itemId === 'test-adds' ? 'adds numbers' : itemId,
    })
    expect(screen.getByText('Failed')).toBeInTheDocument()
    expect(screen.getByText('Tests: Vitest · all')).toBeInTheDocument()
    expect(screen.getByText(/1 failed · 1 test/)).toBeInTheDocument()
    expect(screen.getByText('adds numbers')).toBeInTheDocument()
    expect(screen.getByLabelText('Failure message')).toHaveTextContent(
      'Expected 2 but received 3',
    )
    expect(screen.getByLabelText('Expected')).toHaveTextContent('2')
    expect(screen.getByLabelText('Actual')).toHaveTextContent('3')
    expect(
      screen.getAllByRole('button', {
        name: 'Open src/args.test.ts at line 42',
      }).length,
    ).toBeGreaterThan(0)
  })

  it('calls onSelectTest and onOpenLocation from accessible controls', async () => {
    const user = userEvent.setup()
    const failure = result('test-adds')
    const selectedRun = run({ view: { results: [failure] } })
    const onSelectTest = vi.fn()
    const onOpenLocation = vi.fn()
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: () => 'adds numbers',
      onSelectTest,
      onOpenLocation,
    })
    await user.click(
      screen.getByRole('button', { name: /adds numbers/ }),
    )
    expect(onSelectTest).toHaveBeenCalledWith('test-adds')
    await user.click(
      within(
        screen.getByRole('region', { name: 'Selected test result' }),
      ).getByRole('button', {
        name: 'Open src/args.test.ts at line 42',
      }),
    )
    expect(onOpenLocation).toHaveBeenCalledWith(
      'src/args.test.ts',
      42,
      3,
    )
  })

  it('keeps HTML-looking failure text as text', () => {
    const failure = result('test-adds', {
      failureMessage: '<img src=x onerror=alert(1)> expected true',
      expected: '<b>2</b>',
      actual: '<i>3</i>',
    })
    const selectedRun = run({ view: { results: [failure] } })
    const { container } = render(
      <TestResultsPanel
        runs={[selectedRun]}
        selectedRun={selectedRun}
        selectedRunId={selectedRun.info.runId}
        selectedTestId="test-adds"
        loadingRun={false}
        error={null}
        labelFor={() => 'adds numbers'}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    expect(
      container.querySelector('img'),
    ).toBeNull()
    expect(container.querySelector('b')).toBeNull()
    expect(container.querySelector('i')).toBeNull()
    expect(
      screen.getByLabelText('Failure message'),
    ).toHaveTextContent('<img src=x onerror=alert(1)> expected true')
  })

  it('validates project-relative source paths and skips invalid links', () => {
    expect(isSafeTestSourcePath('src/args.test.ts')).toBe(true)
    expect(isSafeTestSourcePath('/abs/args.test.ts')).toBe(false)
    expect(isSafeTestSourcePath('../escape.ts')).toBe(false)
    expect(isSafeTestSourcePath('C:/escape.ts')).toBe(false)
    expect(isSafeTestSourcePath('src/../escape.ts')).toBe(false)

    const failure = result('test-adds', {
      location: { file: '../escape.ts', line: 1, column: null },
    })
    const selectedRun = run({ view: { results: [failure] } })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: () => 'adds numbers',
    })
    expect(
      screen.queryByRole('button', { name: /Open / }),
    ).not.toBeInTheDocument()
  })

  it('opens a file without a line when the location has no line', async () => {
    const user = userEvent.setup()
    const onOpenLocation = vi.fn()
    const failure = result('test-adds', {
      location: { file: 'src/args.test.ts', line: null, column: null },
    })
    const selectedRun = run({ view: { results: [failure] } })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: () => 'adds numbers',
      onOpenLocation,
    })
    await user.click(
      screen.getAllByRole('button', { name: 'Open src/args.test.ts' })[0],
    )
    expect(onOpenLocation).toHaveBeenCalledWith(
      'src/args.test.ts',
      null,
      null,
    )
  })

  it('shows no result for the selected test instead of another run', () => {
    const selectedRun = run({
      info: { runId: 'run_2', startSequence: 2 },
      view: { results: [] },
    })
    const otherRun = run({
      info: { runId: 'run_1', startSequence: 1 },
      view: { results: [result('test-adds')] },
    })
    renderPanel({
      runs: [otherRun, selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: () => 'adds numbers',
    })
    expect(
      screen.getByText('No result for this test in this run.'),
    ).toBeInTheDocument()
    expect(screen.queryByLabelText('Failure message')).not.toBeInTheDocument()
  })

  it('renders active-run progress and elapsed time updates', () => {
    vi.useFakeTimers()
    try {
      vi.setSystemTime(new Date('2026-01-01T00:00:10Z'))
      const selectedRun = run({
        info: {
          state: 'running',
          startedAtMs: Date.parse('2026-01-01T00:00:00Z'),
          endedAtMs: null,
          durationMs: null,
          summary: null,
        },
        view: {
          progress: {
            phase: 'running',
            message: 'Running tests',
            completedCommands: 1,
            totalCommands: 3,
          },
        },
      })
      renderPanel({
        runs: [selectedRun],
        selectedRun,
        selectedRunId: selectedRun.info.runId,
      })
      const progress = screen.getByRole('progressbar', {
        name: 'Test run progress',
      })
      expect(progress).toHaveAttribute('aria-valuenow', '1')
      expect(progress).toHaveAttribute('aria-valuemax', '3')
      expect(screen.getByText(/1 of 3 commands/)).toBeInTheDocument()
      expect(screen.getByText(/10\.0 s/)).toBeInTheDocument()
      act(() => {
        vi.advanceTimersByTime(1000)
      })
      expect(screen.getByText(/11\.0 s/)).toBeInTheDocument()
    } finally {
      vi.useRealTimers()
    }
  })

  it('renders incomplete, evidence, termination and result truncation warnings', () => {
    const selectedRun = run({
      info: { resultsTruncated: true },
      view: {
        incompleteReason: 'the runner stopped early',
        evidenceError: 'evidence could not be stored',
        terminationErrors: [
          'process 1 did not exit',
          'process 2 did not exit',
        ],
      },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
    })
    expect(
      screen.getByText('Incomplete: the runner stopped early'),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Evidence: evidence could not be stored'),
    ).toBeInTheDocument()
    expect(screen.getByText('process 1 did not exit')).toBeInTheDocument()
    expect(screen.getByText('process 2 did not exit')).toBeInTheDocument()
    expect(
      screen.getByText(
        'Test results were truncated by the test service.',
      ),
    ).toBeInTheDocument()
  })

  it('orders recent runs newest-first with active runs included', () => {
    const active = run({
      info: { runId: 'active', startSequence: 30, state: 'running' },
    })
    const newest = run({
      info: { runId: 'newest', startSequence: 25 },
    })
    const oldest = run({
      info: { runId: 'oldest', startSequence: 1 },
    })
    renderPanel({
      runs: [oldest, active, newest],
      selectedRun: active,
      selectedRunId: active.info.runId,
    })
    const options = within(
      screen.getByRole('combobox', { name: 'Recent runs' }),
    )
      .getAllByRole('option')
      .map((option) => option.getAttribute('value'))
    expect(options).toEqual(['active', 'newest', 'oldest'])
  })

  it.each([
    ['noTests', 'No tests ran'],
    ['incomplete', 'Incomplete'],
    ['cancelled', 'Stopped'],
    ['errored', 'Error'],
    ['queued', 'Queued'],
    ['running', 'Running'],
    ['cancelling', 'Stopping'],
  ] as const)('labels the %s run state as %s', (state, label) => {
    const selectedRun = run({ info: { state } })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
    })
    expect(screen.getAllByText(label).length).toBeGreaterThan(0)
  })

  it('shows report errors separately from run errors and keeps results', () => {
    const failure = result('test-adds')
    const selectedRun = run({
      info: {
        state: 'errored',
        error: 'the test process exited with code 1',
        resultError: 'the CTRF report was missing',
      },
      view: { results: [failure] },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      labelFor: () => 'adds numbers',
    })
    expect(screen.getByText(/Report error:/)).toBeInTheDocument()
    expect(screen.getByText(/the CTRF report was missing/)).toBeInTheDocument()
    expect(screen.getByText(/Run error:/)).toBeInTheDocument()
    expect(screen.getByText(/the test process exited with code 1/)).toBeInTheDocument()
    expect(screen.getByText('Failures (1)')).toBeInTheDocument()
  })

  it('renders ANSI output as safe stripped text and keeps display markers', () => {
    expect(stripTestAnsi('\u001b[31mred\u001b[0m')).toBe('red')
    const selectedRun = run({
      view: {
        output: {
          stdout:
            '\u001b[32mpassed\u001b[0m\n[earlier output truncated for display]\n',
          stderr: 'err\n',
          truncated: true,
        },
        displayTruncated: { stdout: true, stderr: false },
      },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
    })
    expect(screen.getByLabelText('Standard output')).toHaveTextContent(
      'passed',
    )
    expect(screen.getByLabelText('Standard output')).not.toHaveTextContent(
      '\u001b',
    )
    expect(
      screen.getByLabelText('Standard output'),
    ).toHaveTextContent('[earlier output truncated for display]')
    expect(screen.getByText('Output was truncated by the test service.')).toBeInTheDocument()
    expect(screen.getByText('Earlier output was truncated for display.')).toBeInTheDocument()
  })

  it('follows the output tail and offers Jump to latest when scrolled up', async () => {
    const user = userEvent.setup()
    const selectedRun = run({
      view: {
        output: {
          stdout: 'line\n'.repeat(100),
          stderr: '',
          truncated: false,
        },
      },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
    })
    await user.click(screen.getByText('Standard output'))
    const pre = screen.getByLabelText(
      'Standard output',
    ) as HTMLPreElement
    Object.defineProperty(pre, 'scrollHeight', {
      configurable: true,
      value: 1000,
    })
    Object.defineProperty(pre, 'clientHeight', {
      configurable: true,
      value: 200,
    })
    Object.defineProperty(pre, 'scrollTop', {
      configurable: true,
      writable: true,
      value: 100,
    })
    fireEvent.scroll(pre)
    const jump = await screen.findByRole('button', {
      name: 'Jump to latest',
    })
    await user.click(jump)
    expect(
      screen.queryByRole('button', { name: 'Jump to latest' }),
    ).not.toBeInTheDocument()
    expect(pre.scrollTop).toBe(1000)
  })

  it('follows new output while scrolled at the bottom', async () => {
    const user = userEvent.setup()
    const first = run({
      view: {
        output: {
          stdout: 'first\n',
          stderr: '',
          truncated: false,
        },
      },
    })
    const view = render(
      <TestResultsPanel
        runs={[first]}
        selectedRun={first}
        selectedRunId={first.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    await user.click(screen.getByText('Standard output'))
    const pre = screen.getByLabelText(
      'Standard output',
    ) as HTMLPreElement
    Object.defineProperty(pre, 'scrollHeight', {
      configurable: true,
      value: 1000,
    })
    Object.defineProperty(pre, 'clientHeight', {
      configurable: true,
      value: 200,
    })
    Object.defineProperty(pre, 'scrollTop', {
      configurable: true,
      writable: true,
      value: 800,
    })
    fireEvent.scroll(pre)
    expect(
      screen.queryByRole('button', { name: 'Jump to latest' }),
    ).not.toBeInTheDocument()
    const second = run({
      view: {
        output: {
          stdout: 'first\nsecond\n',
          stderr: '',
          truncated: false,
        },
      },
    })
    view.rerender(
      <TestResultsPanel
        runs={[second]}
        selectedRun={second}
        selectedRunId={second.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    await waitFor(() => expect(pre.scrollTop).toBe(1000))
    expect(
      screen.queryByRole('button', { name: 'Jump to latest' }),
    ).not.toBeInTheDocument()
  })

  it('shows coverage only for coverage runs and keeps coverage errors separate', () => {
    const coverageRun = run({
      info: {
        request: request({ profileId: 'Coverage' }),
        coverage: {
          statementsBps: 8500,
          linesBps: 8000,
          branchesBps: null,
          functionsBps: 7500,
        },
        coverageError: 'coverage report could not be parsed',
      },
      view: { profileKind: 'coverage' },
    })
    const { rerender } = render(
      <TestResultsPanel
        runs={[coverageRun]}
        selectedRun={coverageRun}
        selectedRunId={coverageRun.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    expect(screen.getByRole('heading', { name: 'Coverage' })).toBeInTheDocument()
    expect(screen.getAllByRole('progressbar')).toHaveLength(4)
    expect(screen.getByText(/85\.0%/)).toBeInTheDocument()
    expect(screen.getByText(/coverage report could not be parsed/)).toBeInTheDocument()

    const runRun = run()
    rerender(
      <TestResultsPanel
        runs={[runRun]}
        selectedRun={runRun}
        selectedRunId={runRun.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    expect(screen.queryByRole('heading', { name: 'Coverage' })).not.toBeInTheDocument()
  })

  it('bounds the recent-run selector and selects another run', async () => {
    const user = userEvent.setup()
    const runs = Array.from({ length: 25 }, (_, index) =>
      run({
        info: {
          runId: `run_${index + 1}`,
          startSequence: index + 1,
          label: `Run ${index + 1}`,
        },
      }),
    )
    const onSelectRun = vi.fn()
    renderPanel({
      runs,
      selectedRun: runs[24],
      selectedRunId: runs[24].info.runId,
      onSelectRun,
    })
    const select = screen.getByRole('combobox', { name: 'Recent runs' })
    expect(within(select).getAllByRole('option')).toHaveLength(20)
    await user.selectOptions(select, 'run_10')
    expect(onSelectRun).toHaveBeenCalledWith('run_10')
  })

  it('exposes working Rerun Failed and Stop actions with a disabled reason', async () => {
    const user = userEvent.setup()
    const selectedRun = run()
    const onRerunFailed = vi.fn()
    const onStop = vi.fn()
    const { rerender } = render(
      <TestResultsPanel
        runs={[selectedRun]}
        selectedRun={selectedRun}
        selectedRunId={selectedRun.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
        canRerunFailed={false}
        rerunFailedReason="A failed test can only run as part of its configured command."
        canStop
        onRerunFailed={onRerunFailed}
        onStop={onStop}
      />,
    )
    const rerun = screen.getByRole('button', { name: 'Rerun Failed' })
    expect(rerun).toBeDisabled()
    expect(rerun).toHaveAccessibleDescription(
      'A failed test can only run as part of its configured command.',
    )
    await user.click(screen.getByRole('button', { name: 'Stop' }))
    expect(onStop).toHaveBeenCalledTimes(1)
    await user.click(rerun)
    expect(onRerunFailed).not.toHaveBeenCalled()

    rerender(
      <TestResultsPanel
        runs={[selectedRun]}
        selectedRun={selectedRun}
        selectedRunId={selectedRun.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={vi.fn()}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
        canRerunFailed
        rerunFailedReason={null}
        canStop
        onRerunFailed={onRerunFailed}
        onStop={onStop}
      />,
    )
    await user.click(screen.getByRole('button', { name: 'Rerun Failed' }))
    expect(onRerunFailed).toHaveBeenCalledTimes(1)
  })

  it('shows loading and a retryable hydration error', async () => {
    const user = userEvent.setup()
    const selectedRun = run({ view: { hydrate: 'info' } })
    const onSelectRun = vi.fn()
    const { rerender } = render(
      <TestResultsPanel
        runs={[selectedRun]}
        selectedRun={selectedRun}
        selectedRunId={selectedRun.info.runId}
        selectedTestId={null}
        loadingRun
        error={null}
        labelFor={(itemId) => itemId}
        onSelectRun={onSelectRun}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    expect(screen.getByText('Loading run results…')).toBeInTheDocument()

    rerender(
      <TestResultsPanel
        runs={[selectedRun]}
        selectedRun={selectedRun}
        selectedRunId={selectedRun.info.runId}
        selectedTestId={null}
        loadingRun={false}
        error="The test run results could not be loaded."
        labelFor={(itemId) => itemId}
        onSelectRun={onSelectRun}
        onSelectTest={vi.fn()}
        onOpenLocation={vi.fn()}
      />,
    )
    expect(
      screen.getByText('The test run results could not be loaded.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    expect(onSelectRun).toHaveBeenCalledWith(selectedRun.info.runId)
  })

  it('has no axe violations for the results panel', async () => {
    const failure = result('test-adds')
    const selectedRun = run({
      info: {
        state: 'failed',
        error: 'a run error',
        resultError: 'a report error',
        coverage: {
          statementsBps: 8500,
          linesBps: 8000,
          branchesBps: 5000,
          functionsBps: 7500,
        },
      },
      view: {
        results: [failure],
        profileKind: 'coverage',
        hydrate: 'record',
      },
    })
    renderPanel({
      runs: [selectedRun],
      selectedRun,
      selectedRunId: selectedRun.info.runId,
      selectedTestId: 'test-adds',
      labelFor: () => 'adds numbers',
      canRerunFailed: false,
      rerunFailedReason: 'No failed test can be rerun.',
      canStop: true,
      onRerunFailed: vi.fn(),
      onStop: vi.fn(),
    })
    await screen.findByRole('region', { name: 'Test Results' })
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
  })
})
