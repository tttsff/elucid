export type ToolCallStatus = 'pending' | 'awaiting' | 'interrupted' | 'complete'

export function toolCallStatus(input: {
  hasResult: boolean
  hasLiveApproval: boolean
  agentBusy: boolean
}): ToolCallStatus {
  if (input.hasResult) return 'complete'
  if (input.hasLiveApproval) return 'awaiting'
  if (input.agentBusy) return 'pending'
  return 'interrupted'
}
