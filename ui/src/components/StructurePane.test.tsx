import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getFileOutline, getStructureOverview, getSymbolContext } from '../api'
import type {
  StructureOverview,
  SymbolContext,
  UcmEdge,
  UcmNode,
} from '../types'
import { StructurePane, type StructurePaneProps } from './StructurePane'

vi.mock('../api', () => ({
  getFileOutline: vi.fn(),
  getStructureOverview: vi.fn(),
  getSymbolContext: vi.fn(),
}))

const mockGetOverview = vi.mocked(getStructureOverview)
const mockGetOutline = vi.mocked(getFileOutline)
const mockGetContext = vi.mocked(getSymbolContext)

function makeNode(
  fields: Partial<UcmNode> & Pick<UcmNode, 'id' | 'name' | 'file' | 'startLine'>,
): UcmNode {
  return {
    kind: 'function',
    qualifiedName: null,
    startColumn: 1,
    endLine: fields.startLine,
    endColumn: 1,
    language: 'typescript',
    origin: 'grammar',
    confidence: 'syntactic',
    attributes: {},
    ...fields,
  }
}

function makeEdge(
  from: UcmNode,
  to: UcmNode,
  kind: UcmEdge['kind'],
  overrides: Partial<UcmEdge> = {},
): UcmEdge {
  return {
    from: from.id,
    to: to.id,
    kind,
    origin: 'grammar',
    confidence: 'syntactic',
    attributes: {},
    ...overrides,
  }
}

const app = makeNode({
  id: 'fn:app',
  name: 'App',
  file: 'web/src/App.tsx',
  startLine: 1,
  attributes: { 'file.hash': 'hash-app' },
})
const helper = makeNode({
  id: 'fn:helper',
  name: 'helper',
  file: 'web/src/App.tsx',
  startLine: 5,
  origin: 'lsp',
  confidence: 'resolved',
  attributes: { 'file.hash': 'hash-app' },
})
const run = makeNode({
  id: 'fn:run',
  name: 'run',
  file: 'web/src/use.ts',
  startLine: 1,
})
const client = makeNode({
  id: 'type:client',
  name: 'Client',
  kind: 'type',
  file: 'web/src/types.ts',
  startLine: 3,
})
const externalRef = makeNode({
  id: 'fn:external-ref',
  name: 'documentedRef',
  file: 'web/src/docs.ts',
  startLine: 7,
  origin: 'text',
  confidence: 'heuristic',
})
const legacy = makeNode({
  id: 'fn:app-legacy',
  name: 'App',
  file: 'web/src/legacy.tsx',
  startLine: 2,
  confidence: 'resolved',
})
const moduleNode = makeNode({
  id: 'module:use',
  name: './use',
  kind: 'module',
  file: 'web/src/App.tsx',
  startLine: 1,
})
const importer = makeNode({
  id: 'fn:importer',
  name: 'importer',
  file: 'web/src/importer.ts',
  startLine: 1,
})

const appOutline: UcmNode[] = [app, helper]
const useOutline: UcmNode[] = [run]

const appContext: SymbolContext = {
  node: app,
  definitions: [legacy, app],
  references: [{ node: externalRef, edge: null }],
  callers: [{ node: run, edge: makeEdge(run, app, 'calls') }],
  callees: [
    {
      node: helper,
      edge: makeEdge(app, helper, 'calls', { confidence: 'heuristic' }),
    },
  ],
  imports: [{ node: moduleNode, edge: makeEdge(app, moduleNode, 'imports') }],
  types: [
    {
      node: client,
      edge: makeEdge(app, client, 'references', {
        origin: 'lsp',
        confidence: 'resolved',
      }),
    },
  ],
  dependencies: [
    { node: moduleNode, edge: makeEdge(app, moduleNode, 'imports') },
  ],
  dependents: [
    { node: importer, edge: makeEdge(importer, app, 'imports') },
  ],
  impact: [run, importer],
}

const runContext: SymbolContext = {
  node: run,
  definitions: [run],
  references: [],
  callers: [],
  callees: [{ node: app, edge: makeEdge(run, app, 'calls') }],
  imports: [],
  types: [],
  dependencies: [],
  dependents: [],
  impact: [],
}

const overview: StructureOverview = {
  root: '/repo',
  totalSymbols: 3,
  architecture: [{ key: 'web', language: 'tsx', files: 2, nodes: 4 }],
  files: [
    {
      path: 'web/src/App.tsx',
      language: 'tsx',
      state: 'parsed',
      symbols: 2,
      fileHash: 'hash-app',
    },
    {
      path: 'web/src/use.ts',
      language: 'typescript',
      state: 'parsed',
      symbols: 1,
      fileHash: 'hash-use',
    },
  ],
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGetOverview.mockResolvedValue(overview)
  mockGetOutline.mockImplementation((path) =>
    Promise.resolve(path === 'web/src/use.ts' ? useOutline : appOutline),
  )
  mockGetContext.mockImplementation((nodeId) => {
    if (nodeId === 'fn:run') return Promise.resolve(runContext)
    if (nodeId === 'fn:app') return Promise.resolve(appContext)
    return Promise.reject(
      new Error(`UCM node is not present in the active index: ${nodeId}`),
    )
  })
})

function renderStructure(props: Partial<StructurePaneProps> = {}) {
  const onOpenCode = props.onOpenCode ?? vi.fn()
  const view = render(
    <StructurePane
      projectRoot="/repo"
      indexRevision={100}
      onOpenCode={onOpenCode}
      {...props}
    />,
  )
  return { ...view, onOpenCode }
}

async function openAppFile(user: ReturnType<typeof userEvent.setup>) {
  const file = await screen.findByRole('button', {
    name: /web\/src\/App\.tsx/,
  })
  await user.click(file)
  const outline = await screen.findByRole('region', { name: 'Outline' })
  return { file, outline }
}

async function openAppSymbol(user: ReturnType<typeof userEvent.setup>) {
  const { file, outline } = await openAppFile(user)
  const symbol = within(outline).getByRole('button', { name: /function App/ })
  await user.click(symbol)
  const context = await screen.findByRole('region', { name: 'Symbol context' })
  return { file, outline, symbol, context }
}

describe('StructurePane', () => {
  it('shows a no-project state without calling the API', () => {
    renderStructure({ projectRoot: null, indexRevision: null })
    expect(screen.getByText('No project open')).toBeInTheDocument()
    expect(mockGetOverview).not.toHaveBeenCalled()
  })

  it('shows loading while the overview is pending and an empty state without files', async () => {
    let resolveOverview: (value: StructureOverview) => void = () => {}
    mockGetOverview.mockReturnValueOnce(
      new Promise<StructureOverview>((resolve) => {
        resolveOverview = resolve
      }),
    )
    const { unmount } = renderStructure()
    expect(screen.getByText('Loading structure…')).toBeInTheDocument()
    resolveOverview({
      root: '/repo',
      totalSymbols: 0,
      architecture: [],
      files: [],
    })
    expect(await screen.findByText('No indexed files.')).toBeInTheDocument()
    unmount()

    mockGetOverview.mockResolvedValueOnce({
      root: '/repo',
      totalSymbols: 0,
      architecture: [],
      files: [],
    })
    renderStructure({ indexRevision: null })
    expect(await screen.findByText('No committed index yet.')).toBeInTheDocument()
  })

  it('shows architecture, files and opens a file-level source target', async () => {
    const user = userEvent.setup()
    const { onOpenCode } = renderStructure()
    const architecture = await screen.findByRole('region', {
      name: 'Architecture',
    })
    expect(within(architecture).getByText('web')).toBeInTheDocument()
    expect(within(architecture).getByText('tsx')).toBeInTheDocument()
    expect(within(architecture).getByText('2 files')).toBeInTheDocument()
    expect(within(architecture).getByText('4 nodes')).toBeInTheDocument()

    const { file, outline } = await openAppFile(user)
    expect(file).toHaveAttribute('aria-pressed', 'true')
    expect(within(file).getByText('Parsed')).toBeInTheDocument()
    expect(within(file).getByText('2 symbols')).toBeInTheDocument()
    expect(within(outline).getByRole('button', { name: /function App/ })).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Open source' }))
    expect(onOpenCode).toHaveBeenCalledWith('web/src/App.tsx', null, 'hash-app')
  })

  it('renders symbol context groups with explicit provenance and no fabricated edges', async () => {
    const user = userEvent.setup()
    const { onOpenCode } = renderStructure()
    const { context } = await openAppSymbol(user)

    expect(mockGetContext).toHaveBeenCalledWith('fn:app')
    expect(
      within(context).getAllByLabelText('Provider: grammar').length,
    ).toBeGreaterThan(0)
    expect(
      within(context).getAllByLabelText('Confidence: syntax').length,
    ).toBeGreaterThan(0)
    for (const title of [
      'Definitions',
      'References',
      'Callers',
      'Callees',
      'Imports',
      'Type references',
      'Dependencies',
      'Dependents',
      'Impact',
    ]) {
      expect(within(context).getByRole('heading', { name: title })).toBeInTheDocument()
    }

    const callers = within(context).getByRole('region', { name: 'Callers' })
    expect(within(callers).getByText('run')).toBeInTheDocument()
    expect(within(callers).getByLabelText('Edge: calls')).toBeInTheDocument()
    expect(
      within(callers).getByRole('button', {
        name: /Select function run, web\/src\/use\.ts line 1, provider grammar, confidence syntax, calls edge, provider grammar, confidence syntax/,
      }),
    ).toBeInTheDocument()
    const callees = within(context).getByRole('region', { name: 'Callees' })
    expect(within(callees).getByLabelText('Provider: lsp')).toBeInTheDocument()
    expect(within(callees).getByLabelText('Confidence: resolved')).toBeInTheDocument()
    const references = within(context).getByRole('region', { name: 'References' })
    const external = within(references).getByRole('button', {
      name: /documentedRef/,
    })
    expect(within(external).queryByLabelText(/^Edge:/)).toBeNull()
    expect(within(external).getByLabelText('Provider: text')).toBeInTheDocument()
    expect(within(external).getByLabelText('Confidence: heuristic')).toBeInTheDocument()

    await user.click(within(context).getByRole('button', { name: 'Open source' }))
    expect(onOpenCode).toHaveBeenCalledWith('web/src/App.tsx', 1, 'hash-app')
  })

  it('navigates to a related node in another file', async () => {
    const user = userEvent.setup()
    renderStructure()
    const { context } = await openAppSymbol(user)
    const callers = within(context).getByRole('region', { name: 'Callers' })
    await user.click(within(callers).getByRole('button', { name: /run/ }))

    await waitFor(() => {
      expect(mockGetContext).toHaveBeenCalledWith('fn:run')
    })
    await waitFor(() => {
      expect(mockGetOutline).toHaveBeenCalledWith('web/src/use.ts')
    })
    const files = await screen.findByRole('region', { name: 'Files' })
    expect(
      await within(files).findByRole('button', { name: /web\/src\/use\.ts/ }),
    ).toHaveAttribute('aria-pressed', 'true')
    const nextContext = await screen.findByRole('region', {
      name: 'Symbol context',
    })
    const nextHeading = within(nextContext).getByRole('heading', { name: 'run' })
    expect(nextHeading).toBeInTheDocument()
    await waitFor(() => {
      expect(nextHeading).toHaveFocus()
    })
  })

  it('refreshes on a new index revision and resets a selection removed from the file list', async () => {
    const user = userEvent.setup()
    const onOpenCode = vi.fn()
    mockGetOverview
      .mockResolvedValueOnce(overview)
      .mockResolvedValueOnce(overview)
      .mockResolvedValueOnce({
        ...overview,
        totalSymbols: 1,
        files: [overview.files[1]!],
      })
    const { rerender } = renderStructure({ onOpenCode })
    await openAppFile(user)
    expect(mockGetOverview).toHaveBeenCalledTimes(1)
    expect(mockGetOutline).toHaveBeenCalledTimes(1)

    rerender(
      <StructurePane
        projectRoot="/repo"
        indexRevision={101}
        onOpenCode={onOpenCode}
      />,
    )
    await waitFor(() => {
      expect(mockGetOverview).toHaveBeenCalledTimes(2)
    })
    await waitFor(() => {
      expect(mockGetOutline).toHaveBeenCalledTimes(2)
    })
    expect(
      screen.getByRole('button', { name: /web\/src\/App\.tsx/ }),
    ).toHaveAttribute('aria-pressed', 'true')

    rerender(
      <StructurePane
        projectRoot="/repo"
        indexRevision={102}
        onOpenCode={onOpenCode}
      />,
    )
    await waitFor(() => {
      expect(mockGetOverview).toHaveBeenCalledTimes(3)
    })
    await waitFor(() => {
      expect(
        screen.queryByRole('button', { name: /web\/src\/App\.tsx/ }),
      ).toBeNull()
    })
    expect(mockGetOutline).toHaveBeenCalledTimes(2)
  })

  it('shows overview, outline and unknown-node errors with retries', async () => {
    const user = userEvent.setup()
    mockGetOverview.mockRejectedValueOnce('overview offline')
    renderStructure()
    expect(await screen.findByText('Could not load structure')).toBeInTheDocument()
    expect(screen.getByText('overview offline')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry structure' }))
    expect(
      await screen.findByRole('button', { name: /web\/src\/App\.tsx/ }),
    ).toBeInTheDocument()

    mockGetOutline.mockRejectedValueOnce('outline offline')
    await user.click(screen.getByRole('button', { name: /web\/src\/App\.tsx/ }))
    expect(await screen.findByText('Could not load outline')).toBeInTheDocument()
    expect(screen.getByText('outline offline')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry outline' }))
    const outline = await screen.findByRole('region', { name: 'Outline' })
    expect(within(outline).getByRole('button', { name: /function App/ })).toBeInTheDocument()

    mockGetContext.mockRejectedValueOnce(
      new Error('UCM node is not present in the active index: fn:app'),
    )
    await user.click(within(outline).getByRole('button', { name: /function App/ }))
    expect(await screen.findByText('Unknown symbol')).toBeInTheDocument()
    expect(
      screen.getByText('This symbol is no longer in the active index.'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Clear selection' }))
    expect(await screen.findByText('Select a symbol')).toBeInTheDocument()
  })

  it('shows a generic context error and retries', async () => {
    const user = userEvent.setup()
    mockGetContext.mockRejectedValueOnce('context offline')
    renderStructure()
    const file = await screen.findByRole('button', {
      name: /web\/src\/App\.tsx/,
    })
    await user.click(file)
    const outline = await screen.findByRole('region', { name: 'Outline' })
    await user.click(
      await within(outline).findByRole('button', { name: /function App/ }),
    )
    expect(await screen.findByText('Could not load symbol context')).toBeInTheDocument()
    expect(screen.getByText('context offline')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry context' }))
    expect(
      await screen.findByRole('region', { name: 'Symbol context' }),
    ).toBeInTheDocument()
  })

  it('reloads symbol context when the active symbol is selected again', async () => {
    const user = userEvent.setup()
    renderStructure()
    const { context, outline } = await openAppSymbol(user)
    const definitions = within(context).getByRole('region', { name: 'Definitions' })
    await user.click(
      within(definitions).getByRole('button', {
        name: /Select function App, web\/src\/App\.tsx line 1/,
      }),
    )
    await waitFor(() => {
      expect(mockGetContext).toHaveBeenCalledTimes(2)
    })
    await screen.findByRole('region', { name: 'Symbol context' })

    await user.click(
      within(outline).getByRole('button', { name: /function App/ }),
    )
    await waitFor(() => {
      expect(mockGetContext).toHaveBeenCalledTimes(3)
    })
    expect(
      await screen.findByRole('region', { name: 'Symbol context' }),
    ).toBeInTheDocument()
  })

  it('shows an empty outline state for a file without symbols', async () => {
    const user = userEvent.setup()
    mockGetOutline.mockResolvedValueOnce([])
    renderStructure()
    await user.click(
      await screen.findByRole('button', { name: /web\/src\/App\.tsx/ }),
    )
    expect(await screen.findByText('No symbols in this file.')).toBeInTheDocument()
  })
  it('focuses an observed UCM node supplied by the selected story step', async () => {
    renderStructure({
      focusNode: { nodeId: 'fn:app', file: 'web/src/App.tsx' },
    })
    const context = await screen.findByRole('region', {
      name: 'Symbol context',
    })
    expect(
      await within(context).findByRole('heading', { name: 'App' }),
    ).toBeInTheDocument()
    const files = screen.getByRole('region', { name: 'Files' })
    expect(
      within(files).getByRole('button', { name: /web\/src\/App\.tsx/ }),
    ).toHaveAttribute('aria-pressed', 'true')
  })

})
