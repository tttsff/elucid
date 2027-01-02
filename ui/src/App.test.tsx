import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import {
  indexReportFixture,
  planFixture,
  runPlanViewFixture,
  sessionFixture,
  sessionNodeFixture,
} from './test/fixtures'
import {
  closeTerminal,
  confirmRunPlan,
  getAgentSessions,
  getAiProviders,
  getCapabilities,
  getLaunchProjectPath,
  getFileOutline,
  getIndexReport,
  getIndexStatus,
  getRunPlan,
  getSearchStatus,
  getSessionLogs,
  getSessionStatus,
  getStartupStatus,
  getStory,
  getStructureOverview,
  getSymbolContext,
  listActions,
  clearLaunchProjectPath,
  openExternal,
  openProject,
  openTerminal,
  prepareSearchModel,
  readFile,
  readSource,
  restartSessionNode,
  runTerminalCommand,
  saveRunPlan,
  searchProject,
  testCancelRun,
  testDiscover,
  testStartRun,
  testStartWatch,
  testStopWatch,
  writeFile,
  startManual,
  startPlan,
  setValuesMode,
  stopSession,
  useSearchModelDirectory,
} from './api'
import type {
  Action,
  IndexStatus,
  SessionInfo,
  SearchResponse,
  SearchStatus,
  SourceRef,
  Step,
  Story,
  SymbolContext,
  TerminalResult,
  TestCatalogReport,
  TestProfile,
  TestResult,
  TestRunInfo,
  TestRunRequest,
  TestServiceEvent,
  TestWatchInfo,
  UcmNode,
} from './types'

const dialogOpen = vi.hoisted(() => vi.fn())

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: dialogOpen,
}))

const tauriClose = vi.hoisted(() => ({
  handlers: [] as Array<(event: { preventDefault: () => void }) => void>,
  destroy: [] as Array<() => Promise<void>>,
}))

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onCloseRequested: vi.fn(
      async (handler: (event: { preventDefault: () => void }) => void) => {
        tauriClose.handlers.push(handler)
        return () => {}
      },
    ),
    destroy: vi.fn(async () => {
      tauriClose.destroy.push(async () => {})
    }),
  }),
}))

const xterm = vi.hoisted(() => ({
  terminals: [] as Array<{ writes: string[]; disposed: boolean }>,
}))

vi.mock('@xterm/xterm', () => {
  class MockTerminal {
    cols = 80
    rows = 24
    options: Record<string, unknown> = {}
    writes: string[] = []
    disposed = false

    constructor(options: Record<string, unknown> = {}) {
      this.options = { ...options }
      xterm.terminals.push(this)
    }

    loadAddon() {}

    open(container: HTMLElement) {
      const textarea = document.createElement('textarea')
      textarea.className = 'xterm-helper-textarea'
      container.appendChild(textarea)
      Object.defineProperty(container, 'clientWidth', {
        configurable: true,
        get: () => 800,
      })
      Object.defineProperty(container, 'clientHeight', {
        configurable: true,
        get: () => 600,
      })
    }

    onData() {
      return { dispose: vi.fn() }
    }

    onResize() {
      return { dispose: vi.fn() }
    }

    write(data: string) {
      this.writes.push(data)
    }

    reset() {}

    focus() {}

    dispose() {
      this.disposed = true
    }

    parser = {
      registerOscHandler: () => ({ dispose: vi.fn() }),
    }
  }
  return { Terminal: MockTerminal }
})

vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit() {}
  },
}))

vi.mock('@xterm/addon-search', () => ({
  SearchAddon: class {
    findNext() {}
    findPrevious() {}
    clearDecorations() {}
    onDidChangeResults() {
      return { dispose() {} }
    }
  },
}))

vi.mock('@xterm/addon-web-links', () => ({
  WebLinksAddon: class {
    constructor(_handler: unknown) {}
  },
}))

vi.mock('./components/ApiWorkspace', async () => {
  const React = await import('react')
  return {
    ApiWorkspace: ({
      onDirtyChange,
    }: {
      onDirtyChange: (dirty: boolean) => void
    }) =>
      React.createElement(
        'button',
        {
          type: 'button',
          onClick: () => onDirtyChange(true),
        },
        'Mock API dirty',
      ),
  }
})

vi.mock('./syntax', () => ({
  shikiLanguageFor: vi.fn(() => 'tsx'),
  highlightCode: vi.fn(async () => null),
}))

vi.mock('./components/CodeEditor', () => ({
  CodeEditor: ({
    value,
    onChange,
    ariaLabel,
  }: {
    value: string
    onChange: (value: string) => void
    ariaLabel?: string
  }) => (
    <textarea
      aria-label={ariaLabel ?? 'Code editor'}
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  ),
}))

vi.mock('./api', () => ({
  cancelIndex: vi.fn(),
  confirmRunPlan: vi.fn(),
  createFolder: vi.fn(),
  deleteIndex: vi.fn(),
  deleteFolder: vi.fn(),
  getCapabilities: vi.fn(),
  getNodeTracing: vi.fn().mockResolvedValue(true),
  setNodeTracing: vi.fn().mockResolvedValue(true),
  getPythonTracing: vi.fn().mockResolvedValue(true),
  setPythonTracing: vi.fn().mockResolvedValue(true),
  gitGutter: vi.fn().mockResolvedValue({ path: '', documentVersion: 1, savedHash: '', output: { stdout: '', stderr: '', code: 0 }, suppressed: true, reason: null }),
  getAiProviders: vi.fn().mockResolvedValue([]),
  getLaunchProjectPath: vi.fn().mockResolvedValue(null),
  clearLaunchProjectPath: vi.fn().mockResolvedValue(undefined),
  onProjectOpenRequest: vi.fn().mockResolvedValue(() => undefined),
  getMcpServers: vi.fn().mockResolvedValue([]),
  getWebStatus: vi.fn().mockResolvedValue({
    enabled: false,
    searchEnabled: false,
    obscuraPath: null,
    resolvedPath: null,
    version: null,
    available: true,
    error: null,
    searchProvider: 'Keenable via Obscura MCP',
  }),
  setWebSettings: vi.fn(),
  getVoiceStatus: vi.fn().mockResolvedValue({
    settings: {
      sttBaseUrl: '',
      sttModel: '',
      sttLanguageMode: 'none',
      sttLanguage: '',
      ttsBaseUrl: '',
      ttsModel: '',
      ttsVoice: '',
      ttsFormat: 'wav',
      inputBackend: 'auto',
      inputDevice: null,
    },
    inputBackends: [{ id: 'auto', label: 'Automatic (system default)' }],
    sttConfigured: false,
    sttLocal: false,
    sttHasKey: false,
    ttsConfigured: false,
    ttsLocal: false,
    ttsHasKey: false,
    recording: false,
    maxSeconds: 60,
  }),
  getVoiceDevices: vi.fn().mockResolvedValue([]),
  setVoiceSettings: vi.fn(),
  getTinyAsrStatus: vi.fn().mockResolvedValue({
    state: 'missing', bytesDownloaded: 0, totalBytes: 78000000, error: null, directory: null,
    modelId: 'tinyasr', name: 'TinyASR', license: 'Apache-2.0',
    source: 'TelegramMessenger/TinyASR · INT4 Zipformer speech-to-text',
    version: 'TelegramMessenger/TinyASR@0b8ad96c',
    pageUrl: 'https://huggingface.co/TelegramMessenger/TinyASR',
    installedPacks: [], packs: [], active: false,
  }),
  prepareTinyAsrModel: vi.fn(),
  applyTinyAsrForVoice: vi.fn(),
  getOmniModelStatus: vi.fn().mockResolvedValue({
    state: 'missing', bytesDownloaded: 0, totalBytes: 25000000000, error: null, directory: null,
    modelId: 'minicpm-o-5.5', name: 'MiniCPM-o 5.5', license: 'Apache-2.0',
    source: 'openbmb/MiniCPM-o-5_5-gguf · Q4_K_M + vision/audio/TTS', version: 'v',
  }),
  prepareOmniModel: vi.fn(),
  applyOmniModelDirectory: vi.fn(),
  getOmniRuntimeSettings: vi.fn().mockResolvedValue({
    binaryPath: '', bridgePort: 8088, omniPort: 19095, threads: 8, contextSize: 65536, gpuLayers: 99,
  }),
  setOmniRuntimeSettings: vi.fn(),
  getOmniRuntimeStatus: vi.fn().mockResolvedValue({
    state: 'stopped', ready: false, endpoint: 'http://127.0.0.1:8088/v1', error: null,
    binaryPath: '', bridgePort: 8088, omniPort: 19095,
    model: { state: 'missing', bytesDownloaded: 0, totalBytes: 25000000000, error: null, directory: null, modelId: 'minicpm-o-5.5', name: 'MiniCPM-o 5.5', license: 'Apache-2.0', source: 'x', version: 'v' },
  }),
  startOmniRuntime: vi.fn(),
  stopOmniRuntime: vi.fn(),
  applyOmniForVoice: vi.fn(),
  startVoiceRecording: vi.fn(),
  stopVoiceRecording: vi.fn(),
  cancelVoiceRecording: vi.fn().mockResolvedValue(undefined),
  speakText: vi.fn(),
  getAgentSessions: vi.fn(),
  getAgentSession: vi.fn(),
  createAgentSession: vi.fn(),
  setAgentMode: vi.fn(),
  setAgentPermissionMode: vi.fn(),
  getProjectConfig: vi.fn().mockResolvedValue({
    path: '',
    exists: false,
    error: null,
    actions: [],
    defaultPermissionMode: null,
  }),
  runProjectAction: vi.fn(),
  deleteAgentSession: vi.fn(),
  sendAgentMessage: vi.fn(),
  skillsOverview: vi.fn().mockResolvedValue({
    master: true,
    projectRoot: null,
    roots: [],
    rootSuggestions: [],
    candidates: [],
    modelCatalog: [],
    userChoices: [],
    warnings: [],
    operationLog: [],
    limits: {
      maxCatalogSkills: 64,
      maxCatalogCharacters: 12_000,
      maxBodyCharacters: 12_000,
      maxEnvelopeCharacters: 20_000,
      maxResourceEntries: 200,
    },
  }),
  approveAgentTool: vi.fn(),
  restoreAgentFileChange: vi.fn(),
  restoreAgentSessionChanges: vi.fn(),
  cancelAgent: vi.fn(),
  getRunPlan: vi.fn(),
  getSessionLogs: vi.fn(),
  getStartupStatus: vi.fn(),
  getFileOutline: vi.fn(),
  getIndexReport: vi.fn(),
  getIndexStatus: vi.fn(),
  getLanguageServers: vi.fn(),
  getSearchStatus: vi.fn(),
  getSessionStatus: vi.fn(),
  getStory: vi.fn(),
  prepareSearchModel: vi.fn(),
  searchProject: vi.fn(),
  useSearchModelDirectory: vi.fn(),
  getStructureOverview: vi.fn(),
  getSymbolContext: vi.fn(),
  listActions: vi.fn(),
  openExternal: vi.fn(),
  openProject: vi.fn(),
  openTerminal: vi.fn(),
  readFile: vi.fn(),
  deleteFile: vi.fn(),
  renameFile: vi.fn(),
  renameFolder: vi.fn(),
  readSource: vi.fn(),
  rebuildIndex: vi.fn(),
  resizeTerminal: vi.fn(),
  restartSessionNode: vi.fn(),
  runTerminalCommand: vi.fn(),
  saveRunPlan: vi.fn(),
  readPayload: vi.fn(),
  setIncludeExcluded: vi.fn(),
  setLanguageServer: vi.fn(),
  setValuesMode: vi.fn(),
  startManual: vi.fn(),
  startPlan: vi.fn(),
  stopSession: vi.fn(),
  closeTerminal: vi.fn(),
  writeFile: vi.fn(),
  writeTerminal: vi.fn(),
  testDiscover: vi.fn(),
  testStartRun: vi.fn(),
  testCancelRun: vi.fn(),
  testStartWatch: vi.fn(),
  testStopWatch: vi.fn(),
  testRecentRuns: vi.fn().mockResolvedValue([]),
  testResults: vi.fn().mockResolvedValue(null),
}))

const mockOpenProject = vi.mocked(openProject)
const mockGetIndexStatus = vi.mocked(getIndexStatus)
const mockGetIndexReport = vi.mocked(getIndexReport)
const mockGetSearchStatus = vi.mocked(getSearchStatus)
const mockGetSessionStatus = vi.mocked(getSessionStatus)
const mockGetCapabilities = vi.mocked(getCapabilities)
const mockGetAgentSessions = vi.mocked(getAgentSessions)
const mockGetAiProviders = vi.mocked(getAiProviders)
const mockGetRunPlan = vi.mocked(getRunPlan)
const mockGetStartupStatus = vi.mocked(getStartupStatus)
const mockGetSessionLogs = vi.mocked(getSessionLogs)
const mockRestartSessionNode = vi.mocked(restartSessionNode)
const mockSaveRunPlan = vi.mocked(saveRunPlan)
const mockConfirmRunPlan = vi.mocked(confirmRunPlan)
const mockStartPlan = vi.mocked(startPlan)
const mockRunTerminalCommand = vi.mocked(runTerminalCommand)
const mockPrepareSearchModel = vi.mocked(prepareSearchModel)
const mockSearchProject = vi.mocked(searchProject)
const mockUseSearchModelDirectory = vi.mocked(useSearchModelDirectory)
const mockGetStructureOverview = vi.mocked(getStructureOverview)
const mockGetFileOutline = vi.mocked(getFileOutline)
const mockGetSymbolContext = vi.mocked(getSymbolContext)
const mockListActions = vi.mocked(listActions)
const mockGetStory = vi.mocked(getStory)
const mockOpenExternal = vi.mocked(openExternal)
const mockReadSource = vi.mocked(readSource)
const mockReadFile = vi.mocked(readFile)
const mockWriteFile = vi.mocked(writeFile)
const mockSetValuesMode = vi.mocked(setValuesMode)
const mockStartManual = vi.mocked(startManual)
const mockStopSession = vi.mocked(stopSession)
const mockOpenTerminal = vi.mocked(openTerminal)
const mockCloseTerminal = vi.mocked(closeTerminal)

let ptySeq = 0

const status: IndexStatus = {
  root: '/repo',
  state: 'ready',
  stage: null,
  completed: 2,
  total: 2,
  files: 2,
  ucmNodes: 18,
  ucmEdges: 11,
  indexedAtMs: 1_700_000_000_000,
  startedAtMs: 1_699_999_999_000,
  finishedAtMs: 1_700_000_000_000,
  error: null,
  watcherError: null,
  includeExcluded: false,
}

const searchStatus: SearchStatus = {
  projectRoot: '/repo',
  indexed: true,
  indexing: false,
  revision: 1_700_000_000_000,
  chunks: 12,
  embeddedChunks: 12,
  model: {
    state: 'ready',
    bytesDownloaded: 346_390_603,
    totalBytes: 346_390_603,
    error: null,
    directory: '/models/embeddinggemma-2',
    model: {
      id: 'google/embeddinggemma-2',
      version:
        'onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0/model_quantized.onnx',
      dimension: 256,
      promptVersion: 'embeddinggemma-code-retrieval-v1',
      maxTokens: 8192,
      source:
        'onnx-community/embeddinggemma-2-ONNX Apache-2.0 conversion of google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e',
      license: 'Apache-2.0',
    },
  },
  modelLoaded: true,
  embedding: {
    running: false,
    pending: false,
    error: null,
    embedded: 12,
    total: 12,
  },
  message: 'search model loaded',
}

const searchResponse: SearchResponse = {
  query: 'checkout',
  requestedMode: 'hybrid',
  effectiveMode: 'hybrid',
  results: [
    {
      chunkId: 'checkout-chunk',
      path: 'web/src/checkout.tsx',
      language: 'tsx',
      kind: 'function',
      symbol: 'checkout',
      qualifiedName: 'checkout',
      origin: 'grammar',
      confidence: 'syntactic',
      fileHash: 'index-checkout-hash',
      startLine: 12,
      endLine: 18,
      title: 'web/src/checkout.tsx · checkout',
      snippet: 'const checkout = true',
      score: 0.9,
      matchedBy: ['lexical', 'semantic'],
      lexicalScore: 2,
      semanticScore: 0.8,
      exact: false,
    },
  ],
  total: 1,
  tookMs: 3,
  semanticUsed: true,
  warnings: [],
}

const capabilityFixture = (): SessionInfo['capabilities'] => ({
  reading: { state: 'ready', reason: null, files: 1, ucmNodes: 1, ucmEdges: 0 },
  search: { state: 'lexical_only', reason: 'model missing', chunks: 1, embeddedChunks: 0, modelState: 'missing', modelLoaded: false },
  languageServers: { state: 'syntax_only', reason: 'none enabled', enabled: 0, ready: 0, total: 5 },
  launch: { state: 'manual', reason: 'confirmed plan' },
  preview: { state: 'available', reason: 'loopback preview proxy' },
  recorder: { state: 'available', reason: 'recorder injected' },
  externalFallback: true,
  otlp: { state: 'available', reason: 'loopback OTLP JSON/protobuf and gRPC endpoints' },
  runtimeAdapters: [{ adapterId: 'none', version: null, state: 'unavailable', reason: 'no runtime adapter is registered' }],
  browserAdapters: [],
  agents: [],
  correlation: { state: 'available', reason: 'otlp and browser evidence' },
  ai: { state: 'not_configured', reason: 'not configured in M2' },
})

const previewSession: SessionInfo = {
  sessionId: 'session-preview',
  previewUrl: 'http://127.0.0.1:43123/',
  previewPath: '/',
  ingestUrl: 'http://127.0.0.1:43124',
  state: 'running',
  planFingerprint: 'fingerprint',
  nodes: [],
  prepLogs: [],
  capabilities: capabilityFixture(),
  recorderInjection: 'injected',
  valuesMode: false,
}

function testProfile(
  id: string,
  label: string,
  kind: TestProfile['kind'],
  supported = true,
  reason: string | null = null,
): TestProfile {
  return { id, label, kind, supported, reason }
}

function testCatalogReportFixture(): TestCatalogReport {
  const rootId = 'vitest:root'
  return {
    catalog: {
      roots: [
        {
          id: rootId,
          providerId: 'vitest',
          label: 'ui',
          cwd: '/repo',
          profiles: [
            testProfile('vitest:run', 'Run', 'run'),
            testProfile('vitest:watch', 'Watch', 'watch'),
          ],
        },
      ],
      items: [
        {
          id: rootId,
          rootId,
          parentId: null,
          kind: 'root',
          label: 'ui',
          location: null,
          runnable: true,
        },
        {
          id: 'vitest:test:renders',
          rootId,
          parentId: rootId,
          kind: 'test',
          label: 'renders',
          location: { file: 'src/app.ts', line: 5, column: null },
          runnable: true,
        },
      ],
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
    ],
    errors: [],
  }
}

function cargoFallbackCatalogReportFixture(): TestCatalogReport {
  const rootId = 'cargo:root'
  return {
    catalog: {
      roots: [
        {
          id: rootId,
          providerId: 'cargo',
          label: 'workspace',
          cwd: '/repo',
          profiles: [testProfile('cargo:run', 'Run', 'run')],
        },
      ],
      items: [
        {
          id: rootId,
          rootId,
          parentId: null,
          kind: 'root',
          label: 'workspace',
          location: null,
          runnable: true,
        },
        {
          id: 'cargo:test:works',
          rootId,
          parentId: rootId,
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
    },
    providers: [
      {
        providerId: 'cargo',
        label: 'Cargo',
        available: true,
        reason: null,
        rootCount: 1,
        discoveryRequiresTooling: true,
        fileScopeFallback: true,
      },
    ],
    errors: [],
  }
}

function testRunInfoFixture(
  request: TestRunRequest,
  overrides: Partial<TestRunInfo> = {},
): TestRunInfo {
  return {
    runId: 'run_test',
    startSequence: 1,
    projectRoot: '/repo',
    request,
    label: 'Tests: Vitest · all',
    watchId: null,
    actionId: 'action_test',
    state: 'running',
    startedAtMs: 1_000,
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

function emitFailedRun(
  request: TestRunRequest,
  onEvent: (event: TestServiceEvent) => void,
): TestRunInfo {
  const info = testRunInfoFixture(request)
  const result: TestResult = {
    itemId: 'vitest:test:renders',
    parentId: 'vitest:root',
    suiteIds: [],
    status: 'failed',
    durationMs: 120,
    failureMessage: 'Expected 2 but received 3',
    expected: '2',
    actual: '3',
    location: { file: 'src/app.ts', line: 5, column: 1 },
    output: null,
  }
  const done = testRunInfoFixture(request, {
    state: 'failed',
    endedAtMs: 1_120,
    durationMs: 120,
    summary: {
      total: 1,
      passed: 0,
      failed: 1,
      skipped: 0,
      cancelled: 0,
      errored: 0,
      durationMs: 120,
    },
  })
  const base = {
    projectRoot: info.projectRoot,
    runId: info.runId,
    watchId: null,
    startSequence: info.startSequence,
  }
  onEvent({ ...base, sequence: 1, type: 'started', run: info })
  onEvent({ ...base, sequence: 2, type: 'result', result, item: null })
  onEvent({
    ...base,
    sequence: 3,
    type: 'finished',
    run: done,
    incompleteReason: null,
    evidenceError: null,
    terminationErrors: [],
  })
  return info
}

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(testCancelRun).mockImplementation(async (runId) => ({
    runId,
    accepted: true,
    state: 'cancelling',
  }))
  vi.mocked(testStopWatch).mockImplementation(async (watchId) => ({
    watchId,
    accepted: true,
    state: 'stopped',
    cancelledRunId: null,
  }))
  dialogOpen.mockReset()
  dialogOpen.mockResolvedValue(null)
  tauriClose.handlers.length = 0
  vi.spyOn(window, 'confirm').mockReturnValue(true)
  window.localStorage.clear()
  // Skip the first-run Models & AI dialog unless a test opts in.
  window.localStorage.setItem('elucid.models.intro.v1', '1')
  ptySeq = 0
  mockOpenTerminal.mockImplementation(async () => ({
    id: `pty-${++ptySeq}`,
    shell: 'bash',
    cwd: '/repo',
  }))
  mockCloseTerminal.mockResolvedValue(undefined)
  mockOpenProject.mockResolvedValue({
    root: '/repo',
    files: 0,
    ucmNodes: 0,
    ucmEdges: 0,
  })
  mockGetIndexStatus.mockResolvedValue(status)
  mockGetIndexReport.mockResolvedValue(indexReportFixture())
  mockGetSearchStatus.mockResolvedValue(searchStatus)
  mockGetSessionStatus.mockResolvedValue(null)
  mockGetStartupStatus.mockResolvedValue({ error: null })
  mockGetCapabilities.mockResolvedValue(capabilityFixture())
  mockGetRunPlan.mockResolvedValue({
    saved: null,
    detected: { fingerprint: 'detected', candidates: [], warnings: [] },
    changed: false,
    confirmationRequired: false,
    diff: [],
  })
  mockGetSessionLogs.mockResolvedValue([])
  mockRestartSessionNode.mockResolvedValue(undefined)
  mockRunTerminalCommand.mockResolvedValue({
    actionId: 'action-terminal',
    exitCode: 0,
    output: ['terminal-ok'],
    durationMs: 4,
    status: 'completed',
    error: null,
  })
  mockSaveRunPlan.mockRejectedValue(new Error('not used'))
  mockConfirmRunPlan.mockRejectedValue(new Error('not used'))
  mockStartPlan.mockRejectedValue(new Error('not used'))
  mockSearchProject.mockResolvedValue(searchResponse)
  mockPrepareSearchModel.mockResolvedValue(searchStatus)
  mockUseSearchModelDirectory.mockResolvedValue(searchStatus)
  mockGetStructureOverview.mockResolvedValue({
    root: '/repo',
    architecture: [],
    files: [],
    totalSymbols: 0,
  })
  mockGetFileOutline.mockResolvedValue([])
  mockGetSymbolContext.mockRejectedValue(new Error('not used'))
  mockListActions.mockResolvedValue([])
  mockGetStory.mockResolvedValue(null)
  mockOpenExternal.mockResolvedValue(undefined)
  mockReadSource.mockResolvedValue({ path: 'web/src/App.tsx', content: '', fileHash: 'hash-app' })
  mockReadFile.mockRejectedValue(new Error('not used'))
  mockWriteFile.mockRejectedValue(new Error('not used'))
  mockStartManual.mockRejectedValue(new Error('not used'))
  mockStopSession.mockResolvedValue(undefined)
})

const structureNode: UcmNode = {
  id: 'fn:app',
  kind: 'function',
  name: 'App',
  qualifiedName: null,
  file: 'web/src/App.tsx',
  startLine: 1,
  startColumn: 1,
  endLine: 1,
  endColumn: 20,
  language: 'tsx',
  origin: 'grammar',
  confidence: 'syntactic',
  attributes: {},
}

const stepRef: SourceRef = {
  path: 'web/src/checkout.tsx',
  startLine: 12,
  startColumn: 1,
  endLine: null,
  endColumn: null,
  symbol: 'checkout',
  language: 'tsx',
  resolution: 'mapped',
  resolvedBy: 'sourcemap',
  fileHash: null,
}

const storyAction: Action = {
  id: 'action-checkout',
  sessionId: 'session-1',
  kind: 'ui',
  label: 'Checkout',
  trigger: 'checkout',
  rootTraceIds: ['trace-checkout'],
  startedAtMs: 1000,
  endedAtMs: 1100,
  durationMs: 100,
  status: 'completed',
  sourceRefs: [stepRef],
}

const storyStep: Step = {
  id: 'step-checkout',
  traceId: 'trace-checkout',
  actionId: 'action-checkout',
  parentId: null,
  kind: 'ui_event',
  stage: 'ui',
  name: 'Click checkout',
  service: null,
  status: 'ok',
  error: null,
  startedAtMs: 1000,
  durationMs: 5,
  attributes: {},
  source: stepRef,
  sourceResolution: 'mapped',
  callSite: null,
  frames: [],
}

const story: Story = {
  action: storyAction,
  steps: [{ step: storyStep, title: 'Click checkout', depth: 0 }],
}

const structureContext: SymbolContext = {
  node: structureNode,
  definitions: [structureNode],
  references: [],
  callers: [],
  callees: [],
  imports: [],
  types: [],
  dependencies: [],
  dependents: [],
  impact: [],
}

function mockGetListActionsWithStory() {
  mockListActions.mockResolvedValue([storyAction])
  mockGetStory.mockResolvedValue(story)
  mockGetStructureOverview.mockResolvedValue({
    root: '/repo',
    totalSymbols: 1,
    architecture: [{ key: 'web', language: 'tsx', files: 1, nodes: 1 }],
    files: [
      {
        path: 'web/src/App.tsx',
        language: 'tsx',
        state: 'parsed',
        symbols: 1,
        fileHash: 'hash-web/src/App.tsx',
      },
    ],
  })
  mockGetFileOutline.mockResolvedValue([structureNode])
  mockGetSymbolContext.mockResolvedValue(structureContext)
  mockReadSource.mockImplementation(async (path) => ({
    path,
    content:
      path === 'web/src/checkout.tsx'
        ? 'const checkout = true'
        : 'export function App() {}',
    fileHash: `hash-${path}`,
  }))
}


async function openProjectViaPath(
  user: ReturnType<typeof userEvent.setup>,
  path: string,
) {
  await user.type(screen.getByLabelText('Project path'), path)
  await user.keyboard('{Enter}')
  await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith(path))
}

async function fillManualSession(
  user: ReturnType<typeof userEvent.setup>,
  values: Partial<{ program: string; args: string; port: string }> = {},
  trigger?: 'Set up launch' | 'Customize launch',
) {
  let triggerButton: HTMLElement
  if (trigger) {
    triggerButton = await screen.findByRole('button', { name: trigger })
  } else {
    triggerButton =
      screen.queryByRole('button', { name: 'Customize launch' }) ??
      (await screen.findByRole('button', { name: 'Set up launch' }))
  }
  await user.click(triggerButton)
  const dialog = await screen.findByRole('dialog', { name: 'Customize launch' })
  await user.click(within(dialog).getByRole('tab', { name: 'Manual command' }))
  const panel = within(dialog).getByRole('tabpanel', { name: 'Manual command' })
  if (values.program) {
    await user.type(within(panel).getByLabelText('Program'), values.program)
  }
  if (values.args) {
    await user.type(within(panel).getByLabelText('Arguments'), values.args)
  }
  if (values.port) {
    await user.type(within(panel).getByLabelText('Port'), values.port)
  }
  await user.click(within(dialog).getByRole('button', { name: 'Done' }))
  await waitFor(() =>
    expect(
      screen.queryByRole('dialog', { name: 'Customize launch' }),
    ).not.toBeInTheDocument(),
  )
}

describe('App index integration', () => {
  it('polls index status, updates the project summary and renders the index trigger', async () => {
    const user = userEvent.setup()
    render(<App />)

    expect(screen.getByText('0.4')).toBeInTheDocument()
    await openProjectViaPath(user, '/repo')

    await waitFor(() => {
      expect(mockOpenProject).toHaveBeenCalledWith('/repo')
    })
    await waitFor(() => {
      expect(mockGetIndexStatus).toHaveBeenCalled()
    })
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()
    expect(mockGetIndexReport).not.toHaveBeenCalled()
  })
  it('opens the native folder picker and opens the chosen project immediately', async () => {
    const user = userEvent.setup()
    dialogOpen.mockResolvedValue('/picked')
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    render(<App />)

    await user.click(screen.getByRole('button', { name: 'Choose project' }))
    await waitFor(() =>
      expect(dialogOpen).toHaveBeenCalledWith(
        expect.objectContaining({
          directory: true,
          multiple: false,
          title: 'Choose project folder',
        }),
      ),
    )
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/picked'))
    expect(screen.getByLabelText('Project path')).toHaveValue('/picked')
    expect(
      await screen.findByRole('region', { name: 'Launch' }),
    ).toBeInTheDocument()
  })

  it('keeps the previous path when the folder picker is cancelled', async () => {
    const user = userEvent.setup()
    dialogOpen.mockResolvedValue(null)
    render(<App />)
    await user.type(screen.getByLabelText('Project path'), '/typed')
    expect(screen.getByRole('button', { name: 'Choose project' })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Choose project' }))
    await waitFor(() => expect(dialogOpen).toHaveBeenCalled())
    expect(screen.getByLabelText('Project path')).toHaveValue('/typed')
    expect(mockOpenProject).not.toHaveBeenCalled()
  })

  it('ignores a status from another project and keeps polling', async () => {
    mockGetIndexStatus
      .mockResolvedValueOnce({
        ...status,
        root: '/other',
        files: 99,
        ucmNodes: 99,
        ucmEdges: 99,
      })
      .mockResolvedValue(status)
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')

    await waitFor(
      () => {
        expect(mockGetIndexStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
      },
      { timeout: 2000 },
    )
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()
  })

  it('shows only the project basename in the status bar', async () => {
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')

    const statusbar = await screen.findByRole('contentinfo', {
      name: 'Status bar',
    })
    expect(within(statusbar).getByText('repo')).toBeInTheDocument()
    expect(within(statusbar).queryByText('/repo')).not.toBeInTheDocument()
    expect(screen.getByLabelText('Project path')).toHaveValue('/repo')
  })

  it('opens a Structure symbol in the Code tab with its selected line', async () => {
    mockGetStructureOverview.mockResolvedValue({
      root: '/repo',
      totalSymbols: 1,
      architecture: [{ key: 'web', language: 'tsx', files: 1, nodes: 1 }],
      files: [
        {
          path: 'web/src/App.tsx',
          language: 'tsx',
          state: 'parsed',
          symbols: 1,
          fileHash: 'hash-app',
        },
      ],
    })
    mockGetFileOutline.mockResolvedValue([structureNode])
    mockGetSymbolContext.mockResolvedValue(structureContext)
    mockReadSource.mockResolvedValue({
      path: 'web/src/App.tsx',
      content: 'export function App() {}\n',
      fileHash: 'hash-app',
    })
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    await user.click(screen.getByRole('tab', { name: 'Structure' }))

    const files = await screen.findByRole('region', { name: 'Files' })
    await user.click(
      await within(files).findByRole('button', { name: /web\/src\/App\.tsx/ }),
    )
    const outline = await screen.findByRole('region', { name: 'Outline' })
    await user.click(
      await within(outline).findByRole('button', { name: /function App/ }),
    )
    const context = await screen.findByRole('region', { name: 'Symbol context' })
    await user.click(within(context).getByRole('button', { name: 'Open source' }))

    await waitFor(() => {
      expect(mockReadSource).toHaveBeenCalledWith('web/src/App.tsx')
    })
    expect(screen.getByRole('tab', { name: 'Code' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await waitFor(() => {
      expect(screen.getByRole('tab', { name: 'Code' })).toHaveFocus()
    })
    const sourceLine = await screen.findByText('export function App() {}')
    expect(sourceLine.closest('[data-highlighted="true"]')).not.toBeNull()
    expect(screen.getByText('Source: direct')).toBeInTheDocument()
  })

  it('switches to the Code tab and clears the structure target when a Story step is selected', async () => {
    mockGetListActionsWithStory()
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })

    await user.click(screen.getByRole('tab', { name: 'Structure' }))
    const files = await screen.findByRole('region', { name: 'Files' })
    await user.click(
      await within(files).findByRole('button', { name: /web\/src\/App\.tsx/ }),
    )
    const outline = await screen.findByRole('region', { name: 'Outline' })
    await user.click(
      await within(outline).findByRole('button', { name: /function App/ }),
    )
    const context = await screen.findByRole('region', { name: 'Symbol context' })
    await user.click(within(context).getByRole('button', { name: 'Open source' }))
    await waitFor(() => {
      expect(mockReadSource).toHaveBeenCalledWith('web/src/App.tsx')
    })

    await user.click(screen.getByRole('tab', { name: 'Structure' }))
    const step = await screen.findByRole('button', { name: /Click checkout/ })
    await user.click(step)

    expect(screen.getByRole('tab', { name: 'Code' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await waitFor(() => {
      expect(mockReadSource).toHaveBeenCalledWith('web/src/checkout.tsx')
    })
    expect(await screen.findByText('const checkout = true')).toBeInTheDocument()
  })
  it('warns about source drift and opens the selected UCM node in Structure', async () => {
    const oldRef = {
      ...stepRef,
      fileHash: 'old-hash',
      ucmNodeId: 'fn:checkout',
    }
    const driftAction = { ...storyAction, sourceRefs: [oldRef] }
    const driftStep = { ...storyStep, source: oldRef }
    const checkoutNode = {
      ...structureNode,
      id: 'fn:checkout',
      name: 'checkout',
      file: 'web/src/checkout.tsx',
      startLine: 12,
    }
    mockListActions.mockResolvedValue([driftAction])
    mockGetStory.mockResolvedValue({
      action: driftAction,
      steps: [{ step: driftStep, title: 'Click checkout', depth: 0 }],
    })
    mockGetStructureOverview.mockResolvedValue({
      root: '/repo',
      totalSymbols: 1,
      architecture: [{ key: 'web', language: 'tsx', files: 1, nodes: 1 }],
      files: [
        {
          path: 'web/src/checkout.tsx',
          language: 'tsx',
          state: 'parsed',
          symbols: 1,
          fileHash: 'hash-web/src/checkout.tsx',
        },
      ],
    })
    mockGetFileOutline.mockResolvedValue([checkoutNode])
    mockGetSymbolContext.mockResolvedValue({
      ...structureContext,
      node: checkoutNode,
      definitions: [checkoutNode],
    })
    mockReadSource.mockResolvedValue({
      path: 'web/src/checkout.tsx',
      content: 'const checkout = true',
      fileHash: 'new-hash',
    })
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    await user.click(
      await screen.findByRole('button', { name: /Click checkout/ }),
    )
    await waitFor(() => {
      expect(mockReadSource).toHaveBeenCalledWith('web/src/checkout.tsx')
    })
    expect(await screen.findByText('File changed since capture')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Open UCM node' }))
    expect(screen.getByRole('tab', { name: 'Structure' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    const context = await screen.findByRole('region', { name: 'Symbol context' })
    expect(
      await within(context).findByRole('heading', { name: 'checkout' }),
    ).toBeInTheDocument()
  })

  it('shows the action-level source when the selected action has no located step', async () => {
    mockListActions.mockResolvedValue([storyAction])
    mockGetStory.mockResolvedValue({
      action: storyAction,
      steps: [
        {
          step: {
            ...storyStep,
            source: null,
            sourceResolution: 'unknown',
            callSite: null,
          },
          title: 'Click checkout',
          depth: 0,
        },
      ],
    })
    mockReadSource.mockImplementation(async (path) => ({
      path,
      content:
        path === 'web/src/checkout.tsx'
          ? 'const checkout = true'
          : 'export function App() {}',
      fileHash: `hash-${path}`,
    }))
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })

    await waitFor(() =>
      expect(mockReadSource).toHaveBeenCalledWith('web/src/checkout.tsx'),
    )
    expect(await screen.findByText('const checkout = true')).toBeInTheDocument()
    expect(screen.queryByText('No source selected')).not.toBeInTheDocument()
  })

  it('returns the selected action to Code when it is clicked again', async () => {
    mockGetListActionsWithStory()
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    const storyRegion = await screen.findByRole('region', { name: 'Story' })
    const action = await within(storyRegion).findByRole('button', {
      name: /Checkout/,
    })
    await user.click(screen.getByRole('tab', { name: 'Structure' }))
    await user.click(action)

    expect(screen.getByRole('tab', { name: 'Code' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    expect(await screen.findByText('const checkout = true')).toBeInTheDocument()
  })

  it('opens the selected action source in Code when another Story action is clicked', async () => {
    const otherRef: SourceRef = {
      ...stepRef,
      path: 'web/src/search.tsx',
      startLine: 4,
      symbol: 'search',
    }
    const otherAction: Action = {
      ...storyAction,
      id: 'action-search',
      label: 'Search',
      trigger: 'search',
      rootTraceIds: ['trace-search'],
      startedAtMs: 2000,
      endedAtMs: 2100,
      durationMs: 100,
      sourceRefs: [otherRef],
    }
    const otherStep: Step = {
      ...storyStep,
      id: 'step-search',
      traceId: 'trace-search',
      actionId: 'action-search',
      name: 'Click search',
      source: otherRef,
      sourceResolution: 'mapped',
    }
    const otherStory: Story = {
      action: otherAction,
      steps: [{ step: otherStep, title: 'Click search', depth: 0 }],
    }
    mockListActions.mockResolvedValue([storyAction, otherAction])
    mockGetStory.mockImplementation(async (id) =>
      id === storyAction.id ? story : otherStory,
    )
    mockReadSource.mockImplementation(async (path) => ({
      path,
      content:
        path === 'web/src/checkout.tsx'
          ? 'const checkout = true'
          : path === 'web/src/search.tsx'
            ? 'const search = true'
            : 'export function App() {}',
      fileHash: `hash-${path}`,
    }))
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    const storyRegion = await screen.findByRole('region', { name: 'Story' })
    await within(storyRegion).findByRole('button', { name: /Checkout/ })

    await user.click(screen.getByRole('tab', { name: 'Structure' }))
    await user.click(
      within(storyRegion).getByRole('button', { name: /Checkout/ }),
    )

    expect(screen.getByRole('tab', { name: 'Code' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await waitFor(() =>
      expect(mockReadSource).toHaveBeenCalledWith('web/src/checkout.tsx'),
    )
    expect(await screen.findByText('const checkout = true')).toBeInTheDocument()
  })

  it('replaces the project summary and index status when another project opens', async () => {
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()
    expect(await screen.findByRole('region', { name: 'Launch' })).toBeInTheDocument()

    mockGetIndexStatus.mockResolvedValue({
      ...status,
      root: '/other',
      files: 1,
      ucmNodes: 3,
      ucmEdges: 1,
      indexedAtMs: 1_700_000_020_000,
    })
    mockGetStructureOverview.mockResolvedValue({
      root: '/other',
      architecture: [],
      files: [],
      totalSymbols: 0,
    })
    mockOpenProject.mockResolvedValue({
      root: '/other',
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    })
    const input = screen.getByLabelText('Project path')
    await user.clear(input)
    await user.type(input, '/other{Enter}')

    expect(await screen.findByTitle('/other')).toBeInTheDocument()
    expect(mockOpenProject).toHaveBeenLastCalledWith('/other')
    expect(screen.queryByTitle('/repo')).toBeNull()
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
  })


  it('opens the search overlay from the top bar and opens a result in Code', async () => {
    mockGetStructureOverview.mockResolvedValue({
      root: '/repo',
      totalSymbols: 0,
      architecture: [],
      files: [],
    })
    mockReadSource.mockImplementation(async (path) => ({
      path,
      content:
        path === 'web/src/checkout.tsx'
          ? 'const checkout = true'
          : 'export function App() {}',
      fileHash: `hash-${path}`,
    }))
    const user = userEvent.setup()
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    await user.click(screen.getByRole('button', { name: 'Search project' }))
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    await waitFor(() => expect(input).toHaveFocus())
    await user.type(input, 'checkout{Enter}')
    const option = await within(dialog).findByRole('option', {
      name: /web\/src\/checkout\.tsx:12/,
    })
    expect(mockSearchProject).toHaveBeenCalledWith({
      query: 'checkout',
      mode: 'hybrid',
    })
    await user.click(option)

    expect(
      screen.queryByRole('dialog', { name: 'Search project' }),
    ).not.toBeInTheDocument()
    expect(screen.getByRole('tab', { name: 'Code' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    await waitFor(() => {
      expect(mockReadSource).toHaveBeenCalledWith('web/src/checkout.tsx')
    })
    expect(await screen.findByText('const checkout = true')).toBeInTheDocument()
    expect(await screen.findByText('File changed since capture')).toBeInTheDocument()
    expect(screen.getByText('Source: direct')).toBeInTheDocument()
  })

  it('opens search with Ctrl/Cmd+K and slash when focus is not in an editor', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.keyboard('{Control>}k{/Control}')
    expect(
      await screen.findByRole('dialog', { name: 'Search project' }),
    ).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: 'Search project' }),
      ).not.toBeInTheDocument()
    })

    const pathInput = screen.getByLabelText('Project path')
    await user.click(pathInput)
    await user.type(pathInput, '/')
    expect(
      screen.queryByRole('dialog', { name: 'Search project' }),
    ).not.toBeInTheDocument()
    await user.clear(pathInput)
    await user.click(document.body)
    await user.keyboard('/')
    expect(
      await screen.findByRole('dialog', { name: 'Search project' }),
    ).toBeInTheDocument()
  })

})

describe('clean first run', () => {
  it('starts with an empty project path and no manual fields in the launcher', () => {
    render(<App />)

    const session = screen.getByRole('region', { name: 'Project and session' })
    expect(within(session).getByLabelText('Project path')).toHaveValue('')
    expect(within(session).queryByLabelText('Program')).toBeNull()
    expect(within(session).queryByLabelText('Arguments')).toBeNull()
    expect(within(session).queryByLabelText('Port')).toBeNull()
    expect(within(session).queryByRole('region', { name: 'Launch' })).toBeNull()
    expect(within(session).getByRole('button', { name: 'Start' })).toBeDisabled()
  })

  it('uses the Elucid product name in the workspace and onboarding', async () => {
    render(<App />)

    expect(
      await screen.findByRole('heading', { name: 'Start with a local project' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Elucid')).toBeInTheDocument()
    expect(screen.getByText(/Elucid follows a real action/)).toBeInTheDocument()
  })

  it('opens Models & AI on the first run so download links are ready', async () => {
    window.localStorage.removeItem('elucid.models.intro.v1')
    mockGetAiProviders.mockResolvedValue([])
    render(<App />)
    expect(
      await screen.findByRole('dialog', { name: /Models & AI/ }),
    ).toBeInTheDocument()
    expect(await screen.findByRole('button', { name: 'Anthropic (Claude)' })).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Open Models & AI', hidden: true }),
    ).toBeInTheDocument()
  })

  it('opens the project passed on the command line', async () => {
    vi.mocked(getLaunchProjectPath).mockResolvedValueOnce('/repo')
    render(<App />)
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    expect(clearLaunchProjectPath).toHaveBeenCalled()
    const stored = JSON.parse(window.localStorage.getItem('elucid.recent-projects.v1') ?? '[]')
    expect(stored[0]?.path).toBe('/repo')
  })

  it('shows the unified project onboarding and opens the folder chooser', async () => {
    const user = userEvent.setup()
    render(<App />)

    expect(
      await screen.findByRole('heading', { name: 'Start with a local project' }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Story' })).toBeNull()
    expect(screen.queryByRole('tab', { name: 'Preview' })).toBeNull()
    expect(
      screen.getByRole('region', { name: 'Project and session' }),
    ).toBeInTheDocument()

    await user.click(
      screen.getByRole('button', { name: 'Choose project folder' }),
    )
    await waitFor(() => expect(dialogOpen).toHaveBeenCalledWith({
      directory: true,
      multiple: false,
      title: 'Choose project folder',
    }))
  })
})

describe('workspace focus', () => {
  it('collapses and restores observed Story without unmounting the app state', async () => {
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    expect(screen.getByRole('region', { name: 'Story' })).toBeInTheDocument()

    await user.click(
      screen.getByRole('button', { name: 'Hide Observed Story' }),
    )
    expect(
      screen.getByRole('button', { name: 'Show Observed Story' }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Story' })).toBeNull()

    await user.click(
      screen.getByRole('button', { name: 'Show Observed Story' }),
    )
    expect(await screen.findByRole('region', { name: 'Story' })).toBeInTheDocument()
  })

  it('enters and exits zen mode while keeping the code workspace alive', async () => {
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })

    await user.click(screen.getByRole('button', { name: 'Enter zen mode' }))
    expect(
      screen.getByRole('button', { name: 'Exit zen mode' }),
    ).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Open command palette' })).toBeNull()
    expect(screen.queryByRole('region', { name: 'Story' })).toBeNull()
    expect(
      screen.getByRole('region', { name: 'Code workspace' }),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Exit zen mode' }))
    expect(await screen.findByRole('region', { name: 'Story' })).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Open command palette' }),
    ).toBeInTheDocument()
  })

  it('keeps open editor tabs mounted while Source & Editing is collapsed', async () => {
    const user = userEvent.setup()
    mockGetIndexReport.mockResolvedValue(indexReportFixture())
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-app',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByRole('button', { name: 'Index ready' })
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(await screen.findByRole('button', { name: 'src/app.ts' }))
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.clear(editor)
    await user.type(editor, 'export const value = 9')
    expect(editor).toHaveValue('export const value = 9')

    await user.click(
      screen.getByRole('button', { name: 'Hide Source & Editing' }),
    )
    expect(
      screen.getByRole('button', { name: 'Show Source & Editing' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('textbox', { name: 'Editing src/app.ts' }),
    ).toBeNull()

    await user.click(
      screen.getByRole('button', { name: 'Show Source & Editing' }),
    )
    await waitFor(() =>
      expect(
        screen.getByRole('textbox', { name: 'Editing src/app.ts' }),
      ).toHaveValue('export const value = 9'),
    )
  })
})

describe('editor tab', () => {
  it('opens files from the explorer and saves an edited buffer', async () => {
    const user = userEvent.setup()
    mockGetIndexReport.mockResolvedValue(indexReportFixture())
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-app',
    })
    mockWriteFile.mockResolvedValue({
      path: 'src/app.ts',
      fileHash: 'hash-saved',
    })

    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    expect(mockGetIndexReport).not.toHaveBeenCalled()

    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(await screen.findByRole('button', { name: 'src/app.ts' }))
    expect(mockReadFile).toHaveBeenCalledWith('src/app.ts')

    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    expect(editor).toHaveValue('export const value = 1\n')
    await user.clear(editor)
    await user.type(editor, 'export const value = 2')
    await user.click(screen.getByRole('button', { name: 'Save' }))

    await waitFor(() =>
      expect(mockWriteFile).toHaveBeenCalledWith({
        path: 'src/app.ts',
        content: 'export const value = 2',
        expectedHash: 'hash-app',
        create: false,
      }),
    )
    expect(await screen.findByText('Saved')).toBeInTheDocument()
  })

  it('opens a file through Quick Open with Mod+P', async () => {
    const user = userEvent.setup()
    mockGetIndexReport.mockResolvedValue(indexReportFixture())
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-app',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await screen.findByRole('tab', { name: 'Editor' })

    await user.keyboard('{Control>}p{/Control}')
    await screen.findByRole('dialog', { name: 'Quick open files' })
    await screen.findByText('README.md')
    await user.type(screen.getByLabelText('File search'), 'app')
    await user.keyboard('{Enter}')

    expect(
      await screen.findByRole('textbox', { name: 'Editing src/app.ts' }),
    ).toBeInTheDocument()
    expect(mockReadFile).toHaveBeenCalledWith('src/app.ts')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Quick open files' }),
      ).not.toBeInTheDocument(),
    )
  })

  async function openAndEditFile() {
    const user = userEvent.setup()
    mockGetIndexReport.mockResolvedValue(indexReportFixture())
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-app',
    })
    mockWriteFile.mockResolvedValue({
      path: 'src/app.ts',
      fileHash: 'hash-saved',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(await screen.findByRole('button', { name: 'src/app.ts' }))
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.clear(editor)
    await user.type(editor, 'changed')
    expect(await screen.findByText('Unsaved changes')).toBeInTheDocument()
    return user
  }

  it('asks before discarding dirty tabs when switching projects', async () => {
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    const user = await openAndEditFile()
    const confirm = vi.mocked(window.confirm)
    confirm.mockReturnValue(false)

    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() => expect(confirm).toHaveBeenCalled())
    expect(mockOpenProject).toHaveBeenCalledTimes(1)

    confirm.mockReturnValue(true)
    await user.type(projectPath, '{Enter}')
    await waitFor(() => expect(mockOpenProject).toHaveBeenLastCalledWith('/other'))
  })

  it('asks before discarding dirty tabs when the window is closed', async () => {
    await openAndEditFile()
    await waitFor(() => expect(tauriClose.handlers.length).toBeGreaterThan(0))
    const handler = tauriClose.handlers.at(-1)!
    const confirm = vi.mocked(window.confirm)
    confirm.mockReturnValue(false)
    tauriClose.destroy.length = 0
    const prevented = { preventDefault: vi.fn() }
    handler(prevented)
    expect(prevented.preventDefault).toHaveBeenCalledTimes(1)
    await waitFor(() =>
      expect(confirm).toHaveBeenCalledWith(
        expect.stringContaining('open editor tab has unsaved changes'),
      ),
    )
    expect(tauriClose.destroy).toHaveLength(0)

    confirm.mockReturnValue(true)
    const allowed = { preventDefault: vi.fn() }
    handler(allowed)
    expect(allowed.preventDefault).toHaveBeenCalledTimes(1)
    await waitFor(() => expect(tauriClose.destroy).toHaveLength(1))
  })
})

describe('API workspace guard', () => {
  it('includes API workspace changes in the window close guard', async () => {
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'API' }))
    await user.click(await screen.findByRole('button', { name: 'Mock API dirty' }))
    await waitFor(() => expect(tauriClose.handlers.length).toBeGreaterThan(0))
    const handler = tauriClose.handlers.at(-1)!
    const confirm = vi.mocked(window.confirm)
    confirm.mockReturnValue(false)
    const prevented = { preventDefault: vi.fn() }
    handler(prevented)
    expect(confirm).toHaveBeenCalledWith(
      expect.stringContaining('The API workspace has unsaved changes'),
    )
    expect(prevented.preventDefault).toHaveBeenCalledTimes(1)
  })
})

describe('agent tab', () => {
  it('opens the Agent workspace with a clean session view and provider status', async () => {
    const user = userEvent.setup()
    mockGetAgentSessions.mockResolvedValue([])
    mockGetAiProviders.mockResolvedValue([
      {
        id: 'local-provider',
        name: 'Local model',
        kind: 'open_ai_compatible',
        baseUrl: 'http://127.0.0.1:1234/v1',
        model: 'local-model',
        timeoutMs: 60000,
        contextTokens: 32000,
        isDefault: true,
        local: true,
        hasKey: false,
        keyPersisted: false,
      },
    ])

    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))

    await user.click(screen.getByRole('tab', { name: 'Agent' }))
    expect(await screen.findByText('Start an agent session')).toBeInTheDocument()
    expect(await screen.findByText(/Local model/)).toBeInTheDocument()
    expect(mockGetAgentSessions).toHaveBeenCalled()
  })
})

describe('project switching', () => {
  it('clears old evidence while the next project loads', async () => {
    const user = userEvent.setup()
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    mockListActions.mockResolvedValue([storyAction])
    render(<App />)

    await openProjectViaPath(user, '/project-a')
    expect(await screen.findByText('Checkout')).toBeInTheDocument()

    mockListActions.mockImplementation(() => new Promise<Action[]>(() => {}))
    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/project-b{Enter}')

    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/project-b'))
    await waitFor(() =>
      expect(screen.queryByText('Checkout')).not.toBeInTheDocument(),
    )
  })
})

describe('embedded preview', () => {
  it('opens the preview iframe after a manual session starts', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledTimes(1))
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))

    await waitFor(() => expect(mockStartManual).toHaveBeenCalledTimes(1))
    expect(
      await screen.findByTitle('Application preview'),
    ).toHaveAttribute('src', 'http://127.0.0.1:43123/')
    expect(screen.getByText('Recorder injected')).toBeInTheDocument()
    expect(mockOpenExternal).not.toHaveBeenCalled()
  })

  it('expands the preview in-app and returns it to the rail', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')

    await user.click(screen.getByRole('button', { name: 'Expand preview' }))
    const dialog = await screen.findByRole('dialog', {
      name: 'Expanded preview',
    })
    expect(within(dialog).getByTitle('Application preview')).toBeInTheDocument()

    await user.click(
      within(dialog).getByRole('button', { name: 'Close expanded preview' }),
    )
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Expanded preview' }),
      ).not.toBeInTheDocument(),
    )
    expect(screen.getByTitle('Application preview')).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Expand preview' }),
    ).toBeInTheDocument()
  })

  it('passes quoted manual arguments as one argv entry', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, {
      program: 'node',
      args: `server.mjs --greeting="hello world"`,
      port: '8787',
    })
    await user.click(screen.getByRole('button', { name: 'Start' }))

    await waitFor(() => expect(mockStartManual).toHaveBeenCalledTimes(1))
    expect(mockStartManual).toHaveBeenCalledWith({
      program: 'node',
      args: ['server.mjs', '--greeting=hello world'],
      port: 8787,
    })
  })

  it('toggles values mode through the session command', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    mockSetValuesMode.mockResolvedValue({ ...previewSession, valuesMode: true })
    render(<App />)

    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await user.click(await screen.findByRole('button', { name: 'Values off' }))
    expect(mockSetValuesMode).toHaveBeenCalledWith(true)
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Values on' })).toHaveAttribute(
        'aria-pressed',
        'true',
      )
    })
  })
})

describe('startup, run plan and terminal integration', () => {
  it('surfaces a startup/data-directory error instead of the workspace', async () => {
    mockGetStartupStatus.mockResolvedValue({
      error: 'another Elucid instance is already using this data directory',
    })
    render(<App />)
    expect(await screen.findByText('Elucid could not start')).toBeInTheDocument()
    expect(
      screen.getByText(/another Elucid instance is already using this data directory/),
    ).toBeInTheDocument()
  })


  it('refreshes detected run plans when indexing completes', async () => {
    const user = userEvent.setup()
    let indexed = false
    mockGetIndexStatus.mockImplementation(async () =>
      indexed
        ? status
        : { ...status, state: 'running', indexedAtMs: null, files: 0, completed: 0 },
    )
    mockGetRunPlan.mockImplementation(async () =>
      runPlanViewFixture({
        saved: null,
        detected: {
          fingerprint: 'detected',
          candidates: indexed ? [planFixture()] : [],
          warnings: [],
        },
      }),
    )
    render(<App />)
    await openProjectViaPath(user, '/repo')
    expect(await screen.findByText(/No runnable commands detected/)).toBeInTheDocument()
    expect(mockGetRunPlan).toHaveBeenCalled()

    indexed = true
    expect(
      await screen.findByText('fixture plan', {}, { timeout: 3000 }),
    ).toBeInTheDocument()
    expect(mockGetRunPlan.mock.calls.length).toBeGreaterThan(1)
  })

  it('opening a project does not call any start API until Start is pressed', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    render(<App />)
    await openProjectViaPath(user, '/repo')
    expect(await screen.findByText('Saved plan')).toBeInTheDocument()
    expect(mockStartPlan).not.toHaveBeenCalled()
    expect(mockStartManual).not.toHaveBeenCalled()
    expect(mockSaveRunPlan).not.toHaveBeenCalled()
    expect(mockConfirmRunPlan).not.toHaveBeenCalled()
  })

  it('shows no runnable commands and disables Start when nothing is saved or detected', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: null,
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
      }),
    )
    render(<App />)
    await openProjectViaPath(user, '/repo')
    expect(await screen.findByText('No runnable commands detected.')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Start' })).toBeDisabled()

    await user.click(screen.getByRole('button', { name: 'Set up launch' }))
    const dialog = await screen.findByRole('dialog', { name: 'Customize launch' })
    expect(
      within(dialog).getByRole('tabpanel', { name: 'Manual command' }),
    ).toBeInTheDocument()
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'start the project')
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await user.click(within(dialog).getByRole('button', { name: 'Done' }))
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Customize launch' }),
      ).not.toBeInTheDocument(),
    )
    expect(mockStartPlan).not.toHaveBeenCalled()
    expect(mockStartManual).not.toHaveBeenCalled()
  })

  it('shows only the launcher before the first session and the session panes after Start', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    expect(await screen.findByRole('region', { name: 'Launch' })).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Session' })).toBeNull()
    expect(screen.queryByRole('tablist', { name: 'App pane' })).toBeNull()

    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')
    expect(screen.getByRole('region', { name: 'Session' })).toBeInTheDocument()
    expect(screen.getByRole('tablist', { name: 'App pane' })).toBeInTheDocument()
  })

  it('one Start on a saved plan confirms and starts without saving', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('Saved plan')
    await user.click(screen.getByRole('button', { name: 'Start' }))

    await waitFor(() => expect(mockConfirmRunPlan).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(mockStartPlan).toHaveBeenCalledTimes(1))
    expect(mockSaveRunPlan).not.toHaveBeenCalled()
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
  })

  it('one Start on a detected plan saves, confirms and starts in order', async () => {
    const user = userEvent.setup()
    const candidate = planFixture()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: null,
        detected: { fingerprint: 'detected', candidates: [candidate], warnings: [] },
      }),
    )
    mockSaveRunPlan.mockResolvedValue(
      runPlanViewFixture({ saved: candidate, confirmationRequired: true }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('Detected plan')
    await user.click(screen.getByRole('button', { name: 'Start' }))

    await waitFor(() => expect(mockStartPlan).toHaveBeenCalledTimes(1))
    expect(mockSaveRunPlan).toHaveBeenCalledTimes(1)
    expect(mockSaveRunPlan).toHaveBeenCalledWith(candidate)
    expect(mockConfirmRunPlan).toHaveBeenCalledTimes(1)
    expect(mockSaveRunPlan.mock.invocationCallOrder[0]).toBeLessThan(
      mockConfirmRunPlan.mock.invocationCallOrder[0],
    )
    expect(mockConfirmRunPlan.mock.invocationCallOrder[0]).toBeLessThan(
      mockStartPlan.mock.invocationCallOrder[0],
    )
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
  })

  it('a saved plan with changed detection shows Use detected launch and Start saves the detected candidate', async () => {
    const user = userEvent.setup()
    const saved = planFixture({
      title: 'saved plan',
      confirmedFingerprint: 'confirmed',
    })
    const detected = planFixture({ title: 'detected plan' })
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved,
        detected: { fingerprint: 'changed', candidates: [detected], warnings: [] },
        changed: true,
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({ saved: detected, confirmationRequired: false }),
    )
    mockSaveRunPlan.mockResolvedValue(
      runPlanViewFixture({ saved: detected, confirmationRequired: true }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')

    const card = await screen.findByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Saved plan')).toBeInTheDocument()
    expect(within(card).getByText('saved plan')).toBeInTheDocument()
    await user.click(within(card).getByRole('button', { name: 'Use detected launch' }))
    await waitFor(() => expect(within(card).getByText('Detected plan')).toBeInTheDocument())
    expect(within(card).getByText('detected plan')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Start' }))
    await waitFor(() => expect(mockSaveRunPlan).toHaveBeenCalledWith(detected))
    expect(mockConfirmRunPlan).toHaveBeenCalledTimes(1)
    expect(mockStartPlan).toHaveBeenCalledTimes(1)
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
  })

  it('a backend rejection shows an error and keeps the session unset', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockRejectedValue('confirmation denied')
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('Saved plan')
    const planCalls = mockGetRunPlan.mock.calls.length

    await user.click(screen.getByRole('button', { name: 'Start' }))
    expect(await screen.findByRole('alert')).toHaveTextContent('confirmation denied')
    expect(mockStartPlan).not.toHaveBeenCalled()
    expect(screen.queryByTitle('Application preview')).toBeNull()
    expect(screen.getAllByText('No session').length).toBeGreaterThan(0)
    await waitFor(() =>
      expect(mockGetRunPlan.mock.calls.length).toBeGreaterThan(planCalls),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Start' })).toBeEnabled(),
    )
  })

  it('manual mode selected in Customize launch starts through start_manual', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: null,
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
      }),
    )
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('No runnable commands detected.')

    await fillManualSession(
      user,
      { program: 'node', args: 'server.mjs', port: '8787' },
      'Set up launch',
    )
    const card = screen.getByRole('region', { name: 'Launch' })
    expect(within(card).getByText('Manual command')).toBeInTheDocument()
    expect(within(card).getByText('node server.mjs')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Start' }))
    await waitFor(() =>
      expect(mockStartManual).toHaveBeenCalledWith({
        program: 'node',
        args: ['server.mjs'],
        port: 8787,
      }),
    )
    expect(mockStartPlan).not.toHaveBeenCalled()
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
  })

  it('clears session, logs and run plan state after Stop', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await user.click(
      within(screen.getByRole('region', { name: 'Project and session' })).getByRole('button', {
        name: 'Start',
      }),
    )
    await screen.findByTitle('Application preview')
    const planCallsBeforeStop = mockGetRunPlan.mock.calls.length
    const launcher = screen.getByRole('region', { name: 'Project and session' })

    await user.click(within(launcher).getByRole('button', { name: 'Stop' }))
    await waitFor(() => expect(mockStopSession).toHaveBeenCalledTimes(1))
    await waitFor(() =>
      expect(within(launcher).getByRole('button', { name: 'Start' })).toBeEnabled(),
    )
    expect(screen.queryByTitle('Application preview')).toBeNull()
    expect(screen.getAllByText('No session').length).toBeGreaterThan(0)
    await waitFor(() =>
      expect(mockGetRunPlan.mock.calls.length).toBeGreaterThan(
        planCallsBeforeStop,
      ),
    )
  })

  it('hides Start the project from the palette before a project is open', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'start the project')
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
  })

  it('closes the Customize launch dialog after a successful palette start', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('Saved plan')
    await user.click(screen.getByRole('button', { name: 'Customize launch' }))
    await screen.findByRole('dialog', { name: 'Customize launch' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'start the project')
    await user.keyboard('{Enter}')
    await waitFor(() => expect(mockStartPlan).toHaveBeenCalledTimes(1))
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
    expect(
      screen.queryByRole('dialog', { name: 'Customize launch' }),
    ).not.toBeInTheDocument()
  })

  it('runs the one-click start from the command palette', async () => {
    const user = userEvent.setup()
    mockGetRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture(),
        detected: { fingerprint: 'detected', candidates: [], warnings: [] },
        confirmationRequired: false,
      }),
    )
    mockConfirmRunPlan.mockResolvedValue(
      runPlanViewFixture({
        saved: planFixture({ confirmedFingerprint: 'confirmed' }),
        confirmationRequired: false,
      }),
    )
    mockStartPlan.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByText('Saved plan')

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'start the project')
    await user.keyboard('{Enter}')
    await waitFor(() => expect(mockStartPlan).toHaveBeenCalledTimes(1))
    expect(await screen.findByTitle('Application preview')).toBeInTheDocument()
  })

  it('opens Customize launch from the command palette without a two-step plan flow', async () => {
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await screen.findByRole('region', { name: 'Launch' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'customize launch')
    await user.keyboard('{Enter}')
    expect(
      await screen.findByRole('dialog', { name: 'Customize launch' }),
    ).toBeInTheDocument()

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'start the confirmed plan',
    )
    await user.keyboard('{Enter}')
    expect(
      screen.queryByRole('button', { name: 'Start plan' }),
    ).not.toBeInTheDocument()
    expect(mockStartPlan).not.toHaveBeenCalled()
  })

  it('restarts a crashed session node from the command palette', async () => {
    const user = userEvent.setup()
    const crashed = sessionFixture({
      nodes: [
        sessionNodeFixture({
          id: 'app',
          label: 'App',
          state: 'crashed',
          error: 'server exited',
          exitCode: 1,
          restartable: true,
        }),
      ],
    })
    mockStartManual.mockResolvedValue(crashed)
    mockGetSessionStatus.mockResolvedValue(crashed)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'restart crashed')
    await user.keyboard('{Enter}')
    await waitFor(() => expect(mockRestartSessionNode).toHaveBeenCalledWith('app'))
  })

  it('keeps Stop available while a terminal command is pending', async () => {
    const user = userEvent.setup()
    const pending = {
      resolve: null as ((value: TerminalResult) => void) | null,
    }
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    mockRunTerminalCommand.mockImplementation(
      () =>
        new Promise<TerminalResult>((resolve) => {
          pending.resolve = resolve
        }),
    )
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')
    await user.click(screen.getByRole('tab', { name: 'Commands' }))
    const terminal = screen.getByRole('region', { name: 'Commands' })
    await user.type(within(terminal).getByLabelText('Program'), 'sleep')
    await user.type(within(terminal).getByLabelText('Arguments'), '3600')
    await user.click(within(terminal).getByRole('button', { name: 'Run command' }))
    await waitFor(() => expect(mockRunTerminalCommand).toHaveBeenCalled())

    expect(
      within(
        screen.getByRole('region', { name: 'Project and session' }),
      ).getByRole('button', { name: 'Stop' }),
    ).toBeEnabled()
    const stop = within(terminal).getByRole('button', { name: 'Stop session' })
    expect(stop).toBeEnabled()
    await user.click(stop)
    await waitFor(() => expect(mockStopSession).toHaveBeenCalledTimes(1))
    pending.resolve?.({
      actionId: 'action-terminal',
      exitCode: null,
      output: [],
      durationMs: 1,
      status: 'failed',
      error: 'terminal command stopped',
    })
  })

  it('runs a CLI command from the Commands tab with a structured request', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    mockRunTerminalCommand.mockResolvedValue({
      actionId: 'action-terminal',
      exitCode: 0,
      output: ['terminal-ok'],
      durationMs: 9,
      status: 'completed',
      error: null,
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await fillManualSession(user, { program: 'node', args: 'server.mjs', port: '8787' })
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')
    await user.click(screen.getByRole('tab', { name: 'Commands' }))
    const terminal = screen.getByRole('region', { name: 'Commands' })
    await user.type(within(terminal).getByLabelText('Program'), 'node')
    await user.type(within(terminal).getByLabelText('Arguments'), '--version')
    await user.click(screen.getByRole('button', { name: 'Run command' }))
    await waitFor(() =>
      expect(mockRunTerminalCommand).toHaveBeenCalledWith({
        program: 'node',
        args: ['--version'],
      }),
    )
    expect(await screen.findByText('terminal-ok')).toBeInTheDocument()
    expect(screen.getByText(/Exit 0/)).toBeInTheDocument()
  })
})

describe('terminal workspace lifecycle', () => {
  async function openProjectWithTerminal(
    user: ReturnType<typeof userEvent.setup>,
  ) {
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'Terminal' }))
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    await within(panel).findByRole('tab', { name: /Terminal 1/ })
    return panel
  }

  it('confirms before opening another project while a terminal tab is live', async () => {
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    const user = userEvent.setup()
    await openProjectWithTerminal(user)
    const confirm = vi.mocked(window.confirm)
    confirm.mockReturnValue(false)

    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() =>
      expect(confirm).toHaveBeenCalledWith(
        expect.stringContaining('terminal sessions will end'),
      ),
    )
    expect(mockOpenProject).toHaveBeenCalledTimes(1)
    expect(mockCloseTerminal).not.toHaveBeenCalled()

    confirm.mockReturnValue(true)
    await user.type(projectPath, '{Enter}')
    await waitFor(() =>
      expect(mockOpenProject).toHaveBeenLastCalledWith('/other'),
    )
    await waitFor(() => expect(mockCloseTerminal).toHaveBeenCalledWith('pty-1'))
  })

  it('does not ask for the terminal guard when no terminal tabs are open', async () => {
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')
    const confirm = vi.mocked(window.confirm)

    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() =>
      expect(mockOpenProject).toHaveBeenLastCalledWith('/other'),
    )
    expect(confirm).not.toHaveBeenCalledWith(
      expect.stringContaining('terminal sessions will end'),
    )
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('guards the native folder picker with the terminal confirmation', async () => {
    dialogOpen.mockResolvedValue('/picked')
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    const user = userEvent.setup()
    await openProjectWithTerminal(user)
    const confirm = vi.mocked(window.confirm)
    confirm.mockReturnValue(false)

    await user.click(screen.getByRole('button', { name: 'Choose project' }))
    await waitFor(() => expect(confirm).toHaveBeenCalledWith(
      expect.stringContaining('terminal sessions will end'),
    ))
    expect(mockOpenProject).toHaveBeenCalledTimes(1)
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('hides the terminal palette commands before a project is open', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'new terminal')
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
  })

  it('toggles the panel, adds a tab and opens search from the palette without a session', async () => {
    const user = userEvent.setup()
    render(<App />)
    await openProjectViaPath(user, '/repo')

    await user.click(screen.getByRole('button', { name: 'Open command palette' }))
    let dialog = await screen.findByRole('dialog', { name: 'Command palette' })
    await user.click(
      within(dialog).getByRole('option', { name: 'Toggle terminal panel' }),
    )
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(
      within(panel).getByText('No terminals are open.'),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Open command palette' }))
    dialog = await screen.findByRole('dialog', { name: 'Command palette' })
    await user.click(within(dialog).getByRole('option', { name: 'New terminal' }))
    expect(
      await within(panel).findByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()
    expect(mockOpenTerminal).toHaveBeenCalledTimes(1)
    expect(mockStartManual).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Open command palette' }))
    dialog = await screen.findByRole('dialog', { name: 'Command palette' })
    await user.click(within(dialog).getByRole('option', { name: 'Search terminal' }))
    expect(
      await within(panel).findByRole('search', { name: 'Terminal search' }),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Open command palette' }))
    dialog = await screen.findByRole('dialog', { name: 'Command palette' })
    await user.click(
      within(dialog).getByRole('option', { name: 'Toggle terminal panel' }),
    )
    expect(
      screen.queryByRole('region', { name: 'Bottom panel' }),
    ).not.toBeInTheDocument()
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })
})

describe('keyboard-first commands', () => {
  it('opens the command palette and cycles the theme from it', async () => {
    const user = userEvent.setup()
    window.localStorage.setItem('engine.theme.v1', 'dark')
    render(<App />)
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    expect(
      await screen.findByRole('dialog', { name: 'Command palette' }),
    ).toBeInTheDocument()
    await user.type(screen.getByLabelText('Command search'), 'cycle theme')
    await user.keyboard('{Enter}')
    expect(
      await screen.findByRole('button', {
        name: /Cycle theme \(current: Light\)/,
      }),
    ).toBeInTheDocument()
    expect(window.localStorage.getItem('engine.theme.v1')).toBe('light')
  })

  it('returns focus after closing the palette and a dialog opened from it', async () => {
    const user = userEvent.setup()
    render(<App />)
    const path = screen.getByLabelText('Project path')
    path.focus()

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await screen.findByRole('dialog', { name: 'Command palette' })
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Command palette' })).not.toBeInTheDocument(),
    )
    expect(path).toHaveFocus()

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await screen.findByRole('dialog', { name: 'Command palette' })
    await user.type(screen.getByLabelText('Command search'), 'keyboard shortcuts')
    await user.keyboard('{Enter}')
    const shortcuts = await screen.findByRole('dialog', { name: 'Keyboard shortcuts' })
    await waitFor(() => expect(shortcuts.contains(document.activeElement)).toBe(true))
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Keyboard shortcuts' }),
      ).not.toBeInTheDocument(),
    )
    expect(path).toHaveFocus()
  })

  it('can reset the keymap from the palette while the shortcut dialog stays open', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(document.body)
    await user.keyboard('?')
    expect(
      await screen.findByRole('dialog', { name: 'Keyboard shortcuts' }),
    ).toBeInTheDocument()

    const row = screen
      .getByText('Open data and diagnostics')
      .closest('li') as HTMLElement
    await user.click(within(row).getByRole('button', { name: 'Rebind' }))
    await user.keyboard('{Control>}{Alt>}d{/Alt}{/Control}')
    await waitFor(() =>
      expect(
        (JSON.parse(window.localStorage.getItem('engine.keymap.v1') ?? '{}') as Record<string, string>)[
          'data.open'
        ],
      ).toBe('Mod+Alt+D'),
    )

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    expect(
      await screen.findByRole('dialog', { name: 'Command palette' }),
    ).toBeInTheDocument()
    expect(
      document.querySelector('[role="dialog"][aria-label="Keyboard shortcuts"]'),
    ).not.toBeNull()

    await user.type(screen.getByLabelText('Command search'), 'reset to standard')
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(
        (JSON.parse(window.localStorage.getItem('engine.keymap.v1') ?? '{}') as Record<string, string>)[
          'data.open'
        ],
      ).toBe('Space d'),
    )
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )
    expect(
      screen.getByRole('dialog', { name: 'Keyboard shortcuts' }),
    ).toBeInTheDocument()
  })

  it('opens the shortcut map with ? and rebinds a chord', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(document.body)
    await user.keyboard('?')
    expect(
      await screen.findByRole('dialog', { name: 'Keyboard shortcuts' }),
    ).toBeInTheDocument()
    const rebind = screen.getAllByRole('button', { name: 'Rebind' })[0]
    await user.click(rebind)
    expect(screen.getByRole('status')).toHaveTextContent(/Press the new chord/)
    await user.keyboard('{Control>}{Shift>}f{/Shift}{/Control}')
    expect(screen.getByText('Mod+Shift+F')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /Reset to Standard/ }))
    expect(screen.getAllByText('Mod+Shift+P').length).toBeGreaterThan(0)
  })

  it('opens search with the Space leader and pauses bare keys in Insert mode', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.click(document.body)
    await user.keyboard(' f')
    expect(
      await screen.findByRole('dialog', { name: 'Search project' }),
    ).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: 'Search project' }),
      ).not.toBeInTheDocument()
    })
    const pathInput = screen.getByLabelText('Project path')
    await user.click(pathInput)
    await user.keyboard(' f')
    expect(
      screen.queryByRole('dialog', { name: 'Search project' }),
    ).not.toBeInTheDocument()
  })
})

function ctrfCatalogReportFixture(): TestCatalogReport {
  const rootId = 'ctrf:root'
  return {
    catalog: {
      roots: [
        {
          id: rootId,
          providerId: 'ctrf',
          label: 'ctrf',
          cwd: '/repo',
          profiles: [testProfile('ctrf:run', 'Run', 'run')],
        },
      ],
      items: [
        {
          id: rootId,
          rootId,
          parentId: null,
          kind: 'root',
          label: 'ctrf',
          location: null,
          runnable: true,
        },
        {
          id: 'ctrf:test:report',
          rootId,
          parentId: rootId,
          kind: 'test',
          label: 'reported test',
          location: { file: 'src/app.ts', line: 1, column: null },
          runnable: false,
        },
      ],
    },
    providers: [
      {
        providerId: 'ctrf',
        label: 'CTRF',
        available: true,
        reason: null,
        rootCount: 1,
        discoveryRequiresTooling: false,
        fileScopeFallback: false,
      },
    ],
    errors: [],
  }
}

describe('test explorer commands', () => {
  it('hides test palette commands before a project is open', async () => {
    const user = userEvent.setup()
    render(<App />)
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'show tests')
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
  })

  it('opens Tests from the command palette and discovers once without a session', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(testCatalogReportFixture())
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    expect(screen.getAllByText('No session').length).toBeGreaterThan(0)

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(screen.getByLabelText('Command search'), 'show tests')
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(screen.getByRole('tab', { name: 'Tests' })).toHaveAttribute(
        'aria-selected',
        'true',
      ),
    )
    await waitFor(() =>
      expect(vi.mocked(testDiscover)).toHaveBeenCalledTimes(1),
    )
    expect(vi.mocked(testDiscover)).toHaveBeenCalledWith(false)
  })

  it('enables active-file test commands only after a file is open', async () => {
    const user = userEvent.setup()
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-src/app.ts',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run tests in the active file',
    )
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )

    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(
      await screen.findByRole('button', { name: 'src/app.ts' }),
    )
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run tests in the active file',
    )
    expect(
      await screen.findByText('Run tests in the active file'),
    ).toBeInTheDocument()
  })

  it('labels the active-file palette command as the Cargo fallback for fallback-only files', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(
      cargoFallbackCatalogReportFixture(),
    )
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-src/app.ts',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(
      await screen.findByRole('button', { name: 'src/app.ts' }),
    )
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    await waitFor(() => expect(testDiscover).toHaveBeenCalled())
    await screen.findByRole('treeitem', { name: /works, test/ })
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run tests in the active file',
    )
    expect(
      await screen.findByText(
        'Run tests in the active file (Cargo owning-target fallback)',
      ),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Cargo owning-target fallback for this file'),
    ).toBeInTheDocument()
    expect(
      screen.queryByText('No runnable test in this file'),
    ).not.toBeInTheDocument()
  })

  it('explains run-at-cursor and run-file for non-runnable CTRF tests without running', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(ctrfCatalogReportFixture())
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 1\n',
      fileHash: 'hash-src/app.ts',
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(await screen.findByRole('button', { name: 'src' }))
    await user.click(
      await screen.findByRole('button', { name: 'src/app.ts' }),
    )
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run test at cursor',
    )
    await user.keyboard('{Enter}')
    expect(
      await screen.findByText(
        'This test can only run as part of its configured command.',
      ),
    ).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.getByRole('tab', { name: 'Tests' })).toHaveAttribute(
        'aria-selected',
        'true',
      ),
    )

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run tests in the active file',
    )
    await user.keyboard('{Enter}')
    expect(
      await screen.findByText(
        'No runnable test in this file. These tests can only run as part of their configured command.',
      ),
    ).toBeInTheDocument()
    expect(vi.mocked(testStartRun)).not.toHaveBeenCalled()
  })

  it('confirms a project switch while test runs are active', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(testCatalogReportFixture())
    vi.mocked(testStartRun).mockImplementation(async (request) =>
      testRunInfoFixture(request),
    )
    vi.mocked(testCancelRun).mockImplementation(async (runId) => ({
      runId,
      accepted: true,
      state: 'cancelling',
    }))
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    await waitFor(() =>
      expect(vi.mocked(testDiscover)).toHaveBeenCalledTimes(1),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Run All' })).toBeEnabled(),
    )
    await user.click(screen.getByRole('button', { name: 'Run All' }))
    await waitFor(() => expect(vi.mocked(testStartRun)).toHaveBeenCalled())
    const explorer = screen.getByRole('region', {
      name: 'Test Explorer',
    })
    await waitFor(() =>
      expect(
        within(explorer).getByRole('button', { name: 'Stop' }),
      ).toBeEnabled(),
    )

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'stop test runs and watches',
    )
    expect(
      await screen.findByText('Stop test runs and watches'),
    ).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )

    const confirm = vi.mocked(window.confirm)
    confirm.mockClear()
    confirm.mockReturnValue(false)
    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() =>
      expect(confirm).toHaveBeenCalledWith(
        expect.stringContaining('test runs and watches'),
      ),
    )
    expect(mockOpenProject).not.toHaveBeenCalledWith('/other')

    confirm.mockReturnValue(true)
    await user.type(projectPath, '{Enter}')
    await waitFor(() =>
      expect(mockOpenProject).toHaveBeenLastCalledWith('/other'),
    )
    await waitFor(() =>
      expect(vi.mocked(testCancelRun)).toHaveBeenCalledWith('run_test'),
    )
  })

  it('runs all tests and reruns failed tests from the command palette', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(testCatalogReportFixture())
    let calls = 0
    vi.mocked(testStartRun).mockImplementation(async (request, onEvent) => {
      calls += 1
      if (calls === 1) return emitFailedRun(request, onEvent)
      return testRunInfoFixture(request, {
        runId: 'run_rerun',
        startSequence: 2,
      })
    })
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'stop test runs and watches',
    )
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )
    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'rerun failed tests',
    )
    expect(await screen.findByText('No command matches.')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'run all tests',
    )
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(vi.mocked(testStartRun)).toHaveBeenCalledTimes(1),
    )
    await waitFor(() =>
      expect(vi.mocked(testDiscover)).toHaveBeenCalledTimes(1),
    )

    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    const explorer = await screen.findByRole('region', {
      name: 'Test Explorer',
    })
    await waitFor(() =>
      expect(
        within(explorer).getByRole('button', { name: 'Rerun Failed' }),
      ).toBeEnabled(),
    )

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'rerun failed tests',
    )
    expect(
      await screen.findByText('Rerun failed tests'),
    ).toBeInTheDocument()
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(vi.mocked(testStartRun)).toHaveBeenCalledTimes(2),
    )
    expect(vi.mocked(testStartRun).mock.calls[1][0]).toMatchObject({
      providerId: 'vitest',
      rootId: 'vitest:root',
      profileId: 'vitest:run',
      scope: {
        type: 'failed',
        rootId: 'vitest:root',
        itemIds: ['vitest:test:renders'],
      },
    })
  })

  it('confirms a project switch for watch-only activity and stops watches', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(testCatalogReportFixture())
    vi.mocked(testStartWatch).mockImplementation(async (request) => {
      const info: TestWatchInfo = {
        watchId: 'watch_1',
        projectRoot: '/repo',
        request,
        label: 'Watch ui',
        state: 'watching',
        activeRunId: null,
        lastRunStartSequence: null,
        createdAtMs: 1_000,
        debounceMs: 300,
      }
      return info
    })
    mockOpenProject.mockImplementation(async (path) => ({
      root: path,
      files: 0,
      ucmNodes: 0,
      ucmEdges: 0,
    }))
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    await waitFor(() =>
      expect(vi.mocked(testDiscover)).toHaveBeenCalledTimes(1),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Run All' })).toBeEnabled(),
    )
    await user.click(screen.getByRole('button', { name: 'All tests' }))
    const profileMenu = await screen.findByRole('menu', {
      name: 'All test profiles',
    })
    await user.click(
      within(profileMenu).getByRole('menuitem', { name: 'Watch' }),
    )
    await waitFor(() =>
      expect(vi.mocked(testStartWatch)).toHaveBeenCalledTimes(1),
    )
    await screen.findByText('Watch ui')

    await user.keyboard('{Control>}{Shift>}p{/Shift}{/Control}')
    await user.type(
      screen.getByLabelText('Command search'),
      'stop test runs and watches',
    )
    expect(
      await screen.findByText('Stop test runs and watches'),
    ).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Command palette' }),
      ).not.toBeInTheDocument(),
    )

    const confirm = vi.mocked(window.confirm)
    confirm.mockClear()
    confirm.mockReturnValue(false)
    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() =>
      expect(confirm).toHaveBeenCalledWith(
        expect.stringContaining('test runs and watches'),
      ),
    )
    expect(confirm).toHaveBeenCalledWith(
      expect.stringContaining('0 runs, 1 watch'),
    )
    expect(mockOpenProject).not.toHaveBeenCalledWith('/other')

    confirm.mockReturnValue(true)
    await user.type(projectPath, '{Enter}')
    await waitFor(() =>
      expect(mockOpenProject).toHaveBeenLastCalledWith('/other'),
    )
    await waitFor(() =>
      expect(vi.mocked(testStopWatch)).toHaveBeenCalledWith('watch_1'),
    )
  })

  it('does not ask for the test guard when a catalog is loaded but no runs are active', async () => {
    const user = userEvent.setup()
    vi.mocked(testDiscover).mockResolvedValue(testCatalogReportFixture())
    const confirm = vi.mocked(window.confirm)
    render(<App />)
    await openProjectViaPath(user, '/repo')
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledWith('/repo'))
    await user.click(screen.getByRole('tab', { name: 'Editor' }))
    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    await waitFor(() =>
      expect(vi.mocked(testDiscover)).toHaveBeenCalledTimes(1),
    )
    await screen.findByRole('treeitem', {
      name: /vitest:test:renders|renders/,
    })
    confirm.mockClear()

    const projectPath = screen.getByLabelText('Project path')
    await user.clear(projectPath)
    await user.type(projectPath, '/other{Enter}')
    await waitFor(() =>
      expect(mockOpenProject).toHaveBeenLastCalledWith('/other'),
    )
    expect(confirm).not.toHaveBeenCalledWith(
      expect.stringContaining('test runs and watches'),
    )
  })
})

describe('tools menu', () => {
  it('reaches secondary surfaces from the topbar tools menu', async () => {
    const user = userEvent.setup()
    render(<App />)
    const trigger = await screen.findByRole('button', {
      name: 'Tools and settings',
    })
    await user.click(trigger)
    const menu = await screen.findByRole('menu', {
      name: 'Tools and settings',
    })
    expect(
      within(menu)
        .getAllByRole('menuitem')
        .map((item) => item.textContent?.replace(/\s+/g, ' ').trim()),
    ).toEqual([
      'Models & AI',
      'Skills & memory',
      'Data & diagnostics',
      'Design & components',
      'Plugins & remote hosts',
      'Phone & messaging',
      'Keyboard shortcuts?',
    ])

    await user.keyboard('{Escape}')
    expect(
      screen.queryByRole('menu', { name: 'Tools and settings' }),
    ).not.toBeInTheDocument()
    expect(trigger).toHaveFocus()

    await user.click(trigger)
    await user.click(
      screen.getByRole('menuitem', { name: /Keyboard shortcuts/ }),
    )
    expect(
      await screen.findByRole('dialog', { name: 'Keyboard shortcuts' }),
    ).toBeInTheDocument()
  })
})
