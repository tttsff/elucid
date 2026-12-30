import { useState } from 'react'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CodePane, type CodePaneProps, type CodeTab } from './CodePane'
import { highlightCode } from '../syntax'
import type { SourceContent, SourceRef } from '../types'

vi.mock('../syntax', () => ({
  shikiLanguageFor: vi.fn(() => 'tsx'),
  highlightCode: vi.fn(async () => null),
}))

const location: SourceRef = {
  path: 'web/src/App.tsx',
  startLine: 2,
  startColumn: 1,
  endLine: null,
  endColumn: null,
  symbol: null,
  language: 'tsx',
  resolution: 'mapped',
  resolvedBy: 'sourcemap',
  fileHash: null,
}

const source: SourceContent = {
  path: 'web/src/App.tsx',
  fileHash: 'hash-current',
  content: [
    'export function App() {',
    '  const orderTotal = 42.5',
    '  return <main>{orderTotal}</main>',
    '}',
  ].join('\n'),
}

function ControlledCodePane({
  onTabChange,
}: {
  onTabChange: (tab: CodeTab) => void
}) {
  const [activeTab, setActiveTab] = useState<CodeTab>('code')
  return (
    <CodePane
      source={source}
      location={location}
      activeTab={activeTab}
      onTabChange={(tab) => {
        onTabChange(tab)
        setActiveTab(tab)
      }}
      structure={<div>Structure content</div>}
    />
  )
}

function renderCodePane(overrides: Partial<CodePaneProps> = {}) {
  const onTabChange = overrides.onTabChange ?? vi.fn()
  const view = render(
    <CodePane
      source={source}
      location={location}
      activeTab="code"
      onTabChange={onTabChange}
      structure={<div>Structure content</div>}
      {...overrides}
    />,
  )
  return { ...view, onTabChange }
}

describe('CodePane', () => {
  it('renders numbered lines and highlights the selected line', () => {
    const { container } = renderCodePane()

    const lineNumbers = Array.from(
      container.querySelectorAll('[data-line-number]'),
    ).map((node) => node.textContent)
    expect(lineNumbers).toEqual(['1', '2', '3', '4'])

    expect(screen.getByText('const orderTotal = 42.5')).toBeInTheDocument()
    const highlighted = screen
      .getByText('const orderTotal = 42.5')
      .closest('[data-highlighted="true"]')
    expect(highlighted).not.toBeNull()
    expect(highlighted).toHaveAttribute('aria-current', 'location')
    expect(
      screen.getByText('export function App() {').closest('[data-highlighted="true"]'),
    ).toBeNull()
  })

  it('renders Shiki tokens when highlighting resolves for the active theme', async () => {
    vi.mocked(highlightCode).mockResolvedValueOnce([
      [
        { text: 'export', color: '#ff0000' },
        { text: ' function App() {', color: '#00ff00' },
      ],
      [{ text: '}', color: '#0000ff' }],
    ])
    renderCodePane({
      source: { ...source, content: 'export function App() {\n}' },
      location: { ...location, startLine: 1 },
      theme: 'light',
    })

    const line = await waitFor(() => {
      const node = document.querySelector('[data-line="1"] .line-code')
      expect(node?.textContent).toBe('export function App() {')
      return node as HTMLElement
    })
    expect(within(line).getByText('export')).toHaveStyle({ color: 'rgb(255, 0, 0)' })
    expect(highlightCode).toHaveBeenCalledWith(
      'export function App() {\n}',
      'tsx',
      'light',
    )
  })

  it('renders replacement characters without crashing', () => {
    renderCodePane({
      source: { path: 'web/src/broken.ts', content: 'before \uFFFD after', fileHash: 'hash-broken' },
      location: { ...location, path: 'web/src/broken.ts', startLine: 1 },
    })

    expect(screen.getByText('before \uFFFD after')).toBeInTheDocument()
  })

  it('shows an unavailable state when no tree or structure target is selected', () => {
    renderCodePane({ source: null, location: null })
    expect(screen.getByRole('heading', { name: 'No source selected' })).toBeInTheDocument()
    expect(
      screen.getByText(/Select a step in Story or choose a file or symbol in Structure/),
    ).toBeInTheDocument()
  })

  it('distinguishes an unresolved Story step from no source selection', () => {
    renderCodePane({
      source: null,
      location: null,
      emptyReason: 'unresolved-step',
    })
    expect(screen.getByRole('heading', { name: 'Unknown location' })).toBeInTheDocument()
    expect(
      screen.getByText(/code location could not be resolved/),
    ).toBeInTheDocument()
  })

  it('renders accessible tabs and handles clicks and arrow keys', async () => {
    const user = userEvent.setup()
    const onTabChange = vi.fn()
    render(<ControlledCodePane onTabChange={onTabChange} />)
    const codeTab = screen.getByRole('tab', { name: 'Code' })
    const structureTab = screen.getByRole('tab', { name: 'Structure' })

    expect(codeTab).toHaveAttribute('aria-selected', 'true')
    expect(structureTab).toHaveAttribute('aria-selected', 'false')
    expect(codeTab).toHaveAttribute('aria-controls')

    codeTab.focus()
    await user.keyboard('{ArrowRight}')
    expect(onTabChange).toHaveBeenCalledWith('structure')
    expect(structureTab).toHaveFocus()
    expect(structureTab).toHaveAttribute('aria-selected', 'true')

    await user.keyboard('{ArrowLeft}')
    expect(onTabChange).toHaveBeenCalledWith('code')
    expect(codeTab).toHaveFocus()
    expect(codeTab).toHaveAttribute('aria-selected', 'true')

    await user.click(structureTab)
    expect(onTabChange).toHaveBeenLastCalledWith('structure')
    expect(structureTab).toHaveAttribute('aria-selected', 'true')
  })

  it('renders an editor tab and panel when an editor is supplied', () => {
    renderCodePane({
      activeTab: 'editor',
      editor: <div>Editor content</div>,
    })

    expect(screen.getByRole('tab', { name: 'Editor' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    const panel = screen.getByRole('tabpanel', { name: 'Editor' })
    expect(within(panel).getByText('Editor content')).toBeInTheDocument()
    expect(screen.getByText('Code workspace')).toBeInTheDocument()
  })

  it('renders an agent tab and panel when an agent is supplied', () => {
    renderCodePane({
      activeTab: 'agent',
      agent: <div>Agent content</div>,
    })

    expect(screen.getByRole('tab', { name: 'Agent' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    const panel = screen.getByRole('tabpanel', { name: 'Agent' })
    expect(within(panel).getByText('Agent content')).toBeInTheDocument()
  })

  it('renders an API tab and panel when an API workspace is supplied', () => {
    renderCodePane({
      activeTab: 'api',
      api: <div>API content</div>,
    })

    expect(screen.getByRole('tab', { name: 'API' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    const panel = screen.getByRole('tabpanel', { name: 'API' })
    expect(within(panel).getByText('API content')).toBeInTheDocument()
    expect(screen.getByText('API workspace')).toBeInTheDocument()
  })

  it('renders structure content in its tab panel and hides the code panel', () => {
    renderCodePane({ activeTab: 'structure' })

    expect(screen.getByRole('tab', { name: 'Structure' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    const panel = screen.getByRole('tabpanel', { name: 'Structure' })
    expect(within(panel).getByText('Structure content')).toBeInTheDocument()
    expect(screen.queryByRole('tabpanel', { name: 'Code' })).toBeNull()
  })

  it('renders a file-level source target without highlighting a line', () => {
    const { container } = renderCodePane({
      location: { ...location, startLine: 0 },
    })

    expect(container.querySelectorAll('[data-highlighted="true"]')).toHaveLength(0)
    expect(
      screen.getByText('web/src/App.tsx', { selector: '.code-location' }),
    ).toBeInTheDocument()
  })

  it('keeps loading and error states for a source target', () => {
    const onTabChange = vi.fn()
    const { rerender } = renderCodePane({ source: null, loading: true })
    expect(screen.getByText('Reading source…')).toBeInTheDocument()

    rerender(
      <CodePane
        source={null}
        location={location}
        error="read failed"
        activeTab="code"
        onTabChange={onTabChange}
        structure={<div>Structure content</div>}
      />,
    )
    expect(screen.getByText('Source unavailable')).toBeInTheDocument()
    expect(screen.getByText('read failed')).toBeInTheDocument()
  })
  it('shows source resolution, UCM linkage, drift and can open the UCM node', async () => {
    const ucmLocation: SourceRef = {
      ...location,
      symbol: 'App',
      fileHash: 'hash-old',
      ucmNodeId: 'fn:app',
    }
    const { onTabChange } = renderCodePane({
      location: ucmLocation,
      drift: true,
    })
    expect(screen.getByText('Source: mapped')).toBeInTheDocument()
    expect(
      within(screen.getByRole('tabpanel', { name: 'Code' })).getByText(
        'Source: mapped',
      ),
    ).toBeInTheDocument()
    expect(screen.getByText('App')).toBeInTheDocument()
    expect(screen.getByText('File changed since capture')).toBeInTheDocument()
    expect(
      screen.getByText(/The file has changed since this source was captured/),
    ).toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: 'Open UCM node' }))
    expect(onTabChange).toHaveBeenCalledWith('structure')
  })

  it('does not claim a UCM node when the source is not linked', () => {
    renderCodePane()
    expect(screen.getByText('UCM unlinked')).toBeInTheDocument()
  })

})
