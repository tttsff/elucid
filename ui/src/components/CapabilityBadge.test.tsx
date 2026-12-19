import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { CapabilityBadge } from './CapabilityBadge'
import { capabilitiesFixture } from '../test/fixtures'

describe('CapabilityBadge', () => {
  it('reflects the supplied capability states and reasons', () => {
    render(<CapabilityBadge capabilities={capabilitiesFixture()} error={null} />)
    expect(screen.getByText('Capabilities')).toBeInTheDocument()
    const text = document.body.textContent ?? ''
    for (const expected of [
      'Reading ready',
      'Launch detected',
      'Preview available',
      'Recorder pending',
      'AI not configured',
      'No runtime adapters ship in M2',
    ]) {
      expect(text).toContain(expected)
    }
  })

  it('shows unavailable capabilities with the loading and error states', () => {
    const { rerender } = render(<CapabilityBadge capabilities={null} error={null} />)
    expect(screen.getByText('Capabilities loading')).toBeInTheDocument()
    rerender(<CapabilityBadge capabilities={capabilitiesFixture()} error="not available" />)
    expect(screen.getByText('Capabilities unavailable')).toBeInTheDocument()
  })

  it('shows a failure state for the recorder', () => {
    const capabilities = capabilitiesFixture()
    render(
      <CapabilityBadge
        capabilities={{
          ...capabilities,
          recorder: { state: 'failed', reason: 'the preview could not reach the target application' },
        }}
        error={null}
      />,
    )
    expect(document.body.textContent).toContain('Recorder failed')
  })
})
