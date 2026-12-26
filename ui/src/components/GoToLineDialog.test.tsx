import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { GoToLineDialog } from './GoToLineDialog'

describe('GoToLineDialog', () => {
  it('reveals the requested line and column', async () => {
    const onReveal = vi.fn()
    const onClose = vi.fn()
    render(<GoToLineDialog open onClose={onClose} onReveal={onReveal} />)
    const inputs = screen.getAllByRole('spinbutton')
    await userEvent.clear(inputs[0])
    await userEvent.type(inputs[0], '4')
    await userEvent.clear(inputs[1])
    await userEvent.type(inputs[1], '3')
    await userEvent.click(screen.getByRole('button', { name: 'Go to line' }))
    expect(onReveal).toHaveBeenCalledWith(4, 3)
    expect(onClose).toHaveBeenCalled()
  })
})
