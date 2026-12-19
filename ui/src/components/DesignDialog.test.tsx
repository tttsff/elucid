import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { DesignDialog } from './DesignDialog'

describe('DesignDialog', () => {
  it('shows tokens, components and cycles the theme', async () => {
    const onCycleTheme = vi.fn()
    render(
      <DesignDialog
        open
        onOpenChange={() => undefined}
        theme="dark"
        onCycleTheme={onCycleTheme}
      />,
    )
    expect(screen.getByText('Design & components')).toBeInTheDocument()
    expect(screen.getByText(/Geist Variable/)).toBeInTheDocument()
    expect(screen.getByText('AI-generated')).toBeInTheDocument()
    expect(screen.getByText(/NAVIGATE/)).toBeInTheDocument()
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: /Cycle theme/ }))
    expect(onCycleTheme).toHaveBeenCalled()
  })
})
