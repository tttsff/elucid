import { invoke } from '@tauri-apps/api/core'
import type { PluginApi, PluginCapability, PluginRegistration } from './types'

export const tauriPluginApi: PluginApi = {
  list: () => invoke<PluginRegistration[]>('list_plugins'),
  can: (id, capability: PluginCapability) =>
    invoke<boolean>('plugin_can', { id, capability }),
  execute: (pluginId, commandId, context) =>
    invoke('execute_plugin_command', { id: pluginId, command: commandId, context }),
}
