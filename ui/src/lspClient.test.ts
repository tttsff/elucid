import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  sendEditorLspCommand,
  subscribeEditorLsp,
  readFile,
  writeFile,
} from './api'
import { EditorLspClient } from './lspClient'
import type { EditorLspEventEnvelope } from './types'

vi.mock('./api', () => ({
  sendEditorLspCommand: vi.fn(),
  startEditorLsp: vi.fn(),
  stopEditorLsp: vi.fn(),
  subscribeEditorLsp: vi.fn(),
  setEditorLspTrust: vi.fn(),
  readFile: vi.fn(),
  writeFile: vi.fn(),
}))

const mockedSend = vi.mocked(sendEditorLspCommand)
const mockedSubscribe = vi.mocked(subscribeEditorLsp)
const mockedReadFile = vi.mocked(readFile)
const mockedWriteFile = vi.mocked(writeFile)

describe('EditorLspClient', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    mockedSend.mockResolvedValue(undefined)
  })

  it('opens, changes and reports diagnostics through the shared client', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    expect(client.readyServers()).toEqual(['typescript'])

    await client.openDocument('typescript', 'a.ts', 'ts', 'ab')
    await client.changeDocument('typescript', 'a.ts', 'aXb')
    expect(mockedSend).toHaveBeenLastCalledWith('typescript', {
      change: {
        path: 'a.ts',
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

    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'textDocument/publishDiagnostics',
          params: {
            uri: 'file:///repo/a.ts',
            diagnostics: [
              {
                message: 'Type error',
                severity: 1,
                range: {
                  start: { line: 0, character: 0 },
                  end: { line: 0, character: 1 },
                },
              },
            ],
          },
        },
      },
    })
    expect(client.diagnosticsFor('a.ts')).toEqual([
      expect.objectContaining({ message: 'Type error', severity: 1 }),
    ])
  })

  it('resolves and applies a completion through a token', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'ab')
    const token = await client.requestCompletion('typescript', 'a.ts', {
      line: 0,
      character: 0,
    })
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'elucid/completionReady',
          params: { token, items: [{ label: 'X', kind: 1 }] },
        },
      },
    })
    expect(client.completion(token)?.items).toEqual([{ label: 'X', kind: 1 }])
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'elucid/completionResolved',
          params: { token, index: 0, item: { label: 'X' } },
        },
      },
    })
    await client.resolveCompletion(token, 0)
    await expect(client.applyCompletion(token)).resolves.toBe('Xab')
  })

  it('resolves generic LSP requests by request id', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    const pending = client.requestLsp<unknown[]>(
      'typescript',
      'workspace/symbol',
      { query: 'foo' },
    )
    const command = mockedSend.mock.calls.at(-1)?.[1]
    const requestId = (
      command as { request?: { requestId?: number } } | undefined
    )?.request?.requestId
    expect(requestId).toBeTypeOf('number')
    deliver?.({
      serverId: 'typescript',
      event: {
        response: { requestId, result: [{ name: 'foo' }] },
      },
    })
    await expect(pending).resolves.toEqual([{ name: 'foo' }])
  })

  it('uses distinct ids for generic and completion requests', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'ab')

    const pending = client.requestLsp<unknown[]>('typescript', 'workspace/symbol', {
      query: 'foo',
    })
    const genericCommand = mockedSend.mock.calls.at(-1)?.[1] as {
      request?: { requestId?: number }
    }
    const token = await client.requestCompletion('typescript', 'a.ts', {
      line: 0,
      character: 0,
    })
    const completionCommand = mockedSend.mock.calls.at(-1)?.[1] as {
      request?: { requestId?: number }
    }
    expect(completionCommand.request?.requestId).toBe(token)
    expect(completionCommand.request?.requestId).not.toBe(
      genericCommand.request?.requestId,
    )

    deliver?.({
      serverId: 'typescript',
      event: {
        response: {
          requestId: genericCommand.request?.requestId,
          result: [],
        },
      },
    })
    await expect(pending).resolves.toEqual([])
  })

  it('applies formatting edits through the document queue', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'a  b')
    const pending = client.formatDocument('typescript', 'a.ts')
    const command = mockedSend.mock.calls.at(-1)?.[1]
    const requestId = (
      command as { request?: { requestId?: number } } | undefined
    )?.request?.requestId
    deliver?.({
      serverId: 'typescript',
      event: {
        response: {
          requestId,
          result: [
            {
              range: {
                start: { line: 0, character: 1 },
                end: { line: 0, character: 3 },
              },
              text: ' ',
            },
          ],
        },
      },
    })
    await expect(pending).resolves.toBe('a b')
  })

  it('refuses formatting edits for text that has changed since', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'a  b')
    let editorText = 'a  b'
    const pending = client.formatDocument('typescript', 'a.ts', () => editorText)
    const command = mockedSend.mock.calls.at(-1)?.[1]
    const requestId = (
      command as { request?: { requestId?: number } } | undefined
    )?.request?.requestId
    editorText = 'a  bc'
    deliver?.({
      serverId: 'typescript',
      event: { response: { requestId, result: [] } },
    })
    await expect(pending).rejects.toThrow(/changed while it was being formatted/)
  })
})

describe('LSP diagnostics validation', () => {
  it('drops stale, outside and invalid diagnostics and caps floods', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'a')
    const uri = 'file:///repo/a.ts'
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'textDocument/publishDiagnostics',
          params: {
            uri,
            version: 1,
            diagnostics: [{ message: 'valid', severity: 1 }],
          },
        },
      },
    })
    expect(client.diagnosticsFor('a.ts')).toHaveLength(1)
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'textDocument/publishDiagnostics',
          params: {
            uri,
            version: 2,
            diagnostics: [{ message: 'stale', severity: 1 }],
          },
        },
      },
    })
    expect(client.diagnosticsFor('a.ts')[0].message).toBe('valid')
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'textDocument/publishDiagnostics',
          params: {
            uri: 'file:///outside/a.ts',
            diagnostics: [{ message: 'outside', severity: 1 }],
          },
        },
      },
    })
    expect(client.diagnosticsFor('a.ts')).toHaveLength(1)
    deliver?.({
      serverId: 'typescript',
      event: {
        notification: {
          method: 'textDocument/publishDiagnostics',
          params: {
            uri,
            version: 1,
            diagnostics: Array.from({ length: 600 }, () => ({
              message: 'flood',
              severity: 1,
            })),
          },
        },
      },
    })
    expect(client.diagnosticsStateFor('a.ts').items).toHaveLength(500)
    expect(client.diagnosticsStateFor('a.ts').truncated).toBe(true)
  })

  it('renames open and unopened files with expected hashes', async () => {
    let deliver: ((event: EditorLspEventEnvelope) => void) | undefined
    mockedSubscribe.mockImplementation(async (callback) => {
      deliver = callback
    })
    mockedReadFile.mockResolvedValue({
      path: 'b.ts',
      content: 'b\r\n',
      fileHash: 'hash-b',
    })
    mockedWriteFile.mockResolvedValue({ path: 'b.ts', fileHash: 'new-hash' })
    const client = new EditorLspClient()
    client.setProjectRoot('/repo')
    await client.connect()
    deliver?.({
      serverId: 'typescript',
      event: { ready: { serverInfo: null, capabilities: {} } },
    })
    await client.openDocument('typescript', 'a.ts', 'ts', 'a')
    const pending = client.renameDocument('typescript', 'a.ts', {
      line: 0,
      character: 0,
    }, 'x')
    const command = mockedSend.mock.calls.at(-1)?.[1]
    const requestId = (
      command as { request?: { requestId?: number } } | undefined
    )?.request?.requestId
    deliver?.({
      serverId: 'typescript',
      event: {
        response: {
          requestId,
          result: {
            changes: {
              'file:///repo/a.ts': [
                {
                  range: {
                    start: { line: 0, character: 0 },
                    end: { line: 0, character: 1 },
                  },
                  text: 'x',
                },
              ],
              'file:///repo/b.ts': [
                {
                  range: {
                    start: { line: 0, character: 0 },
                    end: { line: 0, character: 1 },
                  },
                  text: 'y',
                },
              ],
            },
          },
        },
      },
    })
    await pending
    expect(mockedWriteFile).toHaveBeenCalledWith({
      path: 'b.ts',
      content: 'y\r\n',
      expectedHash: 'hash-b',
      create: false,
    })
  })
})
