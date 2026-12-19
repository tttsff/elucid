import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import App from './App'
import {
  getFileOutline,
  getIndexReport,
  getIndexStatus,
  getSearchStatus,
  getSessionStatus,
  getStory,
  getStructureOverview,
  getSymbolContext,
  listActions,
  openExternal,
  openProject,
  prepareSearchModel,
  readSource,
  searchProject,
  startManual,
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
  UcmNode,
} from './types'

vi.mock('./api', () => ({
  cancelIndex: vi.fn(),
  deleteIndex: vi.fn(),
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
  readSource: vi.fn(),
  rebuildIndex: vi.fn(),
  setIncludeExcluded: vi.fn(),
  setLanguageServer: vi.fn(),
  startManual: vi.fn(),
  stopSession: vi.fn(),
}))

const mockOpenProject = vi.mocked(openProject)
const mockGetIndexStatus = vi.mocked(getIndexStatus)
const mockGetIndexReport = vi.mocked(getIndexReport)
const mockGetSearchStatus = vi.mocked(getSearchStatus)
const mockGetSessionStatus = vi.mocked(getSessionStatus)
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
const mockStartManual = vi.mocked(startManual)
const mockStopSession = vi.mocked(stopSession)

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

const previewSession: SessionInfo = {
  sessionId: 'session-preview',
  previewUrl: 'http://127.0.0.1:43123/',
  previewPath: '/',
  ingestUrl: 'http://127.0.0.1:43124',
  state: 'running',
  planFingerprint: 'fingerprint',
  nodes: [],
  capabilities: {
    launch: { state: 'available', reason: 'manual plan' },
    preview: { state: 'available', reason: 'loopback preview proxy' },
    recorder: { state: 'available', reason: 'injected' },
    otlp: { state: 'available', reason: 'loopback OTLP JSON endpoint' },
    runtimeAdapters: [],
    correlation: { state: 'available', reason: 'otlp and browser evidence' },
    ai: { state: 'unavailable', reason: 'not configured' },
  },
  recorderInjection: 'injected',
}

beforeEach(() => {
  vi.clearAllMocks()
  mockOpenProject.mockResolvedValue({
    root: '/repo',
    files: 0,
    ucmNodes: 0,
    ucmEdges: 0,
  })
  mockGetIndexStatus.mockResolvedValue(status)
  mockGetSearchStatus.mockResolvedValue(searchStatus)
  mockGetSessionStatus.mockResolvedValue(null)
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
  mockReadSource.mockResolvedValue({ path: 'web/src/App.tsx', content: '' })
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
  }))
}

describe('App index integration', () => {
  it('polls index status, updates the project summary and renders the index trigger', async () => {
    const user = userEvent.setup()
    render(<App />)

    expect(screen.getByText('0.1')).toBeInTheDocument()
    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))

    await waitFor(() => {
      expect(mockOpenProject).toHaveBeenCalledWith('/repo')
    })
    await waitFor(() => {
      expect(mockGetIndexStatus).toHaveBeenCalled()
    })
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByText('2 files')).toBeInTheDocument()
    expect(screen.getByText('18 UCM nodes')).toBeInTheDocument()
    expect(mockGetIndexReport).not.toHaveBeenCalled()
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

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))

    await waitFor(
      () => {
        expect(mockGetIndexStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
      },
      { timeout: 2000 },
    )
    expect(
      await screen.findByRole('button', { name: 'Index ready' }),
    ).toBeInTheDocument()
    expect(await screen.findByText('2 files')).toBeInTheDocument()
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
        },
      ],
    })
    mockGetFileOutline.mockResolvedValue([structureNode])
    mockGetSymbolContext.mockResolvedValue(structureContext)
    mockReadSource.mockResolvedValue({
      path: 'web/src/App.tsx',
      content: 'export function App() {}\n',
    })
    const user = userEvent.setup()
    render(<App />)

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))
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
  })

  it('switches to the Code tab and clears the structure target when a Story step is selected', async () => {
    mockGetListActionsWithStory()
    const user = userEvent.setup()
    render(<App />)

    const step = await screen.findByRole('button', { name: /Click checkout/ })
    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))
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
  it('replaces the project summary and index status when another project opens', async () => {
    const user = userEvent.setup()
    render(<App />)

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))
    expect(await screen.findByText('2 files')).toBeInTheDocument()
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()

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
    await user.type(input, '/other')
    await user.click(screen.getByRole('button', { name: 'Open project' }))

    expect(await screen.findByTitle('/other')).toBeInTheDocument()
    expect(await screen.findByText('1 file')).toBeInTheDocument()
    expect(screen.getByText('3 UCM nodes')).toBeInTheDocument()
    expect(screen.queryByText('2 files')).toBeNull()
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
    }))
    const user = userEvent.setup()
    render(<App />)

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))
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

describe('embedded preview', () => {
  it('opens the preview iframe after a manual session starts', async () => {
    const user = userEvent.setup()
    mockStartManual.mockResolvedValue(previewSession)
    mockGetSessionStatus.mockResolvedValue(previewSession)
    render(<App />)

    await user.type(screen.getByLabelText('Project path'), '/repo')
    await user.click(screen.getByRole('button', { name: 'Open project' }))
    await waitFor(() => expect(mockOpenProject).toHaveBeenCalledTimes(1))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Start' })).toBeEnabled(),
    )
    await user.click(screen.getByRole('button', { name: 'Start' }))

    await waitFor(() => expect(mockStartManual).toHaveBeenCalledTimes(1))
    expect(
      await screen.findByTitle('Application preview'),
    ).toHaveAttribute('src', 'http://127.0.0.1:43123/')
    expect(screen.getByText('Recorder injected')).toBeInTheDocument()
    expect(mockOpenExternal).not.toHaveBeenCalled()
  })
})
