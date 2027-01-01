import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { compareStories } from '../api'
import type { Action, ComparedStep, StepRuns, StoryComparison } from '../types'
import { StoryCompare } from './StoryCompare'

vi.mock('../api', () => ({ compareStories: vi.fn() }))
const mockCompare = vi.mocked(compareStories)

function action(id: string, startedAtMs: number, fields: Partial<Action> = {}): Action {
  return {
    id,
    sessionId: 'session-1',
    kind: 'ui',
    label: 'Click "Load orders"',
    trigger: null,
    rootTraceIds: [],
    startedAtMs,
    endedAtMs: startedAtMs + 800,
    durationMs: 800,
    status: 'completed',
    sourceRefs: [],
    ...fields,
  }
}

function runs(stepId: string, fields: Partial<StepRuns> = {}): StepRuns {
  return { stepId, source: null, count: 1, totalDurationMs: 10, errors: [], ...fields }
}

function row(title: string, fields: Partial<ComparedStep> = {}): ComparedStep {
  return {
    kind: 'method',
    stage: 'backend',
    title,
    before: runs(`before-${title}`),
    after: runs(`after-${title}`),
    timing: 'unchanged',
    newErrors: [],
    goneErrors: [],
    ...fields,
  }
}

const first = action('first', 1_000)
const second = action('second', 2_000)
const third = action('third', 3_000)
const other = action('other', 2_500, { label: 'Click "Save"' })
const actions = [third, other, second, first]

function comparison(rows: ComparedStep[], fields: Partial<StoryComparison> = {}): StoryComparison {
  return {
    before: { action: first, queries: 1 },
    after: { action: second, queries: 12 },
    timing: 'unchanged',
    rows,
    timingMinDeltaMs: 100,
    timingMinPercent: 50,
    ...fields,
  }
}

async function open(selectedAction: Action, onOpenStep = vi.fn()) {
  const user = userEvent.setup()
  render(
    <StoryCompare actions={actions} selectedAction={selectedAction} onOpenStep={onOpenStep} />,
  )
  await user.click(screen.getByRole('button', { name: 'Compare' }))
  return { user, dialog: await screen.findByRole('dialog', { name: 'Compare Stories' }) }
}

function rowFor(title: string): HTMLElement {
  return screen.getByText(title).closest('tr')!
}

describe('StoryCompare', () => {
  beforeEach(() => mockCompare.mockResolvedValue(comparison([])))

  it('pairs the selected action with the previous run of the same action', async () => {
    await open(third)
    expect(screen.getByLabelText('Before')).toHaveValue('second')
    expect(screen.getByLabelText('After')).toHaveValue('third')
    expect(mockCompare).toHaveBeenCalledWith('second', 'third')
  })

  it('uses a later run when the selected action is the oldest', async () => {
    await open(first)
    expect(mockCompare).toHaveBeenCalledWith('first', 'second')
  })

  it('shows errors, missing steps, timing and query counts side by side', async () => {
    mockCompare.mockResolvedValue(
      comparison([
        row('GET /api/orders', {
          timing: 'slower',
          after: runs('after-get', { totalDurationMs: 410, errors: ['HTTP 500'] }),
          newErrors: ['HTTP 500'],
        }),
        row('SELECT * FROM orders WHERE id = ?', {
          kind: 'db_query',
          stage: 'data',
          after: runs('after-sql', { count: 12, totalDurationMs: 31 }),
        }),
        row('cache.set', { after: null }),
        row('steady', { after: runs('after-steady', { totalDurationMs: 60 }) }),
      ]),
    )
    const { user, dialog } = await open(second)
    await screen.findByRole('table')

    expect(within(rowFor('GET /api/orders')).getByText('New error')).toBeVisible()
    expect(within(rowFor('GET /api/orders')).getByText('Slower +400 ms')).toBeVisible()
    expect(within(rowFor('GET /api/orders')).getByText('HTTP 500')).toBeVisible()
    const query = within(rowFor('SELECT * FROM orders WHERE id = ?'))
    expect(query.getByText('+11 queries')).toBeVisible()
    expect(query.getByText('×12 · 31 ms')).toBeVisible()
    expect(within(rowFor('cache.set')).getByText('Missing')).toBeVisible()
    expect(within(rowFor('cache.set')).getByText('Not recorded')).toBeVisible()
    expect(within(dialog).getByText('1 → 12')).toBeVisible()

    expect(screen.queryByText('steady')).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'All steps (4)' }))
    const steady = within(rowFor('steady'))
    expect(steady.getByText('60 ms')).toBeVisible()
    expect(steady.queryByText(/slower/i)).not.toBeInTheDocument()
    expect((await axe.run(dialog)).violations).toEqual([])
  })

  it('keeps an error that happened in both Stories visible', async () => {
    mockCompare.mockResolvedValue(
      comparison([
        row('GET /api/orders', {
          before: runs('a', { errors: ['HTTP 500'] }),
          after: runs('b', { errors: ['HTTP 500'] }),
        }),
      ]),
    )
    await open(second)
    expect(await screen.findByText('Still failing')).toBeVisible()
    expect(screen.queryByText('New error')).not.toBeInTheDocument()
  })

  it('says so when nothing clear changed', async () => {
    mockCompare.mockResolvedValue(comparison([row('steady')]))
    await open(second)
    expect(
      await screen.findByText('No clear differences between these Stories.'),
    ).toBeVisible()
    expect(screen.getByText('No clear change')).toBeVisible()
  })

  it('opens a step in the Story it belongs to', async () => {
    const source = {
      path: 'server.mjs',
      startLine: 42,
      startColumn: 1,
      endLine: null,
      endColumn: null,
      symbol: null,
      language: null,
      resolution: 'direct' as const,
      resolvedBy: null,
      fileHash: null,
    }
    mockCompare.mockResolvedValue(
      comparison([row('audit', { before: null, after: runs('after-audit', { source }) })]),
    )
    const onOpenStep = vi.fn()
    const { user } = await open(second, onOpenStep)
    await user.click(await screen.findByRole('button', { name: 'After: server.mjs:42' }))
    expect(onOpenStep).toHaveBeenCalledWith('second', 'after-audit')
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument())
  })

  it('compares again when another Story is chosen and refuses the same one', async () => {
    const { user } = await open(third)
    await user.selectOptions(screen.getByLabelText('Before'), 'first')
    await waitFor(() => expect(mockCompare).toHaveBeenLastCalledWith('first', 'third'))
    await user.selectOptions(screen.getByLabelText('Before'), 'third')
    expect(screen.getByText('Choose two different Stories.')).toBeVisible()
    expect(mockCompare).toHaveBeenCalledTimes(2)
  })

  it('explains a removed Story and a failed comparison', async () => {
    mockCompare.mockResolvedValueOnce(null)
    const { user } = await open(third)
    expect(await screen.findByRole('alert')).toHaveTextContent('no longer stored')
    mockCompare.mockRejectedValueOnce('store failed')
    await user.selectOptions(screen.getByLabelText('Before'), 'first')
    await waitFor(() => expect(screen.getByRole('alert')).toHaveTextContent('store failed'))
  })
})
