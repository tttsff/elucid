import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { ProblemsPanel, type ProblemItem } from './ProblemsPanel'

const items: ProblemItem[] = [
  {
    path: 'a.ts',
    diagnostic: {
      uri: 'file:///repo/a.ts',
      message: 'Type error',
      severity: 1,
      range: {
        start: { line: 0, character: 0 },
        end: { line: 0, character: 1 },
      },
    },
  },
  {
    path: 'a.ts',
    diagnostic: {
      uri: 'file:///repo/a.ts',
      message: 'Warning',
      severity: 2,
    },
  },
]

describe('ProblemsPanel', () => {
  it('filters and reveals a diagnostic', async () => {
    const onReveal = vi.fn()
    render(<ProblemsPanel items={items} onReveal={onReveal} />)
    await userEvent.selectOptions(
      screen.getByLabelText('Filter problems by severity'),
      '2',
    )
    expect(screen.queryByText('Type error')).not.toBeInTheDocument()
    await userEvent.click(screen.getByRole('button', { name: /Reveal Warning/ }))
    expect(onReveal).toHaveBeenCalledWith(items[1])
  })
})
