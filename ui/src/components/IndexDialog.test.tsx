import { render, screen, waitFor, within } from '@testing-library/react'
import axe from 'axe-core'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  cancelIndex,
  deleteIndex,
  getIndexReport,
  getLanguageServers,
  rebuildIndex,
  setIncludeExcluded,
  setLanguageServer,
} from '../api'
import type { IndexReport, IndexStatus } from '../types'
import { IndexDialog } from './IndexDialog'

vi.mock('../api', () => ({
  cancelIndex: vi.fn(),
  deleteIndex: vi.fn(),
  getIndexReport: vi.fn(),
  getLanguageServers: vi.fn(),
  rebuildIndex: vi.fn(),
  setIncludeExcluded: vi.fn(),
  setLanguageServer: vi.fn(),
  startEditorLsp: vi.fn(),
  setEditorLspTrust: vi.fn(),
  stopEditorLsp: vi.fn(),
  subscribeEditorLsp: vi.fn().mockResolvedValue(undefined),
}))

const mockReport = vi.mocked(getIndexReport)
const mockRebuild = vi.mocked(rebuildIndex)
const mockCancel = vi.mocked(cancelIndex)
const mockDelete = vi.mocked(deleteIndex)
const mockInclude = vi.mocked(setIncludeExcluded)
const mockGetLanguageServers = vi.mocked(getLanguageServers)
const mockSetLanguageServer = vi.mocked(setLanguageServer)

function makeStatus(overrides: Partial<IndexStatus> = {}): IndexStatus {
  return {
    root: '/repo',
    state: 'ready',
    stage: null,
    completed: 5,
    total: 5,
    files: 5,
    ucmNodes: 12,
    ucmEdges: 9,
    indexedAtMs: 1_700_000_000_000,
    startedAtMs: 1_699_999_999_000,
    finishedAtMs: 1_700_000_000_000,
    error: null,
    watcherError: null,
    includeExcluded: false,
    ...overrides,
  }
}

const report: IndexReport = {
  root: '/repo',
  indexedAtMs: 1_700_000_000_000,
  includeExcluded: false,
  ucmNodes: 12,
  ucmEdges: 9,
  directories: [],
  files: [
    {
      relativePath: 'web/src/App.tsx',
      language: 'tsx',
      state: 'parsed',
      reason: null,
      size: 42,
      fileHash: 'abc123',
      encoding: 'utf-8',
    },
    {
      relativePath: 'README.md',
      language: 'markdown',
      state: 'indexed_text',
      reason: { code: 'unsupported', detail: 'No grammar for this file' },
      size: 2048,
      fileHash: 'def456',
      encoding: 'utf-8',
    },
    {
      relativePath: 'image.png',
      language: null,
      state: 'catalogued',
      reason: { code: 'binary', detail: 'NUL byte in file' },
      size: 1024,
      fileHash: null,
      encoding: null,
    },
    {
      relativePath: 'node_modules/ignored.js',
      language: 'javascript',
      state: 'excluded',
      reason: { code: 'vcs_ignore', detail: 'node_modules' },
      size: 512,
      fileHash: null,
      encoding: null,
    },
    {
      relativePath: 'web/src/broken.ts',
      language: 'typescript',
      state: 'error',
      reason: { code: 'parse_error', detail: 'unexpected token' },
      size: 128,
      fileHash: 'ghi789',
      encoding: 'utf-8',
    },
  ],
  errors: [{ path: 'web/src/broken.ts', message: 'parse failed' }],
  providers: [
    {
      id: 'tree-sitter',
      version: '0.1.0',
      origin: 'grammar',
      languages: ['typescript', 'tsx'],
      capabilities: {
        structure: true,
        symbols: true,
        references: true,
        calls: true,
        types: true,
        docs: false,
      },
      nodes: 10,
      edges: 8,
    },
    {
      id: 'text',
      version: '0.1.0',
      origin: 'text',
      languages: ['markdown'],
      capabilities: {
        structure: false,
        symbols: false,
        references: false,
        calls: false,
        types: false,
        docs: true,
      },
      nodes: 2,
      edges: 1,
    },
  ],
}

function renderDialog(
  statusValue: IndexStatus | null = makeStatus(),
  props: { projectOpen?: boolean; queryError?: string | null } = {},
) {
  return render(
    <IndexDialog
      status={statusValue}
      projectOpen={props.projectOpen ?? true}
      queryError={props.queryError}
    />,
  )
}

async function openDialog() {
  const user = userEvent.setup()
  await user.click(screen.getByRole('button', { name: /^Index/ }))
  const dialog = await screen.findByRole('dialog', { name: 'Index report' })
  return { user, dialog }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockReport.mockResolvedValue(report)
  mockRebuild.mockResolvedValue(undefined)
  mockCancel.mockResolvedValue(undefined)
  mockDelete.mockResolvedValue(undefined)
  mockInclude.mockResolvedValue(undefined)
  mockGetLanguageServers.mockResolvedValue([])
  mockSetLanguageServer.mockResolvedValue([])
})

describe('IndexDialog', () => {
  it('labels the trigger from the index state and disables it without a project', () => {
    const { rerender } = renderDialog(makeStatus({ state: 'idle' }))
    expect(screen.getByRole('button', { name: 'Index' })).toBeEnabled()
    expect(mockReport).not.toHaveBeenCalled()

    rerender(
      <IndexDialog
        status={makeStatus({ state: 'running', completed: 2, total: 5 })}
        projectOpen
      />,
    )
    expect(screen.getByRole('button', { name: 'Indexing 2/5' })).toBeInTheDocument()

    rerender(<IndexDialog status={makeStatus({ state: 'ready' })} projectOpen />)
    expect(screen.getByRole('button', { name: 'Index ready' })).toBeInTheDocument()

    rerender(<IndexDialog status={makeStatus({ state: 'cancelled' })} projectOpen />)
    expect(screen.getByRole('button', { name: 'Index cancelled' })).toBeInTheDocument()

    rerender(<IndexDialog status={makeStatus({ state: 'error' })} projectOpen />)
    expect(screen.getByRole('button', { name: 'Index error' })).toBeInTheDocument()

    rerender(<IndexDialog status={null} projectOpen={false} />)
    expect(screen.getByRole('button', { name: 'Index' })).toBeDisabled()
  })

  it('shows file, UCM node and UCM edge totals in the report summary', async () => {
    renderDialog()
    const { dialog } = await openDialog()
    const summary = await within(dialog).findByRole('region', {
      name: 'Report summary',
    })
    expect(within(summary).getByRole('listitem', { name: 'Files: 5' })).toBeInTheDocument()
    expect(within(summary).getByRole('listitem', { name: 'UCM nodes: 12' })).toBeInTheDocument()
    expect(within(summary).getByRole('listitem', { name: 'UCM edges: 9' })).toBeInTheDocument()
  })

  it('has no axe violations in the index report dialog', async () => {
    renderDialog()
    const { dialog } = await openDialog()
    await within(dialog).findByRole('region', { name: 'File counts' })
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(
      results.violations.map(
        (violation) => `${violation.id}: ${violation.help} (${violation.nodes.length} node(s))`,
      ),
    ).toEqual([])
  })

  it('loads the report and shows counts, providers, diagnostics and files', async () => {
    renderDialog()
    const { dialog } = await openDialog()

    await waitFor(() => {
      expect(mockReport).toHaveBeenCalledTimes(1)
    })
    expect(
      await within(dialog).findByRole('region', { name: 'Language servers' }),
    ).toBeInTheDocument()
    const fileCounts = await within(dialog).findByRole('region', {
      name: 'File counts',
    })
    for (const [label, count] of [
      ['Parsed', 1],
      ['Indexed text', 1],
      ['Catalogued', 1],
      ['Excluded', 1],
      ['Error', 1],
    ] as const) {
      expect(within(fileCounts).getByLabelText(`${label}: ${count}`)).toBeInTheDocument()
    }
    const reasons = within(dialog).getByRole('region', { name: 'File reasons' })
    expect(within(reasons).getByLabelText('Parse error: 1')).toBeInTheDocument()
    expect(within(reasons).getByLabelText('VCS ignored: 1')).toBeInTheDocument()

    const provider = within(dialog).getByRole('region', {
      name: 'Provider tree-sitter',
    })
    expect(within(provider).getByText('0.1.0')).toBeInTheDocument()
    expect(within(provider).getByText('Grammar')).toBeInTheDocument()
    expect(within(provider).getByText('typescript, tsx')).toBeInTheDocument()
    expect(within(provider).getByLabelText('Symbols: available')).toBeInTheDocument()
    expect(within(provider).getByLabelText('Docs: unavailable')).toBeInTheDocument()
    expect(within(provider).getByText('10 nodes')).toBeInTheDocument()
    expect(within(provider).getByText('8 edges')).toBeInTheDocument()

    const diagnostics = within(dialog).getByRole('region', {
      name: 'Scan diagnostics',
    })
    expect(within(diagnostics).getByText('web/src/broken.ts')).toBeInTheDocument()
    expect(within(diagnostics).getByText('parse failed')).toBeInTheDocument()

    const table = within(dialog).getByRole('table', { name: 'Indexed files' })
    expect(within(table).getByText('web/src/App.tsx')).toBeInTheDocument()
    expect(within(table).getByText('Parsed')).toBeInTheDocument()
    expect(within(table).getByText('42 B')).toBeInTheDocument()
    expect(within(table).getByText('abc123')).toBeInTheDocument()
    expect(within(table).getByText('No grammar for this file')).toBeInTheDocument()
    expect(within(table).getByText('unexpected token')).toBeInTheDocument()
    expect(within(dialog).queryByRole('button', { name: 'Cancel index' })).toBeNull()
  })

  it('runs rebuild, include toggling and the two-step delete action', async () => {
    renderDialog()
    const { user, dialog } = await openDialog()
    await within(dialog).findByRole('region', { name: 'File counts' })

    await user.click(within(dialog).getByRole('button', { name: 'Rebuild index' }))
    expect(mockRebuild).toHaveBeenCalledTimes(1)

    const include = within(dialog).getByRole('checkbox', {
      name: 'Include ignored files',
    })
    expect(include).not.toBeChecked()
    await user.click(include)
    expect(mockInclude).toHaveBeenCalledWith(true)
    expect(include).toBeChecked()

    const deleteButton = within(dialog).getByRole('button', { name: 'Delete index' })
    await user.click(deleteButton)
    expect(mockDelete).not.toHaveBeenCalled()
    await user.click(within(dialog).getByRole('button', { name: 'Confirm delete' }))
    expect(mockDelete).toHaveBeenCalledTimes(1)
  })

  it('reflects the status include-excluded setting', async () => {
    renderDialog(makeStatus({ includeExcluded: true }))
    const { dialog } = await openDialog()
    await within(dialog).findByRole('region', { name: 'File counts' })
    expect(
      within(dialog).getByRole('checkbox', { name: 'Include ignored files' }),
    ).toBeChecked()
  })

  it('reverts the include checkbox when the setting update fails', async () => {
    renderDialog()
    const { user, dialog } = await openDialog()
    await within(dialog).findByRole('region', { name: 'File counts' })
    mockInclude.mockRejectedValueOnce('include update denied')
    const include = within(dialog).getByRole('checkbox', {
      name: 'Include ignored files',
    })
    await user.click(include)
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'include update denied',
    )
    expect(include).not.toBeChecked()
  })

  it('shows cancel only while the index is running', async () => {
    renderDialog(makeStatus({ state: 'running', completed: 2, total: 5 }))
    const { user, dialog } = await openDialog()

    await user.click(within(dialog).getByRole('button', { name: 'Cancel index' }))
    expect(mockCancel).toHaveBeenCalledTimes(1)
  })

  it('refetches the report when the committed index changes', async () => {
    const nextReport: IndexReport = {
      ...report,
      indexedAtMs: 1_700_000_010_000,
      errors: [],
      providers: [],
      files: [report.files[0]!],
    }
    mockReport.mockResolvedValueOnce(report).mockResolvedValueOnce(nextReport)
    const { rerender } = renderDialog()
    const { dialog } = await openDialog()
    await within(dialog).findByRole('region', { name: 'File counts' })
    expect(mockReport).toHaveBeenCalledTimes(1)

    rerender(
      <IndexDialog
        status={makeStatus({ indexedAtMs: 1_700_000_010_000 })}
        projectOpen
      />,
    )
    await waitFor(() => {
      expect(mockReport).toHaveBeenCalledTimes(2)
    })
    await waitFor(() => {
      const table = within(dialog).getByRole('table', { name: 'Indexed files' })
      expect(within(table).queryByText('README.md')).toBeNull()
    })
  })

  it('surfaces action and report errors and can retry the report', async () => {
    mockReport.mockRejectedValueOnce('report offline')
    renderDialog()
    const { user, dialog } = await openDialog()
    const alert = await within(dialog).findByRole('alert')
    expect(alert).toHaveTextContent('Could not load the index report: report offline')

    mockReport.mockResolvedValueOnce(report)
    await user.click(within(dialog).getByRole('button', { name: 'Retry report' }))
    await within(dialog).findByRole('region', { name: 'File counts' })
    expect(mockReport).toHaveBeenCalledTimes(2)

    mockRebuild.mockRejectedValueOnce('rebuild denied')
    await user.click(within(dialog).getByRole('button', { name: 'Rebuild index' }))
    expect(await within(dialog).findByRole('alert')).toHaveTextContent('rebuild denied')
  })

  it('shows an empty report and a polling warning', async () => {
    mockReport.mockResolvedValue({
      root: '/repo',
      indexedAtMs: null,
      includeExcluded: false,
      ucmNodes: 0,
      ucmEdges: 0,
      directories: [],
      files: [],
      errors: [],
      providers: [],
    })
    renderDialog(makeStatus({ state: 'idle' }), { queryError: 'status offline' })
    const { dialog } = await openDialog()
    expect(await within(dialog).findByText('No committed index yet.')).toBeInTheDocument()
    expect(within(dialog).getByRole('alert')).toHaveTextContent('status offline')
  })

  it('shows loading while the report request is pending', async () => {
    let resolveReport: (value: IndexReport) => void = () => {}
    mockReport.mockReturnValue(
      new Promise<IndexReport>((resolve) => {
        resolveReport = resolve
      }),
    )
    renderDialog()
    const { dialog } = await openDialog()
    expect(within(dialog).getByText('Loading index report…')).toBeInTheDocument()
    resolveReport(report)
    await within(dialog).findByRole('region', { name: 'File counts' })
  })

  it('restores trigger focus when closed with Escape and the close button', async () => {
    renderDialog()
    const user = userEvent.setup()
    const trigger = screen.getByRole('button', { name: 'Index ready' })
    await user.click(trigger)
    expect(await screen.findByRole('dialog', { name: 'Index report' })).toBeInTheDocument()
    await user.keyboard('{Escape}')
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Index report' })).toBeNull()
    })
    expect(trigger).toHaveFocus()

    await user.click(trigger)
    expect(await screen.findByRole('dialog', { name: 'Index report' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Close' }))
    await waitFor(() => {
      expect(screen.queryByRole('dialog', { name: 'Index report' })).toBeNull()
    })
    expect(trigger).toHaveFocus()
  })
})
