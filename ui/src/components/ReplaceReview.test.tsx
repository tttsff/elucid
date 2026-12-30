import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ReplaceReview } from './ReplaceReview'
import type { ReplaceOutcome, ReplacePlan } from '../types'

const plan: ReplacePlan = {
  id: 'replace-1',
  query: { query: 'one', caseSensitive: false, wholeWord: false },
  replacement: '1',
  matches: [
    { path: 'src/a.ts', start: 0, end: 3 },
    { path: 'src/a.ts', start: 8, end: 11 },
  ],
  baseHashes: { 'src/a.ts': 'base' },
  baseDocuments: { 'src/a.ts': 'one two one' },
  afterHashes: { 'src/a.ts': 'after' },
}

const outcome: ReplaceOutcome = {
  documents: { 'src/a.ts': '1 two 1' },
  applied: 2,
  skipped: 0,
}

describe('ReplaceReview', () => {
  it('shows literal scope and offers apply and cancel before writing', () => {
    const onApply = vi.fn()
    const onUndo = vi.fn()
    const onCancel = vi.fn()
    render(
      <ReplaceReview
        plan={plan}
        busy={false}
        onApply={onApply}
        onUndo={onUndo}
        onCancel={onCancel}
      />,
    )
    expect(screen.getByText('2 matches in 1 file')).toBeInTheDocument()
    expect(screen.getByText(/Literal matching only/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Apply replace' }))
    expect(onApply).toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onCancel).toHaveBeenCalled()
    expect(
      screen.queryByRole('button', { name: 'Undo' }),
    ).not.toBeInTheDocument()
  })

  it('shows the outcome with undo, and the restored state after undo', () => {
    const onUndo = vi.fn()
    const onCancel = vi.fn()
    const { rerender } = render(
      <ReplaceReview
        plan={plan}
        busy={false}
        onApply={vi.fn()}
        onUndo={onUndo}
        onCancel={onCancel}
        outcome={outcome}
      />,
    )
    expect(screen.getByText(/Replaced 2 matches/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(onUndo).toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Done' }))
    expect(onCancel).toHaveBeenCalled()

    rerender(
      <ReplaceReview
        plan={plan}
        busy={false}
        onApply={vi.fn()}
        onUndo={onUndo}
        onCancel={onCancel}
        undone
      />,
    )
    expect(screen.getByText(/Restored 1 file/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Close' })).toBeInTheDocument()
  })

  it('shows an error inside the review', () => {
    render(
      <ReplaceReview
        plan={plan}
        busy={false}
        onApply={vi.fn()}
        onUndo={vi.fn()}
        onCancel={vi.fn()}
        error="stale replace plan"
      />,
    )
    expect(screen.getByRole('alert')).toHaveTextContent('stale replace plan')
  })
})
