import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  DEFAULT_WORKSPACE_LAYOUT,
  loadWorkspaceLayout,
  saveWorkspaceLayout,
  setWorkspacePaneCollapsed,
  toggleWorkspacePane,
  WORKSPACE_LAYOUT_STORAGE_KEY,
  workspaceColumns,
} from './workspaceLayout'

describe('workspace layout persistence', () => {
  beforeEach(() => {
    window.localStorage.clear()
  })

  afterEach(() => {
    window.localStorage.clear()
    vi.restoreAllMocks()
  })

  it('starts with every pane expanded', () => {
    expect(loadWorkspaceLayout()).toEqual(DEFAULT_WORKSPACE_LAYOUT)
  })

  it('round-trips collapsed panes and ignores malformed fields', () => {
    const stored = {
      collapsed: { control: true, story: 'no', code: true, extra: true },
    }
    window.localStorage.setItem(
      WORKSPACE_LAYOUT_STORAGE_KEY,
      JSON.stringify(stored),
    )
    expect(loadWorkspaceLayout().collapsed).toEqual({
      control: true,
      story: false,
      code: true,
    })
  })

  it('never restores every main pane collapsed', () => {
    window.localStorage.setItem(
      WORKSPACE_LAYOUT_STORAGE_KEY,
      JSON.stringify({
        collapsed: { control: true, story: true, code: true },
      }),
    )
    expect(loadWorkspaceLayout().collapsed).toEqual({
      control: true,
      story: true,
      code: false,
    })
  })

  it('falls back safely when storage is missing, invalid or unavailable', () => {
    window.localStorage.setItem(WORKSPACE_LAYOUT_STORAGE_KEY, '{bad json')
    expect(loadWorkspaceLayout()).toEqual(DEFAULT_WORKSPACE_LAYOUT)

    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage unavailable')
    })
    expect(loadWorkspaceLayout()).toEqual(DEFAULT_WORKSPACE_LAYOUT)
  })

  it('toggles one pane without mutating the previous layout', () => {
    const current = {
      collapsed: { control: false, story: false, code: false },
    }
    const next = toggleWorkspacePane(current, 'story')
    expect(next.collapsed).toEqual({
      control: false,
      story: true,
      code: false,
    })
    expect(current.collapsed.story).toBe(false)
    expect(setWorkspacePaneCollapsed(next, 'story', true)).toBe(next)
  })

  it('persists the layout through localStorage', () => {
    const next = toggleWorkspacePane(DEFAULT_WORKSPACE_LAYOUT, 'code')
    saveWorkspaceLayout(next)
    expect(loadWorkspaceLayout()).toEqual(next)
  })
})

describe('workspace column tracks', () => {
  it('keeps the onboarding area flexible before a project is open', () => {
    expect(
      workspaceColumns({
        projectOpen: false,
        zen: false,
        collapsed: { control: false, story: false, code: false },
      }),
    ).toBe('336px minmax(0, 1fr)')
    expect(
      workspaceColumns({
        projectOpen: false,
        zen: false,
        collapsed: { control: true, story: false, code: false },
      }),
    ).toBe('44px minmax(0, 1fr)')
  })

  it('hides the story track when the API workspace is expanded', () => {
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: false,
        collapsed: { control: false, story: false, code: false },
        apiExpanded: true,
      }),
    ).toBe('336px minmax(0, 1fr)')
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: false,
        collapsed: { control: true, story: false, code: false },
        apiExpanded: true,
      }),
    ).toBe('44px minmax(0, 1fr)')
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: true,
        collapsed: { control: false, story: false, code: false },
        apiExpanded: true,
      }),
    ).toBe('minmax(0, 1fr)')
  })

  it('gives the remaining pane the flexible track when others collapse', () => {
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: false,
        collapsed: { control: false, story: false, code: true },
      }),
    ).toBe('336px minmax(0, 1fr) 44px')
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: false,
        collapsed: { control: true, story: false, code: true },
      }),
    ).toBe('44px minmax(0, 1fr) 44px')
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: false,
        collapsed: { control: false, story: true, code: true },
      }),
    ).toBe('minmax(0, 1fr) 44px 44px')
    expect(
      workspaceColumns({
        projectOpen: true,
        zen: true,
        collapsed: { control: true, story: true, code: false },
      }),
    ).toBe('minmax(0, 1fr)')
  })
})
