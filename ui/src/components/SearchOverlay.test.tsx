import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import axe from 'axe-core'
import { useState } from 'react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getIndexReport,
  getSearchStatus,
  prepareSearchModel,
  replaceApply,
  replaceCancel,
  replacePrepare,
  replaceUndo,
  searchProject,
  useSearchModelDirectory,
  workspaceConfirmReplace,
  workspaceDirtyProbeResponse,
} from '../api'
import type {
  ModelAssetStatus,
  ReplacePlan,
  SearchResponse,
  SearchResult,
  SearchStatus,
} from '../types'
import { SearchOverlay } from './SearchOverlay'

vi.mock('../api', () => ({
  getIndexReport: vi.fn(),
  getSearchStatus: vi.fn(),
  prepareSearchModel: vi.fn(),
  replaceApply: vi.fn(),
  replaceCancel: vi.fn(),
  replacePrepare: vi.fn(),
  replaceUndo: vi.fn(),
  searchProject: vi.fn(),
  useSearchModelDirectory: vi.fn(),
  workspaceConfirmReplace: vi.fn(),
  workspaceDirtyProbeResponse: vi.fn(),
}))

const mockGetSearchStatus = vi.mocked(getSearchStatus)
const mockPrepareSearchModel = vi.mocked(prepareSearchModel)
const mockSearchProject = vi.mocked(searchProject)
const mockUseSearchModelDirectory = vi.mocked(useSearchModelDirectory)
const mockGetIndexReport = vi.mocked(getIndexReport)
const mockReplacePrepare = vi.mocked(replacePrepare)
const mockReplaceApply = vi.mocked(replaceApply)
const mockReplaceCancel = vi.mocked(replaceCancel)
const mockReplaceUndo = vi.mocked(replaceUndo)
const mockConfirmReplace = vi.mocked(workspaceConfirmReplace)
const mockDirtyProbeResponse = vi.mocked(workspaceDirtyProbeResponse)

const model: ModelAssetStatus = {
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
}

function makeStatus(overrides: Partial<SearchStatus> = {}): SearchStatus {
  return {
    projectRoot: '/repo',
    indexed: true,
    indexing: false,
    revision: 100,
    chunks: 12,
    embeddedChunks: 12,
    model,
    modelLoaded: true,
    embedding: {
      running: false,
      pending: false,
      error: null,
      embedded: 12,
      total: 12,
    },
    message: 'search model loaded',
    ...overrides,
  }
}

const result: SearchResult = {
  chunkId: 'chunk-cart',
  path: 'web/src/cart.ts',
  language: 'typescript',
  kind: 'function',
  symbol: 'checkoutCart',
  qualifiedName: 'checkoutCart',
  origin: 'grammar',
  confidence: 'syntactic',
  fileHash: 'index-cart-hash',
  startLine: 7,
  endLine: 9,
  title: 'web/src/cart.ts · checkoutCart',
  snippet: 'export function checkoutCart() { return sendOrder(getCart()); }',
  score: 0.7,
  matchedBy: ['lexical', 'semantic'],
  lexicalScore: 2.1,
  semanticScore: 0.8,
  exact: false,
}

const response: SearchResponse = {
  query: 'checkoutCart',
  requestedMode: 'hybrid',
  effectiveMode: 'hybrid',
  results: [result],
  total: 1,
  tookMs: 4,
  semanticUsed: true,
  warnings: [],
}

const replacePlan: ReplacePlan = {
  id: 'replace-1',
  query: { query: 'checkoutCart', caseSensitive: true, wholeWord: false },
  replacement: 'buyCart',
  matches: [{ path: 'web/src/cart.ts', start: 0, end: 12 }],
  baseHashes: { 'web/src/cart.ts': 'base' },
  baseDocuments: { 'web/src/cart.ts': 'old' },
  afterHashes: { 'web/src/cart.ts': 'after' },
}

const missingStatus = makeStatus({
  model: { ...model, state: 'missing', bytesDownloaded: 0, directory: null },
  modelLoaded: false,
  embeddedChunks: 0,
  chunks: 12,
  embedding: {
    running: false,
    pending: false,
    error: null,
    embedded: 0,
    total: 12,
  },
})

const downloadingStatus = makeStatus({
  model: {
    ...model,
    state: 'downloading',
    bytesDownloaded: 1024,
    totalBytes: 346_390_603,
    directory: null,
  },
  modelLoaded: false,
  message: 'the search model is being prepared',
})

const failedStatus = makeStatus({
  model: {
    ...model,
    state: 'failed',
    error: 'download failed',
    directory: null,
  },
  modelLoaded: false,
  message: 'download failed',
})

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason?: unknown) => void
  const promise = new Promise<T>((res, rej) => {
    resolve = res
    reject = rej
  })
  return { promise, resolve, reject }
}

function renderOverlay(props: Partial<{
  projectOpen: boolean
  indexRevision: number | null
  open: boolean
}> = {}) {
  const onOpenChange = vi.fn()
  const onOpenSource = vi.fn()
  const view = render(
    <SearchOverlay
      open={props.open ?? true}
      onOpenChange={onOpenChange}
      projectOpen={props.projectOpen ?? true}
      indexRevision={props.indexRevision ?? 100}
      onOpenSource={onOpenSource}
    />,
  )
  return { ...view, onOpenChange, onOpenSource }
}

function ControlledOverlay({
  onOpenChange,
  onOpenSource,
}: {
  onOpenChange: (open: boolean) => void
  onOpenSource: (path: string, line: number, fileHash?: string | null) => void
}) {
  const [open, setOpen] = useState(true)
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Reopen search
      </button>
      <SearchOverlay
        open={open}
        onOpenChange={(next) => {
          onOpenChange(next)
          setOpen(next)
        }}
        projectOpen
        indexRevision={100}
        onOpenSource={onOpenSource}
      />
    </>
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGetSearchStatus.mockResolvedValue(makeStatus())
  mockSearchProject.mockResolvedValue(response)
  mockPrepareSearchModel.mockResolvedValue(makeStatus())
  mockUseSearchModelDirectory.mockResolvedValue(makeStatus())
  mockGetIndexReport.mockResolvedValue({
    root: '/repo',
    indexedAtMs: 100,
    includeExcluded: false,
    files: [
      {
        relativePath: 'web/src/cart.ts',
        language: 'typescript',
        state: 'parsed',
        reason: null,
        size: 10,
        fileHash: 'hash-cart',
        encoding: 'utf-8',
      },
    ],
    directories: [],
    errors: [],
    providers: [],
    ucmNodes: 1,
    ucmEdges: 0,
  })
  mockReplacePrepare.mockResolvedValue(replacePlan)
  mockReplaceApply.mockResolvedValue({
    applyId: 'replace-replace-1',
    kind: 'replace',
    paths: ['web/src/cart.ts'],
    probe: {
      requestId: 'probe-1',
      generation: 2,
      paths: ['web/src/cart.ts'],
    },
  })
  mockReplaceCancel.mockResolvedValue(undefined)
  mockReplaceUndo.mockResolvedValue({ 'web/src/cart.ts': 'old' })
  mockConfirmReplace.mockResolvedValue({
    documents: { 'web/src/cart.ts': 'new' },
    applied: 1,
    skipped: 0,
  })
  mockDirtyProbeResponse.mockResolvedValue(undefined)
})

describe('SearchOverlay', () => {
  it('autofocuses, switches mode and submits the selected mode on Enter', async () => {
    const user = userEvent.setup()
    renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    expect(input).toHaveAttribute('maxlength', '4096')
    await waitFor(() => expect(input).toHaveFocus())

    const literal = within(dialog).getByRole('button', { name: 'Literal' })
    await user.click(literal)
    expect(literal).toHaveAttribute('aria-pressed', 'true')

    await user.type(input, 'checkoutCart{Enter}')
    await waitFor(() => {
      expect(mockSearchProject).toHaveBeenCalledWith({
        query: 'checkoutCart',
        mode: 'literal',
      })
    })
    const option = await within(dialog).findByRole('option', {
      name: /web\/src\/cart\.ts:7/,
    })
    expect(option).toHaveTextContent('checkoutCart')
    expect(option).toHaveTextContent('typescript')
    expect(option).toHaveTextContent('grammar')
    expect(option).toHaveTextContent('syntactic')
    expect(option).toHaveTextContent('lexical')
    expect(option).toHaveTextContent('semantic')
  })

  it('opens results by click and by keyboard and closes the overlay', async () => {
    const user = userEvent.setup()
    const first = renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    await user.type(input, 'checkoutCart{Enter}')
    const option = await within(dialog).findByRole('option', {
      name: /web\/src\/cart\.ts:7/,
    })
    await user.click(option)
    expect(first.onOpenSource).toHaveBeenCalledWith('web/src/cart.ts', 7, 'index-cart-hash')
    expect(first.onOpenChange).toHaveBeenCalledWith(false)
    first.unmount()

    const second = renderOverlay()
    const nextDialog = await screen.findByRole('dialog', { name: 'Search project' })
    const nextInput = within(nextDialog).getByRole('searchbox', {
      name: 'Search query',
    })
    await user.type(nextInput, 'checkoutCart{Enter}')
    await within(nextDialog).findByRole('option', {
      name: /web\/src\/cart\.ts:7/,
    })
    await user.keyboard('{ArrowDown}{Enter}')
    expect(second.onOpenSource).toHaveBeenCalledWith('web/src/cart.ts', 7, 'index-cart-hash')
    expect(second.onOpenChange).toHaveBeenCalledWith(false)
    second.unmount()
  })

  it('shows empty, loading, zero and error states', async () => {
    const user = userEvent.setup()
    renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    expect(within(dialog).getByText('Search the project')).toBeInTheDocument()
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })

    const pending = deferred<SearchResponse>()
    mockSearchProject.mockReturnValueOnce(pending.promise)
    await user.type(input, 'cart{Enter}')
    expect(
      within(dialog).getByText('Searching the committed index…'),
    ).toBeInTheDocument()
    await act(async () => {
      pending.resolve({ ...response, query: 'cart', results: [], total: 0 })
    })
    expect(await within(dialog).findByText(/No code matched/)).toBeInTheDocument()

    mockSearchProject.mockRejectedValueOnce(new Error('search failed'))
    await user.clear(input)
    await user.type(input, 'broken{Enter}')
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'search failed',
    )
  })

  it('handles model missing, failed, ready and local directory actions without losing errors', async () => {
    const user = userEvent.setup()
    mockGetSearchStatus.mockReset()
    mockGetSearchStatus
      .mockResolvedValueOnce(missingStatus)
      .mockResolvedValue(failedStatus)
    mockPrepareSearchModel.mockRejectedValueOnce(new Error('download failed'))
    renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    expect(await within(dialog).findByText('Not downloaded')).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: 'Download model' }))
    expect(mockPrepareSearchModel).toHaveBeenCalled()
    await waitFor(() => {
      expect(mockGetSearchStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
    })
    expect(
      within(dialog)
        .getAllByRole('alert')
        .some((alert) => alert.textContent?.includes('download failed')),
    ).toBe(true)
    expect(within(dialog).getByText('Failed')).toBeInTheDocument()

    mockGetSearchStatus.mockResolvedValue(makeStatus())
    mockPrepareSearchModel.mockResolvedValue(makeStatus())
    await user.click(within(dialog).getByRole('button', { name: 'Retry download' }))
    expect(await within(dialog).findByText('Ready')).toBeInTheDocument()
    expect(within(dialog).getByText(/Apache-2\.0 ·/)).toBeInTheDocument()

    const directory = within(dialog).getByLabelText('Model directory')
    await user.type(directory, '/opt/embeddinggemma-2')
    await user.click(within(dialog).getByRole('button', { name: 'Use directory' }))
    expect(mockUseSearchModelDirectory).toHaveBeenCalledWith(
      '/opt/embeddinggemma-2',
    )
  })

  it('shows download progress, polls while busy and stops polling on unmount', async () => {
    mockGetSearchStatus.mockResolvedValue(downloadingStatus)
    const view = renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    expect(await within(dialog).findByText('Downloading')).toBeInTheDocument()
    expect(
      within(dialog).getByRole('progressbar', { name: 'Model download progress' }),
    ).toHaveAttribute('aria-valuenow', '1024')
    await waitFor(
      () => {
        expect(mockGetSearchStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
      },
      { timeout: 2000 },
    )
    const calls = mockGetSearchStatus.mock.calls.length
    view.unmount()
    await new Promise((resolve) => setTimeout(resolve, 650))
    expect(mockGetSearchStatus.mock.calls.length).toBe(calls)
  })

  it('keeps an in-flight status poll when a model action begins', async () => {
    const user = userEvent.setup()
    mockGetSearchStatus.mockReset()
    mockGetSearchStatus.mockResolvedValueOnce(downloadingStatus)
    const pendingStatus = deferred<SearchStatus>()
    mockGetSearchStatus.mockReturnValue(pendingStatus.promise)
    const pendingDirectory = deferred<SearchStatus>()
    mockUseSearchModelDirectory.mockReturnValue(pendingDirectory.promise)
    const view = renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    expect(await within(dialog).findByText('Downloading')).toBeInTheDocument()
    await waitFor(
      () => {
        expect(mockGetSearchStatus.mock.calls.length).toBeGreaterThanOrEqual(2)
      },
      { timeout: 2000 },
    )
    const calls = mockGetSearchStatus.mock.calls.length
    const directory = within(dialog).getByLabelText('Model directory')
    await user.type(directory, '/models/local')
    await user.click(within(dialog).getByRole('button', { name: 'Use directory' }))
    expect(mockGetSearchStatus.mock.calls.length).toBe(calls)
    view.unmount()
  })

  it('has no axe violations in the search overlay', async () => {
    renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    await within(dialog).findByText('EmbeddingGemma 2')
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(
      results.violations.map(
        (violation) => `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes.slice(0, 2).map((node) => node.html).join(' | ')}`,
      ),
    ).toEqual([])
  })

  it('suppresses an older search response when a newer search completes first', async () => {
    const user = userEvent.setup()
    const oldSearch = deferred<SearchResponse>()
    const newSearch = deferred<SearchResponse>()
    mockSearchProject
      .mockReturnValueOnce(oldSearch.promise)
      .mockReturnValueOnce(newSearch.promise)
    renderOverlay()
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    await user.type(input, 'old{Enter}')
    await user.clear(input)
    await user.type(input, 'new{Enter}')
    const oldResult = { ...result, chunkId: 'old', path: 'web/src/old.ts' }
    const newResult = { ...result, chunkId: 'new', path: 'web/src/new.ts' }
    await act(async () => {
      newSearch.resolve({ ...response, query: 'new', results: [newResult], total: 1 })
    })
    expect(
      await within(dialog).findByRole('option', { name: /web\/src\/new\.ts/ }),
    ).toBeInTheDocument()
    await act(async () => {
      oldSearch.resolve({ ...response, query: 'old', results: [oldResult], total: 1 })
    })
    expect(within(dialog).queryByRole('option', { name: /web\/src\/old\.ts/ })).toBeNull()
  })

  it('restores focus to the control that opened it', async () => {
    const user = userEvent.setup()
    render(
      <ControlledOverlay
        onOpenChange={() => undefined}
        onOpenSource={() => undefined}
      />,
    )
    const first = await screen.findByRole('dialog', { name: 'Search project' })
    await user.click(within(first).getByRole('button', { name: 'Close' }))
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Search project' })).not.toBeInTheDocument(),
    )
    const trigger = screen.getByRole('button', { name: 'Reopen search' })
    trigger.focus()
    await user.click(trigger)
    await screen.findByRole('dialog', { name: 'Search project' })
    await user.keyboard('{Escape}')
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'Search project' })).not.toBeInTheDocument(),
    )
    expect(trigger).toHaveFocus()
  })

  it('clears pending search state on close and invalidates results on index revisions', async () => {
    const user = userEvent.setup()
    const onOpenChange = vi.fn()
    const onOpenSource = vi.fn()
    render(
      <ControlledOverlay
        onOpenChange={onOpenChange}
        onOpenSource={onOpenSource}
      />,
    )
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    const pending = deferred<SearchResponse>()
    mockSearchProject.mockReturnValueOnce(pending.promise)
    await user.type(input, 'cart{Enter}')
    expect(
      within(dialog).getByText('Searching the committed index…'),
    ).toBeInTheDocument()
    await user.click(within(dialog).getByRole('button', { name: 'Close' }))
    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: 'Search project' }),
      ).not.toBeInTheDocument()
    })
    await user.click(screen.getByRole('button', { name: 'Reopen search' }))
    const reopened = await screen.findByRole('dialog', { name: 'Search project' })
    expect(
      within(reopened).queryByText('Searching the committed index…'),
    ).not.toBeInTheDocument()
    await act(async () => {
      pending.resolve(response)
    })
    expect(within(reopened).queryByRole('option')).not.toBeInTheDocument()

    const second = renderOverlay()
    const nextDialog = await screen.findByRole('dialog', { name: 'Search project' })
    const nextInput = within(nextDialog).getByRole('searchbox', {
      name: 'Search query',
    })
    await user.type(nextInput, 'cart{Enter}')
    await within(nextDialog).findByRole('option', { name: /web\/src\/cart\.ts:7/ })
    second.rerender(
      <SearchOverlay
        open
        onOpenChange={second.onOpenChange}
        projectOpen
        indexRevision={101}
        onOpenSource={second.onOpenSource}
      />,
    )
    expect(within(nextDialog).queryByRole('option')).not.toBeInTheDocument()
    second.unmount()
  })

  it('labels the effective mode truthfully and scrolls the keyboard selection into view', async () => {
    const user = userEvent.setup()
    const scroll = vi.fn()
    const original = HTMLElement.prototype.scrollIntoView
    HTMLElement.prototype.scrollIntoView = scroll
    try {
      mockSearchProject.mockResolvedValue({
        ...response,
        requestedMode: 'literal',
        effectiveMode: 'literal',
        semanticUsed: false,
      })
      renderOverlay()
      const dialog = await screen.findByRole('dialog', { name: 'Search project' })
      const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
      await user.type(input, 'checkoutCart{Enter}')
      expect(await within(dialog).findByText(/1 result · literal search/)).toBeInTheDocument()
      await user.keyboard('{ArrowDown}')
      expect(scroll).toHaveBeenCalled()
    } finally {
      HTMLElement.prototype.scrollIntoView = original
    }
  })

  it('disables search without a project and closes through Escape', async () => {
    const user = userEvent.setup()
    const first = renderOverlay({ projectOpen: false })
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    expect(within(dialog).getByRole('searchbox', { name: 'Search query' })).toBeDisabled()
    expect(within(dialog).getByRole('button', { name: 'Search' })).toBeDisabled()
    expect(within(dialog).getByText('Open a project before searching.')).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(first.onOpenChange).toHaveBeenCalledWith(false)
    first.unmount()

    const second = renderOverlay()
    await screen.findByRole('dialog', { name: 'Search project' })
    await user.click(screen.getByRole('button', { name: 'Close' }))
    expect(second.onOpenChange).toHaveBeenCalledWith(false)
  })

  it('previews, applies and undoes a literal replace through the dirty probe', async () => {
    const user = userEvent.setup()
    const onFilesChanged = vi.fn()
    render(
      <SearchOverlay
        open
        onOpenChange={vi.fn()}
        projectOpen
        indexRevision={100}
        onOpenSource={vi.fn()}
        dirtyPaths={['other.ts']}
        onFilesChanged={onFilesChanged}
      />,
    )
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    await user.click(within(dialog).getByRole('button', { name: 'Literal' }))
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    await user.type(input, 'checkoutCart{Enter}')
    await within(dialog).findByRole('option', { name: /web\/src\/cart\.ts:7/ })
    const replaceInput = within(dialog).getByRole('textbox', {
      name: 'Replace with',
    })
    await user.type(replaceInput, 'buyCart')
    await user.click(
      within(dialog).getByRole('checkbox', { name: 'Match case' }),
    )
    await user.click(
      within(dialog).getByRole('button', { name: 'Review replace…' }),
    )
    const review = await within(dialog).findByRole('region', {
      name: 'Review literal replace',
    })
    expect(mockReplacePrepare).toHaveBeenCalledWith({
      paths: ['web/src/cart.ts'],
      query: { query: 'checkoutCart', caseSensitive: true, wholeWord: false },
      replacement: 'buyCart',
    })
    expect(within(review).getByText('1 match in 1 file')).toBeInTheDocument()

    await user.click(within(review).getByRole('button', { name: 'Apply replace' }))
    await waitFor(() =>
      expect(mockConfirmReplace).toHaveBeenCalledWith(
        'replace-replace-1',
        2,
        [],
      ),
    )
    expect(mockDirtyProbeResponse).toHaveBeenCalledWith({
      requestId: 'probe-1',
      generation: 2,
      dirtyPaths: [],
    })
    expect(onFilesChanged).toHaveBeenCalledTimes(1)
    expect(await within(review).findByText(/Replaced 1 match/)).toBeInTheDocument()

    await user.click(within(review).getByRole('button', { name: 'Undo' }))
    await waitFor(() => expect(mockReplaceUndo).toHaveBeenCalledWith('replace-1'))
    expect(await within(review).findByText(/Restored 1 file/)).toBeInTheDocument()
  })

  it('does not open a result when Enter confirms an input method', async () => {
    mockSearchProject.mockResolvedValue(response)
    const user = userEvent.setup()
    const { onOpenSource } = renderOverlay()
    const input = await screen.findByRole('searchbox', { name: 'Search query' })
    await user.type(input, 'checkoutCart{Enter}')
    await screen.findByRole('option', { name: /web\/src\/cart\.ts:7/ })
    await user.keyboard('{ArrowDown}')
    fireEvent.keyDown(input, { key: 'Enter', isComposing: true })
    expect(onOpenSource).not.toHaveBeenCalled()
  })

  it('blocks a replace when a target file has unsaved editor changes', async () => {
    const user = userEvent.setup()
    render(
      <SearchOverlay
        open
        onOpenChange={vi.fn()}
        projectOpen
        indexRevision={100}
        onOpenSource={vi.fn()}
        dirtyPaths={['web/src/cart.ts']}
      />,
    )
    const dialog = await screen.findByRole('dialog', { name: 'Search project' })
    await user.click(within(dialog).getByRole('button', { name: 'Literal' }))
    const input = within(dialog).getByRole('searchbox', { name: 'Search query' })
    await user.type(input, 'checkoutCart{Enter}')
    await within(dialog).findByRole('option', { name: /web\/src\/cart\.ts:7/ })
    await user.click(
      within(dialog).getByRole('button', { name: 'Review replace…' }),
    )
    const review = await within(dialog).findByRole('region', {
      name: 'Review literal replace',
    })
    await user.click(within(review).getByRole('button', { name: 'Apply replace' }))
    await waitFor(() =>
      expect(mockReplaceCancel).toHaveBeenCalledWith('replace-replace-1'),
    )
    expect(mockConfirmReplace).not.toHaveBeenCalled()
    expect(await within(review).findByRole('alert')).toHaveTextContent(
      'Save or close unsaved changes before replacing: web/src/cart.ts',
    )
  })

})
