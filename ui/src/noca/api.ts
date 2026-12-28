import { invoke } from '@tauri-apps/api/core'
import type {
  NocaApi,
  NocaApproval,
  NocaAuditEntry,
  NocaTarget,
  NocaTargetProvider,
  NocaTask,
} from './types'

export const tauriNocaApi: NocaApi = {
  registerTarget: (id, provider: NocaTargetProvider, isolated) =>
    invoke<NocaTarget>('register_noca_target', { id, provider, isolated }),
  createTask: (targetId, prompt) => invoke<NocaTask>('create_noca_task', { targetId, prompt }),
  requestApproval: (taskId, action) =>
    invoke<NocaApproval>('request_noca_approval', { taskId, action }),
  decideApproval: (taskId, action, approved) =>
    invoke<void>('decide_noca_approval', { taskId, action, approved }),
  cancelTask: (taskId) => invoke<void>('cancel_noca_task', { taskId }),
  listTargets: () => invoke<NocaTarget[]>('list_noca_targets'),
  listTasks: () => invoke<NocaTask[]>('list_noca_tasks'),
  listApprovals: () => invoke<NocaApproval[]>('list_noca_approvals'),
  audit: () => invoke<NocaAuditEntry[]>('noca_audit'),
  computerUse: (taskId, operation, payload) =>
    invoke<unknown>('noca_computer_use', { taskId, operation, payload }),
  undo: () => invoke<unknown>('noca_undo'),
  complete: (taskId) => invoke<unknown>('noca_complete', { taskId }),
  mcp: (request) => invoke<unknown>('noca_mcp', { request }),
}
