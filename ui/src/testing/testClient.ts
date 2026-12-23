import {
  testCancelRun,
  testDiscover,
  testRecentRuns,
  testResults,
  testStartRun,
  testStartWatch,
  testStopWatch,
} from '../api'
import type {
  TestCancelResult,
  TestCatalogReport,
  TestRunInfo,
  TestRunRecord,
  TestRunRequest,
  TestServiceEvent,
  TestWatchInfo,
  TestWatchStopResult,
} from '../types'

/**
 * Transport seam for the project-scoped test service. The workspace only
 * talks to this interface, so a later transport can replace the Tauri adapter
 * without touching reducer or tree code. Wrappers add no policy: they forward
 * commands, events and errors unchanged.
 */
export type TestClient = {
  discover(refresh: boolean): Promise<TestCatalogReport>
  startRun(
    request: TestRunRequest,
    onEvent: (event: TestServiceEvent) => void,
  ): Promise<TestRunInfo>
  cancelRun(runId: string): Promise<TestCancelResult>
  startWatch(
    request: TestRunRequest,
    onEvent: (event: TestServiceEvent) => void,
  ): Promise<TestWatchInfo>
  stopWatch(watchId: string): Promise<TestWatchStopResult>
  recentRuns(): Promise<TestRunInfo[]>
  results(runId?: string | null): Promise<TestRunRecord | null>
}

export const tauriTestClient: TestClient = {
  discover: (refresh) => testDiscover(refresh),
  startRun: (request, onEvent) => testStartRun(request, onEvent),
  cancelRun: (runId) => testCancelRun(runId),
  startWatch: (request, onEvent) => testStartWatch(request, onEvent),
  stopWatch: (watchId) => testStopWatch(watchId),
  recentRuns: () => testRecentRuns(),
  results: (runId) => testResults(runId),
}
