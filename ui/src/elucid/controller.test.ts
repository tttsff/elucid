import { describe, expect, it, vi } from 'vitest'
import { ElucidController } from './controller'
import type { ElucidApi } from './types'

function api(): ElucidApi {
  return {
    registerTarget: vi.fn().mockImplementation((id, _provider, isolated) =>
      Promise.resolve({ id, provider: 'ssh', isolated }),
    ),
    createTask: vi.fn().mockResolvedValue({ id: 'task', targetId: 'isolated', prompt: 'inspect', state: 'pending' }),
    requestApproval: vi.fn().mockResolvedValue({ taskId: 'task', action: 'screen', decision: 'pending' }),
    decideApproval: vi.fn().mockResolvedValue(undefined),
    cancelTask: vi.fn().mockResolvedValue(undefined),
    listTargets: vi.fn().mockResolvedValue([]),
    listTasks: vi.fn().mockResolvedValue([]),
    listApprovals: vi.fn().mockResolvedValue([]),
    audit: vi.fn().mockResolvedValue([]),
    computerUse: vi.fn().mockResolvedValue({ ok: true }),
    undo: vi.fn().mockResolvedValue(null),
    complete: vi.fn().mockResolvedValue({ summary: 'done' }),
    mcp: vi.fn().mockResolvedValue({ ok: true }),
  }
}

describe('ElucidController', () => {
  it('rejects non-isolated targets and forwards approval decisions', async () => {
    const pluginApi = api()
    const controller = new ElucidController(pluginApi)
    await expect(controller.registerTarget('host', 'ssh', false)).rejects.toThrow('isolated')
    await controller.registerTarget('isolated', 'ssh', true)
    await controller.createTask('isolated', 'inspect')
    await controller.requestApproval('task', 'screen')
    await controller.decideApproval('task', 'screen', true)
    await controller.computerUse('task', 'act', { action: 'screen' })
    expect(pluginApi.decideApproval).toHaveBeenCalledWith('task', 'screen', true)
    expect(pluginApi.computerUse).toHaveBeenCalledWith('task', 'act', { action: 'screen' })
  })
})
