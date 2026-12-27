import { useEffect, useRef } from 'react'

export function LinkConfirmDialog({
  url,
  onConfirm,
  onCancel,
}: {
  url: string
  onConfirm: () => void
  onCancel: () => void
}) {
  const confirmRef = useRef<HTMLButtonElement | null>(null)
  useEffect(() => confirmRef.current?.focus(), [])
  return (
    <div role="dialog" aria-label="Open external link" aria-modal="true">
      <p>Open this external link in your browser?</p>
      <code>{url}</code>
      <button ref={confirmRef} type="button" onClick={onConfirm}>
        Open link
      </button>
      <button type="button" onClick={onCancel}>
        Cancel
      </button>
    </div>
  )
}
