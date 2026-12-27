import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { AgentAttachmentChips } from './AgentAttachmentChips'
import { attachmentContextMenu } from '../agent/attachments'
import type { AgentContextItem } from '../types'

const item: AgentContextItem = {
  contextId: 'attachment-1',
  source: 'attachments',
  label: 'src/a.ts',
  descriptor: { path: 'src/a.ts', unsaved: true },
  providerText: 'alpha',
  providerDigest: 'provider-hash',
  retainedText: 'alpha',
  retainedDigest: 'retained-hash',
  truncated: true,
  omitted: false,
}

describe('AgentAttachmentComposer', () => {
  it('removes chips, opens source and registers but does not auto-run context actions', async () => {
    const removeItem = vi.fn()
    const opened: string[] = []
    const listener = (event: Event) => opened.push((event as CustomEvent).detail.path)
    window.addEventListener('elucid:open-source', listener)
    render(
      <AgentAttachmentChips
        items={[item]}
        addItems={vi.fn()}
        removeItem={removeItem}
        disabled={false}
        budget={{ usedScalars: 1, limitScalars: 100 }}
      />,
    )
    expect(screen.getByText(/truncated/)).toBeInTheDocument()
    expect(screen.getByText(/unsaved/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Open source' }))
    expect(opened).toEqual(['src/a.ts'])
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
    expect(removeItem).toHaveBeenCalledWith('attachment-1')
    window.removeEventListener('elucid:open-source', listener)

    const attached: string[] = []
    const attachListener = (event: Event) => attached.push((event as CustomEvent).detail.path)
    window.addEventListener('elucid:attach-selection', attachListener)
    expect(attached).toEqual([])
    await attachmentContextMenu.executeForSource('attachments.attach-selection', {
      path: 'src/a.ts',
    })
    expect(attached).toEqual(['src/a.ts'])
    window.removeEventListener('elucid:attach-selection', attachListener)
  })
})
