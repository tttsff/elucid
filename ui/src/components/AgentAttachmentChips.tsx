import { attachmentChip, requestSourceOpen } from '../agent/attachments'
import type { ContextExtensionProps } from '../agent/contextExtensions'

export function AgentAttachmentChips(props: ContextExtensionProps) {
  return (
    <div className="agent-attachment-chips" aria-label="Attached context">
      {props.items.filter((item) => item.source === 'attachments').map((item) => {
        const chip = attachmentChip(item)
        return (
          <span key={item.contextId} className="agent-attachment-chip">
            <span>{chip.label}</span>
            <span>
              {chip.size} bytes{chip.truncated ? ' · truncated' : ''}
              {chip.unsaved ? ' · unsaved' : ''}
            </span>
            <button type="button" onClick={() => requestSourceOpen(chip.label)}>
              Open source
            </button>
            <button type="button" onClick={() => props.removeItem(item.contextId)}>
              Remove
            </button>
          </span>
        )
      })}
    </div>
  )
}
