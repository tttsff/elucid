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
      'no runtime adapter is registered',
    ]) {
      expect(text).toContain(expected)
    }
  })

  it('keeps the full readable status on the compact summary', () => {
    render(<CapabilityBadge capabilities={capabilitiesFixture()} error={null} />)
    const summary = screen
      .getByText('Capabilities')
      .closest('summary') as HTMLElement
    expect(summary).toHaveAccessibleName('Capabilities launch detected')
    expect(summary).toHaveAttribute('title', 'Capabilities launch detected')
  })

  it('shows unavailable capabilities with the loading and error states', () => {
    const { rerender } = render(<CapabilityBadge capabilities={null} error={null} />)
    expect(screen.getByText('Capabilities loading')).toBeInTheDocument()
    rerender(<CapabilityBadge capabilities={capabilitiesFixture()} error="not available" />)
    expect(screen.getByText('Capabilities unavailable')).toBeInTheDocument()
  })

  it('shows attached agent identity, version and pid', () => {
    const capabilities = capabilitiesFixture()
    render(
      <CapabilityBadge
        capabilities={{
          ...capabilities,
          agents: [{ agentId: 'engine-jvm', agentVersion: '0.1.0', protocolVersion: 1, pid: 42 }],
        }}
        error={null}
      />,
    )
    expect(document.body.textContent).toContain('engine-jvm 0.1.0 (protocol 1, pid 42)')
  })

  it('shows registered adapter identity and version', () => {
    const capabilities = capabilitiesFixture()
    render(
      <CapabilityBadge
        capabilities={{
          ...capabilities,
          runtimeAdapters: [
            { adapterId: 'jvm', version: '0.1.0', state: 'available', reason: 'runtime ready' },
          ],
        }}
        error={null}
      />,
    )
    expect(document.body.textContent).toContain('jvm 0.1.0: available (runtime ready)')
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
  it('shows browser adapter identity and version separately from runtime adapters', () => {
    const capabilities = capabilitiesFixture()
    render(
      <CapabilityBadge
        capabilities={{
          ...capabilities,
          browserAdapters: [
            { adapterId: 'react', version: '0.1.0', state: 'available', reason: 'browser adapter script is available' },
          ],
        }}
        error={null}
      />,
    )
    expect(document.body.textContent).toContain(
      'react 0.1.0: available (browser adapter script is available)',
    )
  })

})
