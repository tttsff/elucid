import { render, screen, waitFor, within } from '@testing-library/react'
import axe from 'axe-core'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  createFolder,
  deleteFile,
  deleteFolder,
  getIndexReport,
  readFile,
  renameFile,
  renameFolder,
  writeFile,
} from '../api'
import { indexReportFixture } from '../test/fixtures'
import { EditorPane } from './EditorPane'

vi.mock('../api', () => ({
  createFolder: vi.fn(),
  deleteFile: vi.fn(),
  deleteFolder: vi.fn(),
  getIndexReport: vi.fn(),
  readFile: vi.fn(),
  renameFile: vi.fn(),
  renameFolder: vi.fn(),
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
const mockDeleteFile = vi.mocked(deleteFile)
const mockRenameFile = vi.mocked(renameFile)
const mockCreateFolder = vi.mocked(createFolder)
const mockRenameFolder = vi.mocked(renameFolder)
const mockDeleteFolder = vi.mocked(deleteFolder)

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
  mockDeleteFile.mockResolvedValue(undefined)
  mockRenameFile.mockImplementation(async (_from, to, expectedHash) => ({
    path: to,
    fileHash: expectedHash,
  }))
  mockCreateFolder.mockImplementation(async (path) => ({ path }))
  mockRenameFolder.mockImplementation(async (_from, to) => ({ path: to }))
  mockDeleteFolder.mockResolvedValue(undefined)
})

function renderEditor(
  active = true,
  onDirtyChange?: (dirtyTabs: number) => void,
) {
  return render(
    <EditorPane
      projectRoot="/repo"
      indexRevision={1}
      theme="dark"
      active={active}
      onDirtyChange={onDirtyChange}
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

  it('opens a file requested from Quick Open once its tab becomes active', async () => {
    const view = renderEditor(false)
    expect(mockReadFile).not.toHaveBeenCalled()
    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={1}
        theme="dark"
        active
        openRequest={{ path: 'src/lib/util.ts', language: 'typescript', token: 1 }}
      />,
    )
    expect(
      await screen.findByRole('textbox', { name: 'Editing src/lib/util.ts' }),
    ).toBeInTheDocument()
    expect(mockReadFile).toHaveBeenCalledWith('src/lib/util.ts')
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

  it('opens a CRLF file without marking it dirty and saves it with CRLF', async () => {
    mockReadFile.mockImplementation(async (path) => ({
      path,
      content: path === 'src/app.ts' ? 'one\r\ntwo\r\n' : files[path as keyof typeof files] ?? '',
      fileHash: path === 'src/app.ts' ? 'hash-crlf' : `hash-${path}`,
    }))
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    expect(editor).toHaveValue('one\ntwo\n')
    expect(screen.queryByText('Unsaved changes')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled()

    await user.type(editor, 'three')
    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() =>
      expect(mockWriteFile).toHaveBeenCalledWith({
        path: 'src/app.ts',
        content: 'one\r\ntwo\r\nthree',
        expectedHash: 'hash-crlf',
        create: false,
      }),
    )
    expect(await screen.findByText('Saved')).toBeInTheDocument()
  })

  it('reports the unsaved tab count to its parent', async () => {
    const onDirtyChange = vi.fn()
    renderEditor(true, onDirtyChange)
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(0))

    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.type(editor, '!')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(1))

    await user.click(screen.getByRole('button', { name: 'Save' }))
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(0))
  })

  it('creates an empty file and opens it', async () => {
    const user = userEvent.setup()
    renderEditor()
    await screen.findByRole('button', { name: 'README.md' })
    await user.click(screen.getByRole('button', { name: 'New file' }))
    const input = await screen.findByRole('textbox', { name: 'New file' })
    await user.type(input, 'src/new.ts')
    await user.click(screen.getByRole('button', { name: 'Create' }))

    await waitFor(() =>
      expect(mockWriteFile).toHaveBeenCalledWith({
        path: 'src/new.ts',
        content: '',
        expectedHash: null,
        create: true,
      }),
    )
    expect(mockReadFile).toHaveBeenCalledWith('src/new.ts')
    expect(
      await screen.findByRole('textbox', { name: 'Editing src/new.ts' }),
    ).toBeInTheDocument()
  })

  it('renames the active saved file with its current hash', async () => {
    renderEditor()
    const user = await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(screen.getByRole('button', { name: 'Rename current file' }))
    const input = await screen.findByRole('textbox', {
      name: 'Rename src/app.ts',
    })
    await user.clear(input)
    await user.type(input, 'src/renamed.ts')
    await user.click(screen.getByRole('button', { name: 'Rename' }))

    await waitFor(() =>
      expect(mockRenameFile).toHaveBeenCalledWith(
        'src/app.ts',
        'src/renamed.ts',
        'hash-src/app.ts',
      ),
    )
    expect(
      await screen.findByRole('textbox', { name: 'Editing src/renamed.ts' }),
    ).toBeInTheDocument()
    const tabs = screen.getByRole('group', { name: 'Open files' })
    expect(
      within(tabs).getByRole('button', { name: 'src/renamed.ts' }),
    ).toBeInTheDocument()
  })

  it('deletes the active saved file after confirmation', async () => {
    renderEditor()
    const user = await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(screen.getByRole('button', { name: 'Delete current file' }))
    expect(
      screen.getByText(
        'Delete src/app.ts from disk? This cannot be undone.',
      ),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Delete file' }))

    await waitFor(() =>
      expect(mockDeleteFile).toHaveBeenCalledWith(
        'src/app.ts',
        'hash-src/app.ts',
      ),
    )
    await waitFor(() =>
      expect(
        screen.queryByRole('textbox', { name: 'Editing src/app.ts' }),
      ).not.toBeInTheDocument(),
    )
    expect(screen.getByText('No file open')).toBeInTheDocument()
  })

  it('keeps tabs opened while a file delete is in flight', async () => {
    let resolveDelete: (() => void) | undefined
    mockDeleteFile.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          resolveDelete = resolve
        }),
    )
    renderEditor()
    const user = await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(screen.getByRole('button', { name: 'Delete current file' }))
    await user.click(screen.getByRole('button', { name: 'Delete file' }))
    await waitFor(() =>
      expect(mockDeleteFile).toHaveBeenCalledWith(
        'src/app.ts',
        'hash-src/app.ts',
      ),
    )

    await user.click(await screen.findByRole('button', { name: 'README.md' }))
    const readme = await screen.findByRole('textbox', {
      name: 'Editing README.md',
    })
    await user.type(readme, ' changed')
    resolveDelete?.()

    const openFiles = screen.getByRole('group', { name: 'Open files' })
    await waitFor(() =>
      expect(
        within(openFiles).queryByRole('button', { name: 'src/app.ts' }),
      ).not.toBeInTheDocument(),
    )
    expect(
      within(openFiles).getByRole('button', { name: 'README.md (unsaved)' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('textbox', { name: 'Editing README.md' }),
    ).toHaveValue('readme\n changed')
  })

  it('disables rename and delete while the active file has unsaved changes', async () => {
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.type(editor, ' changed')

    expect(
      screen.getByRole('button', { name: 'Rename current file' }),
    ).toBeDisabled()
    expect(
      screen.getByRole('button', { name: 'Delete current file' }),
    ).toBeDisabled()
  })

  it('reloads a clean open tab when workspace files change', async () => {
    const view = renderEditor()
    await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 2\n',
      fileHash: 'hash-new',
    })
    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={2}
        fileRevision={1}
        theme="dark"
        active
      />,
    )
    await waitFor(() =>
      expect(screen.getByRole('textbox', { name: 'Editing src/app.ts' })).toHaveValue(
        'export const value = 2\n',
      ),
    )
  })

  it('keeps dirty tabs and warns when the file changes on disk', async () => {
    const view = renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.type(editor, '!')
    mockReadFile.mockResolvedValue({
      path: 'src/app.ts',
      content: 'export const value = 2\n',
      fileHash: 'hash-new',
    })
    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={2}
        fileRevision={1}
        theme="dark"
        active
      />,
    )
    expect(
      await screen.findByText(
        'This file changed on disk while you have unsaved edits.',
      ),
    ).toBeInTheDocument()
    expect(editor).toHaveValue('export const value = 1\n!')

    vi.spyOn(window, 'confirm').mockReturnValue(true)
    await user.click(screen.getByRole('button', { name: 'Reload' }))
    await waitFor(() =>
      expect(screen.getByRole('textbox', { name: 'Editing src/app.ts' })).toHaveValue(
        'export const value = 2\n',
      ),
    )
    expect(window.confirm).toHaveBeenCalled()
  })

  it('creates a folder and refreshes the explorer', async () => {
    const user = userEvent.setup()
    let created = false
    mockGetIndexReport.mockImplementation(async () =>
      indexReportFixture({
        directories: created ? ['src/new-folder'] : [],
      }),
    )
    mockCreateFolder.mockImplementation(async (path) => {
      created = true
      return { path }
    })
    renderEditor()
    await user.click(
      await screen.findByRole('button', { name: 'New folder' }),
    )
    const input = await screen.findByRole('textbox', { name: 'New folder' })
    await user.type(input, 'src/new-folder')
    await user.click(screen.getByRole('button', { name: 'Create' }))

    await waitFor(() =>
      expect(mockCreateFolder).toHaveBeenCalledWith('src/new-folder'),
    )
    expect(
      await screen.findByRole('button', { name: 'src/new-folder' }),
    ).toBeInTheDocument()
  })

  it('renames a folder and updates open tab paths', async () => {
    renderEditor()
    const user = await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(
      await screen.findByRole('button', { name: 'Rename folder src' }),
    )
    const input = await screen.findByRole('textbox', {
      name: 'Rename folder src',
    })
    await user.clear(input)
    await user.type(input, 'source')
    await user.click(screen.getByRole('button', { name: 'Rename' }))

    await waitFor(() =>
      expect(mockRenameFolder).toHaveBeenCalledWith('src', 'source'),
    )
    const tabs = await screen.findByRole('group', { name: 'Open files' })
    expect(
      await within(tabs).findByRole('button', { name: 'source/app.ts' }),
    ).toBeInTheDocument()
    expect(
      await screen.findByRole('textbox', { name: 'Editing source/app.ts' }),
    ).toBeInTheDocument()
  })

  it('deletes a folder after confirmation and closes its clean tabs', async () => {
    renderEditor()
    const user = await openFile()
    await screen.findByRole('textbox', { name: 'Editing src/app.ts' })
    await user.click(
      await screen.findByRole('button', { name: 'Delete folder src' }),
    )
    expect(
      screen.getByText(
        'Delete folder src and everything inside it? This cannot be undone.',
      ),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Delete folder' }))

    await waitFor(() => expect(mockDeleteFolder).toHaveBeenCalledWith('src'))
    await waitFor(() =>
      expect(
        screen.queryByRole('textbox', { name: 'Editing src/app.ts' }),
      ).not.toBeInTheDocument(),
    )
    expect(screen.getByText('No file open')).toBeInTheDocument()
  })

  it('blocks deleting a folder that has unsaved files open', async () => {
    renderEditor()
    const user = await openFile()
    const editor = await screen.findByRole('textbox', {
      name: 'Editing src/app.ts',
    })
    await user.type(editor, ' changed')
    await user.click(
      await screen.findByRole('button', { name: 'Delete folder src' }),
    )
    expect(
      await screen.findByText(
        'Save or discard unsaved changes in files inside this folder before deleting it.',
      ),
    ).toBeInTheDocument()
    expect(mockDeleteFolder).not.toHaveBeenCalled()
    expect(
      screen.queryByRole('button', { name: 'Delete folder' }),
    ).not.toBeInTheDocument()
  })

  it('has no axe violations with the new-file form open', async () => {
    const user = userEvent.setup()
    renderEditor()
    await screen.findByRole('button', { name: 'README.md' })
    await user.click(screen.getByRole('button', { name: 'New file' }))
    await screen.findByRole('textbox', { name: 'New file' })
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
  })

  it('shows a readable error when a file cannot be read', async () => {
    mockReadFile.mockRejectedValueOnce(new Error('binary files cannot be read'))
    renderEditor()
    await openFile()
    expect(await screen.findByText('File could not be opened')).toBeInTheDocument()
    expect(screen.getByText('binary files cannot be read')).toBeInTheDocument()
  })
})
