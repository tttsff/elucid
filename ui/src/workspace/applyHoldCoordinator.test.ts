import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ApplyHoldCoordinator } from './applyHoldCoordinator'
import { EditorWorkspaceService } from './editorWorkspace'

describe('ApplyHoldCoordinator', () => {
  beforeEach(() => window.localStorage.clear())

  it('rejects dirty pre-Apply and releases clean holds after confirm', async () => {
    const workspace = new EditorWorkspaceService()
    const document = workspace.openDocument({ path: 'src/a.ts' })
    await workspace.setSavedContent(document.handle, { content: 'a', fileHash: 'a' })
    workspace.updateContent(document.handle, 'ab')
    const confirm = vi.fn().mockResolvedValue({ status: 'applied' })
    const coordinator = new ApplyHoldCoordinator({
      workspace,
      generation: () => 7,
      confirm,
    })
    await expect(coordinator.acquire('apply-1', ['src/a.ts'])).rejects.toThrow(
      /dirty apply target/,
    )
    expect(confirm).not.toHaveBeenCalled()

    await workspace.setSavedContent(document.handle, { content: 'ab', fileHash: 'ab' })
    const lease = await coordinator.acquire('apply-1', ['src/a.ts'])
    expect(workspace.closeDocument(document.handle)).toBe(false)
    await coordinator.confirm('apply-1')
    expect(confirm).toHaveBeenCalledWith('apply-1', 7, [])
    expect(workspace.locks.reason(document.path)).toBeNull()
    expect(lease.holds).toHaveLength(1)
  })

  it('allows clean read-only and cancels/release on lock loss', async () => {
    const workspace = new EditorWorkspaceService()
    const document = workspace.openDocument({ path: 'src/a.ts', readOnly: true })
    await workspace.setSavedContent(document.handle, { content: 'a', fileHash: 'a' })
    const cancel = vi.fn().mockResolvedValue({ status: 'cancelled' })
    const coordinator = new ApplyHoldCoordinator({
      workspace,
      generation: () => 7,
      confirm: vi.fn(),
      cancel,
    })
    await coordinator.acquire('apply-1', ['src/a.ts'])
    workspace.locks.lose(document.path)
    expect(coordinator.isLost()).toBe(true)
    await coordinator.cancel('apply-1')
    expect(cancel).toHaveBeenCalledWith('apply-1')
    expect(workspace.locks.reason(document.path)).toBeNull()
  })
})
