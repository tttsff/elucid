import { resolveAttachments } from '../api'
import { ContextMenuRegistry, type WorkspaceContextMenuTarget } from '../workspace/contextMenu'
import type { AgentAttachmentRequest, AgentContextItem } from '../types'

export type AttachmentChip = {
  descriptor: AgentContextItem
  label: string
  unsaved: boolean
  size: number
  truncated: boolean
}

export function attachmentChip(item: AgentContextItem): AttachmentChip {
  return {
    descriptor: item,
    label: String(item.descriptor.path ?? item.label),
    unsaved: Boolean(item.descriptor.unsaved),
    size: item.providerText.length,
    truncated: item.truncated || item.omitted,
  }
}

export function resolveAttachmentRequests(
  requests: AgentAttachmentRequest[],
): Promise<AgentContextItem[]> {
  return resolveAttachments('composer', requests)
}

export function requestSourceOpen(path: string): void {
  window.dispatchEvent(new CustomEvent('elucid:open-source', { detail: { path } }))
}

export const attachmentContextMenu = new ContextMenuRegistry<WorkspaceContextMenuTarget>(
  (source) => source as WorkspaceContextMenuTarget,
)

attachmentContextMenu.register({
  id: 'attachments.attach-selection',
  label: 'Attach selection',
  order: 40,
  available: (target) => target.path.length > 0,
  run: (target) => {
    window.dispatchEvent(
      new CustomEvent('elucid:attach-selection', { detail: { path: target.path } }),
    )
  },
})
