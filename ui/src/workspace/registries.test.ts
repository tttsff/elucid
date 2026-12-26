import { beforeEach, describe, expect, it, vi } from 'vitest'
import { CommandRegistry } from './commands'
import { DecorationLaneRegistry } from './decorationLanes'
import {
  SIDEBAR_STORAGE_KEY_V1,
  SIDEBAR_STORAGE_KEY_V2,
  SidebarRegistry,
  SidebarStorageOwner,
} from './sidebarViews'

describe('workspace registries', () => {
  beforeEach(() => window.localStorage.clear())

  it('migrates sidebar storage once and retires the old owner', () => {
    window.localStorage.setItem(SIDEBAR_STORAGE_KEY_V1, '{"view":"tests"}')
    const owner = new SidebarStorageOwner()
    expect(owner.read()).toBe('tests')
    expect(window.localStorage.getItem(SIDEBAR_STORAGE_KEY_V1)).toBeNull()
    expect(window.localStorage.getItem(SIDEBAR_STORAGE_KEY_V2)).toBe('{"view":"tests"}')
    expect(owner.handover()).toEqual({ view: 'tests' })
    expect(() => owner.write('explorer')).toThrow(/retired/)
  })

  it('keeps activation session-only and supports restore pause and disposal', () => {
    const registry = new SidebarRegistry()
    const dispose = vi.fn()
    registry.register({ id: 'explorer', label: 'Explorer', order: 1 })
    registry.register({ id: 'tests', label: 'Tests', order: 2, dispose })
    expect(registry.activate('tests', true)).toBe(false)
    expect(registry.restorePaused).toBe(true)
    expect(registry.activate('tests')).toBe(true)
    expect(registry.isActive('tests')).toBe(true)
    expect(registry.unregister('tests')).toBe(true)
    expect(dispose).toHaveBeenCalled()
    expect(registry.availableViews().map((view) => view.id)).toEqual(['explorer'])
  })

  it('composes lanes in order and disposes commands', async () => {
    const lanes = new DecorationLaneRegistry<string>()
    lanes.register({ id: 'git', order: 10, getDecorations: () => ['git'] })
    lanes.register({ id: 'tests', order: 20, getDecorations: () => ['test'] })
    expect(lanes.compose({})).toEqual(['git', 'test'])
    const commands = new CommandRegistry()
    const run = vi.fn()
    commands.register({ id: 'test.show', label: 'Show', run })
    expect(await commands.execute('test.show')).toBe(true)
    expect(run).toHaveBeenCalled()
    commands.unregister('test.show')
    expect(await commands.execute('test.show')).toBe(false)
  })
})
