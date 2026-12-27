import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { HunkReview } from './HunkReview'
import type { AgentChangeSetView } from '../types'

const view: AgentChangeSetView = {
  proposalId: 'patch-1',
  path: 'src/a.ts',
  baseHash: 'base',
  create: false,
  format: { bom: true, lineEnding: 'crlf', finalNewline: true },
  hunks: [
    { id: 'hunk-1', old: 'one', new: 'ONE' },
    { id: 'hunk-2', old: 'two', new: 'TWO' },
  ],
  secretWarning: true,
}

describe('HunkReview', () => {
  it('supports one-of-two, accept all, deny all and interrupted state', () => {
    const onDecision = vi.fn()
    render(<HunkReview view={view} busy={false} onDecision={onDecision} />)
    expect(screen.getByText(/BOM/)).toBeInTheDocument()
    expect(screen.getByText(/Possible secret/)).toBeInTheDocument()
    fireEvent.click(screen.getAllByRole('checkbox')[1])
    fireEvent.click(screen.getByRole('button', { name: 'Apply selected' }))
    expect(onDecision).toHaveBeenCalledWith({ apply: { hunkIds: ['hunk-1'] } })
    fireEvent.click(screen.getByRole('button', { name: 'Accept all' }))
    expect(onDecision).toHaveBeenCalledWith({ apply: { hunkIds: ['hunk-1', 'hunk-2'] } })
    fireEvent.click(screen.getByRole('button', { name: 'Deny all' }))
    expect(onDecision).toHaveBeenCalledWith('deny')
  })

  it('disables decisions when interrupted and shows result counts', () => {
    render(
      <HunkReview
        view={view}
        busy={false}
        interrupted
        result={{ status: 'applied', applied: 1, rejected: 1, secretWarning: true }}
        onDecision={vi.fn()}
      />,
    )
    expect(screen.getByText(/Interrupted by application exit/)).toBeInTheDocument()
    expect(screen.getByText(/1 applied, 1 rejected/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Apply selected' })).toBeDisabled()
  })
})
