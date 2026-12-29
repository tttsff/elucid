import { useState } from 'react'
import type { ContextExtensionProps } from '../agent/contextExtensions'
import { resolveAttachmentRequests } from '../agent/attachments'
import type { AgentAttachmentRequest, AttachmentKind } from '../types'

export function AttachmentPicker(props: ContextExtensionProps) {
  const [kind, setKind] = useState<AttachmentKind>('file')
  const [path, setPath] = useState('')
  const [symbol, setSymbol] = useState('')
  const [unsavedContent, setUnsavedContent] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  async function attach() {
    if (!path.trim() || busy) return
    setBusy(true)
    setError(null)
    try {
      const request: AgentAttachmentRequest = {
        kind,
        path: path.trim(),
        symbol: kind === 'symbol' ? symbol.trim() || null : null,
        unsavedContent: kind === 'selection' ? unsavedContent : null,
        range: null,
      }
      const items = await resolveAttachmentRequests([request])
      props.addItems(items)
      setPath('')
      setSymbol('')
      setUnsavedContent('')
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="attachment-picker" aria-label="Attach context">
      <label>
        Kind
        <select value={kind} onChange={(event) => setKind(event.target.value as AttachmentKind)}>
          <option value="file">File</option>
          <option value="selection">Selection</option>
          <option value="symbol">Symbol</option>
          <option value="directory">Directory</option>
        </select>
      </label>
      <label>
        Path
        <input value={path} onChange={(event) => setPath(event.target.value)} />
      </label>
      {kind === 'symbol' ? (
        <label>
          Symbol
          <input value={symbol} onChange={(event) => setSymbol(event.target.value)} />
        </label>
      ) : null}
      {kind === 'selection' ? (
        <label>
          Unsaved selection
          <textarea value={unsavedContent} onChange={(event) => setUnsavedContent(event.target.value)} />
        </label>
      ) : null}
      <button type="button" disabled={props.disabled || busy || !path.trim()} onClick={() => void attach()}>
        Attach
      </button>
      <span>
        {props.items.length} / {props.budget.limitScalars} context scalars
      </span>
      <p className="attachment-picker-hint">
        Raw attachment content is sent to the selected provider for the live turn/session cache.
        Only descriptors, hashes and a redacted body are persisted locally. Provider-side retention
        is outside Elucid; ordinary prose and existing tool data remain under the existing policy.
        You can reattach after reload.
      </p>
      {error ? <p role="alert">{error}</p> : null}
    </div>
  )
}
