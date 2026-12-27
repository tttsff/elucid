import { describe, expect, it } from 'vitest'
import { toolCallStatus } from './toolStatus'

describe('toolCallStatus', () => {
  it('distinguishes live approvals from interrupted calls', () => {
    expect(toolCallStatus({ hasResult: false, hasLiveApproval: true, agentBusy: false })).toBe('awaiting')
    expect(toolCallStatus({ hasResult: false, hasLiveApproval: false, agentBusy: false })).toBe('interrupted')
    expect(toolCallStatus({ hasResult: false, hasLiveApproval: false, agentBusy: true })).toBe('pending')
    expect(toolCallStatus({ hasResult: true, hasLiveApproval: false, agentBusy: false })).toBe('complete')
  })
})
