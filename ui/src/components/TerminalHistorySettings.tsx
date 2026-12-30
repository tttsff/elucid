import { useEffect, useState } from 'react'
import { workspaceSetPreferences } from '../api'
import type { WorkspacePreferences } from '../types'
import { confirmAction } from '../confirm'

export function TerminalHistorySettings({
  preferences,
  onChange,
  loadPreferences = false,
}: {
  preferences?: WorkspacePreferences | null
  onChange?: (preferences: WorkspacePreferences, purgeCount: number) => void
  loadPreferences?: boolean
}) {
  const [current, setCurrent] = useState<WorkspacePreferences | null>(preferences ?? null)
  const [purgeCount, setPurgeCount] = useState(0)

  useEffect(() => setCurrent(preferences ?? null), [preferences])
  useEffect(() => {
    if (!loadPreferences || preferences) return
    let active = true
    void import('../api')
      .then((api) => {
        if (typeof api.workspacePreferences === 'function') {
          return api.workspacePreferences().then((next) => {
            if (active) setCurrent(next)
          })
        }
      })
      .catch(() => undefined)
    return () => {
      active = false
    }
  }, [loadPreferences, preferences])

  async function toggle(checked: boolean) {
    if (!current) return
    if (!checked && !(await confirmAction('Disable terminal history and purge all saved history?'))) return
    const next = { ...current, rememberTerminalHistory: checked }
    const report = await workspaceSetPreferences(next)
    setCurrent(next)
    setPurgeCount(report.history)
    onChange?.(next, report.history)
  }

  if (!current) return null
  return (
    <label className="terminal-settings-item">
      <input
        type="checkbox"
        checked={current.rememberTerminalHistory}
        onChange={(event) => void toggle(event.target.checked)}
      />
      Remember terminal history
      {purgeCount > 0 ? <span> · purged {purgeCount}</span> : null}
    </label>
  )
}
