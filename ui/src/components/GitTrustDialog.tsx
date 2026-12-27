import { useEffect, useState } from 'react'
import { gitTrustGrant, gitTrustPreview, gitTrustRevoke } from '../api'
import type { GitTrustPreview, GitTrustRecord } from '../types'

export function GitTrustDialog({
  open,
  onClose,
  onChanged,
}: {
  open: boolean
  onClose: () => void
  onChanged?: (record: GitTrustRecord | null) => void
}) {
  const [preview, setPreview] = useState<GitTrustPreview | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    if (!open) return
    let active = true
    void gitTrustPreview()
      .then((next) => {
        if (active) setPreview(next)
      })
      .catch((cause) => active && setError(String(cause)))
    return () => {
      active = false
    }
  }, [open])
  if (!open) return null
  return (
    <div role="dialog" aria-label="Git trust" aria-modal="true">
      <h2>Trust this repository for read-only Git?</h2>
      <p>
        Repository helpers and content filters may execute with your authority. Elucid only runs
        fixed read-only Git subcommands; it does not run Git writes or network commands.
      </p>
      {preview ? <code>{preview.executable}</code> : null}
      {error ? <p role="alert">{error}</p> : null}
      <button
        type="button"
        disabled={!preview}
        onClick={() =>
          preview &&
          void gitTrustGrant(preview).then((record) => {
            onChanged?.(record)
            onClose()
          })
        }
      >
        Grant read-only access
      </button>
      <button type="button" onClick={() => void gitTrustRevoke().then(() => onChanged?.(null))}>
        Revoke
      </button>
      <button type="button" onClick={onClose}>
        Cancel
      </button>
    </div>
  )
}
