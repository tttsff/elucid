import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getIndexReport } from '../api'
import { indexReportFixture } from '../test/fixtures'
import { QuickOpen } from './QuickOpen'

vi.mock('../api', () => ({
  getIndexReport: vi.fn(),
}))

const mockedGetIndexReport = vi.mocked(getIndexReport)

beforeEach(() => {
  vi.clearAllMocks()
  mockedGetIndexReport.mockResolvedValue(indexReportFixture())
})

function renderQuickOpen(onOpenFile = vi.fn(), onClose = vi.fn()) {
  const view = render(
    <QuickOpen
      projectOpen
      indexRevision={1}
      onOpenFile={onOpenFile}
      onClose={onClose}
    />,
  )
  return { ...view, onOpenFile, onClose }
}

describe('QuickOpen', () => {
  it('filters editable files and opens the active match', async () => {
    const user = userEvent.setup()
    const { onOpenFile, onClose } = renderQuickOpen()
    expect(
      screen.getByRole('dialog', { name: 'Quick open files' }),
    ).toBeInTheDocument()
    await screen.findByText('README.md')
    expect(screen.queryByText('index.js')).not.toBeInTheDocument()

    const input = screen.getByLabelText('File search')
    await user.type(input, 'app')
    expect(screen.getByText('app.ts')).toBeInTheDocument()
    expect(screen.queryByText('README.md')).not.toBeInTheDocument()
    await user.keyboard('{Enter}')

    expect(onOpenFile).toHaveBeenCalledWith('src/app.ts', 'typescript')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('moves through matches with arrow keys and closes on Escape', async () => {
    const user = userEvent.setup()
    const { onOpenFile, onClose } = renderQuickOpen()
    await screen.findByText('README.md')
    const input = screen.getByLabelText('File search')
    await user.type(input, 'src')
    await screen.findByText('app.ts')
    await user.keyboard('{ArrowDown}{Enter}')

    expect(onOpenFile).toHaveBeenCalledWith('src/lib/util.ts', 'typescript')
    expect(onClose).toHaveBeenCalledTimes(1)
  })

  it('does not open a file when Enter confirms an input method', async () => {
    const { onOpenFile } = renderQuickOpen()
    await screen.findByText('README.md')
    const input = screen.getByLabelText('File search')
    fireEvent.keyDown(input, { key: 'Enter', isComposing: true })
    expect(onOpenFile).not.toHaveBeenCalled()
  })

  it('reports an empty query and handles no matches', async () => {
    const user = userEvent.setup()
    renderQuickOpen()
    await screen.findByText('README.md')
    await user.type(screen.getByLabelText('File search'), 'does-not-exist')
    expect(await screen.findByText(/No files match/)).toBeInTheDocument()
  })

  it('shows an error when the project index cannot be loaded', async () => {
    mockedGetIndexReport.mockRejectedValue(new Error('index unavailable'))
    renderQuickOpen()
    expect(await screen.findByRole('alert')).toHaveTextContent('index unavailable')
  })

  it('does not read the index when no project is open', () => {
    render(
      <QuickOpen
        projectOpen={false}
        indexRevision={null}
        onOpenFile={vi.fn()}
        onClose={vi.fn()}
      />,
    )
    expect(screen.getByText('Open a project to use Quick Open.')).toBeInTheDocument()
    expect(mockedGetIndexReport).not.toHaveBeenCalled()
  })
})
