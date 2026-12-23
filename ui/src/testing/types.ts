import type {
  TestCatalog,
  TestCatalogError,
  TestItem,
  TestItemKind,
  TestLocation,
  TestProfile,
  TestProfileKind,
  TestProviderStatus,
  TestResult,
  TestRunInfo,
  TestRunOutput,
  TestRunPhase,
  TestScope,
  TestStatus,
  TestWatchInfo,
  TestWatchState,
  TestWatchTrigger,
} from '../types'

/** Finished runs retained in the workspace; all observed active runs stay. */
export const TEST_RECENT_RUN_LIMIT = 20

/** Display tail per stream; the service's 8 MiB tail remains authoritative. */
export const TEST_OUTPUT_DISPLAY_LIMIT = 512 * 1024

export const TEST_OUTPUT_DISPLAY_MARKER =
  '[earlier output truncated for display]\n'

export type TestFilters = {
  providerId: string | 'all'
  query: string
  status: TestStatus | 'all'
}

export type TestItemOwner = {
  runId: string
  startSequence: number
  status: TestStatus
  durationMs: number | null
  location: TestLocation | null
  failureMessage: string | null
  source: 'queued' | 'result' | 'notRun'
}

export type TestRunProgress = {
  phase: TestRunPhase
  message: string
  completedCommands: number
  totalCommands: number
}

export type TestRunHydration = 'live' | 'record' | 'info' | 'error'

/** Why the workspace first observed a run; drives selection and auto-open. */
export type TestRunCause = 'user' | 'watch' | 'hydrated'

export type TestRunView = {
  info: TestRunInfo
  profileKind: TestProfileKind | null
  results: TestResult[]
  output: TestRunOutput
  displayTruncated: { stdout: boolean; stderr: boolean }
  outputGaps: { stdout: boolean; stderr: boolean }
  progress: TestRunProgress | null
  incompleteReason: string | null
  evidenceError: string | null
  terminationErrors: string[]
  unresolvedItemIds: string[]
  hydrate: TestRunHydration
  live: boolean
}

export type TestWatchView = {
  info: TestWatchInfo
  state: TestWatchState
  activeRunId: string | null
  trigger: TestWatchTrigger | null
  changedFiles: string[]
  error: string | null
}

export type TestLabel = {
  label: string
  location: TestLocation | null
}

export type TestRunTracking = {
  lastSequence: number
  scopeClaimed: boolean
  provisional: boolean
  offsets: { stdout: number; stderr: number }
  gaps: { stdout: boolean; stderr: boolean }
}

export type TestWorkspaceState = {
  projectRoot: string
  catalog: TestCatalog | null
  providers: TestProviderStatus[]
  catalogErrors: TestCatalogError[]
  loading: boolean
  loadedOnce: boolean
  discoveryError: string | null
  actionError: string | null
  resultsError: string | null
  notice: string | null
  filters: TestFilters
  selectedTestId: string | null
  selectedRunId: string | null
  runs: TestRunView[]
  watches: TestWatchView[]
  owners: Record<string, TestItemOwner>
  labels: Record<string, TestLabel>
  runTracking: Record<string, TestRunTracking>
}

export type TestTreeCounts = Record<TestStatus, number> & { total: number }

/**
 * The workspace surface consumed by the Tests view, the results panel, the
 * editor decorations and the App commands. Async actions always resolve and
 * report failures through state; they never reject into React.
 */
export type TestWorkspace = {
  projectRoot: string
  catalog: TestCatalog | null
  providers: TestProviderStatus[]
  catalogErrors: TestCatalogError[]
  tree: TestTreeNode[]
  filters: TestFilters
  selectedTestId: string | null
  selectedRunId: string | null
  selectedRun: TestRunView | null
  runs: TestRunView[]
  watches: TestWatchView[]
  owners: Record<string, TestItemOwner>
  labels: Record<string, TestLabel>
  profilesByRoot: Record<string, TestProfile[]>
  activeRuns: number
  activeWatches: number
  canRerunFailed: boolean
  rerunFailedReason: string | null
  loading: boolean
  loadedOnce: boolean
  discoveryError: string | null
  actionError: string | null
  resultsError: string | null
  notice: string | null
  discover(): Promise<void>
  refresh(): Promise<void>
  reloadRecent(): Promise<void>
  runAll(): Promise<void>
  runSelected(): Promise<void>
  runFile(file: string, profileId?: string): Promise<void>
  runItem(itemId: string, profileId?: string): Promise<void>
  runScope(
    rootId: string,
    scope: TestScope,
    profileId?: string,
  ): Promise<void>
  rerunFailed(): Promise<void>
  cancelRun(runId: string): Promise<void>
  stopAll(): Promise<void>
  startWatch(
    rootId: string,
    scope: TestScope,
    profileId?: string,
  ): Promise<void>
  stopWatch(watchId: string): Promise<void>
  selectTest(itemId: string | null): void
  selectRun(runId: string | null): void
  setFilters(patch: Partial<TestFilters>): void
  clearNotice(): void
  labelFor(itemId: string): string
  statusFor(itemId: string): TestStatus
}

export type TestTreeNode = {
  key: string
  kind: TestItemKind | 'provider'
  item: TestItem | null
  rootId: string
  providerId: string
  filePath: string | null
  label: string
  children: TestTreeNode[]
  counts: TestTreeCounts
  status: TestStatus
  active: boolean
  durationMs: number | null
}

export function createTestWorkspaceState(
  projectRoot: string,
): TestWorkspaceState {
  return {
    projectRoot,
    catalog: null,
    providers: [],
    catalogErrors: [],
    loading: false,
    loadedOnce: false,
    discoveryError: null,
    actionError: null,
    resultsError: null,
    notice: null,
    filters: { providerId: 'all', query: '', status: 'all' },
    selectedTestId: null,
    selectedRunId: null,
    runs: [],
    watches: [],
    owners: {},
    labels: {},
    runTracking: {},
  }
}
