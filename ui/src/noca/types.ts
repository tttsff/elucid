export type NocaTargetProvider = 'ssh' | 'multipass' | 'external'
export type NocaTaskState = 'pending' | 'running' | 'awaiting_approval' | 'completed' | 'failed' | 'cancelled'
export type NocaApprovalDecision = 'pending' | 'approved' | 'denied'

export type NocaTarget = { id: string; provider: NocaTargetProvider; isolated: boolean }
export type NocaTask = { id: string; targetId: string; prompt: string; state: NocaTaskState }
export type NocaApproval = { taskId: string; action: string; decision: NocaApprovalDecision }
export type NocaAuditEntry = { sequence: number; kind: string; taskId?: string; detail: string }

export type NocaOperation = 'look' | 'act' | 'check' | 'task' | 'stop'

export type NocaApi = {
  registerTarget: (id: string, provider: NocaTargetProvider, isolated: boolean) => Promise<NocaTarget>
  createTask: (targetId: string, prompt: string) => Promise<NocaTask>
  requestApproval: (taskId: string, action: string) => Promise<NocaApproval>
  decideApproval: (taskId: string, action: string, approved: boolean) => Promise<void>
  cancelTask: (taskId: string) => Promise<void>
  listTargets: () => Promise<NocaTarget[]>
  listTasks: () => Promise<NocaTask[]>
  listApprovals: () => Promise<NocaApproval[]>
  audit: () => Promise<NocaAuditEntry[]>
  computerUse?: (taskId: string, operation: NocaOperation, payload: unknown) => Promise<unknown>
  undo?: () => Promise<unknown>
  complete?: (taskId: string) => Promise<unknown>
  mcp?: (request: unknown) => Promise<unknown>
}
