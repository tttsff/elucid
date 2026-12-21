import { useCallback, useState } from 'react'

export type BottomPanelLayout = {
  open: boolean
  activeTab: string
  height: number
  maximized: boolean
}

export const BOTTOM_PANEL_LAYOUT_STORAGE_KEY = 'engine.workspace.bottomPanel.v1'

export const BOTTOM_PANEL_DEFAULT_HEIGHT = 245
export const BOTTOM_PANEL_MIN_HEIGHT = 140
export const BOTTOM_PANEL_MAX_HEIGHT_RATIO = 0.8

export function clampBottomPanelHeight(
  height: number,
  containerHeight: number,
): number {
  const safeHeight = Number.isFinite(height)
    ? height
    : BOTTOM_PANEL_DEFAULT_HEIGHT
  const safeContainer = Number.isFinite(containerHeight)
    ? Math.max(0, containerHeight)
    : Number.POSITIVE_INFINITY
  const max = Math.max(
    BOTTOM_PANEL_MIN_HEIGHT,
    safeContainer * BOTTOM_PANEL_MAX_HEIGHT_RATIO,
  )
  return Math.min(Math.max(safeHeight, BOTTOM_PANEL_MIN_HEIGHT), max)
}

function firstTabId(tabIds: string[]): string {
  return tabIds.length > 0 ? tabIds[0] : ''
}

function defaultLayout(activeTab: string): BottomPanelLayout {
  return {
    open: false,
    activeTab,
    height: BOTTOM_PANEL_DEFAULT_HEIGHT,
    maximized: false,
  }
}

export function loadBottomPanelLayout(tabIds: string[]): BottomPanelLayout {
  const next = defaultLayout(firstTabId(tabIds))
  try {
    const raw = window.localStorage.getItem(BOTTOM_PANEL_LAYOUT_STORAGE_KEY)
    if (!raw) return next
    const stored = JSON.parse(raw) as unknown
    if (!stored || typeof stored !== 'object') return next
    const record = stored as Record<string, unknown>
    if (typeof record.open === 'boolean') next.open = record.open
    if (
      typeof record.activeTab === 'string' &&
      tabIds.includes(record.activeTab)
    ) {
      next.activeTab = record.activeTab
    }
    if (typeof record.height === 'number' && Number.isFinite(record.height)) {
      next.height = Math.max(record.height, BOTTOM_PANEL_MIN_HEIGHT)
    }
    if (typeof record.maximized === 'boolean') next.maximized = record.maximized
  } catch {
    // A corrupt or unavailable layout falls back to the default panel.
  }
  return next
}

export function saveBottomPanelLayout(layout: BottomPanelLayout): void {
  try {
    window.localStorage.setItem(
      BOTTOM_PANEL_LAYOUT_STORAGE_KEY,
      JSON.stringify({
        open: layout.open,
        activeTab: layout.activeTab,
        height: layout.height,
        maximized: layout.maximized,
      }),
    )
  } catch {
    // The current layout still applies for this session when storage fails.
  }
}

export function useBottomPanelLayout(tabIds: string[]): {
  layout: BottomPanelLayout
  setLayout: (next: BottomPanelLayout) => void
  toggle: () => void
  openTab: (id: string) => void
} {
  const [layout, setLayoutState] = useState<BottomPanelLayout>(() =>
    loadBottomPanelLayout(tabIds),
  )

  const setLayout = useCallback(
    (next: BottomPanelLayout) => {
      const resolved: BottomPanelLayout = {
        open: typeof next.open === 'boolean' ? next.open : layout.open,
        activeTab: tabIds.includes(next.activeTab)
          ? next.activeTab
          : firstTabId(tabIds),
        height: clampBottomPanelHeight(next.height, Number.POSITIVE_INFINITY),
        maximized:
          typeof next.maximized === 'boolean'
            ? next.maximized
            : layout.maximized,
      }
      setLayoutState(resolved)
      saveBottomPanelLayout(resolved)
    },
    [tabIds, layout],
  )

  const toggle = useCallback(() => {
    setLayout({ ...layout, open: !layout.open })
  }, [layout, setLayout])

  const openTab = useCallback(
    (id: string) => {
      setLayout({ ...layout, open: true, activeTab: id })
    },
    [layout, setLayout],
  )

  return { layout, setLayout, toggle, openTab }
}
