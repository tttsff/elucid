import { invoke } from '@tauri-apps/api/core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  cancelIndex,
  confirmRunPlan,
  deleteFile,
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
  renameFile,
  openTerminal,
  getAgentSessions,
  getAgentSession,
  createAgentSession,
  setAgentMode,
  deleteAgentSession,
  sendAgentMessage,
  approveAgentTool,
  restoreAgentFileChange,
  restoreAgentSessionChanges,
  cancelAgent,
  applyAgentWorkspace,
  writeTerminal,
  resizeTerminal,
  closeTerminal,
  rebuildIndex,
  setIncludeExcluded,
  setLanguageServer,
  startEditorLsp,
  getEditorLspDiagnostics,
  sendEditorLspCommand,
  stopEditorLsp,
  subscribeEditorLsp,
  workspaceSnapshotList,
  localDataStatus,
  purgeRawCheckpoints,
  mediaOpen,
  mediaRead,
  openValidatedLink,
  gitTrustPreview,
  replacePrepare,
  replaceApply,
  workspaceConfirmReplace,
  replaceCancel,
  replaceUndo,
  gitTrustGrant,
  gitTrustRevoke,
  gitStatus,
  gitDiff,
  gitGutter,
  gitWriteState,
  gitWriteGrant,
  gitStage,
  gitUnstage,
  gitApplyHunk,
  gitCommit,
  mediaRevoke,
  mediaRevokeProject,
  workspaceSnapshotLoad,
  workspaceSnapshotSave,
  workspaceSnapshotForget,
  workspaceSnapshotPurge,
  workspaceReportDirty,
  workspaceBeginDirtyProbe,
  workspaceDirtyProbeResponse,
  workspaceExpireDirtyProbe,
  workspacePreferences,
  workspaceSetPreferences,
  subscribeWorkspace,
  patchFile,
  agentDecideChangeSet,
  workspaceConfirmApply,
  workspaceCancelApply,
  getWebStatus,
  setWebSettings,
  cancelVoiceRecording,
  getVoiceDevices,
  getVoiceStatus,
  setVoiceSettings,
  speakText,
  startVoiceRecording,
  stopVoiceRecording,
  skillsOverview,
  skillsSetMaster,
  skillDetail,
  skillPreview,
  skillSetEnabled,
  skillReload,
  skillImportPreview,
  skillImport,
  skillExport,
  skillCreate,
  skillUpdate,
  skillDelete,
  skillRoots,
  skillRootsUpdate,
  skillTrustCurrent,
  skillReveal,
  pickSkillImportSource,
  pickSkillExportDestination,
  pickSkillRoot,
  agentProfile,
  setAgentProfile,
  memoryEntries,
  memorySearch,
  memoryOverview,
  memoryCreate,
  memoryUpdate,
  memoryDelete,
  memorySetPinned,
  memoryProposals,
  memoryReview,
  memoryClear,
  memoryExport,
  memoryImportPreview,
  memoryImport,
  memoryImportBatches,
  memoryImportUndo,
  pickMemoryImportSource,
  pickMemoryExportDestination,
  sessionSearch,
  sessionRead,
  memorySettings,
  setMemorySettings,
} from './api'

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage?: unknown
  },
}))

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
    await renameFile('src/app.ts', 'src/renamed.ts', 'abc123')
    await deleteFile('src/app.ts', 'abc123')

    expect(mockedInvoke).toHaveBeenCalledWith('write_file', {
      request: {
        path: 'src/app.ts',
        content: 'export const value = 2\n',
        expectedHash: 'abc123',
        create: false,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('rename_file', {
      from: 'src/app.ts',
      to: 'src/renamed.ts',
      expectedHash: 'abc123',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('delete_file', {
      path: 'src/app.ts',
      expectedHash: 'abc123',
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

  it('uses the PTY terminal commands and wires the output channel', async () => {
    const onEvent = vi.fn()
    mockedInvoke.mockResolvedValueOnce({
      id: 'terminal-1',
      shell: '/bin/bash',
      cwd: '/repo',
    })

    const info = await openTerminal({ cols: 80, rows: 24 }, onEvent)
    expect(info.id).toBe('terminal-1')
    const call = mockedInvoke.mock.calls.find(([command]) => command === 'open_terminal')
    expect(call?.[0]).toBe('open_terminal')
    const payload = call?.[1] as {
      request: unknown
      channel: { onmessage?: unknown }
    }
    expect(payload.request).toEqual({ cols: 80, rows: 24 })
    expect(payload.channel.onmessage).toBe(onEvent)

    await writeTerminal('terminal-1', 'ls\r')
    await resizeTerminal('terminal-1', 100, 30)
    await closeTerminal('terminal-1')
    expect(mockedInvoke).toHaveBeenCalledWith('write_terminal', {
      terminalId: 'terminal-1',
      data: 'ls\r',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('resize_terminal', {
      terminalId: 'terminal-1',
      cols: 100,
      rows: 30,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('close_terminal', {
      terminalId: 'terminal-1',
    })
  })

  it('uses the agent command names and wires the stream channel', async () => {
    await getAgentSessions()
    await getAgentSession('session-1')
    await createAgentSession('build')
    await setAgentMode('session-1', 'plan')
    await deleteAgentSession('session-1')
    await approveAgentTool('call-1', 'approve')
    await restoreAgentFileChange('change-1')
    await restoreAgentSessionChanges('session-1')
    await cancelAgent()
    await cancelAgent('session-1')
    await applyAgentWorkspace('session-1')

    const onEvent = vi.fn()
    mockedInvoke.mockResolvedValueOnce(undefined)
    await sendAgentMessage(
      {
        sessionId: 'session-1',
        prompt: 'Inspect the project',
        profileId: 'local',
        consentRemote: false,
      },
      onEvent,
    )

    expect(mockedInvoke).toHaveBeenCalledWith('agent_sessions')
    expect(mockedInvoke).toHaveBeenCalledWith('agent_session', {
      sessionId: 'session-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_create_session', {
      request: { mode: 'build' },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_set_mode', {
      sessionId: 'session-1',
      mode: 'plan',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_delete_session', {
      sessionId: 'session-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_approve', {
      callId: 'call-1',
      decision: 'approve',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_restore_file_change', {
      changeId: 'change-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_restore_session_changes', {
      sessionId: 'session-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_cancel', {})
    expect(mockedInvoke).toHaveBeenCalledWith('agent_cancel', {
      sessionId: 'session-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('agent_apply_workspace', {
      sessionId: 'session-1',
    })
    const call = mockedInvoke.mock.calls.find(
      ([command]) => command === 'agent_send',
    )
    const payload = call?.[1] as {
      request: unknown
      channel: { onmessage?: (event: unknown) => void }
    }
    expect(payload.request).toEqual({
      sessionId: 'session-1',
      prompt: 'Inspect the project',
      profileId: 'local',
      consentRemote: false,
    })
    expect(payload.channel.onmessage).toBe(onEvent)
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


describe('agent web access API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the web settings command names and camelCase settings', async () => {
    await getWebStatus()
    await setWebSettings({
      enabled: true,
      searchEnabled: false,
      obscuraPath: '/usr/bin/obscura',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('web_status')
    expect(mockedInvoke).toHaveBeenCalledWith('set_web_settings', {
      settings: {
        enabled: true,
        searchEnabled: false,
        obscuraPath: '/usr/bin/obscura',
      },
    })
  })
})


describe('voice API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the voice command names and camelCase arguments', async () => {
    const settings = {
      sttBaseUrl: 'http://127.0.0.1:8099/v1',
      sttModel: '',
      sttLanguageMode: 'none' as const,
      sttLanguage: '',
      ttsBaseUrl: 'http://127.0.0.1:8099/v1',
      ttsModel: '',
      ttsVoice: '',
      ttsFormat: 'wav',
      inputBackend: 'auto',
      inputDevice: null,
    }
    await getVoiceStatus()
    await setVoiceSettings(settings)
    await getVoiceDevices()
    await getVoiceDevices('pulseaudio')
    await startVoiceRecording(true)
    await stopVoiceRecording()
    await cancelVoiceRecording()
    await speakText({ text: 'Reply', consentRemote: false })

    expect(mockedInvoke).toHaveBeenCalledWith('voice_status')
    expect(mockedInvoke).toHaveBeenCalledWith('voice_set_settings', { settings })
    expect(mockedInvoke).toHaveBeenCalledWith('voice_devices')
    expect(mockedInvoke).toHaveBeenCalledWith('voice_devices', {
      backend: 'pulseaudio',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('voice_start_recording', {
      consentRemote: true,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('voice_stop_recording')
    expect(mockedInvoke).toHaveBeenCalledWith('voice_cancel_recording')
    expect(mockedInvoke).toHaveBeenCalledWith('voice_speak', {
      request: { text: 'Reply', consentRemote: false },
    })
  })
})

describe('skills API', () => {
  beforeEach(() => {
    mockedInvoke.mockReset()
  })

  it('uses the Task 4 skill command names and camelCase arguments', async () => {
    await skillsOverview()
    await skillsSetMaster(false)
    await skillDetail('user-alpha')
    await skillPreview('user-alpha')
    await skillSetEnabled({
      key: 'user-alpha',
      enabled: true,
      expectedManifestDigest: 'digest-alpha',
    })
    await skillReload()
    await skillImportPreview({
      sourceToken: 'source-token',
      destination: 'project',
    })
    await skillImport({
      reviewToken: 'review-token',
      expectedDigest: 'stage-digest',
      destination: 'project',
    })
    await skillExport({
      key: 'user-alpha',
      destinationToken: 'export-token',
      acknowledge: false,
    })
    await skillExport({
      key: 'user-alpha',
      reviewToken: 'review-token',
      acknowledge: true,
    })
    await skillCreate({
      scope: 'user',
      content: '---\nname: alpha\ndescription: Alpha\n---\n',
      enable: true,
    })
    await skillUpdate({
      key: 'user-alpha',
      content: '---\nname: alpha\ndescription: Alpha edited\n---\n',
      expectedManifestDigest: 'digest-alpha',
      enable: false,
    })
    await skillDelete({
      key: 'user-alpha',
      expectedManifestDigest: 'digest-alpha',
    })
    await skillRoots()
    await skillRootsUpdate({
      action: 'add',
      scope: 'project',
      selectionToken: 'root-token',
    })
    await skillRootsUpdate({
      action: 'add',
      scope: 'user',
      suggestionId: 'suggestion-user',
    })
    await skillRootsUpdate({
      action: 'remove',
      rootId: 'root-1',
    })
    await skillTrustCurrent([
      { key: 'user-alpha', manifestDigest: 'digest-alpha' },
    ])
    await skillReveal('user-alpha')
    await pickSkillImportSource()
    await pickSkillExportDestination()
    await pickSkillRoot('user')

    expect(mockedInvoke).toHaveBeenCalledWith('skills_overview')
    expect(mockedInvoke).toHaveBeenCalledWith('skills_set_master', {
      enabled: false,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_detail', {
      key: 'user-alpha',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_preview', {
      key: 'user-alpha',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_set_enabled', {
      key: 'user-alpha',
      enabled: true,
      expectedManifestDigest: 'digest-alpha',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_reload')
    expect(mockedInvoke).toHaveBeenCalledWith('skill_import_preview', {
      sourceToken: 'source-token',
      destination: 'project',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_import', {
      reviewToken: 'review-token',
      expectedDigest: 'stage-digest',
      destination: 'project',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_export', {
      key: 'user-alpha',
      destinationToken: 'export-token',
      acknowledge: false,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_export', {
      key: 'user-alpha',
      reviewToken: 'review-token',
      acknowledge: true,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_create', {
      scope: 'user',
      content: '---\nname: alpha\ndescription: Alpha\n---\n',
      enable: true,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_update', {
      key: 'user-alpha',
      content: '---\nname: alpha\ndescription: Alpha edited\n---\n',
      expectedManifestDigest: 'digest-alpha',
      enable: false,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_delete', {
      key: 'user-alpha',
      expectedManifestDigest: 'digest-alpha',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_roots')
    expect(mockedInvoke).toHaveBeenCalledWith('skill_roots_update', {
      action: 'add',
      scope: 'project',
      selectionToken: 'root-token',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_roots_update', {
      action: 'add',
      scope: 'user',
      suggestionId: 'suggestion-user',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_roots_update', {
      action: 'remove',
      rootId: 'root-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_trust_current', {
      entries: [{ key: 'user-alpha', manifestDigest: 'digest-alpha' }],
    })
    expect(mockedInvoke).toHaveBeenCalledWith('skill_reveal', {
      key: 'user-alpha',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('pick_skill_import_source')
    expect(mockedInvoke).toHaveBeenCalledWith('pick_skill_export_destination')
    expect(mockedInvoke).toHaveBeenCalledWith('pick_skill_root', {
      scope: 'user',
    })
  })

  it('uses the Task 5/6 memory command names and camelCase arguments', async () => {
    await agentProfile()
    await setAgentProfile('profile text')
    await memoryEntries()
    await memoryEntries('global', 5)
    await memorySearch('needle', 'project', 20)
    await memoryOverview()
    await memoryCreate({
      scope: 'project',
      category: 'lesson',
      title: 'Title',
      content: 'Content',
      tags: ['tag-a'],
      pinned: true,
    })
    await memoryUpdate({
      id: 'entry-1',
      expectedContentHash: 'hash-1',
      category: 'fact',
      title: 'Updated',
      content: 'Updated content',
      tags: [],
      pinned: false,
    })
    await memoryDelete('entry-1')
    await memorySetPinned('entry-1', true)
    await memoryProposals(10)
    await memoryReview({
      proposalId: 'proposal-1',
      action: 'approve',
      category: 'decision',
      title: 'Edited title',
      content: 'Edited content',
      tags: ['tag-b'],
      pinned: false,
    })
    await memoryClear('global')
    await memoryExport('destination-token')
    await memoryImportPreview('source-token')
    await memoryImportPreview('source-token', {
      projectMapping: 'global',
      replaceProfile: true,
      preservePins: false,
    })
    await memoryImport('review-token', 'source-digest', {
      projectMapping: 'currentProject',
      replaceProfile: false,
      preservePins: true,
    })
    await memoryImportBatches()
    await memoryImportUndo('batch-1')
    await pickMemoryImportSource()
    await pickMemoryExportDestination()

    expect(mockedInvoke).toHaveBeenCalledWith('agent_profile')
    expect(mockedInvoke).toHaveBeenCalledWith('set_agent_profile', {
      content: 'profile text',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_entries', {
      scope: null,
      limit: null,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_entries', {
      scope: 'global',
      limit: 5,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_search', {
      query: 'needle',
      scope: 'project',
      limit: 20,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_overview')
    expect(mockedInvoke).toHaveBeenCalledWith('memory_create', {
      input: {
        scope: 'project',
        category: 'lesson',
        title: 'Title',
        content: 'Content',
        tags: ['tag-a'],
        pinned: true,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_update', {
      patch: {
        id: 'entry-1',
        expectedContentHash: 'hash-1',
        category: 'fact',
        title: 'Updated',
        content: 'Updated content',
        tags: [],
        pinned: false,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_delete', {
      id: 'entry-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_set_pinned', {
      id: 'entry-1',
      pinned: true,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_proposals', {
      limit: 10,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_review', {
      decision: {
        proposalId: 'proposal-1',
        action: 'approve',
        category: 'decision',
        title: 'Edited title',
        content: 'Edited content',
        tags: ['tag-b'],
        pinned: false,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_clear', {
      clear: 'global',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_export', {
      destinationToken: 'destination-token',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_import_preview', {
      sourceToken: 'source-token',
      options: null,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_import_preview', {
      sourceToken: 'source-token',
      options: {
        projectMapping: 'global',
        replaceProfile: true,
        preservePins: false,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_import', {
      reviewToken: 'review-token',
      expectedDigest: 'source-digest',
      options: {
        projectMapping: 'currentProject',
        replaceProfile: false,
        preservePins: true,
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_import_batches')
    expect(mockedInvoke).toHaveBeenCalledWith('memory_import_undo', {
      batchId: 'batch-1',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('pick_memory_import_source')
    expect(mockedInvoke).toHaveBeenCalledWith(
      'pick_memory_export_destination',
    )
  })

  it('uses the Task 7 History and memory-settings command names and camelCase arguments', async () => {
    await sessionSearch({ query: 'needle' })
    await sessionSearch({
      query: 'needle',
      projectId: 'prj_abc',
      currentOnly: false,
      limit: 5,
    })
    await sessionSearch({ query: 'needle', currentOnly: true })
    await sessionRead({ sessionId: 'session-1' })
    await sessionRead({ sessionId: 'session-1', offset: 20, limit: 10 })
    await memorySettings()
    await setMemorySettings({ crossProjectRecallEnabled: true })

    expect(mockedInvoke).toHaveBeenCalledWith('session_search', {
      query: 'needle',
      projectId: null,
      currentOnly: false,
      limit: null,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('session_search', {
      query: 'needle',
      projectId: 'prj_abc',
      currentOnly: false,
      limit: 5,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('session_search', {
      query: 'needle',
      projectId: null,
      currentOnly: true,
      limit: null,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('session_read', {
      sessionId: 'session-1',
      offset: null,
      limit: null,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('session_read', {
      sessionId: 'session-1',
      offset: 20,
      limit: 10,
    })
    expect(mockedInvoke).toHaveBeenCalledWith('memory_settings')
    expect(mockedInvoke).toHaveBeenCalledWith('set_memory_settings', {
      settings: { crossProjectRecallEnabled: true },
    })
  })

  it('uses editor LSP command names and camelCase arguments', async () => {
    await startEditorLsp('typescript')
    await getEditorLspDiagnostics('typescript')
    await sendEditorLspCommand('typescript', {
      open: {
        path: 'src/app.ts',
        languageId: 'typescript',
        version: 1,
        text: 'export const value = 1\n',
      },
    })
    await stopEditorLsp('typescript')
    await subscribeEditorLsp(() => {})

    expect(mockedInvoke).toHaveBeenCalledWith('editor_lsp_start', {
      serverId: 'typescript',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('editor_lsp_diagnostics', {
      serverId: 'typescript',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('editor_lsp_command', {
      serverId: 'typescript',
      command: {
        open: {
          path: 'src/app.ts',
          languageId: 'typescript',
          version: 1,
          text: 'export const value = 1\n',
        },
      },
    })
    expect(mockedInvoke).toHaveBeenCalledWith('editor_lsp_stop', {
      serverId: 'typescript',
    })
    expect(mockedInvoke).toHaveBeenCalledWith('editor_lsp_subscribe', {
      channel: expect.anything(),
    })
  })

  it('uses workspace snapshot, probe and preference command names', async () => {
    await workspaceSnapshotList()
    await localDataStatus()
    await purgeRawCheckpoints()
    await workspaceSnapshotLoad('snapshot-1', 1)
    await workspaceSnapshotSave(1, { schema: 1 })
    await workspaceSnapshotForget('snapshot-1', 1)
    await workspaceSnapshotPurge(1)
    await workspaceReportDirty(1, ['src/a.ts'])
    await workspaceBeginDirtyProbe(1, ['src/a.ts'])
    await workspaceDirtyProbeResponse({
      requestId: 'probe-1',
      generation: 1,
      dirtyPaths: [],
    })
    await workspaceExpireDirtyProbe('probe-1')
    await workspacePreferences()
    await workspaceSetPreferences({
      rememberWorkspace: true,
      rememberTerminalHistory: false,
      keepRawFileCheckpoints: false,
    })
    await subscribeWorkspace(() => {})

    for (const name of [
      'workspace_snapshot_list',
      'local_data_status',
      'purge_raw_checkpoints',
      'workspace_snapshot_load',
      'workspace_snapshot_save',
      'workspace_snapshot_forget',
      'workspace_snapshot_purge',
      'workspace_report_dirty',
      'workspace_begin_dirty_probe',
      'workspace_dirty_probe_response',
      'workspace_expire_dirty_probe',
      'workspace_preferences',
      'workspace_set_preferences',
      'workspace_subscribe',
    ]) {
      expect(mockedInvoke.mock.calls.some(([command]) => command === name)).toBe(true)
    }
  })


  it('uses patch and change-set command names', async () => {
    await patchFile({ path: 'src/a.ts', create: false, edits: [] })
    await agentDecideChangeSet('patch-1', 'deny')
    await workspaceConfirmApply('apply-1', 1, [])
    await workspaceCancelApply('apply-1')
    for (const name of [
      'patch_file',
      'agent_decide_change_set',
      'workspace_confirm_apply',
      'workspace_cancel_apply',
    ]) {
      expect(mockedInvoke.mock.calls.some(([command]) => command === name)).toBe(true)
    }
  })


  it('uses media command names', async () => {
    await mediaOpen('src/a.png')
    await mediaRead('media-1')
    await mediaRevoke('media-1')
    await mediaRevokeProject()
    for (const name of ['media_open', 'media_read', 'media_revoke', 'media_revoke_project']) {
      expect(mockedInvoke.mock.calls.some(([command]) => command === name)).toBe(true)
    }
  })


  it('uses validated link command name', async () => {
    await openValidatedLink('https://example.com')
    expect(mockedInvoke.mock.calls.some(([command]) => command === 'open_validated_link')).toBe(true)
  })


  it('uses Git command names', async () => {
    await gitTrustPreview()
    await gitTrustGrant({ projectRoot: '/repo', executable: '/usr/bin/git', argvDigest: 'git-readonly-v1' })
    await gitTrustRevoke()
    await gitStatus()
    await gitDiff('src/a.txt', false)
    await gitGutter('src/a.txt', 1, 'hash')
    await gitWriteState()
    await gitWriteGrant()
    await gitStage('t', ['src/a.txt'])
    await gitUnstage('t', ['src/a.txt'])
    await gitApplyHunk('t', 'src/a.txt', '@@ -1 +1 @@\n', false)
    await gitCommit('t', 'message', { name: null, email: null })
    for (const name of ['git_trust_preview', 'git_trust_grant', 'git_trust_revoke', 'git_status', 'git_diff', 'git_gutter', 'git_write_state', 'git_write_grant', 'git_stage', 'git_unstage', 'git_apply_hunk', 'git_commit']) {
      expect(mockedInvoke.mock.calls.some(([command]) => command === name)).toBe(true)
    }
  })


  it('uses replace command names', async () => {
    await replacePrepare({ paths: ['src/a.ts'], query: { query: 'one', caseSensitive: false, wholeWord: false }, replacement: '1' })
    await replaceApply('replace-1')
    await workspaceConfirmReplace('apply-1', 1, [])
    await replaceCancel('apply-1')
    await replaceUndo('replace-1')
    for (const name of ['replace_prepare', 'replace_apply', 'workspace_confirm_replace', 'replace_cancel', 'replace_undo']) {
      expect(mockedInvoke.mock.calls.some(([command]) => command === name)).toBe(true)
    }
  })

})
