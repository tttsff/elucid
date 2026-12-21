import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it } from 'vitest'
import {
  BOTTOM_PANEL_DEFAULT_HEIGHT,
  BOTTOM_PANEL_LAYOUT_STORAGE_KEY,
  BOTTOM_PANEL_MIN_HEIGHT,
  clampBottomPanelHeight,
  loadBottomPanelLayout,
  saveBottomPanelLayout,
  useBottomPanelLayout,
  type BottomPanelLayout,
} from './bottomPanelLayout'

function defaultLayout(activeTab: string): BottomPanelLayout {
  return {
    open: false,
    activeTab,
    height: BOTTOM_PANEL_DEFAULT_HEIGHT,
    maximized: false,
  }
}

beforeEach(() => {
  window.localStorage.clear()
})

describe('loadBottomPanelLayout', () => {
  it('returns closed, first tab active, 245 px and not maximized when storage is missing or corrupt', () => {
    const corrupt = [
      '',
      'not json',
      'null',
      '[]',
      '"text"',
      '{"open":"yes","activeTab":7,"height":"tall","maximized":1}',
    ]
    expect(loadBottomPanelLayout(['terminal', 'tests'])).toEqual(
      defaultLayout('terminal'),
    )
    for (const raw of corrupt) {
      window.localStorage.setItem(BOTTOM_PANEL_LAYOUT_STORAGE_KEY, raw)
      expect(loadBottomPanelLayout(['terminal', 'tests'])).toEqual(
        defaultLayout('terminal'),
      )
    }
  })

  it('falls back to the first tab when the stored active tab is missing from tabIds', () => {
    window.localStorage.setItem(
      BOTTOM_PANEL_LAYOUT_STORAGE_KEY,
      JSON.stringify({
        open: true,
        activeTab: 'tests',
        height: 320,
        maximized: true,
      }),
    )
    expect(loadBottomPanelLayout(['terminal'])).toEqual({
      open: true,
      activeTab: 'terminal',
      height: 320,
      maximized: true,
    })
  })

  it('uses the versioned storage key from the brief', () => {
    expect(BOTTOM_PANEL_LAYOUT_STORAGE_KEY).toBe('engine.workspace.bottomPanel.v1')
  })
})

describe('clampBottomPanelHeight', () => {
  it('clamps below the 140 px minimum', () => {
    expect(clampBottomPanelHeight(40, 1000)).toBe(BOTTOM_PANEL_MIN_HEIGHT)
    expect(BOTTOM_PANEL_MIN_HEIGHT).toBe(140)
  })

  it('clamps above 80% of the container height', () => {
    expect(clampBottomPanelHeight(5000, 1000)).toBe(800)
    expect(BOTTOM_PANEL_DEFAULT_HEIGHT).toBe(245)
  })

  it('leaves an in-range height unchanged', () => {
    expect(clampBottomPanelHeight(300, 1000)).toBe(300)
    expect(clampBottomPanelHeight(BOTTOM_PANEL_DEFAULT_HEIGHT, 1000)).toBe(245)
  })
})

describe('saveBottomPanelLayout', () => {
  it('round-trips open/active/height/maximized under the storage key', () => {
    const layout: BottomPanelLayout = {
      open: true,
      activeTab: 'tests',
      height: 320,
      maximized: true,
    }
    saveBottomPanelLayout(layout)
    expect(
      window.localStorage.getItem(BOTTOM_PANEL_LAYOUT_STORAGE_KEY),
    ).toBeTruthy()
    expect(loadBottomPanelLayout(['terminal', 'tests'])).toEqual(layout)
  })

  it('persists the stored height even when closed', () => {
    saveBottomPanelLayout({
      open: false,
      activeTab: 'terminal',
      height: 400,
      maximized: false,
    })
    expect(loadBottomPanelLayout(['terminal'])).toEqual({
      open: false,
      activeTab: 'terminal',
      height: 400,
      maximized: false,
    })
  })
})

describe('useBottomPanelLayout', () => {
  it('openTab opens the panel on that tab', () => {
    const { result } = renderHook(() => useBottomPanelLayout(['terminal']))
    act(() => {
      result.current.openTab('terminal')
    })
    expect(result.current.layout).toEqual({
      open: true,
      activeTab: 'terminal',
      height: BOTTOM_PANEL_DEFAULT_HEIGHT,
      maximized: false,
    })
  })

  it('toggle flips open without changing height or maximized', () => {
    saveBottomPanelLayout({
      open: false,
      activeTab: 'terminal',
      height: 300,
      maximized: true,
    })
    const { result } = renderHook(() => useBottomPanelLayout(['terminal']))
    expect(result.current.layout.open).toBe(false)
    act(() => {
      result.current.toggle()
    })
    expect(result.current.layout).toEqual({
      open: true,
      activeTab: 'terminal',
      height: 300,
      maximized: true,
    })
    act(() => {
      result.current.toggle()
    })
    expect(result.current.layout).toEqual({
      open: false,
      activeTab: 'terminal',
      height: 300,
      maximized: true,
    })
  })

  it('setLayout persists the layout and re-validates activeTab and height', () => {
    const { result } = renderHook(() =>
      useBottomPanelLayout(['terminal', 'tests']),
    )
    act(() => {
      result.current.setLayout({
        open: true,
        activeTab: 'tests',
        height: 320,
        maximized: false,
      })
    })
    expect(result.current.layout.activeTab).toBe('tests')
    expect(loadBottomPanelLayout(['terminal', 'tests'])).toEqual(
      result.current.layout,
    )
    act(() => {
      result.current.setLayout({
        open: true,
        activeTab: 'missing',
        height: 90,
        maximized: false,
      })
    })
    expect(result.current.layout).toEqual({
      open: true,
      activeTab: 'terminal',
      height: BOTTOM_PANEL_MIN_HEIGHT,
      maximized: false,
    })
  })
})
