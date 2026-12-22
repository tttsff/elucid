import { render, screen } from '@testing-library/react'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import {
  BOTTOM_PANEL_DEFAULT_HEIGHT,
  BOTTOM_PANEL_MIN_HEIGHT,
  type BottomPanelLayout,
} from './bottomPanelLayout'
import { BottomPanel, type BottomPanelTab } from './BottomPanel'

// Same helper/pattern as src/a11y.test.tsx.
async function expectNoViolations() {
  const results = await axe.run(document.body, {
    rules: {
      // jsdom has no layout/paint engine, so colour contrast cannot be computed here.
      'color-contrast': { enabled: false },
      region: { enabled: false },
    },
  })
  const messages = results.violations.map(
    (violation) =>
      `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
        .slice(0, 2)
        .map((node) => node.html)
        .join(' | ')}`,
  )
  expect(messages, messages.join('\n')).toEqual([])
}

vi.spyOn(Element.prototype, 'getBoundingClientRect').mockReturnValue(
  new DOMRect(0, 0, 800, 1000),
)

const tabs: BottomPanelTab[] = [
  { id: 'terminal', label: 'Terminal', content: <p>No terminals are open.</p> },
  { id: 'tests', label: 'Tests', content: <p>Test results</p> },
]

function layout(overrides: Partial<BottomPanelLayout> = {}): BottomPanelLayout {
  return {
    open: true,
    activeTab: 'terminal',
    height: BOTTOM_PANEL_DEFAULT_HEIGHT,
    maximized: false,
    ...overrides,
  }
}

describe('BottomPanel accessibility', () => {
  it('finds no axe violations in the open panel with tabs and controls', async () => {
    render(
      <BottomPanel
        layout={layout()}
        onLayoutChange={() => undefined}
        tabs={tabs}
      />,
    )
    await screen.findByRole('region', { name: 'Bottom panel' })
    expect(
      screen.getByRole('separator', { name: 'Bottom panel height' }),
    ).toHaveAttribute('aria-valuemin', String(BOTTOM_PANEL_MIN_HEIGHT))
    await expectNoViolations()
  })

  it('finds no axe violations in the maximized panel', async () => {
    render(
      <BottomPanel
        layout={layout({ maximized: true })}
        onLayoutChange={() => undefined}
        tabs={tabs}
      />,
    )
    await screen.findByRole('region', { name: 'Bottom panel' })
    await expectNoViolations()
  })
})
