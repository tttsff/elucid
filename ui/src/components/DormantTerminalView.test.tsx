import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DormantTerminalView } from './DormantTerminalView'

describe('DormantTerminalView', () => {
  it('shows history without a PTY and starts at saved cwd or project root', () => {
    const onStart = vi.fn()
    const onClear = vi.fn()
    render(
      <DormantTerminalView
        tab={{ id: 'term-1', title: 'Terminal 1', cwd: '', history: { data: 'one\ntwo', savedAtMs: 1 } }}
        projectRoot="/project"
        onStart={onStart}
        onClear={onClear}
      />,
    )
    expect(screen.getByText(/no shell is running/)).toBeInTheDocument()
    expect(screen.getByText(/one/)).toBeInTheDocument()
    expect(screen.queryByRole('textbox', { name: 'Terminal input' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: 'Start shell' }))
    expect(onStart).toHaveBeenCalledWith('/project')
    fireEvent.click(screen.getByRole('button', { name: 'Start and clear history' }))
    expect(onClear).toHaveBeenCalledWith('term-1')
  })
})
