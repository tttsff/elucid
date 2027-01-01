import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { getRepeatedQueries } from '../api'
import type { RepeatedQuery, SourceRef, Story, StoryStep } from '../types'
import { StoryQueryWarnings } from './StoryQueryWarnings'

vi.mock('../api', () => ({ getRepeatedQueries: vi.fn() }))
const mockRepeated = vi.mocked(getRepeatedQueries)

const source: SourceRef = {
  path: 'src/orders.js',
  startLine: 42,
  startColumn: 1,
  endLine: null,
  endColumn: null,
  symbol: null,
  language: null,
  resolution: 'direct',
  resolvedBy: null,
  fileHash: null,
}

const repeated: RepeatedQuery = {
  id: 'hash-1',
  statement: 'SELECT name FROM customers WHERE id = ?',
  count: 12,
  totalDurationMs: 30,
  locations: [{ stepId: 'step-0', source, count: 12 }],
}

function story(queries: number): Story {
  const steps = Array.from({ length: queries }, (_, index) => ({
    title: 'SELECT',
    depth: 0,
    step: { id: `step-${index}`, kind: 'db_query' },
  })) as unknown as StoryStep[]
  return { action: { id: 'action-1' } as Story['action'], steps }
}

describe('StoryQueryWarnings', () => {
  beforeEach(() => {
    window.localStorage.clear()
    mockRepeated.mockResolvedValue([repeated])
  })

  it('shows the count and opens the source line of the query', async () => {
    const onSelectStep = vi.fn()
    render(<StoryQueryWarnings story={story(12)} projectRoot="/repo" onSelectStep={onSelectStep} />)
    expect(await screen.findByText('Same query ran 12 times')).toBeVisible()
    expect(screen.getByText(repeated.statement)).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'src/orders.js:42' }))
    expect(onSelectStep).toHaveBeenCalledWith('step-0')
  })

  it('stays hidden in later Stories of the same project only, and can be shown again', async () => {
    const view = (projectRoot: string) => (
      <StoryQueryWarnings story={story(12)} projectRoot={projectRoot} onSelectStep={vi.fn()} />
    )
    const first = render(view('/repo'))
    await userEvent.click(await screen.findByRole('button', { name: /^Hide warning/ }))
    expect(screen.queryByText('Same query ran 12 times')).not.toBeInTheDocument()
    expect(JSON.stringify({ ...window.localStorage })).not.toContain('customers')
    first.unmount()

    const elsewhere = render(view('/other'))
    expect(await screen.findByText('Same query ran 12 times')).toBeVisible()
    elsewhere.unmount()

    render(view('/repo'))
    expect(await screen.findByText(/1 repeated-query warning hidden/)).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Show' }))
    expect(screen.getByText('Same query ran 12 times')).toBeVisible()
  })

  it('does not ask for a check when no query can repeat', () => {
    const { container } = render(
      <StoryQueryWarnings story={story(1)} projectRoot="/repo" onSelectStep={vi.fn()} />,
    )
    expect(mockRepeated).not.toHaveBeenCalled()
    expect(container).toBeEmptyDOMElement()
  })
})
