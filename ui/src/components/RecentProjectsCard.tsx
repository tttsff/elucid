import { X } from 'lucide-react'
import { useState } from 'react'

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

function writeRecentProjects(items: RecentProject[]): void {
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

export function RecentProjectsCard({
  onOpen,
  disabled = false,
}: {
  onOpen: (path: string) => void
  disabled?: boolean
}) {
  const [items, setItems] = useState<RecentProject[]>(() => readRecentProjects())
  if (items.length === 0) return null

  const remove = (path: string) => {
    const next = items.filter((item) => item.path !== path)
    writeRecentProjects(next)
    setItems(next)
  }

  return (
    <section className="recent-projects-card" aria-label="Recent projects">
      <div className="recent-projects-head">
        <div>
          <p className="pane-kicker">Recent projects</p>
          <p className="models-launch-copy">Open a folder you worked on recently.</p>
        </div>
      </div>
      <ul className="recent-projects-list">
        {items.map((item) => (
          <li key={item.path} className="recent-projects-item">
            <button
              type="button"
              className="recent-project-open"
              onClick={() => onOpen(item.path)}
              disabled={disabled}
              title={item.path}
            >
              <strong>{item.name}</strong>
              <span>{item.path}</span>
            </button>
            <button
              type="button"
              className="recent-project-remove"
              aria-label={`Remove ${item.name} from recent projects`}
              title="Remove from recent projects"
              onClick={() => remove(item.path)}
            >
              <X size={13} aria-hidden="true" />
            </button>
          </li>
        ))}
      </ul>
    </section>
  )
}
