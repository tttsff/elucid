import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { AttachmentPicker } from './AttachmentPicker'
import { resolveAttachments } from '../api'
import type { AgentContextItem } from '../types'

vi.mock('../api', () => ({ resolveAttachments: vi.fn() }))

const item: AgentContextItem = {
  contextId: 'attachment-1',
  source: 'attachments',
  label: 'src/a.ts',
  descriptor: { path: 'src/a.ts', unsaved: false },
  providerText: 'alpha',
  providerDigest: 'provider-hash',
  retainedText: 'alpha',
  retainedDigest: 'retained-hash',
  truncated: false,
  omitted: false,
}

function props() {
  return {
    items: [] as AgentContextItem[],
    addItems: vi.fn(),
    removeItem: vi.fn(),
    disabled: false,
    budget: { usedScalars: 0, limitScalars: 1000 },
  }
}

describe('AttachmentPicker', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(resolveAttachments).mockResolvedValue([item])
  })

  it('attaches only on explicit action and shows consent and budget', async () => {
    const properties = props()
    render(<AttachmentPicker {...properties} />)
    expect(screen.getByText(/Raw attachment content is sent/)).toBeInTheDocument()
    expect(screen.getByText(/0 \/ 1000 context scalars/)).toBeInTheDocument()
    fireEvent.change(screen.getByLabelText('Path'), { target: { value: 'src/a.ts' } })
    fireEvent.click(screen.getByRole('button', { name: 'Attach' }))
    await waitFor(() => expect(properties.addItems).toHaveBeenCalledWith([item]))
    expect(resolveAttachments).toHaveBeenCalledWith('composer', [
      expect.objectContaining({ kind: 'file', path: 'src/a.ts' }),
    ])
  })
})
