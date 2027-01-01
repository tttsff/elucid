import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { ElucidPanel } from './ElucidPanel'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn().mockResolvedValue([]),
}))

describe('ElucidPanel', () => {
  it('shows the Elucid computer-use label', () => {
    render(<ElucidPanel />)
    expect(screen.getByText('Computer Use (Elucid)')).toBeInTheDocument()
    expect(screen.getByLabelText('Computer Use Elucid')).toBeInTheDocument()
  })
})
