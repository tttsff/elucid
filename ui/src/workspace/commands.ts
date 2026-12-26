export type WorkspaceCommandContext = unknown

export type WorkspaceCommand = {
  id: string
  label: string
  shortcut?: string
  available?: (context: WorkspaceCommandContext) => boolean
  run: (context: WorkspaceCommandContext) => void | Promise<void>
}

export class CommandRegistry {
  private commands = new Map<string, WorkspaceCommand>()

  register(command: WorkspaceCommand): () => void {
    if (this.commands.has(command.id)) {
      throw new Error(`command already registered: ${command.id}`)
    }
    this.commands.set(command.id, command)
    return () => this.unregister(command.id)
  }

  unregister(id: string): boolean {
    return this.commands.delete(id)
  }

  availableCommands(context?: WorkspaceCommandContext): WorkspaceCommand[] {
    return [...this.commands.values()].filter(
      (command) => command.available?.(context) ?? true,
    )
  }

  async execute(
    id: string,
    context?: WorkspaceCommandContext,
  ): Promise<boolean> {
    const command = this.commands.get(id)
    if (!command || !(command.available?.(context) ?? true)) return false
    await command.run(context)
    return true
  }

  clear(): void {
    this.commands.clear()
  }
}
