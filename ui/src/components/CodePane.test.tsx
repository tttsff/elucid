import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { CodePane } from './CodePane'
import type { SourceContent, SourceRef } from '../types'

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
  content: [
    'export function App() {',
    '  const orderTotal = 42.5',
    '  return <main>{orderTotal}</main>',
    '}',
  ].join('\n'),
}

describe('CodePane', () => {
  it('renders numbered lines and highlights the selected line', () => {
    const { container } = render(
      <CodePane source={source} location={location} />,
    )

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

  it('renders replacement characters without crashing', () => {
    render(
      <CodePane
        source={{ path: 'web/src/broken.ts', content: 'before \uFFFD after' }}
        location={{ ...location, path: 'web/src/broken.ts', startLine: 1 }}
      />,
    )

    expect(screen.getByText('before \uFFFD after')).toBeInTheDocument()
  })

  it('shows an unavailable state when the step has no location', () => {
    render(<CodePane source={null} location={null} />)
    expect(screen.getByText('Unknown location')).toBeInTheDocument()
  })
})
