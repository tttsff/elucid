import { invoke } from '@tauri-apps/api/core'
import type {
  ElucidApi,
  ElucidApproval,
  ElucidAuditEntry,
  ElucidTarget,
  ElucidTargetProvider,
  ElucidTask,
} from './types'

export const tauriElucidApi: ElucidApi = {
  registerTarget: (id, provider: ElucidTargetProvider, isolated) =>
    invoke<ElucidTarget>('register_elucid_target', { id, provider, isolated }),
  createTask: (targetId, prompt) => invoke<ElucidTask>('create_elucid_task', { targetId, prompt }),
  requestApproval: (taskId, action) =>
    invoke<ElucidApproval>('request_elucid_approval', { taskId, action }),
  decideApproval: (taskId, action, approved) =>
    invoke<void>('decide_elucid_approval', { taskId, action, approved }),
  cancelTask: (taskId) => invoke<void>('cancel_elucid_task', { taskId }),
  listTargets: () => invoke<ElucidTarget[]>('list_elucid_targets'),
  listTasks: () => invoke<ElucidTask[]>('list_elucid_tasks'),
  listApprovals: () => invoke<ElucidApproval[]>('list_elucid_approvals'),
  audit: () => invoke<ElucidAuditEntry[]>('elucid_audit'),
  computerUse: (taskId, operation, payload) =>
    invoke<unknown>('elucid_computer_use', { taskId, operation, payload }),
  undo: () => invoke<unknown>('elucid_undo'),
  complete: (taskId) => invoke<unknown>('elucid_complete', { taskId }),
  mcp: (request) => invoke<unknown>('elucid_mcp', { request }),
}
