import { useEffect, useRef, useState } from 'react'
import type {
  KeyboardEvent as ReactKeyboardEvent,
  PointerEvent as ReactPointerEvent,
  ReactNode,
} from 'react'
import { Maximize2, Minimize2, X } from 'lucide-react'
import {
  BOTTOM_PANEL_MIN_HEIGHT,
  clampBottomPanelHeight,
  type BottomPanelLayout,
} from './bottomPanelLayout'

export type BottomPanelTab = {
  id: string
  label: string
  content: ReactNode
}

export type BottomPanelProps = {
  layout: BottomPanelLayout
  onLayoutChange: (next: BottomPanelLayout) => void
  tabs: BottomPanelTab[]
  ariaLabel?: string
}

const KEYBOARD_HEIGHT_STEP = 16

function tabDomId(id: string): string {
  return `bottom-panel-tab-${id}`
}

function panelDomId(id: string): string {
  return `bottom-panel-panel-${id}`
}

export function BottomPanel({
  layout,
  onLayoutChange,
  tabs,
  ariaLabel = 'Bottom panel',
}: BottomPanelProps) {
  const sectionRef = useRef<HTMLElement | null>(null)
  const dragRef = useRef<{
    pointerId: number
    startY: number
    startHeight: number
  } | null>(null)
  const [containerHeight, setContainerHeight] = useState(0)

  useEffect(() => {
    const parent = sectionRef.current?.parentElement
    if (!parent) return
    const measure = () => setContainerHeight(parent.getBoundingClientRect().height)
    measure()
    if (typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(measure)
    observer.observe(parent)
    return () => observer.disconnect()
  }, [])

  const maxHeight = clampBottomPanelHeight(
    Number.MAX_SAFE_INTEGER,
    containerHeight,
  )

  function setHeight(height: number) {
    onLayoutChange({
      ...layout,
      height: clampBottomPanelHeight(height, containerHeight),
    })
  }

  function handleSeparatorKeyDown(event: ReactKeyboardEvent<HTMLElement>) {
    if (event.key === 'ArrowUp') {
      event.preventDefault()
      setHeight(layout.height + KEYBOARD_HEIGHT_STEP)
    } else if (event.key === 'ArrowDown') {
      event.preventDefault()
      setHeight(layout.height - KEYBOARD_HEIGHT_STEP)
    } else if (event.key === 'Home') {
      event.preventDefault()
      setHeight(BOTTOM_PANEL_MIN_HEIGHT)
    } else if (event.key === 'End') {
      event.preventDefault()
      setHeight(maxHeight)
    }
  }

  function handleSeparatorPointerDown(event: ReactPointerEvent<HTMLElement>) {
    if (event.button !== 0) return
    dragRef.current = {
      pointerId: event.pointerId,
      startY: event.clientY,
      startHeight: layout.height,
    }
    event.currentTarget.setPointerCapture?.(event.pointerId)
  }

  function handleSeparatorPointerMove(event: ReactPointerEvent<HTMLElement>) {
    const drag = dragRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    setHeight(drag.startHeight - (event.clientY - drag.startY))
  }

  function handleSeparatorPointerEnd(event: ReactPointerEvent<HTMLElement>) {
    const drag = dragRef.current
    if (!drag || drag.pointerId !== event.pointerId) return
    dragRef.current = null
    event.currentTarget.releasePointerCapture?.(event.pointerId)
  }

  return (
    <section
      ref={sectionRef}
      className={`bottom-panel${layout.maximized ? ' is-maximized' : ''}`}
      aria-label={ariaLabel}
      hidden={!layout.open}
      style={
        layout.maximized
          ? undefined
          : { height: clampBottomPanelHeight(layout.height, containerHeight) }
      }
    >
      <div
        className="bottom-panel-separator"
        role="separator"
        tabIndex={0}
        aria-label="Bottom panel height"
        aria-orientation="horizontal"
        aria-valuemin={BOTTOM_PANEL_MIN_HEIGHT}
        aria-valuemax={maxHeight}
        aria-valuenow={clampBottomPanelHeight(layout.height, containerHeight)}
        hidden={!layout.open}
        onKeyDown={handleSeparatorKeyDown}
        onDoubleClick={() =>
          onLayoutChange({ ...layout, maximized: !layout.maximized })
        }
        onPointerDown={handleSeparatorPointerDown}
        onPointerMove={handleSeparatorPointerMove}
        onPointerUp={handleSeparatorPointerEnd}
        onPointerCancel={handleSeparatorPointerEnd}
      />
      <header className="bottom-panel-head">
        <div
          className="bottom-panel-tabs"
          role="tablist"
          aria-label="Bottom panel tabs"
        >
          {tabs.map((tab) => {
            const active = tab.id === layout.activeTab
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                id={tabDomId(tab.id)}
                aria-selected={active}
                aria-controls={panelDomId(tab.id)}
                tabIndex={active ? 0 : -1}
                className={`bottom-panel-tab${active ? ' is-active' : ''}`}
                onClick={() => onLayoutChange({ ...layout, activeTab: tab.id })}
              >
                {tab.label}
              </button>
            )
          })}
        </div>
        <div className="bottom-panel-actions">
          <button
            type="button"
            className="editor-icon-button bottom-panel-maximize"
            aria-label={layout.maximized ? 'Restore panel' : 'Maximize panel'}
            onClick={() =>
              onLayoutChange({ ...layout, maximized: !layout.maximized })
            }
          >
            {layout.maximized ? (
              <Minimize2 size={14} aria-hidden="true" />
            ) : (
              <Maximize2 size={14} aria-hidden="true" />
            )}
          </button>
          <button
            type="button"
            className="editor-icon-button bottom-panel-close"
            aria-label="Close panel"
            onClick={() => onLayoutChange({ ...layout, open: false })}
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      </header>
      <div className="bottom-panel-body">
        {tabs.map((tab) => (
          <div
            key={tab.id}
            id={panelDomId(tab.id)}
            role="tabpanel"
            aria-labelledby={tabDomId(tab.id)}
            tabIndex={0}
            className="bottom-panel-tabpanel"
            hidden={tab.id !== layout.activeTab}
          >
            {tab.content}
          </div>
        ))}
      </div>
    </section>
  )
}
