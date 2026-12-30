import { X } from 'lucide-react'
import { useState } from 'react'
import { readRecentProjects, writeRecentProjects, type RecentProject } from './recentProjectsStore'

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
