export type PluginCapability =
  | 'commands'
  | 'keybindings'
  | 'status'
  | 'commandLenses'
  | 'customViews'
  | 'terminalHooks'
  | 'testEditorExtensions'

export type PluginState = 'disabled' | 'trusted' | 'enabled'

export type PluginCommand = {
  id: string
  title: string
  program?: string
  args?: string[]
}

export type PluginView = {
  id: string
  title: string
  component: string
}

export type PluginHook = {
  event: string
  handler: string
}

export type PluginManifest = {
  schemaVersion: number
  id: string
  version: string
  entry: string
  capabilities: PluginCapability[]
  commands: PluginCommand[]
  keybindings?: { command: string; keys: string }[]
  views?: PluginView[]
  hooks?: PluginHook[]
}

export type PluginRegistration = {
  manifest: PluginManifest
  state: PluginState
  granted: PluginCapability[]
  root: string
}

export type PluginApi = {
  list: () => Promise<PluginRegistration[]>
  can: (id: string, capability: PluginCapability) => Promise<boolean>
  execute: (
    pluginId: string,
    commandId: string,
    context: unknown,
  ) => Promise<unknown>
}
