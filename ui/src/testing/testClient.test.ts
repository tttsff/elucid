import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  TestCatalogReport,
  TestRunInfo,
  TestRunRequest,
  TestServiceEvent,
  TestWatchInfo,
} from '../types'
import { tauriTestClient } from './testClient'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage?: unknown
  },
}))

const mockedInvoke = vi.mocked(invoke)

type InvokePayload = {
  request?: TestRunRequest
  channel?: { onmessage?: (event: TestServiceEvent) => void }
  refresh?: boolean
  runId?: string | null
  watchId?: string
}

const request: TestRunRequest = {
  providerId: 'vitest',
  rootId: 'vitest:root',
  profileId: 'vitest:run',
  scope: { type: 'items', rootId: 'vitest:root', itemIds: ['test-1'] },
}

const report: TestCatalogReport = {
  catalog: {
    roots: [
      {
        id: 'vitest:root',
        providerId: 'vitest',
        label: 'ui',
        cwd: '/repo',
        profiles: [],
      },
    ],
    items: [],
  },
  providers: [
    {
      providerId: 'vitest',
      label: 'Vitest',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: true,
      fileScopeFallback: false,
    },
    {
      providerId: 'ctrf',
      label: 'CTRF',
      available: false,
      reason: 'no .engine/tests.json',
      rootCount: 0,
      discoveryRequiresTooling: false,
      fileScopeFallback: false,
    },
  ],
  errors: [
    {
      providerId: 'cargo',
      rootId: 'cargo:root',
      message: 'cargo is not installed',
    },
  ],
}

function runInfo(overrides: Partial<TestRunInfo> = {}): TestRunInfo {
  return {
    runId: 'run_1',
    startSequence: 1,
    projectRoot: '/repo',
    request,
    label: 'Vitest · ui/src/args.test.ts',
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

function watchInfo(overrides: Partial<TestWatchInfo> = {}): TestWatchInfo {
  return {
    watchId: 'watch_1',
    projectRoot: '/repo',
    request,
    label: 'Watch · ui/src/args.test.ts',
    state: 'running',
    activeRunId: 'run_1',
    lastRunStartSequence: 1,
    createdAtMs: 1,
    debounceMs: 300,
    ...overrides,
  }
}

function event(
  data: Partial<TestServiceEvent> & Pick<TestServiceEvent, 'type'>,
): TestServiceEvent {
  return {
    sequence: 1,
    projectRoot: '/repo',
    runId: 'run_1',
    watchId: null,
    startSequence: 1,
    ...data,
  } as TestServiceEvent
}

describe('tauriTestClient', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('sends test_discover with the exact refresh flag and keeps the report intact', async () => {
    mockedInvoke.mockResolvedValueOnce(report)

    const result = await tauriTestClient.discover(true)
    expect(mockedInvoke).toHaveBeenCalledWith('test_discover', {
      refresh: true,
    })
    expect(result).toBe(report)
    expect(result.providers).toHaveLength(2)
    expect(result.providers[1]).toMatchObject({
      providerId: 'ctrf',
      available: false,
      reason: 'no .engine/tests.json',
    })
    expect(result.errors).toEqual([
      {
        providerId: 'cargo',
        rootId: 'cargo:root',
        message: 'cargo is not installed',
      },
    ])

    mockedInvoke.mockResolvedValueOnce(report)
    await tauriTestClient.discover(false)
    expect(mockedInvoke).toHaveBeenLastCalledWith('test_discover', {
      refresh: false,
    })
  })

  it('wires the start-run channel before invoke and forwards events unchanged', async () => {
    const onEvent = vi.fn()
    const payloads: InvokePayload[] = []
    mockedInvoke.mockImplementationOnce(async (_command, args) => {
      const payload = args as InvokePayload
      payloads.push(payload)
      expect(payload.request).toBe(request)
      expect(payload.channel?.onmessage).toBe(onEvent)
      payload.channel?.onmessage?.(event({ type: 'started', run: runInfo() }))
      return runInfo()
    })

    const info = await tauriTestClient.startRun(request, onEvent)
    expect(mockedInvoke).toHaveBeenCalledWith('test_start_run', {
      request,
      channel: expect.any(Object),
    })
    expect(info).toEqual(runInfo())
    expect(payloads[0].channel?.onmessage).toBe(onEvent)
    expect(onEvent).toHaveBeenCalledTimes(1)
    expect(onEvent.mock.calls[0][0]).toMatchObject({
      type: 'started',
      run: { runId: 'run_1' },
    })
  })

  it('wires the start-watch channel and returns the watch info', async () => {
    const onEvent = vi.fn()
    mockedInvoke.mockImplementationOnce(async (_command, args) => {
      const payload = args as InvokePayload
      expect(payload.request).toBe(request)
      expect(payload.channel?.onmessage).toBe(onEvent)
      payload.channel?.onmessage?.(
        event({
          type: 'watch',
          state: 'running',
          previous: null,
          trigger: 'initial',
          changedFiles: [],
          error: null,
          runId: null,
          startSequence: null,
          watchId: 'watch_1',
        }),
      )
      return watchInfo()
    })

    const info = await tauriTestClient.startWatch(request, onEvent)
    expect(mockedInvoke).toHaveBeenCalledWith('test_start_watch', {
      request,
      channel: expect.any(Object),
    })
    expect(info).toEqual(watchInfo())
    expect(onEvent).toHaveBeenCalledTimes(1)
    expect(onEvent.mock.calls[0][0]).toMatchObject({
      type: 'watch',
      state: 'running',
    })
  })

  it('uses the exact cancel/stop identifiers', async () => {
    mockedInvoke.mockResolvedValueOnce({
      runId: 'run_1',
      accepted: true,
      state: 'cancelling',
    })
    await expect(tauriTestClient.cancelRun('run_1')).resolves.toEqual({
      runId: 'run_1',
      accepted: true,
      state: 'cancelling',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('test_cancel_run', {
      runId: 'run_1',
    })

    mockedInvoke.mockResolvedValueOnce({
      watchId: 'watch_1',
      accepted: true,
      state: 'stopped',
      cancelledRunId: 'run_1',
    })
    await expect(tauriTestClient.stopWatch('watch_1')).resolves.toEqual({
      watchId: 'watch_1',
      accepted: true,
      state: 'stopped',
      cancelledRunId: 'run_1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('test_stop_watch', {
      watchId: 'watch_1',
    })
  })

  it('fetches test_results with null by default and the requested id otherwise', async () => {
    mockedInvoke.mockResolvedValueOnce(null)
    await expect(tauriTestClient.results()).resolves.toBeNull()
    expect(mockedInvoke).toHaveBeenLastCalledWith('test_results', {
      runId: null,
    })

    const record = {
      ...runInfo({ state: 'passed' }),
      results: [],
      resultItems: [],
      unresolvedItemIds: [],
      output: { stdout: '', stderr: '', truncated: false },
      incompleteReason: null,
      evidenceError: null,
    }
    mockedInvoke.mockResolvedValueOnce(record)
    await expect(tauriTestClient.results('run_1')).resolves.toBe(record)
    expect(mockedInvoke).toHaveBeenLastCalledWith('test_results', {
      runId: 'run_1',
    })

    mockedInvoke.mockResolvedValueOnce(null)
    await tauriTestClient.results(null)
    expect(mockedInvoke).toHaveBeenLastCalledWith('test_results', {
      runId: null,
    })
  })

  it('calls test_recent_runs with no arguments and does not truncate or parse its result', async () => {
    const infos = Array.from({ length: 25 }, (_, index) =>
      runInfo({
        runId: `run_${index + 1}`,
        startSequence: index + 1,
        state: 'passed',
      }),
    )
    mockedInvoke.mockResolvedValueOnce(infos)

    const result = await tauriTestClient.recentRuns()
    expect(mockedInvoke).toHaveBeenCalledWith('test_recent_runs')
    expect(result).toBe(infos)
    expect(result).toHaveLength(25)
  })

  it('propagates every command rejection unchanged', async () => {
    const failure = new Error('test service unavailable')
    const onEvent = vi.fn()

    for (const call of [
      () => tauriTestClient.discover(false),
      () => tauriTestClient.startRun(request, onEvent),
      () => tauriTestClient.cancelRun('run_1'),
      () => tauriTestClient.startWatch(request, onEvent),
      () => tauriTestClient.stopWatch('watch_1'),
      () => tauriTestClient.recentRuns(),
      () => tauriTestClient.results(null),
    ]) {
      mockedInvoke.mockRejectedValueOnce(failure)
      await expect(call()).rejects.toBe(failure)
    }
  })
})
