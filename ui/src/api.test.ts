import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  cancelIndex,
  deleteIndex,
  getFileOutline,
  getIndexReport,
  getIndexStatus,
  getLanguageServers,
  getStructureOverview,
  getSymbolContext,
  rebuildIndex,
  setIncludeExcluded,
  setLanguageServer,
} from './api'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

const mockedInvoke = vi.mocked(invoke)

describe('index and structure API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the index lifecycle command names and camelCase arguments', async () => {
    await getIndexStatus()
    await getIndexReport()
    await rebuildIndex()
    await cancelIndex()
    await setIncludeExcluded(true)
    await deleteIndex()

    expect(mockedInvoke).toHaveBeenCalledWith('index_status')
    expect(mockedInvoke).toHaveBeenCalledWith('index_report')
    expect(mockedInvoke).toHaveBeenCalledWith('rebuild_index')
    expect(mockedInvoke).toHaveBeenCalledWith('cancel_index')
    expect(mockedInvoke).toHaveBeenCalledWith('set_include_excluded', {
      includeExcluded: true,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('delete_index')
  })

  it('uses the language-server command names and update argument', async () => {
    await getLanguageServers()
    await setLanguageServer({
      id: 'typescript',
      enabled: true,
      command: 'custom-lsp --stdio',
    })

    expect(mockedInvoke).toHaveBeenCalledWith('language_servers')
    expect(mockedInvoke).toHaveBeenCalledWith('set_language_server', {
      update: {
        id: 'typescript',
        enabled: true,
        command: 'custom-lsp --stdio',
      },
    })
  })

  it('uses the structure command names and argument keys', async () => {
    await getStructureOverview()
    await getFileOutline('web/src/App.tsx')
    await getSymbolContext('grammar:web/src/App.tsx:function:App:1')

    expect(mockedInvoke).toHaveBeenCalledWith('structure_overview')
    expect(mockedInvoke).toHaveBeenCalledWith('file_outline', {
      path: 'web/src/App.tsx',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('symbol_context', {
      nodeId: 'grammar:web/src/App.tsx:function:App:1',
    })
  })
})
