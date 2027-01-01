import type { ContextExtensionProps } from '../agent/contextExtensions'
import type { AgentContextItem, AgentMessageView } from '../types'

export const STORY_CONTEXT_SOURCE = 'story'

function storyItemLabel(item: AgentContextItem): string {
  return typeof item.descriptor.stepId === 'string'
    ? `Story step: ${item.label}`
    : `Story: ${item.label}`
}

/** Pending Story context, with the exact text that leaves with the message. */
export function AgentStoryChips({
  items,
  removeItem,
  disabled,
}: ContextExtensionProps) {
  return items
    .filter((item) => item.source === STORY_CONTEXT_SOURCE)
    .map((item) => (
      <div key={item.contextId} className="agent-attachment-chip">
        <span>
          {storyItemLabel(item)}
          {item.truncated ? ' · shortened' : ''}
        </span>
        <button
          type="button"
          aria-label={`Remove ${storyItemLabel(item)}`}
          disabled={disabled}
          onClick={() => removeItem(item.contextId)}
        >
          Remove
        </button>
        <details className="agent-tool-detail agent-story-preview">
          <summary>Show what is sent</summary>
          <pre className="agent-tool-output">{item.providerText}</pre>
        </details>
      </div>
    ))
}

/** Story context that was attached to a message in the conversation. */
export function AgentSentStory({ message }: { message: AgentMessageView }) {
  const metadata = message.metadata as Record<string, unknown> | null
  if (metadata?.source !== STORY_CONTEXT_SOURCE) return null
  const label = typeof metadata.label === 'string' ? metadata.label : 'Story'
  return (
    <details className="agent-tool-detail">
      <summary>
        {metadata.budgetStatus === 'dropped'
          ? `Story not sent, it did not fit: ${label}`
          : `Story sent with your message: ${label}`}
      </summary>
      <pre className="agent-tool-output">{message.content}</pre>
    </details>
  )
}
