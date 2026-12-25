import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import type { AgentMessageView } from '../types'
import { AgentTurnEvidence } from './AgentTurnEvidence'

function message(metadata: unknown): AgentMessageView {
  return {
    id: 'message-1',
    sessionId: 'session-1',
    role: 'user',
    content: 'Original prompt',
    metadata,
    createdAtMs: 0,
  }
}

describe('AgentTurnEvidence', () => {
  it('renders actor, digests, base, resources and dropped reason', () => {
    render(
      <AgentTurnEvidence
        message={message({
          skillEvidence: {
            activations: [
              {
                key: 'sk_test',
                name: 'Test skill',
                actor: 'model',
                status: 'dropped',
                reason: 'provider budget exceeded',
                bodyDigest: 'body-digest',
                manifestDigest: 'manifest-digest',
                baseDirectory: '/skills/test',
                resourceReads: [
                  { path: 'references/info.txt', offset: 12 },
                ],
              },
            ],
          },
        })}
      />,
    )
    expect(screen.getByText('Skill: Test skill')).toBeInTheDocument()
    expect(screen.getByText(/model · dropped/)).toBeInTheDocument()
    expect(screen.getByText(/provider budget exceeded/)).toBeInTheDocument()
    expect(screen.getByText('/skills/test')).toBeInTheDocument()
    expect(screen.getByText('references/info.txt')).toBeInTheDocument()
    expect(screen.getByText('Informational — not permissions')).toBeInTheDocument()
    expect(screen.queryByText('Original prompt')).not.toBeInTheDocument()
  })

  it('links write_memory results to Memory without changing the message', () => {
    const onOpenMemory = vi.fn()
    render(
      <AgentTurnEvidence
        message={message({ toolName: 'write_memory' })}
        onOpenMemory={onOpenMemory}
      />,
    )
    screen.getByRole('button', { name: 'Open Memory' }).click()
    expect(onOpenMemory).toHaveBeenCalled()
    expect(screen.queryByText('Original prompt')).not.toBeInTheDocument()
  })
})
