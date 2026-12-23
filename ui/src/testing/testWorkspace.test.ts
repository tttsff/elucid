import { act, renderHook } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type {
  TestCancelResult,
  TestCatalog,
  TestCatalogError,
  TestCatalogReport,
  TestItem,
  TestLocation,
  TestProfile,
  TestProviderStatus,
  TestResult,
  TestRoot,
  TestRunInfo,
  TestRunRecord,
  TestRunRequest,
  TestScope,
  TestServiceEvent,
  TestStatus,
  TestWatchInfo,
  TestWatchState,
  TestWatchStopResult,
  TestWatchTrigger,
} from '../types'
import type { TestClient } from './testClient'
import {
  buildTestTree,
  fileScopeFallbackRoots,
  testItemScope,
  testWorkspaceReducer,
  unlocatedTestRoots,
  TEST_OUTPUT_DISPLAY_LIMIT,
  TEST_OUTPUT_DISPLAY_MARKER,
  TEST_RECENT_RUN_LIMIT,
  useTestWorkspace,
} from './testWorkspace'
import {
  createTestWorkspaceState,
  type TestFilters,
  type TestItemOwner,
  type TestTreeNode,
  type TestWorkspace,
} from './types'

const PROJECT = '/repo'
const SERVICE_TRUNCATION_MARKER = '[output truncated at the configured limit]'

function profile(
  id: string,
  kind: TestProfile['kind'],
  supported = true,
  reason: string | null = null,
): TestProfile {
  return { id, label: id, kind, supported, reason }
}

function vitestRoot(): TestRoot {
  return {
    id: 'vitest:root',
    providerId: 'vitest',
    label: 'ui',
    cwd: PROJECT,
    profiles: [
      profile('vitest:run', 'run'),
      profile('vitest:watch', 'watch'),
      profile('vitest:coverage', 'coverage', false, 'coverage provider is missing'),
      profile('vitest:debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function cargoRoot(): TestRoot {
  return {
    id: 'cargo:root',
    providerId: 'cargo',
    label: 'engine',
    cwd: PROJECT,
    profiles: [
      profile('cargo:run', 'run'),
      profile('cargo:watch', 'watch'),
      profile('cargo:coverage', 'coverage', false, 'cargo-llvm-cov is missing'),
      profile('cargo:debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function ctrfRoot(): TestRoot {
  return {
    id: 'ctrf:root',
    providerId: 'ctrf',
    label: 'Browser tests',
    cwd: PROJECT,
    profiles: [
      profile('ctrf:run', 'run'),
      profile('ctrf:watch', 'watch'),
      profile('ctrf:coverage', 'coverage'),
      profile('ctrf:debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function loc(file: string, line: number | null = null): TestLocation {
  return { file, line, column: null }
}

function rootItem(root: TestRoot): TestItem {
  return {
    id: root.id,
    rootId: root.id,
    parentId: null,
    kind: 'root',
    label: root.label,
    location: null,
    runnable: true,
  }
}

function vitestItems(): TestItem[] {
  const root = vitestRoot()
  return [
    rootItem(root),
    {
      id: 'vitest:file:src/args.test.ts',
      rootId: root.id,
      parentId: root.id,
      kind: 'file',
      label: 'src/args.test.ts',
      location: loc('src/args.test.ts'),
      runnable: true,
    },
    {
      id: 'vitest:suite:args',
      rootId: root.id,
      parentId: 'vitest:file:src/args.test.ts',
      kind: 'suite',
      label: 'args',
      location: loc('src/args.test.ts', 1),
      runnable: true,
    },
    {
      id: 'vitest:test:adds',
      rootId: root.id,
      parentId: 'vitest:suite:args',
      kind: 'test',
      label: 'adds',
      location: loc('src/args.test.ts', 5),
      runnable: true,
    },
    {
      id: 'vitest:test:subtracts',
      rootId: root.id,
      parentId: 'vitest:suite:args',
      kind: 'test',
      label: 'subtracts',
      location: loc('src/args.test.ts', 10),
      runnable: true,
    },
  ]
}

function cargoItems(): TestItem[] {
  const root = cargoRoot()
  return [
    rootItem(root),
    {
      id: 'cargo:suite:engine',
      rootId: root.id,
      parentId: root.id,
      kind: 'suite',
      label: 'engine',
      location: null,
      runnable: true,
    },
    {
      id: 'cargo:test:one',
      rootId: root.id,
      parentId: 'cargo:suite:engine',
      kind: 'test',
      label: 'one',
      location: null,
      runnable: true,
    },
    {
      id: 'cargo:test:two',
      rootId: root.id,
      parentId: 'cargo:suite:engine',
      kind: 'test',
      label: 'two',
      location: null,
      runnable: true,
    },
  ]
}

function ctrfItems(): TestItem[] {
  const root = ctrfRoot()
  return [
    rootItem(root),
    {
      id: 'ctrf:file:browser.spec.ts',
      rootId: root.id,
      parentId: root.id,
      kind: 'file',
      label: 'browser.spec.ts',
      location: loc('browser.spec.ts'),
      runnable: false,
    },
    {
      id: 'ctrf:suite:browser',
      rootId: root.id,
      parentId: 'ctrf:file:browser.spec.ts',
      kind: 'suite',
      label: 'browser',
      location: loc('browser.spec.ts', 1),
      runnable: false,
    },
    {
      id: 'ctrf:test:checkout',
      rootId: root.id,
      parentId: 'ctrf:suite:browser',
      kind: 'test',
      label: 'checkout',
      location: loc('browser.spec.ts', 5),
      runnable: false,
    },
  ]
}

function reportOnlyItem(): TestItem {
  return {
    id: 'ctrf:test:report-only',
    rootId: 'vitest:root',
    parentId: 'vitest:root',
    kind: 'test',
    label: 'report only test',
    location: loc('src/report.test.ts', 12),
    runnable: false,
  }
}

function providerStatus(
  providerId: string,
  label: string,
  overrides: Partial<TestProviderStatus> = {},
): TestProviderStatus {
  return {
    providerId,
    label,
    available: true,
    reason: null,
    rootCount: 1,
    discoveryRequiresTooling: true,
    fileScopeFallback: false,
    ...overrides,
  }
}

function makeReport(
  roots: TestRoot[],
  items: TestItem[],
  providers: TestProviderStatus[],
  errors: TestCatalogError[] = [],
): TestCatalogReport {
  return { catalog: { roots, items }, providers, errors }
}

function vitestReport(): TestCatalogReport {
  return makeReport([vitestRoot()], vitestItems(), [
    providerStatus('vitest', 'Vitest'),
  ])
}

function cargoReport(): TestCatalogReport {
  return makeReport([cargoRoot()], cargoItems(), [
    providerStatus('cargo', 'Cargo'),
  ])
}

function multiProviderReport(): TestCatalogReport {
  return makeReport(
    [vitestRoot(), cargoRoot()],
    [...vitestItems(), ...cargoItems()],
    [providerStatus('vitest', 'Vitest'), providerStatus('cargo', 'Cargo')],
  )
}

function ctrfReport(): TestCatalogReport {
  return makeReport([ctrfRoot()], ctrfItems(), [
    providerStatus('ctrf', 'CTRF', { discoveryRequiresTooling: false }),
  ])
}

function emptyReport(): TestCatalogReport {
  return makeReport(
    [],
    [],
    [
      providerStatus('vitest', 'Vitest', { rootCount: 0 }),
      providerStatus('cargo', 'Cargo', {
        available: false,
        reason: 'cargo is not installed',
        rootCount: 0,
      }),
      providerStatus('ctrf', 'CTRF', {
        available: false,
        reason: 'invalid .engine/tests.json: report path is outside the project',
        rootCount: 0,
        discoveryRequiresTooling: false,
      }),
    ],
  )
}

function noFilters(): TestFilters {
  return { providerId: 'all', query: '', status: 'all' }
}

function findNodeByKey(
  nodes: TestTreeNode[],
  key: string,
): TestTreeNode | null {
  for (const node of nodes) {
    if (node.key === key) return node
    const found = findNodeByKey(node.children, key)
    if (found) return found
  }
  return null
}

function collectLabels(nodes: TestTreeNode[]): string[] {
  const labels: string[] = []
  for (const node of nodes) {
    labels.push(node.label)
    labels.push(...collectLabels(node.children))
  }
  return labels
}

function owner(
  runId: string,
  startSequence: number,
  status: TestStatus,
  durationMs: number | null = null,
): TestItemOwner {
  return {
    runId,
    startSequence,
    status,
    durationMs,
    location: null,
    failureMessage: null,
    source: 'result',
  }
}

function requestFor(
  root: TestRoot,
  profileId = 'vitest:run',
  scope: TestScope = { type: 'all' },
): TestRunRequest {
  return {
    providerId: root.providerId,
    rootId: root.id,
    profileId,
    scope,
  }
}

function infoFor(
  request: TestRunRequest,
  overrides: Partial<TestRunInfo> = {},
): TestRunInfo {
  return {
    runId: 'run_1',
    startSequence: 1,
    projectRoot: PROJECT,
    request,
    label: 'Tests',
    watchId: null,
    actionId: 'action_1',
    state: 'running',
    startedAtMs: 1,
    endedAtMs: null,
    durationMs: null,
    summary: null,
    coverage: null,
    coverageError: null,
    resultError: null,
    error: null,
    outputTruncated: false,
    resultsTruncated: false,
    ...overrides,
  }
}

function runRecord(
  info: TestRunInfo,
  overrides: Partial<TestRunRecord> = {},
): TestRunRecord {
  return {
    ...info,
    results: [],
    resultItems: [],
    unresolvedItemIds: [],
    output: { stdout: '', stderr: '', truncated: false },
    incompleteReason: null,
    evidenceError: null,
    ...overrides,
  }
}

function watchInfo(
  request: TestRunRequest,
  overrides: Partial<TestWatchInfo> = {},
): TestWatchInfo {
  return {
    watchId: 'watch_1',
    projectRoot: PROJECT,
    request,
    label: 'Watch',
    state: 'running',
    activeRunId: 'run_1',
    lastRunStartSequence: 1,
    createdAtMs: 1,
    debounceMs: 300,
    ...overrides,
  }
}

function testResult(
  itemId: string,
  status: TestStatus,
  overrides: Partial<TestResult> = {},
): TestResult {
  return {
    itemId,
    parentId: null,
    suiteIds: [],
    status,
    durationMs: null,
    failureMessage: null,
    expected: null,
    actual: null,
    location: null,
    output: null,
    ...overrides,
  }
}

function startedEvent(sequence: number, run: TestRunInfo): TestServiceEvent {
  return {
    sequence,
    projectRoot: run.projectRoot,
    runId: run.runId,
    watchId: run.watchId,
    startSequence: run.startSequence,
    type: 'started',
    run,
  }
}

function resultEvent(
  sequence: number,
  run: TestRunInfo,
  result: TestResult,
  item: TestItem | null = null,
): TestServiceEvent {
  return {
    sequence,
    projectRoot: run.projectRoot,
    runId: run.runId,
    watchId: run.watchId,
    startSequence: run.startSequence,
    type: 'result',
    result,
    item,
  }
}

function outputEvent(
  sequence: number,
  run: TestRunInfo,
  chunk: string,
  offsetBytes: number,
  options: {
    stream?: 'stdout' | 'stderr'
    truncated?: boolean
    commandIndex?: number
  } = {},
): TestServiceEvent {
  return {
    sequence,
    projectRoot: run.projectRoot,
    runId: run.runId,
    watchId: run.watchId,
    startSequence: run.startSequence,
    type: 'output',
    commandIndex: options.commandIndex ?? 0,
    stream: options.stream ?? 'stdout',
    chunk,
    offsetBytes,
    truncated: options.truncated ?? false,
  }
}

function finishedEvent(
  sequence: number,
  run: TestRunInfo,
  overrides: {
    incompleteReason?: string | null
    evidenceError?: string | null
    terminationErrors?: string[]
  } = {},
): TestServiceEvent {
  return {
    sequence,
    projectRoot: run.projectRoot,
    runId: run.runId,
    watchId: run.watchId,
    startSequence: run.startSequence,
    type: 'finished',
    run,
    incompleteReason: overrides.incompleteReason ?? null,
    evidenceError: overrides.evidenceError ?? null,
    terminationErrors: overrides.terminationErrors ?? [],
  }
}

function watchEvent(
  sequence: number,
  watchId: string,
  state: TestWatchState,
  trigger: TestWatchTrigger | null,
  changedFiles: string[] = [],
  error: string | null = null,
): TestServiceEvent {
  return {
    sequence,
    projectRoot: PROJECT,
    runId: null,
    watchId,
    startSequence: null,
    type: 'watch',
    state,
    previous: null,
    trigger,
    changedFiles,
    error,
  }
}

type PendingRun = {
  request: TestRunRequest
  onEvent: (event: TestServiceEvent) => void
  resolve: (info: TestRunInfo) => void
  reject: (error: unknown) => void
}

type PendingWatch = {
  request: TestRunRequest
  onEvent: (event: TestServiceEvent) => void
  resolve: (info: TestWatchInfo) => void
  reject: (error: unknown) => void
}

type FakeClient = {
  client: TestClient
  discoverCalls: boolean[]
  discoverHandler: (refresh: boolean) => Promise<TestCatalogReport>
  startRunCalls: PendingRun[]
  startWatchCalls: PendingWatch[]
  cancelCalls: string[]
  cancelHandler: (runId: string) => Promise<TestCancelResult>
  stopWatchCalls: string[]
  stopWatchHandler: (watchId: string) => Promise<TestWatchStopResult>
  recentCalls: number
  recentInfos: TestRunInfo[]
  resultsCalls: (string | null)[]
  resultsHandler: (runId: string | null) => Promise<TestRunRecord | null>
}

function createFakeClient(): FakeClient {
  const fake: FakeClient = {
    client: undefined as unknown as TestClient,
    discoverCalls: [],
    discoverHandler: async () => vitestReport(),
    startRunCalls: [],
    startWatchCalls: [],
    cancelCalls: [],
    cancelHandler: async (runId) => ({
      runId,
      accepted: true,
      state: 'cancelling',
    }),
    stopWatchCalls: [],
    stopWatchHandler: async (watchId) => ({
      watchId,
      accepted: true,
      state: 'stopped',
      cancelledRunId: null,
    }),
    recentCalls: 0,
    recentInfos: [],
    resultsCalls: [],
    resultsHandler: async () => null,
  }
  fake.client = {
    discover: (refresh) => {
      fake.discoverCalls.push(refresh)
      return fake.discoverHandler(refresh)
    },
    startRun: (request, onEvent) =>
      new Promise<TestRunInfo>((resolve, reject) => {
        fake.startRunCalls.push({ request, onEvent, resolve, reject })
      }),
    cancelRun: (runId) => {
      fake.cancelCalls.push(runId)
      return fake.cancelHandler(runId)
    },
    startWatch: (request, onEvent) =>
      new Promise<TestWatchInfo>((resolve, reject) => {
        fake.startWatchCalls.push({ request, onEvent, resolve, reject })
      }),
    stopWatch: (watchId) => {
      fake.stopWatchCalls.push(watchId)
      return fake.stopWatchHandler(watchId)
    },
    recentRuns: async () => {
      fake.recentCalls += 1
      return fake.recentInfos
    },
    results: (runId) => {
      fake.resultsCalls.push(runId ?? null)
      return fake.resultsHandler(runId ?? null)
    },
  }
  return fake
}

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0))
}

async function flush(): Promise<void> {
  await act(async () => {
    await nextTick()
  })
}

type Callbacks = {
  onActivityChange?: (summary: {
    activeRuns: number
    activeWatches: number
  }) => void
  onRunStarted?: (info: TestRunInfo, cause: string) => void
}

async function renderWorkspace(
  fake: FakeClient,
  callbacks: Callbacks = {},
  projectRoot = PROJECT,
) {
  const rendered = renderHook(
    ({ projectRoot }: { projectRoot: string }) =>
      useTestWorkspace({
        client: fake.client,
        projectRoot,
        onActivityChange: callbacks.onActivityChange,
        onRunStarted: callbacks.onRunStarted,
      }),
    { initialProps: { projectRoot } },
  )
  await flush()
  return rendered
}

async function discover(
  result: { current: TestWorkspace },
  fake: FakeClient,
  report: TestCatalogReport = vitestReport(),
): Promise<void> {
  fake.discoverHandler = async () => report
  await act(async () => {
    await result.current.discover()
  })
}

async function beginAction(
  result: { current: TestWorkspace },
  action: (workspace: TestWorkspace) => Promise<void>,
): Promise<{ promise: Promise<void> }> {
  let promise = Promise.resolve()
  await act(async () => {
    promise = action(result.current)
    await nextTick()
  })
  return { promise }
}

async function beginRun(
  result: { current: TestWorkspace },
  fake: FakeClient,
  action: (workspace: TestWorkspace) => Promise<void>,
): Promise<{ call: PendingRun; promise: Promise<void> }> {
  const { promise } = await beginAction(result, action)
  const call = fake.startRunCalls[fake.startRunCalls.length - 1]
  if (!call) throw new Error('expected a pending test run')
  return { call, promise }
}

async function startRun(
  result: { current: TestWorkspace },
  fake: FakeClient,
  action: (workspace: TestWorkspace) => Promise<void>,
  overrides: Partial<TestRunInfo> = {},
): Promise<{ call: PendingRun; info: TestRunInfo }> {
  const { call, promise } = await beginRun(result, fake, action)
  const info = infoFor(call.request, overrides)
  await act(async () => {
    call.resolve(info)
    await promise
    await nextTick()
  })
  return { call, info }
}

async function beginWatch(
  result: { current: TestWorkspace },
  fake: FakeClient,
  action: (workspace: TestWorkspace) => Promise<void>,
): Promise<{ call: PendingWatch; promise: Promise<void> }> {
  const { promise } = await beginAction(result, action)
  const call = fake.startWatchCalls[fake.startWatchCalls.length - 1]
  if (!call) throw new Error('expected a pending test watch')
  return { call, promise }
}

function emit(call: PendingRun | PendingWatch, event: TestServiceEvent): void {
  act(() => {
    call.onEvent(event)
  })
}

async function emitFinished(
  call: PendingRun | PendingWatch,
  sequence: number,
  run: TestRunInfo,
  overrides: {
    incompleteReason?: string | null
    evidenceError?: string | null
    terminationErrors?: string[]
  } = {},
): Promise<void> {
  await act(async () => {
    call.onEvent(finishedEvent(sequence, run, overrides))
    await nextTick()
  })
}

describe('test discovery and project states', () => {
  it('discovers lazily once, coalesces in-flight requests and refreshes explicitly', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)

    expect(fake.discoverCalls).toEqual([])
    expect(result.current.catalog).toBeNull()
    expect(result.current.loadedOnce).toBe(false)

    await act(async () => {
      await result.current.discover()
    })
    expect(fake.discoverCalls).toEqual([false])
    expect(result.current.loadedOnce).toBe(true)
    expect(result.current.loading).toBe(false)
    expect(result.current.catalog).not.toBeNull()
    expect(result.current.tree.length).toBeGreaterThan(0)

    await act(async () => {
      await result.current.discover()
    })
    expect(fake.discoverCalls).toEqual([false])

    await act(async () => {
      await result.current.refresh()
    })
    expect(fake.discoverCalls).toEqual([false, true])
  })

  it('coalesces a concurrent discover and refresh into one request', async () => {
    const fake = createFakeClient()
    let resolveDiscover: (report: TestCatalogReport) => void = () => {}
    fake.discoverHandler = () =>
      new Promise<TestCatalogReport>((resolve) => {
        resolveDiscover = resolve
      })
    const { result } = await renderWorkspace(fake)

    let first = Promise.resolve()
    let second = Promise.resolve()
    let refresh = Promise.resolve()
    act(() => {
      first = result.current.discover()
      second = result.current.discover()
      refresh = result.current.refresh()
    })
    expect(fake.discoverCalls).toEqual([false])

    await act(async () => {
      resolveDiscover(vitestReport())
      await Promise.all([first, second, refresh])
    })
    expect(fake.discoverCalls).toEqual([false])
    expect(result.current.loading).toBe(false)
    expect(result.current.catalog).not.toBeNull()
  })

  it('distinguishes a failed discovery from an empty catalog and retains the report on refresh failure', async () => {
    const fake = createFakeClient()
    fake.discoverHandler = async () => {
      throw new Error('catalog failed')
    }
    const { result } = await renderWorkspace(fake)

    await act(async () => {
      await result.current.discover()
    })
    expect(result.current.catalog).toBeNull()
    expect(result.current.discoveryError).toBe('catalog failed')
    expect(result.current.loadedOnce).toBe(true)
    expect(result.current.loading).toBe(false)

    // discover() does not retry a failed lazy discovery; Refresh is explicit.
    await act(async () => {
      await result.current.discover()
    })
    expect(fake.discoverCalls).toEqual([false])

    fake.discoverHandler = async () => emptyReport()
    await act(async () => {
      await result.current.refresh()
    })
    expect(fake.discoverCalls).toEqual([false, true])
    expect(result.current.catalog).not.toBeNull()
    expect(result.current.catalog?.roots).toEqual([])
    expect(result.current.discoveryError).toBeNull()

    const retained = result.current.catalog
    fake.discoverHandler = async () => {
      throw new Error('empty refresh failed')
    }
    await act(async () => {
      await result.current.refresh()
    })
    expect(result.current.catalog).toBe(retained)
    expect(result.current.discoveryError).toBe('empty refresh failed')
    expect(result.current.providers.some((p) => !p.available)).toBe(true)
  })

  it('keeps provider availability, invalid-config reasons and per-root errors intact', async () => {
    const fake = createFakeClient()
    const report = makeReport(
      [cargoRoot()],
      cargoItems(),
      [
        providerStatus('vitest', 'Vitest', {
          available: false,
          reason: 'vitest is not installed',
          rootCount: 0,
        }),
        providerStatus('ctrf', 'CTRF', {
          available: false,
          reason: 'invalid .engine/tests.json: report path is outside the project',
          rootCount: 0,
          discoveryRequiresTooling: false,
        }),
        providerStatus('cargo', 'Cargo'),
      ],
      [
        {
          providerId: 'cargo',
          rootId: 'cargo:root',
          message: 'cargo discovery timed out',
        },
      ],
    )
    fake.discoverHandler = async () => report
    const { result } = await renderWorkspace(fake)

    await act(async () => {
      await result.current.discover()
    })
    expect(result.current.providers).toEqual(report.providers)
    expect(result.current.catalogErrors).toEqual(report.errors)
    expect(result.current.discoveryError).toBeNull()
    // The affected root remains in the tree; unavailable providers are not
    // turned into an empty-project claim.
    expect(collectLabels(result.current.tree)).toContain('one')
    expect(collectLabels(result.current.tree)).toContain('two')
  })

  it('discovers before a run command issued before the Tests view is opened', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)

    let action = Promise.resolve()
    await act(async () => {
      action = result.current.runAll()
      await nextTick()
    })
    expect(fake.discoverCalls).toEqual([false])
    expect(fake.startRunCalls).toHaveLength(1)
    const call = fake.startRunCalls[0]
    expect(call.request).toMatchObject({
      providerId: 'vitest',
      rootId: 'vitest:root',
      profileId: 'vitest:run',
      scope: { type: 'all' },
    })
    await act(async () => {
      call.resolve(infoFor(call.request))
      await action
    })
    expect(result.current.runs).toHaveLength(1)
  })

  it('loads recent runs once, bounds finished history and hydrates the newest', async () => {
    const fake = createFakeClient()
    const infos = Array.from({ length: 25 }, (_, index) =>
      infoFor(requestFor(vitestRoot()), {
        runId: `run_${index + 1}`,
        startSequence: index + 1,
        state: 'passed',
        label: `Run ${index + 1}`,
      }),
    )
    fake.recentInfos = infos
    const newest = infos[24]
    fake.resultsHandler = async (runId) =>
      runId === 'run_25'
        ? runRecord(newest, {
            results: [testResult('vitest:test:adds', 'passed')],
          })
        : null
    const { result } = await renderWorkspace(fake)
    await flush()

    expect(fake.recentCalls).toBe(1)
    expect(result.current.runs).toHaveLength(TEST_RECENT_RUN_LIMIT)
    expect(result.current.runs.map((run) => run.info.runId)).toEqual(
      Array.from(
        { length: TEST_RECENT_RUN_LIMIT },
        (_, index) => `run_${25 - index}`,
      ),
    )
    expect(result.current.selectedRunId).toBe('run_25')
    expect(fake.resultsCalls).toContain('run_25')
    expect(result.current.selectedRun?.hydrate).toBe('record')
    expect(result.current.activeRuns).toBe(0)
  })

  it('never overwrites a live record with an older recent snapshot', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1, label: 'Live label' },
    )
    await emitFinished(call, 2, {
      ...info,
      state: 'passed',
      label: 'Live label',
    })

    fake.recentInfos = [
      infoFor(call.request, {
        runId: 'run_1',
        startSequence: 1,
        state: 'running',
        label: 'Stale snapshot',
      }),
    ]
    await act(async () => {
      await result.current.reloadRecent()
    })
    const run = result.current.runs.find((candidate) => candidate.info.runId === 'run_1')
    expect(run?.info.state).toBe('passed')
    expect(run?.info.label).toBe('Live label')
    expect(result.current.runs).toHaveLength(1)
  })
})

describe('buildTestTree', () => {
  it('groups provider -> root -> file -> suite -> test and omits trivial levels', () => {
    const report = vitestReport()
    const tree = buildTestTree(report.catalog, report.providers, {}, noFilters())
    expect(tree).toHaveLength(1)
    const file = tree[0]
    expect(file.kind).toBe('file')
    expect(file.key).toBe('vitest:file:src/args.test.ts')
    expect(file.filePath).toBe('src/args.test.ts')
    expect(file.children[0]).toMatchObject({ kind: 'suite', label: 'args' })
    expect(file.children[0].children.map((node) => node.key)).toEqual([
      'vitest:test:adds',
      'vitest:test:subtracts',
    ])
    expect(findNodeByKey(tree, 'vitest:root')).toBeNull()

    const multi = multiProviderReport()
    const multiTree = buildTestTree(
      multi.catalog,
      multi.providers,
      {},
      noFilters(),
    )
    expect(multiTree.map((node) => [node.kind, node.label])).toEqual([
      ['provider', 'Vitest'],
      ['provider', 'Cargo'],
    ])
    expect(multiTree[0].children.map((node) => node.label)).toEqual(['ui'])
    expect(multiTree[1].children.map((node) => node.label)).toEqual(['engine'])
  })

  it('keeps a root-only command catalog visible as its root row', () => {
    const root = ctrfRoot()
    const report = makeReport(
      [root],
      [rootItem(root)],
      [providerStatus('ctrf', 'CTRF', { discoveryRequiresTooling: false })],
    )
    const tree = buildTestTree(
      report.catalog,
      report.providers,
      {},
      noFilters(),
    )
    expect(tree).toHaveLength(1)
    expect(tree[0]).toMatchObject({
      key: 'ctrf:root',
      kind: 'root',
      label: 'Browser tests',
      status: 'notRun',
    })
    expect(tree[0].item?.runnable).toBe(true)
    expect(tree[0].counts.total).toBe(0)
    expect(tree[0].children).toEqual([])
  })

  it('keeps empty command roots visible next to populated roots', () => {
    const populated = ctrfRoot()
    const empty: TestRoot = {
      ...ctrfRoot(),
      id: 'ctrf:empty',
      label: 'Empty command',
    }
    const report = makeReport(
      [populated, empty],
      [...ctrfItems(), rootItem(empty)],
      [
        providerStatus('ctrf', 'CTRF', {
          rootCount: 2,
          discoveryRequiresTooling: false,
        }),
      ],
    )
    const tree = buildTestTree(
      report.catalog,
      report.providers,
      {},
      noFilters(),
    )
    expect(tree.map((node) => node.key)).toEqual(['ctrf:root', 'ctrf:empty'])
    const emptyNode = findNodeByKey(tree, 'ctrf:empty')
    expect(emptyNode).toMatchObject({
      kind: 'root',
      label: 'Empty command',
      status: 'notRun',
    })
    expect(emptyNode?.counts.total).toBe(0)
    expect(emptyNode?.children).toEqual([])
  })

  it('does not synthesize a File level for providers without file items', () => {
    const report = cargoReport()
    const tree = buildTestTree(report.catalog, report.providers, {}, noFilters())
    expect(tree).toHaveLength(1)
    expect(tree[0].key).toBe('cargo:suite:engine')
    expect(tree[0].kind).toBe('suite')
    expect(tree[0].filePath).toBeNull()
    expect(tree[0].children.map((node) => node.key)).toEqual([
      'cargo:test:one',
      'cargo:test:two',
    ])
  })

  it('attaches orphan items to their root and never treats a label as a path', () => {
    const root = vitestRoot()
    const orphan = reportOnlyItem()
    const catalog: TestCatalog = {
      roots: [root],
      items: [
        rootItem(root),
        {
          id: 'vitest:file:labelled',
          rootId: root.id,
          parentId: root.id,
          kind: 'file',
          label: 'src/looks-like.test.ts',
          location: null,
          runnable: true,
        },
        {
          id: 'vitest:test:orphan',
          rootId: root.id,
          parentId: 'missing-parent',
          kind: 'test',
          label: 'orphan',
          location: null,
          runnable: false,
        },
      ],
    }
    const tree = buildTestTree(
      catalog,
      [providerStatus('vitest', 'Vitest')],
      {},
      noFilters(),
    )
    expect(tree.map((node) => node.key)).toEqual([
      'vitest:file:labelled',
      'vitest:test:orphan',
    ])
    expect(tree[0].filePath).toBeNull()
    expect(orphan.runnable).toBe(false)
  })

  it('aggregates counts, status and durations and keeps counts stable under filters', () => {
    const report = vitestReport()
    const owners: Record<string, TestItemOwner> = {
      'vitest:test:adds': owner('run_1', 1, 'passed', 5),
      'vitest:test:subtracts': owner('run_1', 1, 'failed', 7),
    }
    const tree = buildTestTree(report.catalog, report.providers, owners, noFilters())
    const suite = findNodeByKey(tree, 'vitest:suite:args')
    expect(suite?.counts).toMatchObject({
      total: 2,
      passed: 1,
      failed: 1,
      notRun: 0,
    })
    expect(suite?.status).toBe('failed')
    expect(suite?.durationMs).toBe(12)
    expect(findNodeByKey(tree, 'vitest:test:adds')?.status).toBe('passed')

    const queryTree = buildTestTree(report.catalog, report.providers, owners, {
      ...noFilters(),
      query: 'SUBTRACTS',
    })
    const querySuite = findNodeByKey(queryTree, 'vitest:suite:args')
    expect(querySuite?.children.map((node) => node.key)).toEqual([
      'vitest:test:subtracts',
    ])
    expect(querySuite?.counts).toMatchObject({ total: 2, passed: 1, failed: 1 })
    expect(querySuite?.status).toBe('failed')

    const statusTree = buildTestTree(report.catalog, report.providers, owners, {
      ...noFilters(),
      status: 'passed',
    })
    expect(
      findNodeByKey(statusTree, 'vitest:suite:args')?.children.map(
        (node) => node.key,
      ),
    ).toEqual(['vitest:test:adds'])
    expect(
      findNodeByKey(statusTree, 'vitest:suite:args')?.counts.total,
    ).toBe(2)

    expect(
      buildTestTree(report.catalog, report.providers, owners, {
        ...noFilters(),
        status: 'errored',
      }),
    ).toEqual([])
    expect(
      buildTestTree(report.catalog, report.providers, owners, {
        ...noFilters(),
        query: 'no-such-test',
      }),
    ).toEqual([])

    const active = buildTestTree(
      report.catalog,
      report.providers,
      {
        ...owners,
        'vitest:test:adds': owner('run_2', 2, 'queued', null),
      },
      noFilters(),
    )
    expect(findNodeByKey(active, 'vitest:test:adds')?.active).toBe(true)
    expect(findNodeByKey(active, 'vitest:suite:args')?.active).toBe(true)
  })

  it('uses provider labels and provider filters without changing subtree counts', () => {
    const report = multiProviderReport()
    const owners: Record<string, TestItemOwner> = {
      'cargo:test:one': owner('run_1', 1, 'passed', 3),
    }
    const filtered = buildTestTree(report.catalog, report.providers, owners, {
      ...noFilters(),
      providerId: 'cargo',
    })
    expect(filtered.map((node) => node.label)).toEqual(['Cargo'])
    expect(findNodeByKey(filtered, 'vitest:test:adds')).toBeNull()
    expect(
      findNodeByKey(filtered, 'cargo:suite:engine')?.counts.total,
    ).toBe(2)
    expect(
      findNodeByKey(filtered, 'cargo:suite:engine')?.status,
    ).toBe('passed')
  })

  it('computes runnable scopes from locations and never from labels', () => {
    const report = vitestReport()
    const catalog = report.catalog
    const fileNode = buildTestTree(
      catalog,
      report.providers,
      {},
      noFilters(),
    )[0]
    expect(testItemScope(fileNode.item!, catalog)).toEqual({
      type: 'file',
      rootId: 'vitest:root',
      file: 'src/args.test.ts',
    })
    const testNode = findNodeByKey(
      buildTestTree(catalog, report.providers, {}, noFilters()),
      'vitest:test:adds',
    )
    expect(testItemScope(testNode!.item!, catalog)).toEqual({
      type: 'items',
      rootId: 'vitest:root',
      itemIds: ['vitest:test:adds'],
    })

    const root = vitestRoot()
    const noLocationCatalog: TestCatalog = {
      roots: [root],
      items: [
        rootItem(root),
        {
          id: 'no-location-file',
          rootId: root.id,
          parentId: root.id,
          kind: 'file',
          label: 'src/foo.test.ts',
          location: null,
          runnable: true,
        },
        {
          id: 'no-location-test',
          rootId: root.id,
          parentId: 'no-location-file',
          kind: 'test',
          label: 'foo',
          location: null,
          runnable: true,
        },
      ],
    }
    const noLocationTree = buildTestTree(
      noLocationCatalog,
      [providerStatus('vitest', 'Vitest')],
      {},
      noFilters(),
    )
    expect(
      testItemScope(noLocationTree[0].item!, noLocationCatalog),
    ).toEqual({
      type: 'items',
      rootId: root.id,
      itemIds: ['no-location-file'],
    })
    expect(
      testItemScope(
        findNodeByKey(noLocationTree, 'no-location-test')!.item!,
        noLocationCatalog,
      ),
    ).toEqual({
      type: 'items',
      rootId: root.id,
      itemIds: ['no-location-test'],
    })
  })
})

describe('unknown locations and file-scope fallback capabilities', () => {
  it('derives the locations-unavailable root state only when no test or suite has a location', () => {
    const root = vitestRoot()
    const located: TestCatalog = {
      roots: [root],
      items: [rootItem(root), ...vitestItems()],
    }
    expect(unlocatedTestRoots(located)).toEqual([])

    const unlocated: TestCatalog = {
      roots: [root],
      items: located.items.map((item) =>
        item.kind === 'test' || item.kind === 'suite'
          ? { ...item, location: null }
          : item,
      ),
    }
    expect(unlocatedTestRoots(unlocated).map((candidate) => candidate.id)).toEqual([
      root.id,
    ])
    expect(
      unlocatedTestRoots({ roots: [root], items: [rootItem(root)] }),
    ).toEqual([])
    expect(unlocatedTestRoots(null)).toEqual([])
  })

  it('selects file-scope fallback roots only for capable providers under the root', () => {
    const root: TestRoot = {
      ...cargoRoot(),
      cwd: `${PROJECT}/packages/api`,
    }
    const catalog: TestCatalog = { roots: [root], items: [] }
    const capable = [
      providerStatus('cargo', 'Cargo', { fileScopeFallback: true }),
    ]
    expect(
      fileScopeFallbackRoots(
        catalog,
        capable,
        PROJECT,
        'packages/api/src/lib.rs',
      ).map((candidate) => candidate.id),
    ).toEqual([root.id])
    expect(
      fileScopeFallbackRoots(catalog, capable, PROJECT, 'packages/other/src/lib.rs'),
    ).toEqual([])
    const located: TestCatalog = {
      roots: [root],
      items: [
        {
          id: 'cargo:test:located',
          rootId: root.id,
          parentId: root.id,
          kind: 'test',
          label: 'located',
          location: loc('packages/api/src/lib.rs', 3),
          runnable: true,
        },
      ],
    }
    expect(
      fileScopeFallbackRoots(
        located,
        capable,
        PROJECT,
        'packages/api/src/lib.rs',
      ),
    ).toEqual([])
    expect(
      fileScopeFallbackRoots(
        catalog,
        [providerStatus('cargo', 'Cargo', { fileScopeFallback: false })],
        PROJECT,
        'packages/api/src/lib.rs',
      ),
    ).toEqual([])
    const unsupported: TestCatalog = {
      roots: [
        {
          ...root,
          profiles: root.profiles.map((profile) =>
            profile.kind === 'run' ? { ...profile, supported: false } : profile,
          ),
        },
      ],
      items: [],
    }
    expect(
      fileScopeFallbackRoots(
        unsupported,
        capable,
        PROJECT,
        'packages/api/src/lib.rs',
      ),
    ).toEqual([])
  })
})

describe('test workspace runs and ownership', () => {
  it('applies latest-started ownership and keeps the older completion in its own run', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    const second = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_2', startSequence: 2 },
    )
    expect(result.current.selectedRunId).toBe('run_2')

    emit(
      second.call,
      resultEvent(1, second.info, testResult('vitest:test:adds', 'passed')),
    )
    emit(
      first.call,
      resultEvent(1, first.info, testResult('vitest:test:adds', 'failed')),
    )
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('passed')
    const firstView = result.current.runs.find(
      (run) => run.info.runId === 'run_1',
    )
    expect(firstView?.results).toHaveLength(1)
    expect(firstView?.results[0].status).toBe('failed')

    await emitFinished(first.call, 2, {
      ...first.info,
      state: 'failed',
    })
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('passed')
    await emitFinished(second.call, 2, {
      ...second.info,
      state: 'passed',
    })
    expect(
      result.current.runs.find((run) => run.info.runId === 'run_1')?.info.state,
    ).toBe('failed')
    expect(
      result.current.runs.find((run) => run.info.runId === 'run_2')?.info.state,
    ).toBe('passed')
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('passed')
  })

  it('applies event order against the start return and ignores stale or post-terminal events', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    const { call, promise } = await beginRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
    )
    const info = infoFor(call.request, { runId: 'run_1', startSequence: 1 })
    emit(call, startedEvent(1, info))
    expect(result.current.runs).toHaveLength(1)
    expect(result.current.runs[0].info.state).toBe('running')

    emit(call, resultEvent(2, info, testResult('vitest:test:adds', 'passed')))
    // Duplicate/older sequence and the late start return must not overwrite it.
    emit(call, resultEvent(2, info, testResult('vitest:test:adds', 'failed')))
    emit(call, resultEvent(1, info, testResult('vitest:test:adds', 'failed')))
    await act(async () => {
      call.resolve({ ...info, state: 'running', label: 'Late start return' })
      await promise
    })
    expect(result.current.runs).toHaveLength(1)
    expect(result.current.runs[0].info.label).toBe('Tests')
    expect(result.current.runs[0].results).toEqual([
      testResult('vitest:test:adds', 'passed'),
    ])

    await emitFinished(call, 3, { ...info, state: 'passed' })
    await emitFinished(call, 4, { ...info, state: 'errored' })
    expect(result.current.runs[0].info.state).toBe('passed')
    expect(result.current.runs[0].info.label).toBe('Tests')
  })

  it('marks unreported items notRun on cancellation, keeps reported results and never fabricates a pass', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runAll(),
      { runId: 'run_1', startSequence: 1 },
    )

    emit(call, resultEvent(1, info, testResult('vitest:test:adds', 'passed')))
    await emitFinished(call, 2, { ...info, state: 'cancelled' })

    const run = result.current.runs[0]
    expect(run.info.state).toBe('cancelled')
    expect(run.results.map((entry) => entry.itemId)).toEqual([
      'vitest:test:adds',
    ])
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('passed')
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:subtracts')?.status,
    ).toBe('notRun')
  })

  it('treats a zero-result failed compile as a run error with separate coverage errors', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    await emitFinished(call, 2, {
      ...info,
      state: 'errored',
      resultError: 'the test report was invalid',
      error: 'the test report was invalid',
      coverageError: 'coverage tool is not installed',
    })

    const run = result.current.runs[0]
    expect(run.info.state).toBe('errored')
    expect(run.info.resultError).toBe('the test report was invalid')
    expect(run.info.coverageError).toBe('coverage tool is not installed')
    expect(run.results).toEqual([])
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('notRun')
  })

  it('keeps noTests and incomplete terminal states distinct and never pass-styled', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    await emitFinished(first.call, 2, {
      ...first.info,
      state: 'noTests',
    })
    expect(
      result.current.runs.find((run) => run.info.runId === 'run_1')?.info.state,
    ).toBe('noTests')

    const second = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_2', startSequence: 2 },
    )
    await emitFinished(second.call, 2, {
      ...second.info,
      state: 'incomplete',
    })
    expect(
      result.current.runs.find((run) => run.info.runId === 'run_2')?.info.state,
    ).toBe('incomplete')
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('notRun')
  })

  it('streams output, records offset gaps and applies the display tail marker', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )

    emit(call, outputEvent(1, info, 'hello', 0))
    emit(call, outputEvent(2, info, 'world', 10))
    expect(result.current.runs[0].output.stdout).toBe('helloworld')
    expect(result.current.runs[0].outputGaps.stdout).toBe(true)
    expect(result.current.runs[0].displayTruncated.stdout).toBe(false)

    emit(
      call,
      outputEvent(3, info, SERVICE_TRUNCATION_MARKER, 10, {
        truncated: true,
      }),
    )
    expect(result.current.runs[0].output.stdout).toBe(
      `helloworld${SERVICE_TRUNCATION_MARKER}`,
    )
    expect(result.current.runs[0].output.truncated).toBe(true)
    expect(result.current.runs[0].displayTruncated.stdout).toBe(false)

    const big = 'x'.repeat(TEST_OUTPUT_DISPLAY_LIMIT + 10)
    emit(call, outputEvent(4, info, big, 10 + SERVICE_TRUNCATION_MARKER.length))
    const output = result.current.runs[0].output.stdout
    expect(output.startsWith(TEST_OUTPUT_DISPLAY_MARKER)).toBe(true)
    expect(result.current.runs[0].displayTruncated.stdout).toBe(true)
    expect(result.current.runs[0].output.truncated).toBe(true)
    expect(output.length).toBe(
      TEST_OUTPUT_DISPLAY_MARKER.length + TEST_OUTPUT_DISPLAY_LIMIT,
    )
    expect(output.endsWith('x')).toBe(true)
  })

  it('replaces live results and output with the authoritative record on Finished', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    const reportOnly = reportOnlyItem()
    const record = runRecord(
      { ...info, state: 'passed', resultsTruncated: true },
      {
        results: [
          testResult('vitest:test:adds', 'passed', { durationMs: 42 }),
        ],
        resultItems: [reportOnly],
        unresolvedItemIds: ['missing:1'],
        output: {
          stdout: 'authoritative stdout\n',
          stderr: 'authoritative stderr\n',
          truncated: true,
        },
        incompleteReason: '1 selected test was not reported',
        evidenceError: 'evidence store failed',
      },
    )
    fake.resultsHandler = async (runId) => (runId === 'run_1' ? record : null)

    emit(call, outputEvent(1, info, 'live output', 0))
    await emitFinished(call, 2, { ...info, state: 'passed' })

    expect(fake.resultsCalls).toEqual(['run_1'])
    const run = result.current.runs[0]
    expect(run.hydrate).toBe('record')
    expect(run.results).toEqual(record.results)
    expect(run.output).toEqual({
      stdout: 'authoritative stdout\n',
      stderr: 'authoritative stderr\n',
      truncated: true,
    })
    expect(run.displayTruncated).toEqual({ stdout: false, stderr: false })
    expect(run.incompleteReason).toBe('1 selected test was not reported')
    expect(run.evidenceError).toBe('evidence store failed')
    expect(run.unresolvedItemIds).toEqual(['missing:1'])
    expect(findNodeByKey(result.current.tree, 'missing:1')).toBeNull()
    expect(result.current.statusFor('missing:1')).toBe('notRun')
    expect(run.info.resultsTruncated).toBe(true)
    expect(result.current.labels[reportOnly.id]?.label).toBe('report only test')
    expect(findNodeByKey(result.current.tree, reportOnly.id)).not.toBeNull()
    expect(
      findNodeByKey(result.current.tree, reportOnly.id)?.item?.runnable,
    ).toBe(false)
  })

  it('keeps the live record when result hydration returns null or fails', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(
      first.call,
      resultEvent(1, first.info, testResult('vitest:test:adds', 'passed')),
    )
    fake.resultsHandler = async () => null
    await emitFinished(first.call, 2, {
      ...first.info,
      state: 'passed',
    })
    let run = result.current.runs.find(
      (candidate) => candidate.info.runId === 'run_1',
    )
    expect(run?.hydrate).toBe('error')
    expect(run?.results[0].status).toBe('passed')
    expect(result.current.resultsError).toBe(
      'The test run is no longer available.',
    )

    const second = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_2', startSequence: 2 },
    )
    emit(
      second.call,
      resultEvent(1, second.info, testResult('vitest:test:adds', 'failed')),
    )
    fake.resultsHandler = async () => {
      throw new Error('test service is gone')
    }
    await emitFinished(second.call, 2, {
      ...second.info,
      state: 'failed',
    })
    run = result.current.runs.find(
      (candidate) => candidate.info.runId === 'run_2',
    )
    expect(run?.hydrate).toBe('error')
    expect(run?.results[0].status).toBe('failed')
    expect(result.current.resultsError).toBe('test service is gone')
  })

  it('merges report-only results, never makes them runnable, and keeps labels and results after refresh', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    const reportOnly = { ...reportOnlyItem(), runnable: true }
    emit(
      call,
      resultEvent(
        1,
        info,
        testResult(reportOnly.id, 'failed', { location: reportOnly.location }),
        reportOnly,
      ),
    )
    expect(findNodeByKey(result.current.tree, reportOnly.id)).not.toBeNull()
    expect(
      findNodeByKey(result.current.tree, reportOnly.id)?.item?.runnable,
    ).toBe(false)
    expect(result.current.labels[reportOnly.id]?.label).toBe('report only test')

    result.current.selectTest(reportOnly.id)
    const before = fake.startRunCalls.length
    await act(async () => {
      await result.current.runItem(reportOnly.id)
    })
    expect(fake.startRunCalls).toHaveLength(before)
    expect(result.current.notice).toBe(
      'This test can only run as part of its configured command.',
    )

    fake.discoverHandler = async () => vitestReport()
    await act(async () => {
      await result.current.refresh()
    })
    expect(findNodeByKey(result.current.tree, reportOnly.id)).toBeNull()
    expect(result.current.labels[reportOnly.id]?.label).toBe('report only test')
    expect(result.current.runs[0].results[0].itemId).toBe(reportOnly.id)
    expect(result.current.selectedTestId).toBeNull()
  })

  it('never promotes a report-only item to runnable across a result and its Finished hydration', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    const reportOnly = { ...reportOnlyItem(), runnable: true }
    emit(
      call,
      resultEvent(
        1,
        info,
        testResult(reportOnly.id, 'failed', { location: reportOnly.location }),
        reportOnly,
      ),
    )
    expect(
      findNodeByKey(result.current.tree, reportOnly.id)?.item?.runnable,
    ).toBe(false)
    expect(result.current.statusFor(reportOnly.id)).toBe('failed')

    const record = runRecord(
      { ...info, state: 'failed' },
      {
        results: [testResult(reportOnly.id, 'failed')],
        resultItems: [{ ...reportOnly, runnable: true }],
      },
    )
    fake.resultsHandler = async (runId) =>
      runId === 'run_1' ? record : null
    await emitFinished(call, 2, { ...info, state: 'failed' })

    expect(
      findNodeByKey(result.current.tree, reportOnly.id)?.item?.runnable,
    ).toBe(false)
    expect(result.current.labels[reportOnly.id]?.label).toBe(
      'report only test',
    )
    expect(result.current.canRerunFailed).toBe(false)
    expect(result.current.rerunFailedReason).toBe(
      'A failed test can only run as part of its configured command.',
    )
    const startsBefore = fake.startRunCalls.length
    await act(async () => {
      await result.current.runItem(reportOnly.id)
      await result.current.rerunFailed()
    })
    expect(fake.startRunCalls).toHaveLength(startsBefore)
  })

  it('keeps the newer owner when an older run finishes and hydrates a conflicting record', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    const second = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_2', startSequence: 2 },
    )
    emit(
      second.call,
      resultEvent(1, second.info, testResult('vitest:test:adds', 'passed')),
    )
    emit(
      first.call,
      resultEvent(1, first.info, testResult('vitest:test:adds', 'failed')),
    )
    const record = runRecord(
      { ...first.info, state: 'failed' },
      { results: [testResult('vitest:test:adds', 'failed')] },
    )
    fake.resultsHandler = async (runId) =>
      runId === 'run_1' ? record : null
    await emitFinished(first.call, 2, { ...first.info, state: 'failed' })

    expect(
      result.current.runs.find((run) => run.info.runId === 'run_1')?.results[0]
        .status,
    ).toBe('failed')
    expect(result.current.owners['vitest:test:adds']).toMatchObject({
      runId: 'run_2',
      status: 'passed',
    })
    expect(result.current.statusFor('vitest:test:adds')).toBe('passed')
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds')?.status,
    ).toBe('passed')
  })

  it('keeps unfiltered owners and statusFor available when filters hide the tree', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(call, resultEvent(1, info, testResult('vitest:test:adds', 'passed')))
    result.current.setFilters({ providerId: 'cargo', query: 'zzz' })
    await flush()

    expect(result.current.tree).toEqual([])
    expect(result.current.owners['vitest:test:adds']).toMatchObject({
      runId: 'run_1',
      status: 'passed',
    })
    expect(result.current.statusFor('vitest:test:adds')).toBe('passed')
    expect(result.current.statusFor('vitest:test:never-ran')).toBe('notRun')
  })

  it('keeps filters, selection and results independent and runs the real selected scope', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(
      first.call,
      resultEvent(1, first.info, testResult('vitest:test:adds', 'passed')),
    )
    result.current.selectTest('vitest:test:adds')
    result.current.setFilters({ query: 'subtracts' })
    await flush()
    expect(result.current.selectedTestId).toBe('vitest:test:adds')
    expect(result.current.runs[0].results).toHaveLength(1)
    expect(
      findNodeByKey(result.current.tree, 'vitest:test:adds'),
    ).toBeNull()

    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runSelected(),
    )
    expect(call.request).toMatchObject({
      providerId: 'vitest',
      rootId: 'vitest:root',
      profileId: 'vitest:run',
      scope: {
        type: 'items',
        rootId: 'vitest:root',
        itemIds: ['vitest:test:adds'],
      },
    })
    await act(async () => {
      call.resolve(
        infoFor(call.request, { runId: 'run_2', startSequence: 2 }),
      )
      await promise
    })
    expect(result.current.runs).toHaveLength(2)
  })

  it('uses a File scope for runFile and never falls back to the root', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runFile('src/args.test.ts'),
    )
    expect(call.request.scope).toEqual({
      type: 'file',
      rootId: 'vitest:root',
      file: 'src/args.test.ts',
    })
    await act(async () => {
      call.resolve(infoFor(call.request))
      await promise
    })
    const before = fake.startRunCalls.length
    await act(async () => {
      await result.current.runFile('src/missing.test.ts')
    })
    expect(fake.startRunCalls).toHaveLength(before)
    expect(result.current.notice).toBe(
      'No runnable test is located in that file.',
    )
  })

  it('uses the documented Cargo file-scope fallback when no located runnable item matches', async () => {
    const fake = createFakeClient()
    const root = cargoRoot()
    const report = makeReport(
      [root],
      [
        rootItem(root),
        {
          id: 'cargo:test:works',
          rootId: root.id,
          parentId: root.id,
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
      [providerStatus('cargo', 'Cargo', { fileScopeFallback: true })],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runFile('src/lib.rs'),
    )
    expect(call.request.scope).toEqual({
      type: 'file',
      rootId: root.id,
      file: 'src/lib.rs',
    })
    await act(async () => {
      call.resolve(infoFor(call.request))
      await promise
    })
    expect(fake.startRunCalls).toHaveLength(1)
  })

  it('does not add fallback roots when a located runnable target already matches an overlapping workspace file', async () => {
    const fake = createFakeClient()
    const workspaceRoot: TestRoot = {
      ...cargoRoot(),
      id: 'cargo:workspace',
      label: 'workspace',
      cwd: PROJECT,
    }
    const member: TestRoot = {
      ...cargoRoot(),
      id: 'cargo:api',
      label: 'api',
      cwd: `${PROJECT}/crates/api`,
    }
    const file = 'crates/api/src/lib.rs'
    const report = makeReport(
      [workspaceRoot, member],
      [
        rootItem(workspaceRoot),
        rootItem(member),
        {
          id: 'cargo:api:test:works',
          rootId: member.id,
          parentId: member.id,
          kind: 'test',
          label: 'works',
          location: loc(file, 5),
          runnable: true,
        },
      ],
      [providerStatus('cargo', 'Cargo', { fileScopeFallback: true })],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    const { promise } = await beginAction(result, (workspace) =>
      workspace.runFile(file),
    )
    await act(async () => {
      for (const call of fake.startRunCalls) {
        call.resolve(infoFor(call.request))
      }
      await promise
    })
    expect(fake.startRunCalls.map((call) => call.request.rootId)).toEqual([
      member.id,
    ])
  })

  it('does not add a Cargo fallback root when another provider already has a located runnable target', async () => {
    const fake = createFakeClient()
    const vitest = vitestRoot()
    const cargo = cargoRoot()
    const file = 'src/app.ts'
    const report = makeReport(
      [vitest, cargo],
      [
        rootItem(vitest),
        rootItem(cargo),
        {
          id: 'vitest:test:renders',
          rootId: vitest.id,
          parentId: vitest.id,
          kind: 'test',
          label: 'renders',
          location: loc(file, 3),
          runnable: true,
        },
        {
          id: 'cargo:test:works',
          rootId: cargo.id,
          parentId: cargo.id,
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
      [
        providerStatus('vitest', 'Vitest'),
        providerStatus('cargo', 'Cargo', { fileScopeFallback: true }),
      ],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    const { promise } = await beginAction(result, (workspace) =>
      workspace.runFile(file),
    )
    await act(async () => {
      for (const call of fake.startRunCalls) {
        call.resolve(infoFor(call.request))
      }
      await promise
    })
    expect(fake.startRunCalls.map((call) => call.request.rootId)).toEqual([
      vitest.id,
    ])
  })

  it('runs only the fallback-capable provider for a mixed-provider unlocated file', async () => {
    const fake = createFakeClient()
    const vitest = vitestRoot()
    const cargo = cargoRoot()
    const file = 'src/app.ts'
    const report = makeReport(
      [vitest, cargo],
      [
        rootItem(vitest),
        rootItem(cargo),
        {
          id: 'vitest:test:unlocated',
          rootId: vitest.id,
          parentId: vitest.id,
          kind: 'test',
          label: 'unlocated',
          location: null,
          runnable: true,
        },
        {
          id: 'cargo:test:works',
          rootId: cargo.id,
          parentId: cargo.id,
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
      [
        providerStatus('vitest', 'Vitest'),
        providerStatus('cargo', 'Cargo', { fileScopeFallback: true }),
      ],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    const { promise } = await beginAction(result, (workspace) =>
      workspace.runFile(file),
    )
    await act(async () => {
      for (const call of fake.startRunCalls) {
        call.resolve(infoFor(call.request))
      }
      await promise
    })
    expect(fake.startRunCalls.map((call) => call.request.rootId)).toEqual([
      cargo.id,
    ])
  })

  it('does not broaden runFile without the capability or outside the root', async () => {
    const fake = createFakeClient()
    const vitest = vitestRoot()
    const vitestReport = makeReport(
      [vitest],
      [
        rootItem(vitest),
        {
          id: 'vitest:test:unlocated',
          rootId: vitest.id,
          parentId: vitest.id,
          kind: 'test',
          label: 'unlocated',
          location: null,
          runnable: true,
        },
      ],
      [providerStatus('vitest', 'Vitest')],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, vitestReport)
    await act(async () => {
      await result.current.runFile('src/unlocated.test.ts')
    })
    expect(fake.startRunCalls).toHaveLength(0)
    expect(result.current.notice).toBe(
      'No runnable test is located in that file.',
    )

    const cargo: TestRoot = {
      ...cargoRoot(),
      cwd: `${PROJECT}/packages/api`,
    }
    const outsideReport = makeReport(
      [cargo],
      [
        rootItem(cargo),
        {
          id: 'cargo:test:works',
          rootId: cargo.id,
          parentId: cargo.id,
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
      [providerStatus('cargo', 'Cargo', { fileScopeFallback: true })],
    )
    await discover(result, fake, outsideReport)
    await act(async () => {
      await result.current.runFile('packages/other/src/lib.rs')
    })
    expect(fake.startRunCalls).toHaveLength(0)
    expect(result.current.notice).toBe(
      'No runnable test is located in that file.',
    )
  })

  it('starts root-only command roots from runAll with the all scope', async () => {
    const fake = createFakeClient()
    const root = ctrfRoot()
    const report = makeReport(
      [root],
      [rootItem(root)],
      [providerStatus('ctrf', 'CTRF', { discoveryRequiresTooling: false })],
    )
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runAll(),
    )
    expect(call.request).toEqual({
      providerId: 'ctrf',
      rootId: 'ctrf:root',
      profileId: 'ctrf:run',
      scope: { type: 'all' },
    })
    await act(async () => {
      call.resolve(infoFor(call.request))
      await promise
    })
  })

  it('starts runAll once per supported root and ignores filters', async () => {
    const fake = createFakeClient()
    const report = multiProviderReport()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, report)
    result.current.setFilters({ providerId: 'cargo', query: 'one' })
    const { promise: action } = await beginAction(result, (workspace) =>
      workspace.runAll(),
    )
    expect(fake.startRunCalls).toHaveLength(2)
    expect(
      fake.startRunCalls.map((call) => call.request).map((request) => ({
        rootId: request.rootId,
        profileId: request.profileId,
        scope: request.scope,
      })),
    ).toEqual([
      {
        rootId: 'vitest:root',
        profileId: 'vitest:run',
        scope: { type: 'all' },
      },
      {
        rootId: 'cargo:root',
        profileId: 'cargo:run',
        scope: { type: 'all' },
      },
    ])
    await act(async () => {
      fake.startRunCalls[0].resolve(
        infoFor(fake.startRunCalls[0].request, {
          runId: 'run_1',
          startSequence: 1,
        }),
      )
      fake.startRunCalls[1].resolve(
        infoFor(fake.startRunCalls[1].request, {
          runId: 'run_2',
          startSequence: 2,
        }),
      )
      await action
    })
    expect(result.current.runs).toHaveLength(2)
  })

  it('reruns only individually runnable failed test ids and disables unknown failures', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    expect(result.current.canRerunFailed).toBe(false)
    await act(async () => {
      await result.current.rerunFailed()
    })
    expect(fake.startRunCalls).toHaveLength(0)
    expect(result.current.notice).not.toBeNull()

    const first = await startRun(
      result,
      fake,
      (workspace) => workspace.runAll(),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(
      first.call,
      resultEvent(1, first.info, testResult('vitest:test:adds', 'passed')),
    )
    emit(
      first.call,
      resultEvent(2, first.info, testResult('vitest:test:subtracts', 'failed')),
    )
    emit(
      first.call,
      resultEvent(3, first.info, testResult('vitest:test:adds', 'errored')),
    )
    await emitFinished(first.call, 4, { ...first.info, state: 'failed' })
    expect(result.current.canRerunFailed).toBe(true)

    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.rerunFailed(),
    )
    expect(call.request.scope).toEqual({
      type: 'failed',
      rootId: 'vitest:root',
      itemIds: ['vitest:test:adds', 'vitest:test:subtracts'],
    })
    expect(call.request.profileId).toBe('vitest:run')
    await act(async () => {
      call.resolve(
        infoFor(call.request, { runId: 'run_2', startSequence: 2 }),
      )
      await promise
    })

    const second = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_3', startSequence: 3 },
    )
    emit(
      second.call,
      resultEvent(1, second.info, testResult('ctrf:test:missing', 'failed')),
    )
    await emitFinished(second.call, 2, { ...second.info, state: 'failed' })
    expect(result.current.canRerunFailed).toBe(false)
    expect(result.current.rerunFailedReason).toBe(
      'A failed test is no longer in the test catalog.',
    )
    const startsBefore = fake.startRunCalls.length
    await act(async () => {
      await result.current.rerunFailed()
    })
    expect(fake.startRunCalls).toHaveLength(startsBefore)
  })

  it('disables rerunFailed for known non-runnable CTRF failures', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, ctrfReport())
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runScope('ctrf:root', { type: 'all' }),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(
      call,
      resultEvent(1, info, testResult('ctrf:test:checkout', 'failed')),
    )
    await emitFinished(call, 2, { ...info, state: 'failed' })

    expect(result.current.statusFor('ctrf:test:checkout')).toBe('failed')
    expect(result.current.canRerunFailed).toBe(false)
    expect(result.current.rerunFailedReason).toBe(
      'A failed test can only run as part of its configured command.',
    )
    const startsBefore = fake.startRunCalls.length
    await act(async () => {
      await result.current.rerunFailed()
    })
    expect(fake.startRunCalls).toHaveLength(startsBefore)
  })

  it('disables rerunFailed when failed ids mix runnable and non-runnable items', async () => {
    const base = vitestReport()
    const mixed: TestCatalogReport = {
      ...base,
      catalog: {
        ...base.catalog,
        items: [...base.catalog.items, reportOnlyItem()],
      },
    }
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, mixed)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runAll(),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(
      call,
      resultEvent(1, info, testResult('vitest:test:adds', 'failed')),
    )
    emit(
      call,
      resultEvent(2, info, testResult('ctrf:test:report-only', 'failed')),
    )
    await emitFinished(call, 3, { ...info, state: 'failed' })

    expect(result.current.canRerunFailed).toBe(false)
    expect(result.current.rerunFailedReason).toBe(
      'A failed test can only run as part of its configured command.',
    )
    const startsBefore = fake.startRunCalls.length
    await act(async () => {
      await result.current.rerunFailed()
    })
    expect(fake.startRunCalls).toHaveLength(startsBefore)
  })

  it('never starts narrow requests for non-runnable report-only items', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake, ctrfReport())

    result.current.selectTest('ctrf:test:checkout')
    await act(async () => {
      await result.current.runItem('ctrf:test:checkout')
      await result.current.runSelected()
      await result.current.runFile('browser.spec.ts')
      await result.current.runScope(
        'ctrf:root',
        { type: 'items', rootId: 'ctrf:root', itemIds: ['ctrf:test:checkout'] },
        'ctrf:coverage',
      )
      await result.current.startWatch('ctrf:root', {
        type: 'items',
        rootId: 'ctrf:root',
        itemIds: ['ctrf:test:checkout'],
      })
    })
    expect(fake.startRunCalls).toHaveLength(0)
    expect(fake.startWatchCalls).toHaveLength(0)
    expect(result.current.notice).toBe(
      'This test can only run as part of its configured command.',
    )

    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runAll(),
    )
    expect(call.request.scope).toEqual({ type: 'all' })
    await act(async () => {
      call.resolve(infoFor(call.request))
      await promise
    })
  })

  it('cancels only on accepted state and does not fabricate cancellation', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info } = await startRun(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    emit(call, resultEvent(1, info, testResult('vitest:test:adds', 'passed')))
    fake.cancelHandler = async (runId) => ({
      runId,
      accepted: true,
      state: 'cancelling',
    })
    await act(async () => {
      await result.current.cancelRun('run_1')
    })
    expect(fake.cancelCalls).toEqual(['run_1'])
    expect(result.current.runs[0].info.state).toBe('cancelling')
    expect(result.current.runs[0].results).toHaveLength(1)

    fake.cancelHandler = async (runId) => ({
      runId,
      accepted: false,
      state: 'running',
    })
    await act(async () => {
      await result.current.cancelRun('run_1')
    })
    expect(result.current.runs[0].info.state).toBe('cancelling')
    expect(result.current.notice).toBe('The test run could not be cancelled.')

    await emitFinished(call, 2, { ...info, state: 'cancelled' })
    expect(result.current.runs[0].info.state).toBe('cancelled')
    expect(result.current.runs[0].results).toHaveLength(1)
  })

  it('reports start, watch, cancel and stop rejections without rejecting actions', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)

    const runAction = await beginAction(result, (workspace) =>
      workspace.runItem('vitest:test:adds'),
    )
    fake.startRunCalls[0].reject(new Error('start failed'))
    await act(async () => {
      await runAction.promise
      await nextTick()
    })
    expect(result.current.actionError).toBe('start failed')
    expect(result.current.runs).toEqual([])

    const watchAction = await beginAction(result, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    fake.startWatchCalls[0].reject(new Error('watch failed'))
    await act(async () => {
      await watchAction.promise
      await nextTick()
    })
    expect(result.current.actionError).toBe('watch failed')
    expect(result.current.watches).toEqual([])

    fake.cancelHandler = async () => {
      throw new Error('cancel failed')
    }
    await act(async () => {
      await result.current.cancelRun('run_missing')
    })
    expect(result.current.actionError).toBe('cancel failed')

    fake.stopWatchHandler = async () => {
      throw new Error('stop failed')
    }
    await act(async () => {
      await result.current.stopWatch('watch_missing')
    })
    expect(result.current.actionError).toBe('stop failed')
  })

  it('cancels and stops active work on project switch and ignores late events', async () => {
    const fake = createFakeClient()
    const { result, rerender } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info, promise } = await startRunPending(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    await act(async () => {
      call.resolve(info)
      await promise
    })

    const watch = await beginWatch(result, fake, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    const watchRequest = watch.call.request
    await act(async () => {
      watch.call.resolve(
        watchInfo(watchRequest, {
          watchId: 'watch_1',
          activeRunId: null,
        }),
      )
      await watch.promise
    })
    const { promise: lateRun } = await beginAction(result, (workspace) =>
      workspace.runItem('vitest:test:subtracts'),
    )
    const lateCall = fake.startRunCalls[fake.startRunCalls.length - 1]

    act(() => {
      call.onEvent(
        resultEvent(
          3,
          { ...info, projectRoot: '/other' },
          testResult('vitest:test:adds', 'failed'),
        ),
      )
    })
    expect(result.current.runs[0].results).toHaveLength(0)

    await act(async () => {
      rerender({ projectRoot: '/other' })
      await nextTick()
    })
    expect(fake.stopWatchCalls).toContain('watch_1')
    expect(fake.cancelCalls).toContain('run_1')
    expect(result.current.catalog).toBeNull()
    expect(result.current.runs).toEqual([])

    act(() => {
      call.onEvent(resultEvent(4, info, testResult('vitest:test:adds', 'passed')))
    })
    expect(result.current.runs).toEqual([])
    await act(async () => {
      lateCall.resolve(
        infoFor(lateCall.request, { runId: 'run_2', startSequence: 2 }),
      )
      await lateRun
      await nextTick()
    })
    expect(result.current.runs).toEqual([])
  })

  it('cancels and stops active work on unmount', async () => {
    const fake = createFakeClient()
    const { result, unmount } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, info, promise } = await startRunPending(
      result,
      fake,
      (workspace) => workspace.runItem('vitest:test:adds'),
      { runId: 'run_1', startSequence: 1 },
    )
    await act(async () => {
      call.resolve(info)
      await promise
    })
    const watch = await beginWatch(result, fake, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    await act(async () => {
      watch.call.resolve(
        watchInfo(watch.call.request, {
          watchId: 'watch_1',
          activeRunId: null,
        }),
      )
      await watch.promise
    })

    act(() => {
      unmount()
    })
    expect(fake.stopWatchCalls).toContain('watch_1')
    expect(fake.cancelCalls).toContain('run_1')
  })
})

describe('test watches and activity', () => {
  it('fills a watch placeholder from its start result and tracks initial and background runs', async () => {
    const fake = createFakeClient()
    const onRunStarted = vi.fn()
    const { result } = await renderWorkspace(fake, { onRunStarted })
    await discover(result, fake)

    const { call, promise } = await beginWatch(result, fake, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    expect(call.request).toEqual({
      providerId: 'vitest',
      rootId: 'vitest:root',
      profileId: 'vitest:watch',
      scope: { type: 'all' },
    })

    emit(call, watchEvent(1, 'watch_1', 'running', 'initial'))
    const initial = infoFor(call.request, {
      runId: 'run_1',
      startSequence: 1,
      watchId: 'watch_1',
    })
    emit(call, startedEvent(2, initial))
    expect(result.current.watches).toHaveLength(1)
    expect(result.current.watches[0]).toMatchObject({
      state: 'running',
      activeRunId: 'run_1',
      trigger: 'initial',
    })
    expect(result.current.activeWatches).toBe(1)
    expect(result.current.selectedRunId).toBe('run_1')
    expect(onRunStarted).toHaveBeenCalledWith(initial, 'user')

    await act(async () => {
      call.resolve(
        watchInfo(call.request, {
          watchId: 'watch_1',
          activeRunId: 'run_1',
          lastRunStartSequence: 1,
        }),
      )
      await promise
    })
    expect(result.current.watches[0].info.label).toBe('Watch')

    const rerun = infoFor(call.request, {
      runId: 'run_2',
      startSequence: 2,
      watchId: 'watch_1',
    })
    emit(
      call,
      watchEvent(3, 'watch_1', 'running', 'projectChange', [
        'src/args.test.ts',
      ]),
    )
    emit(call, startedEvent(4, rerun))
    expect(result.current.watches).toHaveLength(1)
    expect(result.current.watches[0]).toMatchObject({
      state: 'running',
      activeRunId: 'run_2',
      trigger: 'projectChange',
      changedFiles: ['src/args.test.ts'],
    })
    expect(result.current.selectedRunId).toBe('run_1')
    expect(onRunStarted).toHaveBeenLastCalledWith(rerun, 'watch')

    emit(call, watchEvent(5, 'watch_1', 'watching', null))
    expect(result.current.watches[0]).toMatchObject({
      state: 'watching',
      activeRunId: null,
      trigger: 'projectChange',
      changedFiles: ['src/args.test.ts'],
    })

    fake.stopWatchHandler = async (watchId) => ({
      watchId,
      accepted: false,
      state: 'running',
      cancelledRunId: null,
    })
    await act(async () => {
      await result.current.stopWatch('watch_1')
    })
    expect(result.current.watches[0].state).toBe('watching')
    expect(result.current.notice).toBe('The test watch could not be stopped.')

    fake.stopWatchHandler = async (watchId) => ({
      watchId,
      accepted: true,
      state: 'stopped',
      cancelledRunId: null,
    })
    await act(async () => {
      await result.current.stopWatch('watch_1')
    })
    expect(result.current.watches[0].state).toBe('stopped')
    expect(result.current.watches[0].activeRunId).toBeNull()
    expect(result.current.activeWatches).toBe(0)
  })

  it('reports live run and watch counts and excludes recent active snapshots', async () => {
    const fake = createFakeClient()
    const activity = vi.fn()
    const recentActive = infoFor(requestFor(vitestRoot()), {
      runId: 'run_recent',
      startSequence: 9,
      state: 'running',
    })
    fake.recentInfos = [recentActive]
    fake.resultsHandler = async (runId) =>
      runId === 'run_recent' ? runRecord(recentActive) : null
    const { result } = await renderWorkspace(fake, {
      onActivityChange: activity,
    })
    await flush()
    expect(result.current.runs.map((run) => run.info.runId)).toEqual([
      'run_recent',
    ])
    expect(result.current.activeRuns).toBe(0)
    expect(activity).toHaveBeenCalledWith({ activeRuns: 0, activeWatches: 0 })

    await discover(result, fake)
    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runItem('vitest:test:adds'),
    )
    const info = infoFor(call.request, { runId: 'run_1', startSequence: 1 })
    await act(async () => {
      call.resolve(info)
      await promise
      await nextTick()
    })
    expect(result.current.activeRuns).toBe(1)
    expect(activity).toHaveBeenLastCalledWith({
      activeRuns: 1,
      activeWatches: 0,
    })
    await emitFinished(call, 2, { ...info, state: 'passed' })
    expect(result.current.activeRuns).toBe(0)
    expect(activity).toHaveBeenLastCalledWith({
      activeRuns: 0,
      activeWatches: 0,
    })
  })

  it('stops active watches and cancels remaining live runs, reporting partial failures', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const { call, promise } = await beginRun(result, fake, (workspace) =>
      workspace.runItem('vitest:test:adds'),
    )
    const info = infoFor(call.request, { runId: 'run_1', startSequence: 1 })
    await act(async () => {
      call.resolve(info)
      await promise
    })
    const watch = await beginWatch(result, fake, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    await act(async () => {
      watch.call.resolve(
        watchInfo(watch.call.request, {
          watchId: 'watch_1',
          activeRunId: null,
        }),
      )
      await watch.promise
    })

    fake.stopWatchHandler = async (watchId) => ({
      watchId,
      accepted: false,
      state: 'running',
      cancelledRunId: null,
    })
    await act(async () => {
      await result.current.stopAll()
    })
    expect(fake.stopWatchCalls).toEqual(['watch_1'])
    expect(fake.cancelCalls).toEqual(['run_1'])
    expect(result.current.watches[0].state).toBe('running')
    expect(result.current.runs[0].info.state).toBe('cancelling')
    expect(result.current.actionError).toContain('watch')
  })

  it('does not cancel a watch run again after stopping its watch', async () => {
    const fake = createFakeClient()
    const { result } = await renderWorkspace(fake)
    await discover(result, fake)
    const watch = await beginWatch(result, fake, (workspace) =>
      workspace.startWatch('vitest:root', { type: 'all' }),
    )
    emit(watch.call, watchEvent(1, 'watch_1', 'running', 'initial'))
    const runInfo = infoFor(watch.call.request, {
      runId: 'run_1',
      startSequence: 1,
      watchId: 'watch_1',
    })
    emit(watch.call, startedEvent(2, runInfo))
    await act(async () => {
      watch.call.resolve(
        watchInfo(watch.call.request, {
          watchId: 'watch_1',
          activeRunId: 'run_1',
        }),
      )
      await watch.promise
    })
    expect(result.current.runs[0].info.state).toBe('running')

    await act(async () => {
      await result.current.stopAll()
    })
    expect(fake.stopWatchCalls).toEqual(['watch_1'])
    expect(fake.cancelCalls).toEqual([])
    expect(result.current.watches[0].state).toBe('stopped')
    expect(result.current.actionError).toBeNull()
  })
})

describe('testWorkspaceReducer', () => {
  it('keeps per-run results while protecting the latest-started owner', () => {
    let state = createTestWorkspaceState(PROJECT)
    state = testWorkspaceReducer(state, {
      type: 'discoverySucceeded',
      report: vitestReport(),
    })
    const request = requestFor(vitestRoot(), 'vitest:run', {
      type: 'items',
      rootId: 'vitest:root',
      itemIds: ['vitest:test:adds'],
    })
    const first = infoFor(request, { runId: 'run_1', startSequence: 1 })
    const second = infoFor(request, { runId: 'run_2', startSequence: 2 })
    state = testWorkspaceReducer(state, {
      type: 'runObserved',
      info: first,
      cause: 'user',
      live: true,
      fromEvent: false,
    })
    state = testWorkspaceReducer(state, {
      type: 'runObserved',
      info: second,
      cause: 'user',
      live: true,
      fromEvent: false,
    })
    state = testWorkspaceReducer(state, {
      type: 'serviceEvent',
      event: resultEvent(
        1,
        second,
        testResult('vitest:test:adds', 'passed'),
      ),
      cause: 'watch',
    })
    state = testWorkspaceReducer(state, {
      type: 'serviceEvent',
      event: resultEvent(1, first, testResult('vitest:test:adds', 'failed')),
      cause: 'user',
    })
    expect(state.owners['vitest:test:adds']).toMatchObject({
      runId: 'run_2',
      status: 'passed',
    })
    expect(
      state.runs.find((run) => run.info.runId === 'run_1')?.results[0].status,
    ).toBe('failed')

    // A stale sequence and an older completion never overwrite the newer
    // owner.
    state = testWorkspaceReducer(state, {
      type: 'serviceEvent',
      event: resultEvent(
        1,
        second,
        testResult('vitest:test:adds', 'failed'),
      ),
      cause: 'watch',
    })
    state = testWorkspaceReducer(state, {
      type: 'serviceEvent',
      event: finishedEvent(2, { ...first, state: 'failed' }),
      cause: 'user',
    })
    expect(state.owners['vitest:test:adds']).toMatchObject({
      runId: 'run_2',
      status: 'passed',
    })
  })
})

async function startRunPending(
  result: { current: TestWorkspace },
  fake: FakeClient,
  action: (workspace: TestWorkspace) => Promise<void>,
  overrides: Partial<TestRunInfo> = {},
): Promise<{ call: PendingRun; info: TestRunInfo; promise: Promise<void> }> {
  const { call, promise } = await beginRun(result, fake, action)
  const info = infoFor(call.request, overrides)
  return { call, info, promise }
}
