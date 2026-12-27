import { describe, expect, it, vi } from 'vitest'
import { ContextMenuRegistry, type WorkspaceContextMenuTarget } from './contextMenu'

describe('ContextMenuRegistry', () => {
  it('resolves targets, filters availability, orders and disposes actions', async () => {
    const registry = new ContextMenuRegistry<WorkspaceContextMenuTarget>(
      (source) => (source as WorkspaceContextMenuTarget).path.startsWith('src/')
        ? (source as WorkspaceContextMenuTarget)
        : null,
    )
    const run = vi.fn()
    const dispose = registry.register({
      id: 'preview',
      label: 'Open preview',
      order: 20,
      available: (target) => target.path.endsWith('.md'),
      run,
    })
    registry.register({
      id: 'attach',
      label: 'Attach selection',
      order: 10,
      run: vi.fn(),
    })

    expect(registry.actionsForSource({ path: 'outside/a.md' })).toEqual([])
    expect(
      registry.actionsForSource({ path: 'src/a.md' }).map((action) => action.id),
    ).toEqual(['attach', 'preview'])
    expect(
      await registry.executeForSource('preview', { path: 'src/a.md', line: 2 }),
    ).toBe(true)
    expect(run).toHaveBeenCalledWith({ path: 'src/a.md', line: 2 })
    expect(await registry.executeForSource('preview', { path: 'outside/a.md' })).toBe(false)

    dispose()
    expect(registry.actionsFor({ path: 'src/a.md' }).map((action) => action.id)).toEqual([
      'attach',
    ])
    expect(await registry.execute('preview', { path: 'src/a.md' })).toBe(false)
  })

  it('rejects unavailable and duplicate actions', async () => {
    const registry = new ContextMenuRegistry<WorkspaceContextMenuTarget>()
    registry.register({
      id: 'git',
      label: 'Git status',
      available: () => false,
      run: vi.fn(),
    })
    expect(registry.actionsFor({ path: 'src/a.ts' })).toEqual([])
    expect(await registry.execute('git', { path: 'src/a.ts' })).toBe(false)
    expect(() =>
      registry.register({ id: 'git', label: 'Duplicate', run: vi.fn() }),
    ).toThrow(/already registered/)
  })
})
