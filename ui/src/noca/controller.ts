import type { NocaApi, NocaOperation, NocaTargetProvider } from './types'

export class NocaController {
  private readonly api: NocaApi

  constructor(api: NocaApi) {
    this.api = api
  }

  registerTarget(id: string, provider: NocaTargetProvider, isolated = true) {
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

  computerUse(taskId: string, operation: NocaOperation, payload: unknown) {
    if (!this.api.computerUse) return Promise.reject(new Error('NOCA computer use is unavailable'))
    return this.api.computerUse(taskId, operation, payload)
  }

  undo() {
    if (!this.api.undo) return Promise.reject(new Error('NOCA undo is unavailable'))
    return this.api.undo()
  }

  complete(taskId: string) {
    if (!this.api.complete) return Promise.reject(new Error('NOCA complete is unavailable'))
    return this.api.complete(taskId)
  }

  mcp(request: unknown) {
    if (!this.api.mcp) return Promise.reject(new Error('NOCA MCP is unavailable'))
    return this.api.mcp(request)
  }
}
