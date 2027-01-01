import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MarkdownPreview } from './MarkdownPreview'
import { isMdxPath, resolveMarkdownPath } from './markdownPaths'
import { LinkConfirmDialog } from './LinkConfirmDialog'
import { openValidatedLink } from '../api'
import { renderMermaid } from '../mermaid/client'

vi.mock('../api', () => ({ openValidatedLink: vi.fn() }))
vi.mock('../mermaid/client', () => ({ renderMermaid: vi.fn() }))

describe('MarkdownPreview', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(openValidatedLink).mockResolvedValue(undefined)
  })

  it('omits raw HTML, renders GFM and confirms external links', async () => {
    const onOpenProjectLink = vi.fn()
    const onError = vi.fn()
    render(
      <MarkdownPreview
        content={'# Title\n\n<script>alert(1)</script>\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n[external](https://example.com)\n[project](src/a.ts)\n\n![remote](https://example.com/x.png)'}
        onOpenProjectLink={onOpenProjectLink}
        onError={onError}
      />,
    )
    expect(screen.queryByText('alert(1)')).not.toBeInTheDocument()
    expect(screen.getByRole('table')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('link', { name: 'external' }))
    expect(await screen.findByRole('dialog', { name: 'Open external link' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open link' }))
    await waitFor(() => expect(openValidatedLink).toHaveBeenCalledWith('https://example.com'))
    fireEvent.click(screen.getByRole('link', { name: 'project' }))
    expect(onOpenProjectLink).toHaveBeenCalledWith('src/a.ts')
    expect(onError).toHaveBeenCalledWith(expect.stringContaining('Blocked remote image'))
  })

  it('resolves project-relative Markdown targets and rejects escapes', () => {
    expect(resolveMarkdownPath('docs/screenshots/start.png', 'README.md')).toBe(
      'docs/screenshots/start.png',
    )
    expect(resolveMarkdownPath('./guide.md#intro', 'docs/README.md')).toBe(
      'docs/guide.md',
    )
    expect(resolveMarkdownPath('../guide.md', 'docs/README.md')).toBe('guide.md')
    expect(resolveMarkdownPath('/src/app.ts', 'docs/README.md')).toBe('src/app.ts')
    expect(resolveMarkdownPath('../../escape.md', 'docs/page.md')).toBeNull()
    expect(resolveMarkdownPath('https://example.com/x', 'README.md')).toBeNull()
    expect(resolveMarkdownPath('#anchor', 'README.md')).toBeNull()
  })

  it('resolves links and renders local images relative to the file', () => {
    const onOpenProjectLink = vi.fn()
    const renderProjectImage = vi.fn((path: string) => (
      <span data-testid="project-image">{path}</span>
    ))
    render(
      <MarkdownPreview
        basePath="docs/README.md"
        content={'[guide](guide.md)\n\n![shot](screenshots/start.png)'}
        onOpenProjectLink={onOpenProjectLink}
        renderProjectImage={renderProjectImage}
      />,
    )
    fireEvent.click(screen.getByRole('link', { name: 'guide' }))
    expect(onOpenProjectLink).toHaveBeenCalledWith('docs/guide.md')
    expect(screen.getByTestId('project-image')).toHaveTextContent(
      'docs/screenshots/start.png',
    )
    expect(renderProjectImage).toHaveBeenCalledWith('docs/screenshots/start.png')
  })

  it('draws Mermaid blocks as diagrams and leaves other code blocks alone', async () => {
    vi.mocked(renderMermaid).mockResolvedValue({
      ok: true,
      svg: '<svg xmlns="http://www.w3.org/2000/svg"/>',
      width: 100,
      height: 50,
      label: 'Mermaid diagram (flowchart)',
    })
    const { container } = render(
      <MarkdownPreview
        content={'```mermaid\nflowchart LR\n  A --> B\n```\n\n```js\nconst x = 1\n```'}
      />,
    )
    expect(
      await screen.findByRole('img', { name: 'Mermaid diagram (flowchart)' }),
    ).toBeInTheDocument()
    expect(renderMermaid).toHaveBeenCalledTimes(1)
    expect(renderMermaid).toHaveBeenCalledWith(
      'flowchart LR\n  A --> B\n',
      expect.any(AbortSignal),
    )
    expect(container.querySelectorAll('pre')).toHaveLength(1)
    expect(container.querySelector('pre code')).toHaveTextContent('const x = 1')
  })

  it('does not load the diagram renderer for files without Mermaid blocks', () => {
    render(<MarkdownPreview content={'# Title\n\n```mermaid-like\nA\n```\n\n```\nmermaid\n```'} />)
    expect(renderMermaid).not.toHaveBeenCalled()
  })

  it('excludes MDX and supports dialog cancel', () => {
    expect(isMdxPath('notes.mdx')).toBe(true)
    expect(isMdxPath('notes.md')).toBe(false)
    const onCancel = vi.fn()
    render(<LinkConfirmDialog url="https://example.com" onConfirm={vi.fn()} onCancel={onCancel} />)
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onCancel).toHaveBeenCalled()
  })
})
