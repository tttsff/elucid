export type WorkspacePane = 'control' | 'story' | 'code'

export type WorkspaceLayout = {
  collapsed: Record<WorkspacePane, boolean>
}

export const WORKSPACE_LAYOUT_STORAGE_KEY = 'engine.workspace.layout.v1'

export const PANE_WIDTH_CONTROL = 336
export const PANE_WIDTH_STORY = 480
export const PANE_WIDTH_COLLAPSED = 44

export const DEFAULT_WORKSPACE_LAYOUT: WorkspaceLayout = {
  collapsed: {
    control: false,
    story: false,
    code: false,
  },
}

function freshDefault(): WorkspaceLayout {
  return {
    collapsed: { ...DEFAULT_WORKSPACE_LAYOUT.collapsed },
  }
}

export function loadWorkspaceLayout(): WorkspaceLayout {
  const next = freshDefault()
  try {
    const raw = window.localStorage.getItem(WORKSPACE_LAYOUT_STORAGE_KEY)
    if (!raw) return next
    const stored = JSON.parse(raw) as unknown
    if (!stored || typeof stored !== 'object') return next
    const collapsed = (stored as { collapsed?: unknown }).collapsed
    if (!collapsed || typeof collapsed !== 'object') return next
    for (const pane of Object.keys(next.collapsed) as WorkspacePane[]) {
      const value = (collapsed as Record<string, unknown>)[pane]
      if (typeof value === 'boolean') next.collapsed[pane] = value
    }
    if (next.collapsed.control && next.collapsed.story && next.collapsed.code) {
      next.collapsed.code = false
    }
  } catch {
    // A corrupt or unavailable layout falls back to the default workspace.
  }
  return next
}

export function saveWorkspaceLayout(layout: WorkspaceLayout): void {
  try {
    window.localStorage.setItem(
      WORKSPACE_LAYOUT_STORAGE_KEY,
      JSON.stringify(layout),
    )
  } catch {
    // The current layout still applies for this session when storage fails.
  }
}

export function setWorkspacePaneCollapsed(
  layout: WorkspaceLayout,
  pane: WorkspacePane,
  collapsed: boolean,
): WorkspaceLayout {
  if (layout.collapsed[pane] === collapsed) return layout
  return {
    ...layout,
    collapsed: {
      ...layout.collapsed,
      [pane]: collapsed,
    },
  }
}

export function toggleWorkspacePane(
  layout: WorkspaceLayout,
  pane: WorkspacePane,
): WorkspaceLayout {
  return setWorkspacePaneCollapsed(
    layout,
    pane,
    !layout.collapsed[pane],
  )
}

export function workspaceColumns({
  projectOpen,
  zen,
  collapsed,
  apiExpanded = false,
}: {
  projectOpen: boolean
  zen: boolean
  collapsed: Record<WorkspacePane, boolean>
  apiExpanded?: boolean
}): string {
  if (zen) return 'minmax(0, 1fr)'
  const control = collapsed.control
    ? `${PANE_WIDTH_COLLAPSED}px`
    : `${PANE_WIDTH_CONTROL}px`
  if (!projectOpen) {
    return `${control} minmax(0, 1fr)`
  }
  if (apiExpanded) {
    return `${control} minmax(0, 1fr)`
  }
  const story = collapsed.story
    ? `${PANE_WIDTH_COLLAPSED}px`
    : `${PANE_WIDTH_STORY}px`
  if (!collapsed.code) {
    if (!collapsed.story) return `${control} ${story} minmax(0, 1fr)`
    if (!collapsed.control) return `${control} ${story} minmax(0, 1fr)`
    return `${control} ${story} minmax(0, 1fr)`
  }
  if (!collapsed.story) {
    return `${control} minmax(0, 1fr) ${PANE_WIDTH_COLLAPSED}px`
  }
  if (!collapsed.control) {
    return `minmax(0, 1fr) ${PANE_WIDTH_COLLAPSED}px ${PANE_WIDTH_COLLAPSED}px`
  }
  return `${PANE_WIDTH_COLLAPSED}px ${PANE_WIDTH_COLLAPSED}px minmax(0, 1fr)`
}
