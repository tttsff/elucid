import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ChangeSetReview } from './ChangeSetReview'
import type { AgentChangeSetView } from '../types'

const view: AgentChangeSetView = {
  proposalId: 'patch-1',
  path: 'src/a.ts',
  baseHash: 'base',
  create: false,
  format: { bom: false, lineEnding: 'lf', finalNewline: false },
  hunks: [
    { id: 'hunk-1', old: 'one', new: 'ONE' },
    { id: 'hunk-2', old: 'two', new: 'TWO' },
  ],
  secretWarning: false,
}

describe('ChangeSetReview', () => {
  it('applies only selected hunks and supports deny', () => {
    const onDecision = vi.fn()
    render(<ChangeSetReview view={view} busy={false} onDecision={onDecision} />)
    const boxes = screen.getAllByRole('checkbox')
    fireEvent.click(boxes[1])
    fireEvent.click(screen.getByRole('button', { name: 'Apply selected' }))
    expect(onDecision).toHaveBeenCalledWith({ apply: { hunkIds: ['hunk-1'] } })
    fireEvent.click(screen.getByRole('button', { name: 'Deny' }))
    expect(onDecision).toHaveBeenCalledWith('deny')
  })
})
