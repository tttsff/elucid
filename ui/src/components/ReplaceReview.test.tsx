import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ReplaceReview } from './ReplaceReview'
import type { ReplacePlan } from '../types'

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

describe('ReplaceReview', () => {
  it('shows literal scope and supports apply, undo and cancel', () => {
    const onApply = vi.fn()
    const onUndo = vi.fn()
    const onCancel = vi.fn()
    render(<ReplaceReview plan={plan} busy={false} onApply={onApply} onUndo={onUndo} onCancel={onCancel} />)
    expect(screen.getByText(/2 matches in 1 files/)).toBeInTheDocument()
    expect(screen.getByText(/Only literal matching/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Apply replace' }))
    expect(onApply).toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(onUndo).toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(onCancel).toHaveBeenCalled()
  })
})
