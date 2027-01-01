import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  getAgentSandboxStatus,
  getAgentSessionCommandRules,
  revokeAgentSessionCommandRule,
} from '../api'
import {
  AgentCommandRules,
  SessionRuleApproval,
  sessionRuleOffer,
} from './AgentCommandRules'

vi.mock('../api', () => ({
  getAgentSandboxStatus: vi.fn(),
  getAgentSessionCommandRules: vi.fn(),
  revokeAgentSessionCommandRule: vi.fn(),
}))

const mockStatus = vi.mocked(getAgentSandboxStatus)
const mockRules = vi.mocked(getAgentSessionCommandRules)
const mockRevoke = vi.mocked(revokeAgentSessionCommandRule)

const sandbox = {
  backend: 'bubblewrap',
  available: true,
  detail: 'Commands allowed for a session run in a bubblewrap sandbox.',
}

function details(eligible: boolean, blockedReason: string | null = null) {
  return {
    kind: 'runCommand',
    program: 'cargo',
    args: ['test'],
    cwd: '/repo',
    sessionRule: { eligible, blockedReason, sandbox },
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockStatus.mockResolvedValue(sandbox)
  mockRules.mockResolvedValue([])
  mockRevoke.mockResolvedValue(true)
})

describe('sessionRuleOffer', () => {
  it('reads only run_command details that carry an offer', () => {
    expect(sessionRuleOffer(details(true))?.eligible).toBe(true)
    expect(sessionRuleOffer({ kind: 'writeFile' })).toBeNull()
    expect(sessionRuleOffer({ kind: 'runCommand', program: 'ls' })).toBeNull()
  })
})

describe('SessionRuleApproval', () => {
  it('offers Allow in this session only for eligible commands', async () => {
    const user = userEvent.setup()
    const onAllow = vi.fn()
    const { rerender } = render(
      <SessionRuleApproval
        details={details(true)}
        busy={false}
        toolName="run_command"
        onAllowForSession={onAllow}
      />,
    )
    await user.click(
      screen.getByRole('button', { name: 'Allow run_command in this session' }),
    )
    expect(onAllow).toHaveBeenCalledTimes(1)

    rerender(
      <SessionRuleApproval
        details={details(false, 'git push always asks')}
        busy={false}
        toolName="run_command"
        onAllowForSession={onAllow}
      />,
    )
    expect(
      screen.queryByRole('button', { name: 'Allow run_command in this session' }),
    ).toBeNull()
    expect(screen.getByText('Always asks: git push always asks')).toBeInTheDocument()
  })
})

describe('AgentCommandRules', () => {
  it('lists session rules and revokes one', async () => {
    const user = userEvent.setup()
    mockRules.mockResolvedValueOnce([
      {
        id: 'rule-1',
        sessionId: 'session-1',
        program: 'cargo',
        args: ['test'],
        cwd: '/repo',
        createdAtMs: 1,
      },
    ])
    render(<AgentCommandRules sessionId="session-1" revision={0} onError={vi.fn()} />)
    expect(await screen.findByText('Command sandbox: bubblewrap')).toBeInTheDocument()
    expect(await screen.findByText('1 command rule in this session')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Revoke rule cargo "test"' }))
    await waitFor(() =>
      expect(mockRevoke).toHaveBeenCalledWith('session-1', 'rule-1'),
    )
    expect(await screen.queryByText('1 command rule in this session')).toBeNull()
  })

  it('says when no sandbox is available', async () => {
    mockStatus.mockResolvedValue({
      backend: 'none',
      available: false,
      detail: 'bubblewrap (bwrap) is not installed, so commands keep asking for approval.',
    })
    render(<AgentCommandRules sessionId="session-1" revision={0} onError={vi.fn()} />)
    expect(await screen.findByText('Command sandbox unavailable')).toBeInTheDocument()
    expect(
      screen.getByText(/bubblewrap \(bwrap\) is not installed/),
    ).toBeInTheDocument()
  })
})
