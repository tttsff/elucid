export type ElucidTargetProvider = 'ssh' | 'multipass' | 'external'
export type ElucidTaskState = 'pending' | 'running' | 'awaiting_approval' | 'completed' | 'failed' | 'cancelled'
export type ElucidApprovalDecision = 'pending' | 'approved' | 'denied'

export type ElucidTarget = { id: string; provider: ElucidTargetProvider; isolated: boolean }
export type ElucidTask = { id: string; targetId: string; prompt: string; state: ElucidTaskState }
export type ElucidApproval = { taskId: string; action: string; decision: ElucidApprovalDecision }
export type ElucidAuditEntry = { sequence: number; kind: string; taskId?: string; detail: string }

export type ElucidOperation = 'look' | 'act' | 'check' | 'task' | 'stop'

export type ElucidApi = {
  registerTarget: (id: string, provider: ElucidTargetProvider, isolated: boolean) => Promise<ElucidTarget>
  createTask: (targetId: string, prompt: string) => Promise<ElucidTask>
  requestApproval: (taskId: string, action: string) => Promise<ElucidApproval>
  decideApproval: (taskId: string, action: string, approved: boolean) => Promise<void>
  cancelTask: (taskId: string) => Promise<void>
  listTargets: () => Promise<ElucidTarget[]>
  listTasks: () => Promise<ElucidTask[]>
  listApprovals: () => Promise<ElucidApproval[]>
  audit: () => Promise<ElucidAuditEntry[]>
  computerUse?: (taskId: string, operation: ElucidOperation, payload: unknown) => Promise<unknown>
  undo?: () => Promise<unknown>
  complete?: (taskId: string) => Promise<unknown>
  mcp?: (request: unknown) => Promise<unknown>
}
