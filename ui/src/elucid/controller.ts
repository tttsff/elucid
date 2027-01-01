import type { ElucidApi, ElucidOperation, ElucidTargetProvider } from './types'

export class ElucidController {
  private readonly api: ElucidApi

  constructor(api: ElucidApi) {
    this.api = api
  }

  registerTarget(id: string, provider: ElucidTargetProvider, isolated = true) {
    if (!isolated) return Promise.reject(new Error('computer-use targets must be isolated'))
    return this.api.registerTarget(id, provider, isolated)
  }

  createTask(targetId: string, prompt: string) {
    return this.api.createTask(targetId, prompt)
  }

  requestApproval(taskId: string, action: string) {
    return this.api.requestApproval(taskId, action)
  }

  decideApproval(taskId: string, action: string, approved: boolean) {
    return this.api.decideApproval(taskId, action, approved)
  }

  cancelTask(taskId: string) {
    return this.api.cancelTask(taskId)
  }

  listTargets() { return this.api.listTargets() }
  listTasks() { return this.api.listTasks() }
  listApprovals() { return this.api.listApprovals() }
  audit() { return this.api.audit() }

  computerUse(taskId: string, operation: ElucidOperation, payload: unknown) {
    if (!this.api.computerUse) return Promise.reject(new Error('Elucid computer use is unavailable'))
    return this.api.computerUse(taskId, operation, payload)
  }

  undo() {
    if (!this.api.undo) return Promise.reject(new Error('Elucid undo is unavailable'))
    return this.api.undo()
  }

  complete(taskId: string) {
    if (!this.api.complete) return Promise.reject(new Error('Elucid complete is unavailable'))
    return this.api.complete(taskId)
  }

  mcp(request: unknown) {
    if (!this.api.mcp) return Promise.reject(new Error('Elucid MCP is unavailable'))
    return this.api.mcp(request)
  }
}
