import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { describe, expect, it } from 'vitest'
import type { AgentUsage } from '../types'
import { AgentUsageMeter } from './AgentUsageMeter'

function usage(overrides: Partial<AgentUsage> = {}): AgentUsage {
  return {
    sessionId: 'session-1',
    requests: 2,
    reportedInputTokens: 20_000,
    reportedOutputTokens: 500,
    estimatedInputTokens: 0,
    estimatedOutputTokens: 0,
    incompleteRequests: 0,
    unrecordedReplies: 0,
    latest: {
      model: 'model-a',
      contextTokens: 32_000,
      inputTokens: 12_160,
      estimated: false,
    },
    ...overrides,
  }
}

function text(container: HTMLElement): string {
  return (container.textContent ?? '').replace(/\s+/g, ' ')
}

describe('AgentUsageMeter', () => {
  it('shows exact provider numbers without hedging and never a price', async () => {
    const { container } = render(<AgentUsageMeter usage={usage()} />)
    expect(text(container)).toContain('38% full · 12,160 of 32,000')
    expect(text(container)).toContain('Session 20,500 tokens')
    expect(text(container)).not.toMatch(/about|estimate|incomplete|[$€]/i)
    await userEvent.click(screen.getByText('Context', { exact: false, selector: '.agent-usage-item' }))
    expect(screen.getByText('20,000 reported by the provider')).toBeVisible()
    expect((await axe.run(container)).violations).toEqual([])
  })

  it('labels estimates in the summary and keeps them apart in the details', () => {
    const { container } = render(
      <AgentUsageMeter
        usage={usage({
          estimatedInputTokens: 3_000,
          estimatedOutputTokens: 40,
          latest: {
            model: 'model-a',
            contextTokens: 32_000,
            inputTokens: 3_000,
            estimated: true,
          },
        })}
      />,
    )
    expect(text(container)).toContain('about 9% full · 3,000 of 32,000 (estimate)')
    expect(text(container)).toContain('about 23,540 tokens (includes estimates)')
    expect(text(container)).toContain(
      '20,000 reported by the provider + about 3,000 estimated by Elucid',
    )
  })

  it('says not known instead of zero when nothing can be counted', () => {
    const { container } = render(
      <AgentUsageMeter
        usage={usage({
          requests: 1,
          reportedInputTokens: 0,
          reportedOutputTokens: 0,
          incompleteRequests: 1,
          latest: {
            model: 'model-a',
            contextTokens: 32_000,
            inputTokens: null,
            estimated: false,
          },
        })}
      />,
    )
    expect(text(container)).toContain('Context not known')
    expect(text(container)).toContain('Session not known')
    expect(text(container)).toContain('unknown for 1 request and not included')
    expect(container.querySelector('.agent-usage-meter')).toBeNull()
  })

  it('explains an old session and marks its total incomplete once it continues', () => {
    const old = usage({
      requests: 0,
      reportedInputTokens: 0,
      reportedOutputTokens: 0,
      unrecordedReplies: 3,
      latest: null,
    })
    const { container, rerender } = render(<AgentUsageMeter usage={old} />)
    expect(text(container)).toBe(
      'Token usage was not recorded for the earlier replies in this session.',
    )
    rerender(<AgentUsageMeter usage={usage({ unrecordedReplies: 3 })} />)
    expect(text(container)).toContain('20,500 tokens (incomplete)')
    expect(text(container)).toContain('3 earlier replies are from before')
  })

  it('stays hidden for a new session', () => {
    const { container, rerender } = render(<AgentUsageMeter usage={null} />)
    expect(container).toBeEmptyDOMElement()
    rerender(<AgentUsageMeter usage={usage({ requests: 0, latest: null })} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('reports an overfull context honestly but keeps the bar inside its track', () => {
    const { container } = render(
      <AgentUsageMeter
        usage={usage({
          latest: {
            model: 'model-a',
            contextTokens: 8_000,
            inputTokens: 9_000,
            estimated: false,
          },
        })}
      />,
    )
    expect(text(container)).toContain('113% full · 9,000 of 8,000')
    const meter = container.querySelector('.agent-usage-meter')
    expect(meter).toHaveClass('is-warning')
    expect(meter?.firstElementChild).toHaveStyle({ width: '100%' })
  })
})
