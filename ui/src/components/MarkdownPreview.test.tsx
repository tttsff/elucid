import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MarkdownPreview } from './MarkdownPreview'
import { isMdxPath, resolveMarkdownPath } from './markdownPaths'
import { LinkConfirmDialog } from './LinkConfirmDialog'
import { openValidatedLink } from '../api'

vi.mock('../api', () => ({ openValidatedLink: vi.fn() }))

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

  it('excludes MDX and supports dialog cancel', () => {
    expect(isMdxPath('notes.mdx')).toBe(true)
    expect(isMdxPath('notes.md')).toBe(false)
    const onCancel = vi.fn()
    render(<LinkConfirmDialog url="https://example.com" onConfirm={vi.fn()} onCancel={onCancel} />)
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onCancel).toHaveBeenCalled()
  })
})
