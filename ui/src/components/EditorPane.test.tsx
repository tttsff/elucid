import { render, screen, waitFor, within } from '@testing-library/react'
import axe from 'axe-core'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  closeTerminal,
  createFolder,
  deleteFile,
  deleteFolder,
  getIndexReport,
  openTerminal,
  readFile,
  renameFile,
  renameFolder,
  writeFile,
} from '../api'
import { indexReportFixture } from '../test/fixtures'
import { EditorPane, type EditorPaneProps } from './EditorPane'

vi.mock('../api', () => ({
  closeTerminal: vi.fn(),
  createFolder: vi.fn(),
  deleteFile: vi.fn(),
  deleteFolder: vi.fn(),
  getIndexReport: vi.fn(),
  openTerminal: vi.fn(),
  readFile: vi.fn(),
  renameFile: vi.fn(),
  renameFolder: vi.fn(),
  resizeTerminal: vi.fn(),
  writeFile: vi.fn(),
  writeTerminal: vi.fn(),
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

const mockGetIndexReport = vi.mocked(getIndexReport)
const mockOpenTerminal = vi.mocked(openTerminal)
const mockCloseTerminal = vi.mocked(closeTerminal)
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

let ptySeq = 0

beforeEach(() => {
  vi.clearAllMocks()
  window.localStorage.clear()
  ptySeq = 0
  mockGetIndexReport.mockResolvedValue(indexReportFixture())
  mockOpenTerminal.mockImplementation(async () => ({
    id: `pty-${++ptySeq}`,
    shell: 'bash',
    cwd: '/repo',
  }))
  mockCloseTerminal.mockResolvedValue(undefined)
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
  extra: Partial<EditorPaneProps> = {},
) {
  return render(
    <EditorPane
      projectRoot="/repo"
      indexRevision={1}
      theme="dark"
      active={active}
      onDirtyChange={onDirtyChange}
      {...extra}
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

async function openTerminalPanel(user: ReturnType<typeof userEvent.setup>) {
  const button = await screen.findByRole('button', { name: 'Terminal' })
  await user.click(button)
  return button
}

describe('EditorPane', () => {
  it('opens the shared bottom panel on the Terminal tab from the explorer', async () => {
    const user = userEvent.setup()
    renderEditor()
    const button = await openTerminalPanel(user)

    expect(button).toHaveAttribute('aria-pressed', 'true')
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(within(panel).getByRole('tab', { name: 'Terminal' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    expect(
      within(panel).getByText('No terminals are open.'),
    ).toBeInTheDocument()
    expect(mockOpenTerminal).not.toHaveBeenCalled()
  })

  it('closes the panel without closing tabs and reopens the same tabs', async () => {
    const user = userEvent.setup()
    renderEditor()
    const button = await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    expect(
      await within(panel).findByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()

    await user.click(within(panel).getByRole('button', { name: 'Close panel' }))
    expect(
      screen.queryByRole('region', { name: 'Bottom panel' }),
    ).not.toBeInTheDocument()
    expect(mockCloseTerminal).not.toHaveBeenCalled()
    expect(button).toHaveAttribute('aria-pressed', 'false')

    // The workspace stays mounted while hidden, keeping its tab content.
    expect(
      screen.getByRole('tab', { name: /Terminal 1/, hidden: true }),
    ).toBeInTheDocument()

    await user.click(button)
    const reopened = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(
      within(reopened).getByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()
    expect(mockOpenTerminal).toHaveBeenCalledTimes(1)
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('toggles aria-pressed only when open on Terminal and closes on a second click', async () => {
    const user = userEvent.setup()
    renderEditor()
    const button = await screen.findByRole('button', { name: 'Terminal' })
    expect(button).toHaveAttribute('aria-pressed', 'false')

    await user.click(button)
    expect(button).toHaveAttribute('aria-pressed', 'true')

    await user.click(button)
    expect(button).toHaveAttribute('aria-pressed', 'false')
    expect(
      screen.queryByRole('region', { name: 'Bottom panel' }),
    ).not.toBeInTheDocument()
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('keeps the panel and its tabs mounted in zen mode without closing PTYs', async () => {
    const user = userEvent.setup()
    const view = renderEditor()
    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    await within(panel).findByRole('tab', { name: /Terminal 1/ })
    await waitFor(() => expect(mockOpenTerminal).toHaveBeenCalledTimes(1))

    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={1}
        theme="dark"
        active
        zen
      />,
    )
    expect(
      screen.queryByRole('region', { name: 'Bottom panel' }),
    ).not.toBeInTheDocument()
    const hiddenPanel = view.container.querySelector('.bottom-panel')
    expect(hiddenPanel).not.toBeNull()
    expect(hiddenPanel).not.toBeVisible()
    expect(
      hiddenPanel?.querySelector('[role="tablist"][aria-label="Terminals"]'),
    ).not.toBeNull()
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('expands a maximized panel over the editor area and restores it', async () => {
    const user = userEvent.setup()
    const view = renderEditor()
    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(document.querySelector('.editor-main')).not.toHaveClass('is-hidden')

    await user.click(within(panel).getByRole('button', { name: 'Maximize panel' }))
    expect(document.querySelector('.editor-main')).toHaveClass('is-hidden')

    await user.click(within(panel).getByRole('button', { name: 'Restore panel' }))
    expect(document.querySelector('.editor-main')).not.toHaveClass('is-hidden')

    // Zen hides the panel; the editor area is never hidden by maximization.
    await user.click(within(panel).getByRole('button', { name: 'Maximize panel' }))
    view.rerender(
      <EditorPane projectRoot="/repo" indexRevision={1} theme="dark" active zen />,
    )
    expect(document.querySelector('.editor-main')).not.toHaveClass('is-hidden')
  })

  it('keeps the panel mounted when the editor tab is inactive', async () => {
    const user = userEvent.setup()
    const view = renderEditor()
    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    await within(panel).findByRole('tab', { name: /Terminal 1/ })

    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={1}
        theme="dark"
        active={false}
      />,
    )
    expect(
      screen.getByRole('region', { name: 'Bottom panel' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()
    expect(mockCloseTerminal).not.toHaveBeenCalled()
  })

  it('closes live PTYs when the pane unmounts with the project', async () => {
    const user = userEvent.setup()
    const view = renderEditor()
    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    await within(panel).findByRole('tab', { name: /Terminal 1/ })
    await waitFor(() => expect(mockOpenTerminal).toHaveBeenCalledTimes(1))

    view.unmount()
    await waitFor(() => expect(mockCloseTerminal).toHaveBeenCalledWith('pty-1'))
  })

  it('reports open and live terminal counts to the parent', async () => {
    const user = userEvent.setup()
    const onTerminalSessionsChange = vi.fn()
    renderEditor(true, undefined, { onTerminalSessionsChange })
    await waitFor(() =>
      expect(onTerminalSessionsChange).toHaveBeenLastCalledWith({
        open: 0,
        live: 0,
      }),
    )

    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    await user.click(within(panel).getByRole('button', { name: 'New terminal' }))
    await waitFor(() =>
      expect(onTerminalSessionsChange).toHaveBeenLastCalledWith({
        open: 1,
        live: 1,
      }),
    )

    await user.click(within(panel).getByRole('button', { name: 'Close panel' }))
    await waitFor(() =>
      expect(onTerminalSessionsChange).toHaveBeenLastCalledWith({
        open: 1,
        live: 1,
      }),
    )
  })

  it('renders no legacy fixed terminal drawer or single InteractiveTerminal', async () => {
    const user = userEvent.setup()
    const { container } = renderEditor()
    await openTerminalPanel(user)
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(container.querySelector('.editor-terminal-drawer')).toBeNull()
    expect(
      screen.queryByText('Mock terminal session'),
    ).not.toBeInTheDocument()
    expect(within(panel).getByText('No terminals are open.')).toBeInTheDocument()
    expect(within(panel).getByRole('tab', { name: 'Terminal' })).toBeInTheDocument()
  })

  it('handles terminal command requests from the App palette', async () => {
    const view = renderEditor()
    view.rerender(
      <EditorPane
        projectRoot="/repo"
        indexRevision={1}
        theme="dark"
        active
        terminalCommand={{ id: 'new', token: 1 }}
      />,
    )
    const panel = await screen.findByRole('region', { name: 'Bottom panel' })
    expect(
      within(panel).getByRole('tab', { name: /Terminal 1/ }),
    ).toBeInTheDocument()
    expect(mockOpenTerminal).toHaveBeenCalledTimes(1)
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
