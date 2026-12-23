import { useEffect, useRef, useState } from 'react'
import { fireEvent, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  BottomPanel,
  type BottomPanelProps,
  type BottomPanelTab,
} from './BottomPanel'
import {
  BOTTOM_PANEL_DEFAULT_HEIGHT,
  BOTTOM_PANEL_MIN_HEIGHT,
  type BottomPanelLayout,
} from './bottomPanelLayout'

const CONTAINER_HEIGHT = 1000
const MAX_HEIGHT = CONTAINER_HEIGHT * 0.8

const mountEvents: string[] = []

function TabContent({ id }: { id: string }) {
  useEffect(() => {
    mountEvents.push(`mount:${id}`)
    return () => {
      mountEvents.push(`unmount:${id}`)
    }
  }, [id])
  return <p>{`Content ${id}`}</p>
}

const tabs: BottomPanelTab[] = [
  { id: 'terminal', label: 'Terminal', content: <TabContent id="terminal" /> },
  { id: 'tests', label: 'Tests', content: <TabContent id="tests" /> },
]

function initialLayout(
  overrides: Partial<BottomPanelLayout> = {},
): BottomPanelLayout {
  return {
    open: true,
    activeTab: 'terminal',
    height: BOTTOM_PANEL_DEFAULT_HEIGHT,
    maximized: false,
    ...overrides,
  }
}

function renderPanel(
  overrides: Partial<BottomPanelLayout> & Partial<BottomPanelProps> = {},
) {
  const { ariaLabel, ...layoutOverrides } = overrides
  const initial = initialLayout(layoutOverrides)
  const onLayoutChange = vi.fn()

  function PanelHost() {
    const [layout, setLayout] = useState(initial)
    return (
      <div data-testid="panel-container">
        <BottomPanel
          layout={layout}
          onLayoutChange={(next) => {
            onLayoutChange(next)
            setLayout(next)
          }}
          tabs={tabs}
          ariaLabel={ariaLabel}
        />
      </div>
    )
  }

  render(<PanelHost />)
  return { onLayoutChange }
}

beforeEach(() => {
  mountEvents.length = 0
  // jsdom has no layout engine: report a fixed parent height for clamping.
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockReturnValue(
    new DOMRect(0, 0, 800, CONTAINER_HEIGHT),
  )
})

describe('BottomPanel', () => {
  it('keeps every tab content mounted and shows only the active tabpanel', () => {
    renderPanel()
    expect(screen.getByText('Content terminal')).toBeInTheDocument()
    expect(screen.getByText('Content tests')).toBeInTheDocument()
    expect(screen.getByRole('tabpanel', { name: 'Terminal' })).toBeVisible()
    const hiddenPanel = screen
      .getByText('Content tests')
      .closest('[role="tabpanel"]')
    expect(hiddenPanel).not.toBeNull()
    expect(hiddenPanel).not.toBeVisible()
    expect(mountEvents).toEqual(['mount:terminal', 'mount:tests'])
  })

  it('calls onLayoutChange with the new active id when a tab is clicked', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel()
    await user.click(screen.getByRole('tab', { name: 'Tests' }))
    expect(onLayoutChange).toHaveBeenCalledWith(
      expect.objectContaining({ activeTab: 'tests' }),
    )
    expect(screen.getByRole('tabpanel', { name: 'Tests' })).toBeVisible()
    expect(
      screen
        .getByText('Content terminal')
        .closest('[role="tabpanel"]'),
    ).not.toBeVisible()
  })

  it('closes without unmounting either tab content and hides the separator', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel()
    await user.click(screen.getByRole('button', { name: 'Close panel' }))
    expect(onLayoutChange).toHaveBeenCalledWith(
      expect.objectContaining({ open: false }),
    )
    expect(mountEvents).not.toContain('unmount:terminal')
    expect(mountEvents).not.toContain('unmount:tests')
    expect(screen.getByText('Content terminal')).toBeInTheDocument()
    expect(screen.getByText('Content tests')).toBeInTheDocument()
    expect(screen.queryByRole('separator')).toBeNull()
  })

  it('flips maximized on Maximize/Restore while preserving height', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel({ height: 320 })
    await user.click(screen.getByRole('button', { name: 'Maximize panel' }))
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ maximized: true, height: 320 }),
    )
    await user.click(screen.getByRole('button', { name: 'Restore panel' }))
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ maximized: false, height: 320 }),
    )
  })

  it('exposes the separator with orientation, value, min and max', () => {
    renderPanel()
    const separator = screen.getByRole('separator')
    expect(separator).toHaveAttribute('aria-orientation', 'horizontal')
    expect(separator).toHaveAttribute(
      'aria-valuemin',
      String(BOTTOM_PANEL_MIN_HEIGHT),
    )
    expect(separator).toHaveAttribute('aria-valuemax', String(MAX_HEIGHT))
    expect(separator).toHaveAttribute(
      'aria-valuenow',
      String(BOTTOM_PANEL_DEFAULT_HEIGHT),
    )
  })

  it('updates the height from separator keys ArrowUp/ArrowDown/Home/End', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel()
    const separator = screen.getByRole('separator')
    separator.focus()
    await user.keyboard('{ArrowUp}')
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: BOTTOM_PANEL_DEFAULT_HEIGHT + 16 }),
    )
    await user.keyboard('{ArrowDown}')
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: BOTTOM_PANEL_DEFAULT_HEIGHT }),
    )
    await user.keyboard('{Home}')
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: BOTTOM_PANEL_MIN_HEIGHT }),
    )
    await user.keyboard('{End}')
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: MAX_HEIGHT }),
    )
  })

  it('toggles maximize on separator double-click', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel()
    await user.dblClick(screen.getByRole('separator'))
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ maximized: true }),
    )
    await user.dblClick(screen.getByRole('separator'))
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ maximized: false }),
    )
  })

  it('clamps a pointer drag past the minimum and the maximum', () => {
    const { onLayoutChange } = renderPanel()
    const separator = screen.getByRole('separator')
    fireEvent.pointerDown(separator, { pointerId: 1, clientY: 500 })
    fireEvent.pointerMove(separator, { pointerId: 1, clientY: 900 })
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: BOTTOM_PANEL_MIN_HEIGHT }),
    )
    fireEvent.pointerMove(separator, { pointerId: 1, clientY: -1000 })
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ height: MAX_HEIGHT }),
    )
    fireEvent.pointerUp(separator, { pointerId: 1 })
    fireEvent.pointerMove(separator, { pointerId: 1, clientY: 0 })
    expect(onLayoutChange).toHaveBeenCalledTimes(2)
  })

  it('clamps a persisted oversized height in the rendered inline style', () => {
    // The layout store persists `Math.max(record.height, MIN)`, so an
    // oversized persisted height must be clamped to 80% on render.
    renderPanel({ height: 5000 })
    const panel = screen.getByRole('region', { name: 'Bottom panel' })
    expect(panel).toHaveStyle({ height: `${MAX_HEIGHT}px` })
  })

  it('uses the default accessible name and honours ariaLabel', () => {
    renderPanel()
    expect(screen.getByRole('region', { name: 'Bottom panel' })).toBeInTheDocument()
    renderPanel({ ariaLabel: 'Terminal panel' })
    expect(
      screen.getByRole('region', { name: 'Terminal panel' }),
    ).toBeInTheDocument()
  })

  it('moves and activates tabs with ArrowLeft/ArrowRight/Home/End', async () => {
    const user = userEvent.setup()
    const { onLayoutChange } = renderPanel()
    const terminalTab = screen.getByRole('tab', { name: 'Terminal' })
    const testsTab = screen.getByRole('tab', { name: 'Tests' })
    terminalTab.focus()
    await user.keyboard('{ArrowRight}')
    expect(testsTab).toHaveAttribute('aria-selected', 'true')
    expect(testsTab).toHaveFocus()
    expect(onLayoutChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ activeTab: 'tests' }),
    )
    await user.keyboard('{ArrowLeft}')
    expect(terminalTab).toHaveAttribute('aria-selected', 'true')
    expect(terminalTab).toHaveFocus()
    await user.keyboard('{End}')
    expect(testsTab).toHaveAttribute('aria-selected', 'true')
    expect(testsTab).toHaveFocus()
    await user.keyboard('{Home}')
    expect(terminalTab).toHaveAttribute('aria-selected', 'true')
    expect(terminalTab).toHaveFocus()
    await user.keyboard('{ArrowLeft}')
    expect(testsTab).toHaveAttribute('aria-selected', 'true')
    expect(testsTab).toHaveFocus()
    await user.keyboard('{ArrowRight}')
    expect(terminalTab).toHaveAttribute('aria-selected', 'true')
    expect(terminalTab).toHaveFocus()
  })

  it('restores focus to the opener when the panel closes', async () => {
    const user = userEvent.setup()

    function FocusHost() {
      const [layout, setLayout] = useState(
        initialLayout({ open: false }),
      )
      return (
        <div>
          <button
            type="button"
            onClick={() => setLayout({ ...layout, open: true })}
          >
            Open panel
          </button>
          <div data-testid="panel-container">
            <BottomPanel
              layout={layout}
              onLayoutChange={setLayout}
              tabs={tabs}
            />
          </div>
        </div>
      )
    }

    render(<FocusHost />)
    const opener = screen.getByRole('button', { name: 'Open panel' })
    await user.click(opener)
    await user.click(
      await screen.findByRole('button', { name: 'Close panel' }),
    )
    expect(opener).toHaveFocus()
  })

  it('chooses the visible fallback when the opener becomes hidden', async () => {
    const user = userEvent.setup()

    function HiddenOpenerHost() {
      const [layout, setLayout] = useState(
        initialLayout({ open: false }),
      )
      const [openerHidden, setOpenerHidden] = useState(false)
      const fallbackRef = useRef<HTMLButtonElement | null>(null)
      return (
        <div>
          <button
            type="button"
            hidden={openerHidden}
            onClick={() => setLayout({ ...layout, open: true })}
          >
            Open panel
          </button>
          <button
            type="button"
            onClick={() => setOpenerHidden(true)}
          >
            Hide opener
          </button>
          <button ref={fallbackRef} type="button">
            Visible fallback
          </button>
          <BottomPanel
            layout={layout}
            onLayoutChange={setLayout}
            tabs={tabs}
            focusReturnRef={fallbackRef}
          />
        </div>
      )
    }

    render(<HiddenOpenerHost />)
    await user.click(screen.getByRole('button', { name: 'Open panel' }))
    await user.click(screen.getByRole('button', { name: 'Hide opener' }))
    await user.click(
      await screen.findByRole('button', { name: 'Close panel' }),
    )
    expect(
      screen.getByRole('button', { name: 'Visible fallback' }),
    ).toHaveFocus()
  })

  it('does not steal focus when the panel closes from outside', async () => {
    const user = userEvent.setup()

    function NoStealHost() {
      const [layout, setLayout] = useState(initialLayout())
      return (
        <div>
          <button
            type="button"
            onClick={() => setLayout({ ...layout, open: false })}
          >
            Close externally
          </button>
          <BottomPanel
            layout={layout}
            onLayoutChange={setLayout}
            tabs={tabs}
          />
        </div>
      )
    }

    render(<NoStealHost />)
    const external = screen.getByRole('button', {
      name: 'Close externally',
    })
    await user.click(external)
    expect(external).toHaveFocus()
  })
})
