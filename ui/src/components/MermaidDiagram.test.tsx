import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { renderMermaid } from '../mermaid/client'
import { MermaidDiagram } from './MermaidDiagram'

vi.mock('../mermaid/client', () => ({ renderMermaid: vi.fn() }))

const draw = vi.mocked(renderMermaid)

describe('MermaidDiagram', () => {
  beforeEach(() => {
    draw.mockReset()
  })

  it('shows the diagram as an image that cannot run scripts', async () => {
    draw.mockResolvedValue({
      ok: true,
      svg: '<svg xmlns="http://www.w3.org/2000/svg"><text>A</text></svg>',
      width: 120,
      height: 40,
      label: 'Mermaid diagram (flowchart)',
    })
    render(<MermaidDiagram source={'flowchart LR\nA-->B'} />)
    expect(screen.getByRole('status')).toHaveTextContent('Drawing diagram')
    const image = await screen.findByRole('img', { name: 'Mermaid diagram (flowchart)' })
    expect(image).toHaveAttribute(
      'src',
      expect.stringMatching(/^data:image\/svg\+xml;charset=utf-8,/),
    )
    expect(image).toHaveAttribute('width', '120')
    expect(draw.mock.calls[0][0]).toBe('flowchart LR\nA-->B')
  })

  it('shows the error and the source when a diagram cannot be drawn', async () => {
    draw.mockResolvedValue({ ok: false, message: 'Error at line 2, column 3: Expected `]`' })
    const { container } = render(<MermaidDiagram source={'flowchart LR\nA[x'} />)
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'This Mermaid diagram could not be drawnError at line 2, column 3: Expected `]`',
    )
    expect(container.querySelector('pre code.language-mermaid')).toHaveTextContent(
      'flowchart LR A[x',
    )
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
  })

  it('aborts a pending draw when unmounted and redraws when the theme changes', async () => {
    draw.mockResolvedValue({ ok: false, message: 'x' })
    const { unmount } = render(<MermaidDiagram source={'flowchart LR\nA-->B'} />)
    await waitFor(() => expect(draw).toHaveBeenCalledTimes(1))
    document.documentElement.dataset.theme = 'light'
    await waitFor(() => expect(draw).toHaveBeenCalledTimes(2))
    const signal = draw.mock.calls[1][1]
    unmount()
    expect(signal.aborted).toBe(true)
    document.documentElement.removeAttribute('data-theme')
  })
})
