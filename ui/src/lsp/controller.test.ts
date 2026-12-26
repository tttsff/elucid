import { describe, expect, it, vi } from 'vitest'
import { EditorWorkspaceService } from '../workspace/editorWorkspace'
import { LspWorkspaceController, type LspControllerClient } from './controller'
import type { EditorLspCommand } from '../types'

function fakeClient() {
  const commands: EditorLspCommand[] = []
  const client: LspControllerClient = {
    sendCommand: vi.fn(async (_serverId: string, command: EditorLspCommand) => {
      commands.push(command)
    }),
    readyServers: () => ['typescript'],
    supportsDidSave: () => true,
    subscribe: () => () => {},
    setDocumentChangeHandler: vi.fn(),
    rememberDocument: vi.fn(),
    forgetDocument: vi.fn(),
  }
  return { client, commands }
}

async function flush() {
  await new Promise((resolve) => setTimeout(resolve, 0))
  await new Promise((resolve) => setTimeout(resolve, 0))
}

describe('LspWorkspaceController', () => {
  it('opens, changes, saves and closes through the registry', async () => {
    const workspace = new EditorWorkspaceService()
    const document = workspace.openDocument({
      path: 'src/a.ts',
      languageId: 'typescript',
    })
    await workspace.setSavedContent(document.handle, {
      content: 'ab',
      fileHash: 'hash',
    })
    const { client, commands } = fakeClient()
    const controller = new LspWorkspaceController(workspace, client)
    controller.start()
    await flush()
    expect(commands[0]).toEqual({
      open: {
        path: 'src/a.ts',
        languageId: 'typescript',
        version: 1,
        text: 'ab',
      },
    })
    workspace.updateContent(document.handle, 'aXb')
    await flush()
    expect(commands[1]).toEqual({
      change: {
        path: 'src/a.ts',
        version: 2,
        changes: [
          {
            range: {
              start: { line: 0, character: 1 },
              end: { line: 0, character: 1 },
            },
            text: 'X',
          },
        ],
      },
    })
    await workspace.saveDocument(document.handle, async () => ({ fileHash: 'next' }))
    await flush()
    expect(commands[2]).toEqual({ save: { path: 'src/a.ts' } })
    workspace.closeDocument(document.handle)
    await flush()
    expect(commands[3]).toEqual({ close: { path: 'src/a.ts' } })
    controller.dispose()
  })

  it('coalesces rapid changes and resyncs after a transport failure', async () => {
    const workspace = new EditorWorkspaceService()
    const document = workspace.openDocument({
      path: 'src/a.ts',
      languageId: 'typescript',
    })
    await workspace.setSavedContent(document.handle, {
      content: 'a',
      fileHash: 'hash',
    })
    const { client, commands } = fakeClient()
    let fail = true
    client.sendCommand = vi.fn(async (_serverId: string, command: EditorLspCommand) => {
      if (fail && typeof command === 'object' && 'open' in command) {
        fail = false
        throw new Error('transport failed')
      }
      commands.push(command)
    })
    const controller = new LspWorkspaceController(workspace, client)
    controller.start()
    await flush()
    expect(commands.some((command) => typeof command === 'object' && 'open' in command)).toBe(true)
    workspace.updateContent(document.handle, 'ab')
    workspace.updateContent(document.handle, 'abc')
    await flush()
    const changes = commands.filter((command) => typeof command === 'object' && 'change' in command)
    expect(changes.at(-1)).toMatchObject({
      change: { version: 3, changes: [{ text: 'bc' }] },
    })
    controller.dispose()
  })
})
