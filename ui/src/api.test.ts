import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  cancelIndex,
  confirmRunPlan,
  deleteIndex,
  getCapabilities,
  getRunPlan,
  getSessionLogs,
  getSessionStatus,
  getStartupStatus,
  getFileOutline,
  getIndexReport,
  getIndexStatus,
  getLanguageServers,
  getSearchStatus,
  prepareSearchModel,
  restartSessionNode,
  runTerminalCommand,
  saveRunPlan,
  searchProject,
  startPlan,
  useSearchModelDirectory,
  getStructureOverview,
  getSymbolContext,
  readFile,
  writeFile,
  rebuildIndex,
  setIncludeExcluded,
  setLanguageServer,
} from './api'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

const mockedInvoke = vi.mocked(invoke)

describe('file editing API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the file command names and camelCase request fields', async () => {
    await readFile('src/app.ts')
    await writeFile({
      path: 'src/app.ts',
      content: 'export const value = 2\n',
      expectedHash: 'abc123',
      create: false,
    })

    expect(mockedInvoke).toHaveBeenCalledWith('read_file', {
      path: 'src/app.ts',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('write_file', {
      request: {
        path: 'src/app.ts',
        content: 'export const value = 2\n',
        expectedHash: 'abc123',
        create: false,
      },
    })
  })
})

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

describe('session, capability and terminal API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the capability, session log, terminal and startup command names', async () => {
    await getCapabilities()
    await getSessionLogs('app')
    await getStartupStatus()
    await runTerminalCommand({ program: 'node', args: ['--version'] })

    expect(mockedInvoke).toHaveBeenCalledWith('capabilities')
    expect(mockedInvoke).toHaveBeenCalledWith('session_logs', { nodeId: 'app' })
    expect(mockedInvoke).toHaveBeenCalledWith('startup_status')
    expect(mockedInvoke).toHaveBeenCalledWith('run_terminal_command', {
      request: { program: 'node', args: ['--version'] },
    })
  })
})

describe('search API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the search command names and request/path argument keys', async () => {
    const request = {
      query: 'checkoutCart',
      mode: 'literal' as const,
      limit: 5,
    }
    await searchProject(request)
    await getSearchStatus()
    await prepareSearchModel()
    await useSearchModelDirectory('/tmp/embeddinggemma-2')

    expect(mockedInvoke).toHaveBeenCalledWith('search', { request })
    expect(mockedInvoke).toHaveBeenCalledWith('search_status')
    expect(mockedInvoke).toHaveBeenCalledWith('prepare_search_model')
    expect(mockedInvoke).toHaveBeenCalledWith('use_search_model_directory', {
      path: '/tmp/embeddinggemma-2',
    })
  })

  it('preserves explicit invoke errors such as a missing project', async () => {
    mockedInvoke.mockRejectedValueOnce(new Error('no project is open'))
    await expect(searchProject({ query: 'cart' })).rejects.toThrow(
      'no project is open',
    )
    mockedInvoke.mockRejectedValueOnce(new Error('invalid model directory'))
    await expect(useSearchModelDirectory('/tmp/bad')).rejects.toThrow(
      'invalid model directory',
    )
  })
})

describe('run plan API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the run-plan command names and camelCase arguments', async () => {
    const plan = {
      schemaVersion: 1,
      title: 'fixture',
      source: 'generic_launcher' as const,
      preview: null,
      prep: [],
      nodes: [],
      detectedFingerprint: null,
      confirmedFingerprint: null,
      createdAtMs: 1,
      updatedAtMs: 2,
    }
    await getRunPlan()
    await saveRunPlan(plan)
    await confirmRunPlan()
    await startPlan()
    await getSessionStatus()
    await restartSessionNode('api')

    expect(mockedInvoke).toHaveBeenCalledWith('get_run_plan')
    expect(mockedInvoke).toHaveBeenCalledWith('save_run_plan', { plan })
    expect(mockedInvoke).toHaveBeenCalledWith('confirm_run_plan')
    expect(mockedInvoke).toHaveBeenCalledWith('start_plan')
    expect(mockedInvoke).toHaveBeenCalledWith('session_status')
    expect(mockedInvoke).toHaveBeenCalledWith('restart_node', { nodeId: 'api' })
  })
})
