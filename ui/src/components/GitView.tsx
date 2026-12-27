import { useState } from 'react'
import { gitDiff, gitStatus } from '../api'
import type { GitCommandOutput } from '../types'

export function GitView({
  path,
  paused = false,
}: {
  path: string
  paused?: boolean
}) {
  const [status, setStatus] = useState<GitCommandOutput | null>(null)
  const [diff, setDiff] = useState<GitCommandOutput | null>(null)
  const [error, setError] = useState<string | null>(null)
  async function refresh() {
    if (paused) return
    try {
      const [nextStatus, nextDiff] = await Promise.all([gitStatus(), gitDiff(path, false)])
      setStatus(nextStatus)
      setDiff(nextDiff)
      setError(null)
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    }
  }
  return (
    <section className="git-view" aria-label="Git view" aria-busy={paused}>
      <h2>Git</h2>
      {paused ? <p role="status">Paused until explicitly opened or refreshed.</p> : null}
      <button type="button" disabled={paused} onClick={() => void refresh()}>
        Refresh Git
      </button>
      {error ? <p role="alert">{error}</p> : null}
      {status ? <pre>{status.stdout}</pre> : null}
      {diff ? <pre>{diff.stdout}</pre> : null}
    </section>
  )
}
