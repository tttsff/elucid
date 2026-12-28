import { CommandRegistry } from '../workspace/commands'
import type {
  PluginApi,
  PluginCapability,
  PluginRegistration,
  PluginView,
} from './types'

export class PluginRuntime {
  private readonly api: PluginApi
  private readonly registrations = new Map<string, PluginRegistration>()
  private readonly commands = new CommandRegistry()
  private readonly views = new Map<string, PluginView>()
  private readonly hooks = new Map<
    string,
    Set<(payload: unknown) => void | Promise<void>>
  >()

  constructor(api: PluginApi) {
    this.api = api
  }

  async load(): Promise<void> {
    this.registrations.clear()
    this.commands.clear()
    this.views.clear()
    this.hooks.clear()
    const registrations = await this.api.list()
    for (const registration of registrations) {
      if (registration.state !== 'enabled') continue
      const id = registration.manifest.id
      this.registrations.set(id, registration)
      if (await this.api.can(id, 'commands')) {
        for (const command of registration.manifest.commands) {
          this.commands.register({
            id: `${id}.${command.id}`,
            label: command.title,
            run: async (context) => {
              await this.executeCommand(id, command.id, context)
            },
          })
        }
      }
      if (await this.api.can(id, 'customViews')) {
        for (const view of registration.manifest.views ?? []) {
          this.views.set(view.id, view)
        }
      }
    }
  }

  availableCommands() {
    return this.commands.availableCommands()
  }

  allowedViews(): PluginView[] {
    return [...this.views.values()]
  }

  async executeCommand(
    pluginId: string,
    commandId: string,
    context: unknown,
  ): Promise<boolean> {
    const registration = this.registrations.get(pluginId)
    if (!registration || registration.state !== 'enabled') return false
    if (!registration.manifest.commands.some((command) => command.id === commandId)) {
      return false
    }
    if (!(await this.api.can(pluginId, 'commands'))) return false
    await this.api.execute(pluginId, commandId, context)
    return true
  }

  async onHook(
    pluginId: string,
    event: string,
    handler: (payload: unknown) => void | Promise<void>,
  ): Promise<boolean> {
    const registration = this.registrations.get(pluginId)
    if (!registration || registration.state !== 'enabled') return false
    const capability: PluginCapability = event.startsWith('terminal')
      ? 'terminalHooks'
      : 'testEditorExtensions'
    if (!(await this.api.can(pluginId, capability))) return false
    const handlers = this.hooks.get(event) ?? new Set()
    handlers.add(handler)
    this.hooks.set(event, handlers)
    return true
  }

  async emitHook(event: string, payload: unknown): Promise<void> {
    for (const handler of this.hooks.get(event) ?? []) {
      await handler(payload)
    }
  }
}
