import { invoke } from '@tauri-apps/api/core'
import type { PluginApi, PluginCapability, PluginRegistration } from './types'

export const tauriPluginApi: PluginApi = {
  list: () => invoke<PluginRegistration[]>('list_plugins'),
  can: (id, capability: PluginCapability) =>
    invoke<boolean>('plugin_can', { id, capability }),
  execute: (pluginId, commandId, context) =>
    invoke('execute_plugin_command', { id: pluginId, command: commandId, context }),
}

/** Catalog administration calls (register, trust, enable, disable, revoke). */
export const pluginAdminApi = {
  registerFromPath: (path: string) => invoke<void>('register_plugin_from_path', { path }),
  trust: (id: string, capabilities: PluginCapability[]) =>
    invoke<void>('trust_plugin', { id, capabilities }),
  enable: (id: string) => invoke<void>('enable_plugin', { id }),
  disable: (id: string) => invoke<void>('disable_plugin', { id }),
  revoke: (id: string) => invoke<void>('revoke_plugin', { id }),
}

export type PluginCommandResult = {
  exitCode: number | null
  stdout: string
  stderr: string
}
