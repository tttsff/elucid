import { describe, expect, it, vi } from 'vitest'
import { PluginRuntime } from './runtime'
import type { PluginApi, PluginRegistration } from './types'

function registration(state: 'enabled' | 'disabled' = 'enabled'): PluginRegistration {
  return {
    manifest: {
      schemaVersion: 1,
      id: 'example.plugin',
      version: '1.0.0',
      entry: 'src/main.js',
      capabilities: ['commands', 'customViews', 'terminalHooks'],
      commands: [{ id: 'hello', title: 'Hello', program: '/bin/sh', args: ['-c', 'true'] }],
      views: [{ id: 'hello-view', title: 'Hello', component: 'src/view.js' }],
      hooks: [{ event: 'terminalOutput', handler: 'src/hook.js' }],
    },
    state,
    granted: ['commands', 'terminalHooks'],
    root: '/tmp',
  }
}

function api(overrides: Partial<PluginApi> = {}): PluginApi {
  return {
    list: vi.fn().mockResolvedValue([registration()]),
    can: vi.fn().mockImplementation((_id, capability) =>
      Promise.resolve(
        capability !== 'customViews' && capability !== 'testEditorExtensions',
      ),
    ),
    execute: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  }
}

describe('PluginRuntime', () => {
  it('loads only enabled plugins and enforces capabilities', async () => {
    const pluginApi = api({
      list: vi.fn().mockResolvedValue([registration(), registration('disabled')]),
    })
    const runtime = new PluginRuntime(pluginApi)
    await runtime.load()
    expect(runtime.availableCommands().map((command) => command.id)).toEqual([
      'example.plugin.hello',
    ])
    expect(runtime.allowedViews()).toEqual([])
    await expect(
      runtime.executeCommand('example.plugin', 'hello', { value: 1 }),
    ).resolves.toBe(true)
    expect(pluginApi.execute).toHaveBeenCalledWith('example.plugin', 'hello', { value: 1 })
  })

  it('executes a registered command through its catalog id', async () => {
    const pluginApi = api()
    const runtime = new PluginRuntime(pluginApi)
    await runtime.load()
    await expect(
      runtime.executeRegisteredCommand('example.plugin.hello', { a: 1 }),
    ).resolves.toBe(true)
    expect(pluginApi.execute).toHaveBeenCalledWith('example.plugin', 'hello', { a: 1 })
    await expect(runtime.executeRegisteredCommand('missing', {})).resolves.toBe(false)
  })

  it('allows only granted hook capabilities', async () => {
    const runtime = new PluginRuntime(api())
    await runtime.load()
    const handler = vi.fn()
    await expect(runtime.onHook('example.plugin', 'terminalOutput', handler)).resolves.toBe(true)
    await runtime.emitHook('terminalOutput', { data: 'ok' })
    expect(handler).toHaveBeenCalledWith({ data: 'ok' })
    await expect(runtime.onHook('example.plugin', 'editorChange', handler)).resolves.toBe(false)
  })
})
