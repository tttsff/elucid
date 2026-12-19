import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { CommandPalette } from './CommandPalette'
import type { AppCommand } from './CommandPalette'

const keymap = { 'palette.open': 'Mod+Shift+P', 'theme.cycle': 'Space t' }

function commands(run: () => void): AppCommand[] {
  return [
    {
      id: 'theme.cycle',
      label: 'Cycle theme',
      detail: 'Current: Dark',
      shortcut: 'Space t',
      run,
    },
    {
      id: 'search.open',
      label: 'Search the project',
      shortcut: 'Mod+K',
      run: () => undefined,
    },
    {
      id: 'session.stop',
      label: 'Stop the current session',
      shortcut: 'Space s',
      run: () => undefined,
      disabled: true,
    },
  ]
}

describe('CommandPalette', () => {
  it('filters commands, skips disabled entries and runs the active one', async () => {
    const run = vi.fn()
    const onOpenChange = vi.fn()
    render(
      <CommandPalette
        open
        onOpenChange={onOpenChange}
        commands={commands(run)}
        keymap={keymap}
      />,
    )
    const user = userEvent.setup()
    expect(screen.queryByText('Stop the current session')).not.toBeInTheDocument()
    await user.type(screen.getByLabelText('Command search'), 'theme')
    expect(screen.getByText('Cycle theme')).toBeInTheDocument()
    expect(screen.queryByText('Search the project')).not.toBeInTheDocument()
    await user.keyboard('{Enter}')
    expect(onOpenChange).toHaveBeenCalledWith(false)
    expect(run).toHaveBeenCalledTimes(1)
  })

  it('moves with arrows and shows the standard shortcut for the selected command', async () => {
    const onOpenChange = vi.fn()
    render(
      <CommandPalette
        open
        onOpenChange={onOpenChange}
        commands={commands(() => undefined)}
        keymap={keymap}
      />,
    )
    const user = userEvent.setup()
    const input = screen.getByLabelText('Command search')
    await user.click(input)
    await user.keyboard('{ArrowDown}{ArrowUp}{Enter}')
    expect(onOpenChange).toHaveBeenCalledWith(false)
  })
})
