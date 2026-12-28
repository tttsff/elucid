import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { VoiceModeCard } from './VoiceModeCard'

describe('VoiceModeCard', () => {
  it('offers voice mode from the start screen', () => {
    const onOpen = vi.fn()
    render(<VoiceModeCard onOpen={onOpen} />)
    expect(screen.getByRole('heading', { name: 'Talk to Elucid' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open voice mode' }))
    expect(onOpen).toHaveBeenCalledOnce()
  })
})
