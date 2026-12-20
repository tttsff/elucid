import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getIndexReport, readFile, writeFile } from '../api'
import { indexReportFixture } from '../test/fixtures'
import { EditorPane } from './EditorPane'

vi.mock('../api', () => ({
  getIndexReport: vi.fn(),
  readFile: vi.fn(),
  writeFile: vi.fn(),
}))

vi.mock('./InteractiveTerminal', () => ({
  InteractiveTerminal: ({ onClose }: { onClose: () => void }) => (
    <div>
      <span>Mock terminal session</span>
      <button type="button" onClick={onClose}>
        Mock close terminal
      </button>
    </div>
  ),
}))

vi.mock('./CodeEditor', () => ({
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

const mockGetIndexReport = vi.mocked(getIndexReport)
const mockReadFile = vi.mocked(readFile)
const mockWriteFile = vi.mocked(writeFile)

const files = {
  'src/app.ts': 'export const value = 1\n',
  'src/lib/util.ts': 'export const util = true\n',
  'README.md': 'readme\n',
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGetIndexReport.mockResolvedValue(indexReportFixture())
  mockReadFile.mockImplementation(async (path) => ({
    path,
    content: files[path as keyof typeof files] ?? '',
    fileHash: `hash-${path}`,
  }))
  mockWriteFile.mockImplementation(async (request) => ({
    path: request.path,
    fileHash: `hash-saved-${request.path}`,
  }))
})

function renderEditor(active = true) {
  return render(
    <EditorPane
      projectRoot="/repo"
      indexRevision={1}
      theme="dark"
      active={active}
    />,
  )
}

async function openFile(name = 'src/app.ts') {
  const user = userEvent.setup()
  if (name.startsWith('src/')) {
    await user.click(await screen.findByRole('button', { name: 'src' }))
  }
  await user.click(await screen.findByRole('button', { name }))
  return user
}

describe('EditorPane', () => {
  it('opens and closes the interactive terminal drawer from the explorer', async () => {
    const user = userEvent.setup()
    renderEditor()
    const terminalButton = await screen.findByRole('button', { name: 'Terminal' })
    expect(terminalButton).toHaveAttribute('aria-pressed', 'false')

    await user.click(terminalButton)
    expect(await screen.findByText('Mock terminal session')).toBeInTheDocument()
    expect(terminalButton).toHaveAttribute('aria-pressed', 'true')

    await user.click(screen.getByRole('button', { name: 'Mock close terminal' }))
    await waitFor(() =>
      expect(screen.queryByText('Mock terminal session')).not.toBeInTheDocument(),
    )
    expect(terminalButton).toHaveAttribute('aria-pressed', 'false')
  })

  it('does not load the file index until its tab is active', async () => {
    const view = renderEditor(false)
    expect(mockGetIndexReport).not.toHaveBeenCalled()

    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={1}
        theme="dark"
        active
      />,
    )
    expect(
      await screen.findByRole('button', { name: 'README.md' }),
    ).toBeInTheDocument()
    expect(mockGetIndexReport).toHaveBeenCalledTimes(1)
    expect(
      screen.queryByRole('button', { name: 'node_modules/pkg/index.js' }),
    ).not.toBeInTheDocument()
  })

  it('expands directories, opens a file and marks edits as unsaved', async () => {
    renderEditor()
    const user = await openFile()

    expect(mockReadFile).toHaveBeenCalledWith('src/app.ts')
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    expect(editor).toHaveValue('export const value = 1\n')
    const tabs = screen.getByRole('group', { name: 'Open files' })
    expect(within(tabs).getByRole('button', { name: 'src/app.ts' })).toBeInTheDocument()

    await user.clear(editor)
    await user.type(editor, 'export const value = 2')
    expect(screen.getByText('Unsaved changes')).toBeInTheDocument()
    const tabsNow = screen.getByRole('group', { name: 'Open files' })
    expect(
      within(tabsNow).getByRole('button', { name: 'src/app.ts (unsaved)' }),
    ).toBeInTheDocument()
  })

  it('saves with the hash read from disk and then reports the file as saved', async () => {
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.clear(editor)
    await user.type(editor, 'export const value = 2')

    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(mockWriteFile).toHaveBeenCalledWith({
        path: 'src/app.ts',
        content: 'export const value = 2',
        expectedHash: 'hash-src/app.ts',
        create: false,
      }),
    )
    expect(await screen.findByText('Saved')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()
  })

  it('shows a save conflict without discarding the edit', async () => {
    mockWriteFile.mockRejectedValue(
      new Error('the file changed since it was opened: src/app.ts'),
    )
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.clear(editor)
    await user.type(editor, 'local change')

    await user.click(screen.getByRole('button', { name: 'Save' }))
    expect(
      await screen.findByText(/the file changed since it was opened/),
    ).toBeInTheDocument()
    expect(editor).toHaveValue('local change')
  })

  it('asks before closing a dirty tab and can discard or keep editing', async () => {
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.type(editor, ' changed')

    await user.click(screen.getByRole('button', { name: 'Close src/app.ts' }))
    expect(
      screen.getByText('Discard unsaved changes in src/app.ts?'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Keep editing' }))
    expect(editor).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Close src/app.ts' }))
    await user.click(screen.getByRole('button', { name: 'Discard' }))
    await waitFor(() =>
      expect(
        screen.queryByRole('textbox', { name: 'Editing src/app.ts' }),
      ).not.toBeInTheDocument(),
    )
    expect(screen.getByText('No file open')).toBeInTheDocument()
  })

  it('shows a readable error when a file cannot be read', async () => {
    mockReadFile.mockRejectedValueOnce(new Error('binary files cannot be read'))
    renderEditor()
    await openFile()
    expect(await screen.findByText('File could not be opened')).toBeInTheDocument()
    expect(screen.getByText('binary files cannot be read')).toBeInTheDocument()
  })
})
