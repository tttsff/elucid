const STORAGE_KEY = 'elucid.recent-projects.v1'
const MAX_RECENT = 8

export type RecentProject = {
  path: string
  name: string
  openedAt: number
}

function projectName(path: string): string {
  const normalized = path.replace(/[\\/]+$/, '')
  const parts = normalized.split(/[\\/]/)
  return parts[parts.length - 1] || normalized
}

export function readRecentProjects(): RecentProject[] {
  if (typeof localStorage === 'undefined') return []
  try {
    const raw = localStorage.getItem(STORAGE_KEY)
    if (!raw) return []
    const parsed = JSON.parse(raw) as unknown
    if (!Array.isArray(parsed)) return []
    const items: RecentProject[] = []
    for (const entry of parsed) {
      if (
        entry &&
        typeof entry === 'object' &&
        typeof (entry as RecentProject).path === 'string' &&
        (entry as RecentProject).path.trim().length > 0
      ) {
        const path = (entry as RecentProject).path
        items.push({
          path,
          name:
            typeof (entry as RecentProject).name === 'string'
              ? (entry as RecentProject).name
              : projectName(path),
          openedAt:
            typeof (entry as RecentProject).openedAt === 'number'
              ? (entry as RecentProject).openedAt
              : 0,
        })
      }
    }
    return items.slice(0, MAX_RECENT)
  } catch {
    return []
  }
}

export function writeRecentProjects(items: RecentProject[]): void {
  if (typeof localStorage === 'undefined') return
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(items))
  } catch {
    // Storage can be full or disabled; recent projects are a convenience only.
  }
}

export function rememberRecentProject(path: string): void {
  const trimmed = path.trim()
  if (!trimmed) return
  const existing = readRecentProjects().filter((item) => item.path !== trimmed)
  const next = [{ path: trimmed, name: projectName(trimmed), openedAt: Date.now() }, ...existing].slice(
    0,
    MAX_RECENT,
  )
  writeRecentProjects(next)
}
