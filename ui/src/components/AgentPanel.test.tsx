import { act, render, screen, waitFor } from '@testing-library/react'
import axe from 'axe-core'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  agentStoryContext,
  allowAgentCommandForSession,
  applyAgentWorkspace,
  approveAgentTool,
  cancelAgent,
  cancelVoiceRecording,
  createAgentSession,
  deleteAgentSession,
  getAgentSession,
  getAgentSandboxStatus,
  getAgentSessionCommandRules,
  getAgentSessions,
  getAiProviders,
  getVoiceStatus,
  getWebStatus,
  restoreAgentFileChange,
  restoreAgentSessionChanges,
  sendAgentMessage,
  skillsOverview,
  setAgentMode,
  setAgentPermissionMode,
  startVoiceRecording,
  stopVoiceRecording,
} from '../api'
import type {
  AgentApprovalDetails,
  AgentContextItem,
  AgentDiscoverTestsDetails,
  AgentFileChangeView,
  AgentMessageView,
  AgentMode,
  AgentPermissionMode,

  AgentRunTestsDetails,
  AgentSessionView,
  AgentStreamEvent,
  AgentUsage,
  AiProvider,
  SkillsOverview,
  VoiceStatus,
} from '../types'
import { AgentPanel, type AgentPanelProps } from './AgentPanel'

vi.mock('../api', () => ({
  agentStoryContext: vi.fn(),
  allowAgentCommandForSession: vi.fn(),
  getAgentSandboxStatus: vi.fn().mockResolvedValue({
    backend: 'bubblewrap',
    available: true,
    detail: 'sandbox ready',
  }),
  getAgentSessionCommandRules: vi.fn().mockResolvedValue([]),
  revokeAgentSessionCommandRule: vi.fn().mockResolvedValue(true),
  applyAgentWorkspace: vi.fn(),
  approveAgentTool: vi.fn(),
  cancelAgent: vi.fn(),
  createAgentSession: vi.fn(),
  deleteAgentSession: vi.fn(),
  getAgentSession: vi.fn(),
  getAgentSessions: vi.fn(),
  getAiProviders: vi.fn(),
  getMcpServers: vi.fn().mockResolvedValue([]),
  getWebStatus: vi.fn(),
  restoreAgentFileChange: vi.fn(),
  restoreAgentSessionChanges: vi.fn(),
  sendAgentMessage: vi.fn(),
  skillsOverview: vi.fn().mockResolvedValue({
    master: true,
    projectRoot: null,
    roots: [],
    rootSuggestions: [],
    candidates: [],
    modelCatalog: [],
    userChoices: [],
    warnings: [],
    operationLog: [],
    limits: {
      maxCatalogSkills: 64,
      maxCatalogCharacters: 12_000,
      maxBodyCharacters: 12_000,
      maxEnvelopeCharacters: 20_000,
      maxResourceEntries: 200,
    },
  }),
  setAgentMode: vi.fn(),
  setAgentPermissionMode: vi.fn(),
  getProjectConfig: vi.fn().mockResolvedValue({
    path: '',
    exists: false,
    error: null,
    actions: [],
    defaultPermissionMode: null,
  }),
  runProjectAction: vi.fn(),
  openExternal: vi.fn().mockResolvedValue(undefined),
  setWebSettings: vi.fn(),
  getVoiceStatus: vi.fn().mockResolvedValue({
    settings: {
      sttBaseUrl: '',
      sttModel: '',
      sttLanguageMode: 'none',
      sttLanguage: '',
      ttsBaseUrl: '',
      ttsModel: '',
      ttsVoice: '',
      ttsFormat: 'wav',
      inputBackend: 'auto',
      inputDevice: null,
    },
    inputBackends: [{ id: 'auto', label: 'Automatic (system default)' }],
    sttConfigured: false,
    sttLocal: false,
    sttHasKey: false,
    ttsConfigured: false,
    ttsLocal: false,
    ttsHasKey: false,
    recording: false,
    maxSeconds: 60,
  }),
  getVoiceDevices: vi.fn().mockResolvedValue([]),
  setVoiceSettings: vi.fn(),
  startVoiceRecording: vi.fn(),
  stopVoiceRecording: vi.fn(),
  cancelVoiceRecording: vi.fn().mockResolvedValue(undefined),
  speakText: vi.fn(),
}))

const mockAgentStoryContext = vi.mocked(agentStoryContext)
const mockAllowAgentCommandForSession = vi.mocked(allowAgentCommandForSession)
const mockGetAgentSandboxStatus = vi.mocked(getAgentSandboxStatus)
const mockGetAgentSessionCommandRules = vi.mocked(getAgentSessionCommandRules)
const mockApplyAgentWorkspace = vi.mocked(applyAgentWorkspace)
const mockApproveAgentTool = vi.mocked(approveAgentTool)
const mockCancelAgent = vi.mocked(cancelAgent)
const mockCreateAgentSession = vi.mocked(createAgentSession)
const mockDeleteAgentSession = vi.mocked(deleteAgentSession)
const mockGetAgentSession = vi.mocked(getAgentSession)
const mockGetAgentSessions = vi.mocked(getAgentSessions)
const mockGetAiProviders = vi.mocked(getAiProviders)
const mockRestoreAgentFileChange = vi.mocked(restoreAgentFileChange)
const mockRestoreAgentSessionChanges = vi.mocked(restoreAgentSessionChanges)
const mockSendAgentMessage = vi.mocked(sendAgentMessage)
const mockSetAgentMode = vi.mocked(setAgentMode)
const mockSetAgentPermissionMode = vi.mocked(setAgentPermissionMode)
const mockGetWebStatus = vi.mocked(getWebStatus)
const mockGetVoiceStatus = vi.mocked(getVoiceStatus)
const mockStartVoiceRecording = vi.mocked(startVoiceRecording)
const mockStopVoiceRecording = vi.mocked(stopVoiceRecording)
const mockCancelVoiceRecording = vi.mocked(cancelVoiceRecording)
const mockSkillsOverview = vi.mocked(skillsOverview)

function emptySkillsOverview(): SkillsOverview {
  return {
    master: true,
    projectRoot: null,
    roots: [],
    rootSuggestions: [],
    candidates: [],
    modelCatalog: [],
    userChoices: [],
    warnings: [],
    operationLog: [],
    limits: {
      maxCatalogSkills: 64,
      maxCatalogCharacters: 12_000,
      maxBodyCharacters: 12_000,
      maxEnvelopeCharacters: 20_000,
      maxResourceEntries: 200,
    },
  }
}

const localProvider: AiProvider = {
  id: 'local-provider',
  name: 'Local model',
  kind: 'open_ai_compatible',
  baseUrl: 'http://127.0.0.1:1234/v1',
  model: 'local-model',
  timeoutMs: 60_000,
  contextTokens: 32_000,
  isDefault: true,
  local: true,
  hasKey: false,
  keyPersisted: false,
}

const remoteProvider: AiProvider = {
  ...localProvider,
  id: 'remote-provider',
  name: 'Remote model',
  local: false,
}

function voiceStatus(overrides: Partial<VoiceStatus> = {}): VoiceStatus {
  return {
    settings: {
      sttBaseUrl: '',
      sttModel: '',
      sttLanguageMode: 'none',
      sttLanguage: '',
      ttsBaseUrl: '',
      ttsModel: '',
      ttsVoice: '',
      ttsFormat: 'wav',
      inputBackend: 'auto',
      inputDevice: null,
    },
    inputBackends: [{ id: 'auto', label: 'Automatic (system default)' }],
    sttConfigured: false,
    sttLocal: false,
    sttHasKey: false,
    ttsConfigured: false,
    ttsLocal: false,
    ttsHasKey: false,
    recording: false,
    maxSeconds: 60,
    ...overrides,
  }
}

let sessions: AgentSessionView[] = []
let messages: Map<string, AgentMessageView[]> = new Map()
let fileChanges: Map<string, AgentFileChangeView[]> = new Map()
let sequence = 0

function session(id = 'session-1', mode: AgentMode = 'build'): AgentSessionView {
  return {
    id,
    projectRoot: '/repo',
    title: 'Existing session',
    mode,
    providerId: 'local-provider',
    model: 'local-model',
    createdAtMs: 1,
    updatedAtMs: 2,
  }
}

function noUsage(sessionId: string): AgentUsage {
  return {
    sessionId,
    requests: 0,
    reportedInputTokens: 0,
    reportedOutputTokens: 0,
    estimatedInputTokens: 0,
    estimatedOutputTokens: 0,
    incompleteRequests: 0,
    unrecordedReplies: 0,
    latest: null,
  }
}

function addMessage(
  sessionId: string,
  role: AgentMessageView['role'],
  content: string,
  metadata: unknown = null,
): AgentMessageView {
  sequence += 1
  const message: AgentMessageView = {
    id: `message-${sequence}`,
    sessionId,
    role,
    content,
    metadata,
    createdAtMs: sequence,
  }
  const list = messages.get(sessionId) ?? []
  list.push(message)
  messages.set(sessionId, list)
  return message
}

function addChange(sessionId: string, path: string): AgentFileChangeView {
  sequence += 1
  const change: AgentFileChangeView = {
    id: `change-${sequence}`,
    sessionId,
    toolCallId: 'call-1',
    path,
    action: 'write',
    beforeHash: 'before',
    afterHash: 'after',
    createdAtMs: sequence,
  }
  const list = fileChanges.get(sessionId) ?? []
  list.push(change)
  fileChanges.set(sessionId, list)
  return change
}

async function reply(
  request: { sessionId: string; prompt: string },
  onEvent: (event: AgentStreamEvent) => void,
) {
  const user = addMessage(request.sessionId, 'user', request.prompt)
  onEvent({ type: 'message', message: user })
  const assistant = addMessage(
    request.sessionId,
    'assistant',
    'The agent finished.',
  )
  onEvent({ type: 'delta', text: 'The agent ' })
  onEvent({ type: 'delta', text: 'finished.' })
  onEvent({ type: 'message', message: assistant })
  onEvent({ type: 'done', sessionId: request.sessionId })
}

function installBackend(initialSessions: AgentSessionView[] = []) {
  sessions = initialSessions
  messages = new Map()
  fileChanges = new Map()
  sequence = 0

  mockGetAiProviders.mockResolvedValue([localProvider])
  mockGetAgentSessions.mockImplementation(async () => [...sessions])
  mockGetAgentSession.mockImplementation(async (sessionId: string) => {
    const found = sessions.find((item) => item.id === sessionId)
    if (!found) throw new Error('session not found')
    return {
      session: found,
      messages: [...(messages.get(sessionId) ?? [])],
      fileChanges: [...(fileChanges.get(sessionId) ?? [])],
      usage: noUsage(sessionId),
    }
  })
  mockCreateAgentSession.mockImplementation(async (mode: AgentMode) => {
    const created = { ...session(`new-${++sequence}`, mode), title: 'New session' }
    sessions = [created, ...sessions]
    return created
  })
  mockSetAgentMode.mockImplementation(async (sessionId: string, mode: AgentMode) => {
    const updated = sessions.find((item) => item.id === sessionId)
    if (!updated) throw new Error('session not found')
    updated.mode = mode
    return { ...updated }
  })
  mockSetAgentPermissionMode.mockImplementation(
    async (sessionId: string, permissionMode: AgentPermissionMode) => {
      const updated = sessions.find((item) => item.id === sessionId)
      if (!updated) throw new Error('session not found')
      updated.permissionMode = permissionMode
      return { ...updated }
    },
  )
  mockDeleteAgentSession.mockImplementation(async (sessionId: string) => {
    sessions = sessions.filter((item) => item.id !== sessionId)
    messages.delete(sessionId)
    fileChanges.delete(sessionId)
    return true
  })
  mockApproveAgentTool.mockResolvedValue(undefined)
  mockCancelAgent.mockResolvedValue(undefined)
  mockApplyAgentWorkspace.mockResolvedValue(['beta.txt'])
  mockRestoreAgentFileChange.mockImplementation(async (changeId: string) => {
    const all = [...fileChanges.values()].flat()
    const found = all.find((item) => item.id === changeId)
    if (!found) throw new Error('change not found')
    const restored: AgentFileChangeView = {
      ...found,
      id: `restore-${++sequence}`,
      action: 'restore',
      beforeHash: found.afterHash,
      afterHash: found.beforeHash,
    }
    const list = fileChanges.get(found.sessionId) ?? []
    list.push(restored)
    fileChanges.set(found.sessionId, list)
    return restored
  })
  mockRestoreAgentSessionChanges.mockImplementation(async (sessionId: string) => {
    const list = fileChanges.get(sessionId) ?? []
    const paths = [...new Set(list.map((item) => item.path))]
    const restored = paths.map((path) => {
      const record: AgentFileChangeView = {
        id: `restore-all-${++sequence}`,
        sessionId,
        toolCallId: 'restore-session',
        path,
        action: 'restore',
        beforeHash: 'after',
        afterHash: 'before',
        createdAtMs: sequence,
      }
      return record
    })
    fileChanges.set(sessionId, [...list, ...restored])
    return restored
  })
  mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
    await reply(request, onEvent)
  })
}

function renderPanel(
  onWorkspaceFilesChanged?: (() => void) | Partial<AgentPanelProps>,
) {
  const extra =
    typeof onWorkspaceFilesChanged === 'function'
      ? { onWorkspaceFilesChanged }
      : (onWorkspaceFilesChanged ?? {})
  return render(
    <AgentPanel
      projectRoot="/repo"
      active
      providerRevision={0}
      onOpenAiSettings={() => undefined}
      {...extra}
    />,
  )
}

async function waitForReady() {
  const textarea = await screen.findByLabelText('Agent message')
  await waitFor(() => expect(textarea).toBeEnabled())
  return textarea
}

async function expectNoAxeViolations() {
  const results = await axe.run(document.body, {
    rules: {
      'color-contrast': { enabled: false },
      region: { enabled: false },
    },
  })
  expect(results.violations).toEqual([])
}

const runTestsVitestItems: AgentRunTestsDetails = {
  kind: 'runTests',
  previewId: 'preview_4',
  runId: 'run_01ARZ3NDEKTSV4RRFFQ69G5FAY',
  label: 'Tests: Vitest · 2 tests',
  providerId: 'vitest',
  rootId: 'vitest',
  profileId: 'run',
  scope: {
    type: 'items',
    rootId: 'vitest',
    itemIds: [
      'vitest:src/math.test.ts:adds numbers',
      "vitest:src/math.test.ts:formats 'quoted' output",
    ],
  },
  expiresAtMs: 1893456000000,
  commands: [
    {
      program: '/repo/node_modules/.bin/vitest',
      args: [
        'run',
        '--reporter=tap',
        '--reporter=json',
        '--outputFile.json=/tmp/elucid-data/test-reports/run_01ARZ3NDEKTSV4RRFFQ69G5FAY/run_01ARZ3NDEKTSV4RRFFQ69G5FAY-0.json',
        '--includeTaskLocation',
        'src/math.test.ts',
        '-t',
        '^adds numbers$',
      ],
      cwd: '/repo',
      envKeys: [],
    },
    {
      program: '/repo/node_modules/.bin/vitest',
      args: [
        'run',
        '--reporter=tap',
        '--reporter=json',
        '--outputFile.json=/tmp/elucid-data/test-reports/run_01ARZ3NDEKTSV4RRFFQ69G5FAY/run_01ARZ3NDEKTSV4RRFFQ69G5FAY-1.json',
        '--includeTaskLocation',
        'src/math.test.ts',
        '-t',
        "^formats 'quoted' output$",
      ],
      cwd: '/repo',
      envKeys: [],
    },
  ],
}

const runTestsCargoAll: AgentRunTestsDetails = {
  kind: 'runTests',
  previewId: 'preview_5',
  runId: 'run_01ARZ3NDEKTSV4RRFFQ69G5FAZ',
  label: 'Tests: Cargo · all',
  providerId: 'cargo',
  rootId: 'cargo',
  profileId: 'run',
  scope: { type: 'all' },
  expiresAtMs: 1893456600000,
  commands: [
    {
      program: '/usr/bin/cargo',
      args: [
        'nextest',
        'run',
        '--color',
        'never',
        '--message-format',
        'libtest-json-plus',
        '--message-format-version',
        '0.1',
        '--package',
        'elucid-fixture',
      ],
      cwd: '/repo',
      envKeys: ['NEXTEST_EXPERIMENTAL_LIBTEST_JSON'],
    },
  ],
}

const discoverTestsTooling: AgentDiscoverTestsDetails = {
  kind: 'discoverTests',
  projectRoot: '/repo',
  discoveryMayExecuteTooling: true,
  providers: [
    {
      providerId: 'vitest',
      label: 'Vitest',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: true,
      fileScopeFallback: false,
    },
    {
      providerId: 'cargo',
      label: 'Cargo',
      available: false,
      reason:
        'cargo toolchain not found (install cargo to enable the Cargo provider)',
      rootCount: 0,
      discoveryRequiresTooling: true,
      fileScopeFallback: true,
    },
    {
      providerId: 'ctrf',
      label: 'CTRF',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: false,
      fileScopeFallback: false,
    },
  ],
  roots: [
    {
      id: 'vitest',
      providerId: 'vitest',
      label: 'elucid-fixture',
      cwd: '/repo',
    },
    {
      id: 'ctrf:unit',
      providerId: 'ctrf',
      label: 'Unit tests',
      cwd: '/repo',
    },
  ],
  notice: 'Discovery may execute project test tooling. This is not a test run.',
}

function exactCommand(program: string, args: string[]): string {
  return [program, ...args].map((part) => JSON.stringify(part)).join(' ')
}

beforeEach(() => {
  vi.clearAllMocks()
  mockSkillsOverview.mockResolvedValue(emptySkillsOverview())
  mockGetVoiceStatus.mockResolvedValue(voiceStatus())
  mockCancelVoiceRecording.mockResolvedValue(undefined)
  mockGetAgentSandboxStatus.mockResolvedValue({
    backend: 'bubblewrap',
    available: true,
    detail: 'sandbox ready',
  })
  mockGetAgentSessionCommandRules.mockResolvedValue([])
  mockGetWebStatus.mockResolvedValue({
    enabled: false,
    searchEnabled: false,
    obscuraPath: null,
    resolvedPath: null,
    version: null,
    available: true,
    error: null,
    searchProvider: 'Keenable via Obscura MCP',
  })
  installBackend()
})

describe('AgentPanel', () => {
  it('creates a session and sends a prompt with workspace output', async () => {
    const user = userEvent.setup()
    renderPanel()

    expect(await screen.findByText('Start an agent session')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'New agent session' }))
    await waitFor(() => expect(mockCreateAgentSession).toHaveBeenCalledWith('build'))

    const textarea = await waitForReady()
    await user.type(textarea, 'Inspect this project')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    await waitFor(() =>
      expect(mockSendAgentMessage).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: expect.any(String),
          prompt: 'Inspect this project',
          profileId: 'local-provider',
          consentRemote: false,
        }),
        expect.any(Function),
      ),
    )
    expect(await screen.findByText('Inspect this project')).toBeInTheDocument()
    expect(await screen.findByText('The agent finished.')).toBeInTheDocument()
    expect(screen.getByLabelText('Agent message')).toHaveValue('')
  })

  it('shows only a diff after approval and calls the approval command', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    const onWorkspaceFilesChanged = vi.fn()
    renderPanel(onWorkspaceFilesChanged)
    const textarea = await waitForReady()
    let emit: ((event: AgentStreamEvent) => void) | null = null
    let resolveTurn: (() => void) | null = null
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      emit = onEvent
      const userMessage = addMessage(request.sessionId, 'user', request.prompt)
      onEvent({ type: 'message', message: userMessage })

      const call = {
        id: 'call-1',
        name: 'write_file',
        arguments: { path: 'src/app.ts', content: 'new content\n' },
        summary: 'Write src/app.ts',
      }
      const assistant = addMessage(
        request.sessionId,
        'assistant',
        'I will update it.',
        { toolCall: call },
      )
      onEvent({ type: 'message', message: assistant })
      onEvent({
        type: 'approval_requested',
        callId: 'call-1',
        tool: 'write_file',
        summary: 'Write src/app.ts',
        details: {
          kind: 'writeFile',
          path: 'src/app.ts',
          create: false,
          beforeHash: 'old',
          afterHash: 'new',
        },
        diff: '--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1 +1 @@\n-old content\n+new content',
      })
      await new Promise<void>((resolve) => {
        resolveTurn = resolve
      })
    })

    await user.type(textarea, 'Change the file')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    const approve = await screen.findByRole('button', { name: 'Approve write_file' })
    await waitFor(() => expect(approve).toHaveFocus())
    expect(screen.getByText('Proposed change')).toBeInTheDocument()
    expect(screen.getByText('+new content')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Deny write_file' })).toBeInTheDocument()

    await user.click(approve)
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith('call-1', 'approve'),
    )

    await act(async () => {
      if (!emit) throw new Error('missing event emitter')
      addMessage('session-1', 'tool', 'The file was updated.', {
        toolCallId: 'call-1',
        toolName: 'write_file',
        status: 'ok',
        summary: 'Updated src/app.ts',
        diff: '--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1 +1 @@\n-old content\n+new content',
      })
      addChange('session-1', 'src/app.ts')
      emit({
        type: 'message',
        message: messages.get('session-1')!.at(-1)!,
      })
      emit({
        type: 'message',
        message: addMessage('session-1', 'assistant', 'All done.'),
      })
      emit({ type: 'done', sessionId: 'session-1' })
      resolveTurn?.()
    })

    expect(await screen.findByText('All done.')).toBeInTheDocument()
    await waitFor(() =>
      expect(screen.getByLabelText('Agent message')).toHaveFocus(),
    )
    expect(onWorkspaceFilesChanged).toHaveBeenCalled()
    expect(await screen.findByText(/1 file change in this session/)).toBeInTheDocument()
  })

  it('ignores a stale session-list response after creating a session', async () => {
    const user = userEvent.setup()
    installBackend()
    let resolveList: ((items: AgentSessionView[]) => void) | undefined
    mockGetAgentSessions.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveList = resolve
        }),
    )
    renderPanel()
    await user.click(
      await screen.findByRole('button', { name: 'New agent session' }),
    )
    await waitFor(() => expect(mockCreateAgentSession).toHaveBeenCalled())
    const created = sessions[0]
    const select = screen.getByLabelText('Agent session') as HTMLSelectElement
    await waitFor(() => expect(select.value).toBe(created.id))

    await act(async () => resolveList?.([]))
    expect(select.value).toBe(created.id)
    expect(screen.getByText('New session')).toBeInTheDocument()
  })

  it('keeps a mode change made during a background detail refresh', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    let resolveDetail:
      | ((detail: Awaited<ReturnType<typeof getAgentSession>>) => void)
      | undefined
    mockGetAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveDetail = resolve
        }),
    )

    await user.type(textarea, 'Finish this turn')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await waitFor(() => expect(resolveDetail).toBeDefined())
    const plan = screen.getByRole('button', { name: 'Plan' })
    expect(plan).toBeEnabled()
    await user.click(plan)
    await waitFor(() =>
      expect(mockSetAgentMode).toHaveBeenCalledWith('session-1', 'plan'),
    )

    await act(async () =>
      resolveDetail?.({
        session: session('session-1', 'build'),
        messages: [],
        fileChanges: [],
        usage: noUsage('session-1'),
      }),
    )
    expect(plan).toHaveAttribute('aria-pressed', 'true')
    expect(screen.getByRole('button', { name: 'Build' })).toHaveAttribute(
      'aria-pressed',
      'false',
    )
  })

  it('shows the page, target and value for a web action approval', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-web',
        name: 'web_action',
        arguments: {
          action: 'fill',
          ref: 'e1-2',
          value: 'person@example.com',
        },
        summary: 'Fill e1-2',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will fill the form.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-web',
        tool: 'web_action',
        summary: 'Fill e1-2',
        details: {
          kind: 'webAction',
          action: 'fill',
          ref: 'e1-2',
          value: 'person@example.com',
          key: null,
          url: 'https://example.com/signup',
          title: 'Sign up',
        },
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Fill the signup form')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await screen.findByRole('button', {
      name: 'Approve web_action',
    })
    expect(screen.getByText('https://example.com/signup')).toBeInTheDocument()
    expect(screen.getByText('person@example.com')).toBeInTheDocument()
    expect(screen.getByText('Sign up')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Deny web_action' }))
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith('call-web', 'deny'),
    )
  })

  it('requires consent before sending to a remote provider', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockGetAiProviders.mockResolvedValue([remoteProvider])
    renderPanel()
    const textarea = await waitForReady()
    await user.type(textarea, 'Check this')

    const send = screen.getByRole('button', { name: 'Send message' })
    expect(send).toBeDisabled()
    await user.click(screen.getByRole('checkbox'))
    expect(send).toBeEnabled()
    await user.click(send)

    await waitFor(() =>
      expect(mockSendAgentMessage).toHaveBeenCalledWith(
        expect.objectContaining({
          prompt: 'Check this',
          profileId: 'remote-provider',
          consentRemote: true,
        }),
        expect.any(Function),
      ),
    )
  })

  describe('Story context', () => {
    const storyItem: AgentContextItem = {
      contextId: 'story-1-2',
      source: 'story',
      label: 'GET /api/orders',
      descriptor: { actionId: 'action-1', stepId: 'step-1', errors: 1 },
      providerText: 'Story action-1\n| error: no such column',
      providerDigest: 'digest',
      retainedText: 'Story action-1\n| error: no such column',
      retainedDigest: 'digest',
      truncated: false,
      omitted: false,
    }
    const target = {
      kind: 'step',
      actionId: 'action-1',
      stepId: 'step-1',
    } as const

    it('previews the exact text and sends nothing until the user does', async () => {
      const user = userEvent.setup()
      installBackend([session()])
      mockAgentStoryContext.mockResolvedValue(storyItem)
      const onStoryTargetHandled = vi.fn()
      renderPanel({ storyTarget: target, onStoryTargetHandled })

      expect(
        await screen.findByText('Story step: GET /api/orders'),
      ).toBeInTheDocument()
      expect(mockAgentStoryContext).toHaveBeenCalledTimes(1)
      expect(mockAgentStoryContext).toHaveBeenCalledWith('action-1', 'step-1')
      expect(onStoryTargetHandled).toHaveBeenCalledTimes(1)
      expect(mockSendAgentMessage).not.toHaveBeenCalled()
      await user.click(screen.getByText('Show what is sent'))
      expect(screen.getByText(/\| error: no such column/)).toBeVisible()

      const textarea = screen.getByRole('textbox', {
        name: 'Agent message',
      })
      expect(textarea).toHaveValue('Find out why this failed and suggest a fix.')
      await user.click(screen.getByRole('button', { name: 'Send message' }))
      await waitFor(() =>
        expect(mockSendAgentMessage).toHaveBeenCalledWith(
          expect.objectContaining({ contextItems: [storyItem] }),
          expect.any(Function),
        ),
      )
      expect(
        screen.queryByText('Story step: GET /api/orders'),
      ).not.toBeInTheDocument()
    })

    it('creates a session when there is none and lets the user remove the Story', async () => {
      const user = userEvent.setup()
      installBackend([])
      mockAgentStoryContext.mockResolvedValue(storyItem)
      renderPanel({ storyTarget: target })

      await user.click(
        await screen.findByRole('button', {
          name: 'Remove Story step: GET /api/orders',
        }),
      )
      expect(mockCreateAgentSession).toHaveBeenCalledTimes(1)
      expect(
        screen.queryByText('Story step: GET /api/orders'),
      ).not.toBeInTheDocument()
    })

    it('shows an error when the Story cannot be prepared', async () => {
      installBackend([session()])
      mockAgentStoryContext.mockRejectedValue('the Story is gone')
      renderPanel({ storyTarget: target })
      expect(await screen.findByText('the Story is gone')).toBeInTheDocument()
    })

    it('keeps sent Stories visible and names the remote recipient of tool reads', async () => {
      installBackend([session()])
      addMessage('session-1', 'context', 'Story action-1', {
        contextKind: 'attachment',
        source: 'story',
        label: 'GET /api/orders',
        budgetStatus: 'accepted',
      })
      addMessage('session-1', 'assistant', 'Checking.', {
        toolCall: {
          id: 'call-1',
          name: 'read_run_logs',
          arguments: {},
          summary: 'Read run logs',
        },
      })
      addMessage('session-1', 'tool', 'Run logs, oldest to newest.', {
        toolCallId: 'call-1',
        toolName: 'read_run_logs',
        status: 'ok',
        summary: 'Read 4 run log lines',
        sentTo: { provider: 'Remote model', remote: true },
      })
      renderPanel()
      expect(
        await screen.findByText(
          'Story sent with your message: GET /api/orders',
        ),
      ).toBeInTheDocument()
      expect(
        screen.getByText('Masked text sent to the remote provider Remote model'),
      ).toBeInTheDocument()
    })
  })

  it('switches mode through the engine command and disables the controls while running', async () => {
    const user = userEvent.setup()
    installBackend([session('session-1', 'ask')])
    renderPanel()
    await waitForReady()

    await user.click(screen.getByRole('button', { name: 'Build' }))
    await waitFor(() =>
      expect(mockSetAgentMode).toHaveBeenCalledWith('session-1', 'build'),
    )
    expect(screen.getByRole('button', { name: 'Build' })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  })

  it('switches tool permissions through the engine command', async () => {
    const user = userEvent.setup()
    installBackend([session('session-1', 'build')])
    renderPanel()
    await waitForReady()
    const select = await screen.findByLabelText('Tool permissions')
    expect(select).toHaveValue('supervised')
    await user.selectOptions(select, 'auto_accept_edits')
    await waitFor(() =>
      expect(mockSetAgentPermissionMode).toHaveBeenCalledWith(
        'session-1',
        'auto_accept_edits',
      ),
    )
  })

  it('has no axe violations in a session with a completed tool call', async () => {
    installBackend([session()])
    addMessage('session-1', 'user', 'Change the file.')
    addMessage('session-1', 'assistant', '', {
      toolCall: {
        id: 'call-1',
        name: 'write_file',
        arguments: { path: 'src/app.ts', content: 'new content\n' },
        summary: 'Write src/app.ts',
      },
    })
    addMessage('session-1', 'tool', 'The file was updated.', {
      toolCallId: 'call-1',
      toolName: 'write_file',
      status: 'ok',
      summary: 'Updated src/app.ts',
      diff: '--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1 +1 @@\n-old\n+new',
    })
    addChange('session-1', 'src/app.ts')
    addMessage('session-1', 'assistant', 'All done.')

    renderPanel()
    expect(await screen.findByText('All done.')).toBeInTheDocument()
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
  })

  it('keeps a newer approval interactive while an earlier approval response is pending', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    let emit: ((event: AgentStreamEvent) => void) | null = null
    let resolveTurn: (() => void) | null = null
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      emit = onEvent
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-1',
        name: 'write_file',
        arguments: { path: 'src/app.ts' },
        summary: 'Write src/app.ts',
      }
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'assistant', 'Update app.ts.', {
          toolCall: call,
        }),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-1',
        tool: 'write_file',
        summary: 'Write src/app.ts',
        details: {
          kind: 'writeFile',
          path: 'src/app.ts',
          create: false,
          beforeHash: 'old',
          afterHash: 'new',
        },
        diff: '--- a/src/app.ts\n+++ b/src/app.ts',
      })
      await new Promise<void>((resolve) => {
        resolveTurn = resolve
      })
    })
    let resolveFirstApproval: (() => void) | null = null
    mockApproveAgentTool.mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          resolveFirstApproval = resolve
        }),
    )

    await user.type(textarea, 'Change two files')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    const first = await screen.findByRole('button', {
      name: 'Approve write_file',
    })
    await user.click(first)
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith('call-1', 'approve'),
    )

    await act(async () => {
      if (!emit) throw new Error('missing event emitter')
      emit({
        type: 'message',
        message: addMessage('session-1', 'tool', 'Updated src/app.ts.', {
          toolCallId: 'call-1',
          toolName: 'write_file',
          status: 'ok',
          summary: 'Updated src/app.ts',
        }),
      })
      const secondCall = {
        id: 'call-2',
        name: 'write_file',
        arguments: { path: 'src/other.ts' },
        summary: 'Write src/other.ts',
      }
      emit({
        type: 'message',
        message: addMessage(
          'session-1',
          'assistant',
          'Update other.ts.',
          { toolCall: secondCall },
        ),
      })
      emit({
        type: 'approval_requested',
        callId: 'call-2',
        tool: 'write_file',
        summary: 'Write src/other.ts',
        details: {
          kind: 'writeFile',
          path: 'src/other.ts',
          create: false,
          beforeHash: 'old',
          afterHash: 'new',
        },
        diff: '--- a/src/other.ts\n+++ b/src/other.ts',
      })
    })

    const second = await screen.findByRole('button', {
      name: 'Approve write_file',
    })
    expect(second).toBeEnabled()
    await act(async () => {
      resolveFirstApproval?.()
      await Promise.resolve()
    })
    await waitFor(() => expect(second).toBeEnabled())
    expect(
      screen.getByRole('button', { name: 'Approve write_file' }),
    ).toBe(second)

    await act(async () => {
      if (!emit) throw new Error('missing event emitter')
      emit({ type: 'done', sessionId: 'session-1' })
      resolveTurn?.()
    })
  })

  it('restores a recorded file change and reloads the session history', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    addMessage('session-1', 'user', 'Change the file.')
    addMessage('session-1', 'assistant', 'Updated src/app.ts.')
    const change = addChange('session-1', 'src/app.ts')
    renderPanel()
    await screen.findByText('Updated src/app.ts.')

    await user.click(screen.getByText(/1 file change in this session/))
    await user.click(
      screen.getByRole('button', { name: /^Restore src\/app\.ts/ }),
    )
    await waitFor(() =>
      expect(mockRestoreAgentFileChange).toHaveBeenCalledWith(change.id),
    )
    expect(
      await screen.findByText(/2 file changes in this session/),
    ).toBeInTheDocument()
    expect(await screen.findByText('Restored src/app.ts.')).toBeInTheDocument()
  })

  it('restores all recorded file changes after confirmation', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    addMessage('session-1', 'user', 'Change two files.')
    addMessage('session-1', 'assistant', 'Updated both files.')
    addChange('session-1', 'src/app.ts')
    addChange('session-1', 'src/other.ts')
    renderPanel()
    await screen.findByText('Updated both files.')

    await user.click(
      screen.getByRole('button', { name: 'Restore all changes' }),
    )
    expect(
      screen.getByText(/Shell command side effects are not reverted/),
    ).toBeInTheDocument()
    expect(mockRestoreAgentSessionChanges).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Restore all' }))

    await waitFor(() =>
      expect(mockRestoreAgentSessionChanges).toHaveBeenCalledWith('session-1'),
    )
    expect(
      await screen.findByText(
        'Restored 2 files to the state before this session.',
      ),
    ).toBeInTheDocument()
    expect(
      await screen.findByText(/4 file changes in this session/),
    ).toBeInTheDocument()
  })

  it('shows the agent web status and opens its settings dialog', async () => {
    const user = userEvent.setup()
    installBackend()
    renderPanel()

    expect(await screen.findByText('Web access off · Obscura ready')).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Configure agent web access' }),
    )
    expect(
      await screen.findByRole('dialog', { name: 'Agent web access' }),
    ).toBeInTheDocument()
  })

  it('dicates locally, lets the user edit the transcript and inserts without sending', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockGetVoiceStatus.mockResolvedValue(
      voiceStatus({
        settings: {
          ...voiceStatus().settings,
          sttBaseUrl: 'http://127.0.0.1:8099/v1',
        },
        sttConfigured: true,
        sttLocal: true,
      }),
    )
    mockStartVoiceRecording.mockResolvedValue({
      device: 'default_input',
      sampleRate: 48000,
      channels: 2,
      maxSeconds: 60,
      endpointLocal: true,
    })
    mockStopVoiceRecording.mockResolvedValue({
      text: 'first draft',
      durationMs: 4200,
      device: 'default_input',
      endpointLocal: true,
      droppedFrames: 0,
    })
    renderPanel()
    const textarea = await waitForReady()
    const dictate = await screen.findByRole('button', {
      name: 'Start dictation',
    })
    await waitFor(() => expect(dictate).toBeEnabled())
    await user.click(dictate)
    await waitFor(() =>
      expect(mockStartVoiceRecording).toHaveBeenCalledWith(false),
    )
    expect(
      await screen.findByText(/Recording from default_input/),
    ).toBeInTheDocument()

    await user.click(
      screen.getByRole('button', { name: 'Stop dictation and transcribe' }),
    )
    await waitFor(() => expect(mockStopVoiceRecording).toHaveBeenCalled())
    const transcript = await screen.findByLabelText('Voice transcript')
    expect(transcript).toHaveValue('first draft')
    await user.clear(transcript)
    await user.type(transcript, 'edited transcript')
    await user.click(screen.getByRole('button', { name: 'Insert' }))

    expect(await waitFor(() => screen.getByLabelText('Agent message'))).toHaveValue(
      'edited transcript',
    )
    expect(textarea).toHaveValue('edited transcript')
    expect(mockSendAgentMessage).not.toHaveBeenCalled()
    expect(
      await screen.findByText('Voice: STT local · TTS off'),
    ).toBeInTheDocument()
  })

  it('requires per-recording consent for a remote speech-to-text endpoint', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockGetVoiceStatus.mockResolvedValue(
      voiceStatus({
        settings: {
          ...voiceStatus().settings,
          sttBaseUrl: 'https://speech.example.com/v1',
        },
        sttConfigured: true,
        sttLocal: false,
      }),
    )
    mockStartVoiceRecording.mockResolvedValue({
      device: 'default_input',
      sampleRate: 48000,
      channels: 2,
      maxSeconds: 60,
      endpointLocal: false,
    })
    renderPanel()
    await waitForReady()
    expect(
      await screen.findByText('Voice: STT remote · TTS off'),
    ).toBeInTheDocument()
    const dictate = screen.getByRole('button', { name: 'Start dictation' })
    expect(dictate).toBeDisabled()
    const consent = screen.getByRole('checkbox', {
      name: /Send microphone audio to the remote speech-to-text endpoint/,
    })
    await user.click(consent)
    await waitFor(() => expect(dictate).toBeEnabled())
    await user.click(dictate)
    await waitFor(() =>
      expect(mockStartVoiceRecording).toHaveBeenCalledWith(true),
    )
    await user.click(
      screen.getByRole('button', { name: 'Cancel recording' }),
    )
    await waitFor(() => expect(mockCancelVoiceRecording).toHaveBeenCalled())
    expect(consent).not.toBeChecked()
  })

  it('cancels an active recording when the agent tab becomes inactive', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockGetVoiceStatus.mockResolvedValue(
      voiceStatus({
        settings: {
          ...voiceStatus().settings,
          sttBaseUrl: 'http://127.0.0.1:8099/v1',
        },
        sttConfigured: true,
        sttLocal: true,
      }),
    )
    mockStartVoiceRecording.mockResolvedValue({
      device: 'default_input',
      sampleRate: 48000,
      channels: 2,
      maxSeconds: 60,
      endpointLocal: true,
    })
    const view = render(
      <AgentPanel
        projectRoot="/repo"
        active
        providerRevision={0}
        onOpenAiSettings={() => undefined}
      />,
    )
    await waitForReady()
    await user.click(
      await screen.findByRole('button', { name: 'Start dictation' }),
    )
    expect(
      await screen.findByText(/Recording from default_input/),
    ).toBeInTheDocument()

    view.rerender(
      <AgentPanel
        projectRoot="/repo"
        active={false}
        providerRevision={0}
        onOpenAiSettings={() => undefined}
      />,
    )
    await waitFor(() => expect(mockCancelVoiceRecording).toHaveBeenCalled())
    view.rerender(
      <AgentPanel
        projectRoot="/repo"
        active
        providerRevision={0}
        onOpenAiSettings={() => undefined}
      />,
    )
    await waitFor(() =>
      expect(screen.queryByText(/Recording from default_input/)).not.toBeInTheDocument(),
    )
  })

  it('adds read aloud only to final assistant messages when TTS is configured', async () => {
    installBackend([session()])
    mockGetVoiceStatus.mockResolvedValue(
      voiceStatus({
        settings: {
          ...voiceStatus().settings,
          ttsBaseUrl: 'http://127.0.0.1:8099/v1',
        },
        ttsConfigured: true,
        ttsLocal: true,
      }),
    )
    addMessage('session-1', 'assistant', 'I will inspect it.', {
      toolCall: {
        id: 'call-1',
        name: 'search_project',
        arguments: { query: 'cart' },
        summary: 'Search project',
      },
    })
    addMessage('session-1', 'assistant', 'The final answer.')
    renderPanel()
    expect(await screen.findByText('The final answer.')).toBeInTheDocument()
    expect(
      screen.getAllByRole('button', { name: 'Read the reply aloud' }),
    ).toHaveLength(1)
  })

  it('offers AI settings when no provider is configured', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockGetAiProviders.mockResolvedValue([])
    const onOpenAiSettings = vi.fn()
    render(
      <AgentPanel
        projectRoot="/repo"
        active
        providerRevision={0}
        onOpenAiSettings={onOpenAiSettings}
      />,
    )
    expect(
      await screen.findByText(/No AI provider is configured/),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'AI settings' }))
    expect(onOpenAiSettings).toHaveBeenCalled()
  })
  it('renders every runTests field, all commands and wires Approve', async () => {
    const user = userEvent.setup()
    const scope = runTestsVitestItems.scope
    if (scope.type !== 'items') {
      throw new Error('runTestsVitestItems must use an items scope')
    }
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-run-1',
        name: 'run_tests',
        arguments: {
          provider_id: 'vitest',
          root_id: 'vitest',
          profile_id: 'run',
          scope: {
            type: 'items',
            rootId: 'vitest',
            itemIds: scope.itemIds,
          },
        },
        summary: 'Run tests with vitest in vitest (run)',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will run the selected tests.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-run-1',
        tool: 'run_tests',
        summary: 'Tests: Vitest · 2 tests (vitest/vitest)',
        details: runTestsVitestItems,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Run the selected tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    const approve = await screen.findByRole('button', {
      name: 'Approve run_tests',
    })
    expect(screen.getByText('Run tests')).toBeInTheDocument()
    expect(
      screen.getByText('Tests: Vitest · 2 tests (vitest/vitest)'),
    ).toBeInTheDocument()
    expect(screen.getByText('preview_4')).toBeInTheDocument()
    expect(
      screen.getByText('run_01ARZ3NDEKTSV4RRFFQ69G5FAY'),
    ).toBeInTheDocument()
    expect(screen.getByText('Provider:').closest('p')?.textContent).toMatch(
      /Provider:\s*vitest.*Root:\s*vitest.*Profile:\s*run/,
    )
    expect(screen.getByText(/2 selected tests/)).toBeInTheDocument()
    for (const itemId of scope.itemIds) {
      expect(screen.getByText(itemId)).toBeInTheDocument()
    }
    const expiry = document.querySelector('time')
    expect(expiry).toHaveAttribute('dateTime', '2030-01-01T00:00:00.000Z')
    expect(screen.getByText('Commands (2)')).toBeInTheDocument()
    for (const command of runTestsVitestItems.commands) {
      expect(
        screen.getByText(exactCommand(command.program, command.args)),
      ).toBeInTheDocument()
    }
    expect(screen.getAllByText('No extra environment keys.')).toHaveLength(2)
    expect(screen.queryByText('Proposed change')).not.toBeInTheDocument()
    expect(
      screen.queryByText(/"kind": "runTests"/),
    ).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Deny run_tests' })).toBeInTheDocument()

    await user.click(approve)
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith('call-run-1', 'approve'),
    )
  })

  it('shows env keys but never env values and wires Deny', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    // Inject an unexpected runtime value to prove the renderer reads envKeys
    // only. The canonical payload has no env value at all.
    const leakyDetails = {
      ...runTestsCargoAll,
      commands: runTestsCargoAll.commands.map((command) => ({
        ...command,
        env: { NEXTEST_EXPERIMENTAL_LIBTEST_JSON: 'must-not-appear' },
      })),
    } as unknown as AgentApprovalDetails
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-run-2',
        name: 'run_tests',
        arguments: {
          provider_id: 'cargo',
          root_id: 'cargo',
          profile_id: 'run',
          scope: { type: 'all' },
        },
        summary: 'Run tests with cargo in cargo (run)',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will run the Cargo tests.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-run-2',
        tool: 'run_tests',
        summary: 'Tests: Cargo · all (cargo/cargo)',
        details: leakyDetails,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Run the Cargo tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve run_tests' }),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Environment keys (values hidden):'),
    ).toBeInTheDocument()
    expect(
      screen.getByText('NEXTEST_EXPERIMENTAL_LIBTEST_JSON'),
    ).toBeInTheDocument()
    expect(screen.queryByText(/must-not-appear/)).not.toBeInTheDocument()
    expect(
      screen.getByText(
        exactCommand(
          runTestsCargoAll.commands[0].program,
          runTestsCargoAll.commands[0].args,
        ),
      ),
    ).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Deny run_tests' }))
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith('call-run-2', 'deny'),
    )
  })

  it('renders the discoverTests providers, availability, roots and notice', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-discover-1',
        name: 'list_tests',
        arguments: {},
        summary: 'List tests',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I need to discover the tests first.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-discover-1',
        tool: 'list_tests',
        summary: 'Discover project tests',
        details: discoverTestsTooling,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Find the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve list_tests' }),
    ).toBeInTheDocument()
    expect(screen.getByText('List tests')).toBeInTheDocument()
    expect(screen.getByText('Discover project tests')).toBeInTheDocument()
    expect(screen.getByText('Not a test run.')).toBeInTheDocument()
    expect(
      screen.getByText(
        /Discovery may execute project test tooling\. This is not a test run\./,
      ),
    ).toBeInTheDocument()
    expect(screen.getByText('Project root:').closest('p')?.textContent).toContain(
      '/repo',
    )
    expect(screen.getByText('Vitest')).toBeInTheDocument()
    expect(screen.getByText('Cargo')).toBeInTheDocument()
    expect(screen.getByText('CTRF')).toBeInTheDocument()
    expect(screen.getByText('unavailable')).toBeInTheDocument()
    expect(screen.getAllByText('available')).toHaveLength(2)
    expect(
      screen.getByText(
        'cargo toolchain not found (install cargo to enable the Cargo provider)',
      ),
    ).toBeInTheDocument()
    expect(screen.getAllByText('1 root')).toHaveLength(2)
    expect(screen.getByText('0 roots')).toBeInTheDocument()
    // Two providers require tooling (Vitest and Cargo); CTRF reads reports only.
    expect(screen.getAllByText('requires project tooling')).toHaveLength(2)
    expect(screen.getByText('reads reports only')).toBeInTheDocument()
    expect(screen.getByText('elucid-fixture')).toBeInTheDocument()
    expect(screen.getByText('ctrf:unit')).toBeInTheDocument()
    expect(screen.getByText('elucid-fixture').closest('li')?.textContent).toMatch(
      /provider\s*vitest/,
    )
    expect(screen.getByText('ctrf:unit').closest('li')?.textContent).toMatch(
      /provider\s*ctrf/,
    )
    expect(screen.queryByText('Commands (0)')).not.toBeInTheDocument()
    expect(
      screen.queryByText(/"kind": "discoverTests"/),
    ).not.toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: 'Approve list_tests' }))
    await waitFor(() =>
      expect(mockApproveAgentTool).toHaveBeenCalledWith(
        'call-discover-1',
        'approve',
      ),
    )
  })

  it('accepts legacy discoverTests provider payloads without fileScopeFallback', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    const legacy: AgentDiscoverTestsDetails = {
      ...discoverTestsTooling,
      providers: discoverTestsTooling.providers.map((provider) => ({
        providerId: provider.providerId,
        label: provider.label,
        available: provider.available,
        reason: provider.reason,
        rootCount: provider.rootCount,
        discoveryRequiresTooling: provider.discoveryRequiresTooling,
      })),
    }
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-discover-legacy',
        name: 'list_tests',
        arguments: {},
        summary: 'List tests',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I need to discover the tests first.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-discover-legacy',
        tool: 'list_tests',
        summary: 'Discover project tests',
        details: legacy,
        diff: null,
      })
      await new Promise<void>(() => {})
    })
    await user.type(textarea, 'Find the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    expect(
      await screen.findByRole('button', { name: 'Approve list_tests' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Vitest')).toBeInTheDocument()
    expect(
      screen.queryByText(/"kind": "discoverTests"/),
    ).not.toBeInTheDocument()
  })

  it('keeps the raw-JSON fallback for an unknown approval kind', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      const call = {
        id: 'call-future-1',
        name: 'future_tool',
        arguments: {},
        summary: 'Future tool',
      }
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'A future approval.',
          { toolCall: call },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-future-1',
        tool: 'future_tool',
        summary: 'Future approval',
        details: {
          kind: 'futureApproval',
          nested: { ok: true },
        } as unknown as AgentApprovalDetails,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Use the future tool')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve future_tool' }),
    ).toBeInTheDocument()
    const fallback = screen.getByText(
      (_content, element) =>
        element?.tagName === 'PRE' &&
        (element.textContent ?? '').includes('"kind": "futureApproval"') &&
        (element.textContent ?? '').includes('"ok": true'),
    )
    expect(fallback).toBeInTheDocument()
    expect(screen.getByText('future_tool')).toBeInTheDocument()
  })

  it('has no axe violations in a pending runTests approval', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will run the Cargo tests.',
          {
            toolCall: {
              id: 'call-run-axe',
              name: 'run_tests',
              arguments: {
                provider_id: 'cargo',
                root_id: 'cargo',
                profile_id: 'run',
                scope: { type: 'all' },
              },
              summary: 'Run tests with cargo in cargo (run)',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-run-axe',
        tool: 'run_tests',
        summary: 'Tests: Cargo · all (cargo/cargo)',
        details: runTestsCargoAll,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Run the Cargo tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await screen.findByRole('button', { name: 'Approve run_tests' })
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
  })
  it('renders file scopes, invalid expiry and empty command disclosures', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    const details: AgentRunTestsDetails = {
      ...runTestsVitestItems,
      label: 'Tests: Vitest · src/math.test.ts',
      scope: { type: 'file', rootId: 'vitest', file: 'src/math.test.ts' },
      expiresAtMs: Number.NaN,
      commands: [],
    }
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will run that file.',
          {
            toolCall: {
              id: 'call-run-file',
              name: 'run_tests',
              arguments: {
                provider_id: 'vitest',
                root_id: 'vitest',
                profile_id: 'run',
                scope: {
                  type: 'file',
                  rootId: 'vitest',
                  file: 'src/math.test.ts',
                },
              },
              summary: 'Run tests with vitest in vitest (run)',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-run-file',
        tool: 'run_tests',
        summary: 'Tests: Vitest · src/math.test.ts (vitest/vitest)',
        details,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Run the test file')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve run_tests' }),
    ).toBeInTheDocument()
    expect(screen.getByText('Scope:').closest('p')?.textContent).toContain(
      'File',
    )
    expect(screen.getByText('src/math.test.ts')).toBeInTheDocument()
    expect(screen.getByText('Invalid expiry')).toBeInTheDocument()
    expect(screen.getByText('Commands (0)')).toBeInTheDocument()
    expect(
      screen.getByText('No command was disclosed. Do not approve this request.'),
    ).toBeInTheDocument()
  })

  it('renders failed-scope wording with every failed test id', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    const itemIds = ['cargo:tests:one', 'cargo:tests:two']
    const details: AgentRunTestsDetails = {
      ...runTestsCargoAll,
      label: 'Tests: Cargo · rerun failed (2 tests)',
      scope: { type: 'failed', rootId: 'cargo', itemIds },
    }
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will rerun the failed tests.',
          {
            toolCall: {
              id: 'call-run-failed',
              name: 'run_tests',
              arguments: {
                provider_id: 'cargo',
                root_id: 'cargo',
                profile_id: 'run',
                scope: { type: 'failed', rootId: 'cargo', itemIds },
              },
              summary: 'Run tests with cargo in cargo (run)',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-run-failed',
        tool: 'run_tests',
        summary: 'Tests: Cargo · rerun failed (2 tests) (cargo/cargo)',
        details,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Rerun the failed tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve run_tests' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/2 failed tests/)).toBeInTheDocument()
    for (const itemId of itemIds) {
      expect(screen.getByText(itemId)).toBeInTheDocument()
    }
  })

  it('renders empty discovery lists and report-only discovery wording', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    const details: AgentDiscoverTestsDetails = {
      ...discoverTestsTooling,
      discoveryMayExecuteTooling: false,
      providers: [],
      roots: [],
      notice: 'Discovery reads existing reports. This is not a test run.',
    }
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I will read the reports.',
          {
            toolCall: {
              id: 'call-discover-empty',
              name: 'list_tests',
              arguments: {},
              summary: 'List the catalog',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-discover-empty',
        tool: 'list_tests',
        summary: 'Discover project tests',
        details,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Read the test reports')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve list_tests' }),
    ).toBeInTheDocument()
    expect(screen.getByText(/reads existing reports only\./)).toBeInTheDocument()
    expect(screen.queryByText(/may execute project test tooling\./)).toBeNull()
    expect(screen.getByText('No providers were reported.')).toBeInTheDocument()
    expect(
      screen.getByText('No discovery roots were reported.'),
    ).toBeInTheDocument()
  })

  it('labels the test tools and renders their icons', async () => {
    installBackend([session()])
    addMessage('session-1', 'user', 'Run the tests.')
    addMessage('session-1', 'assistant', '', {
      toolCall: {
        id: 'call-list',
        name: 'list_tests',
        arguments: {},
        summary: 'List the catalog',
      },
    })
    addMessage('session-1', 'assistant', '', {
      toolCall: {
        id: 'call-run',
        name: 'run_tests',
        arguments: {
          provider_id: 'vitest',
          root_id: 'vitest',
          profile_id: 'run',
          scope: { type: 'all' },
        },
        summary: 'Run tests with vitest in vitest (run)',
      },
    })
    addMessage('session-1', 'assistant', '', {
      toolCall: {
        id: 'call-read',
        name: 'get_test_results',
        arguments: {},
        summary: 'Read the latest test results',
      },
    })
    const { container } = renderPanel()
    expect(await screen.findByText('List tests')).toBeInTheDocument()
    expect(screen.getByText('Run tests')).toBeInTheDocument()
    expect(screen.getByText('Read test results')).toBeInTheDocument()
    expect(container.querySelectorAll('.lucide-flask-conical')).toHaveLength(2)
    expect(container.querySelectorAll('.lucide-list-checks')).toHaveLength(1)
  })

  it('falls back to raw JSON for a malformed runTests approval', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'A malformed run approval.',
          {
            toolCall: {
              id: 'call-bad-run',
              name: 'run_tests',
              arguments: {},
              summary: 'Run tests with vitest in vitest (run)',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-bad-run',
        tool: 'run_tests',
        summary: 'Malformed run approval',
        details: { kind: 'runTests' } as unknown as AgentApprovalDetails,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Run the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve run_tests' }),
    ).toBeInTheDocument()
    const fallback = screen.getByText(
      (_content, element) =>
        element?.tagName === 'PRE' &&
        (element.textContent ?? '').includes('"kind": "runTests"'),
    )
    expect(fallback).toBeInTheDocument()
    expect(screen.queryByText('Commands (0)')).toBeNull()
  })

  it('falls back to raw JSON for a malformed discoverTests approval', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'A malformed discovery approval.',
          {
            toolCall: {
              id: 'call-bad-discover',
              name: 'list_tests',
              arguments: {},
              summary: 'List the catalog',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-bad-discover',
        tool: 'list_tests',
        summary: 'Malformed discovery approval',
        details: { kind: 'discoverTests' } as unknown as AgentApprovalDetails,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Find the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    expect(
      await screen.findByRole('button', { name: 'Approve list_tests' }),
    ).toBeInTheDocument()
    const fallback = screen.getByText(
      (_content, element) =>
        element?.tagName === 'PRE' &&
        (element.textContent ?? '').includes('"kind": "discoverTests"'),
    )
    expect(fallback).toBeInTheDocument()
    expect(screen.queryByText('Not a test run.')).toBeNull()
  })

  it('has no axe violations in a pending discoverTests approval', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'I need to discover the tests first.',
          {
            toolCall: {
              id: 'call-discover-axe',
              name: 'list_tests',
              arguments: {},
              summary: 'List the catalog',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-discover-axe',
        tool: 'list_tests',
        summary: 'Discover project tests',
        details: discoverTestsTooling,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Find the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await screen.findByRole('button', { name: 'Approve list_tests' })
    await expectNoAxeViolations()
  })

  it('has no axe violations for the unknown-kind approval fallback', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    renderPanel()
    const textarea = await waitForReady()
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(
          request.sessionId,
          'assistant',
          'A future approval.',
          {
            toolCall: {
              id: 'call-future-axe',
              name: 'future_tool',
              arguments: {},
              summary: 'Future tool',
            },
          },
        ),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-future-axe',
        tool: 'future_tool',
        summary: 'Future approval',
        details: {
          kind: 'futureApproval',
          nested: { ok: true },
        } as unknown as AgentApprovalDetails,
        diff: null,
      })
      await new Promise<void>(() => {})
    })

    await user.type(textarea, 'Use the future tool')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await screen.findByRole('button', { name: 'Approve future_tool' })
    await expectNoAxeViolations()
  })

  it('sends selected skill activations with the composer payload', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    mockSkillsOverview.mockResolvedValue({
      ...emptySkillsOverview(),
      userChoices: [
        { key: 'sk_test', name: 'Test skill', scope: 'user_native' },
      ],
    })
    renderPanel()
    const textarea = await waitForReady()
    const picker = await screen.findByLabelText('Skills')
    await user.selectOptions(picker, 'sk_test')
    await user.type(textarea, 'Use the selected skill')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    await waitFor(() =>
      expect(mockSendAgentMessage).toHaveBeenCalledWith(
        expect.objectContaining({
          skillActivations: ['sk_test'],
          contextItems: [],
        }),
        expect.any(Function),
      ),
    )
  })


  it('allows an eligible command for the session and lists the rule', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    let resolveTurn: (() => void) | null = null
    let emit: ((event: AgentStreamEvent) => void) | null = null
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      emit = onEvent
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'assistant', 'Running tests.', {
          toolCall: {
            id: 'call-rule',
            name: 'run_command',
            arguments: { program: 'cargo', args: ['test'] },
            summary: 'Run cargo test',
          },
        }),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-rule',
        tool: 'run_command',
        summary: 'Run cargo test',
        details: {
          kind: 'runCommand',
          program: 'cargo',
          args: ['test'],
          cwd: '/repo',
          sessionRule: {
            eligible: true,
            blockedReason: null,
            sandbox: { backend: 'bubblewrap', available: true, detail: 'ready' },
          },
        },
        diff: null,
      })
      await new Promise<void>((resolve) => {
        resolveTurn = resolve
      })
    })
    mockAllowAgentCommandForSession.mockImplementation(async () => {
      mockGetAgentSessionCommandRules.mockResolvedValue([
        {
          id: 'rule-1',
          sessionId: 'session-1',
          program: 'cargo',
          args: ['test'],
          cwd: '/repo',
          createdAtMs: 1,
        },
      ])
      return {
        id: 'rule-1',
        sessionId: 'session-1',
        program: 'cargo',
        args: ['test'],
        cwd: '/repo',
        createdAtMs: 1,
      }
    })
    renderPanel()
    const textarea = await waitForReady()
    await user.type(textarea, 'Run the tests')
    await user.click(screen.getByRole('button', { name: 'Send message' }))

    const allow = await screen.findByRole('button', {
      name: 'Allow run_command in this session',
    })
    expect(screen.getByRole('button', { name: 'Approve run_command' })).toBeInTheDocument()
    await user.click(allow)
    await waitFor(() =>
      expect(mockAllowAgentCommandForSession).toHaveBeenCalledWith('call-rule'),
    )
    expect(mockApproveAgentTool).not.toHaveBeenCalled()
    expect(await screen.findByText('1 command rule in this session')).toBeInTheDocument()

    await act(async () => {
      if (!emit) throw new Error('missing event emitter')
      emit({
        type: 'message',
        message: addMessage('session-1', 'tool', 'Exit code: 0', {
          toolCallId: 'call-rule',
          toolName: 'run_command',
          status: 'ok',
          summary: 'Run cargo test exited 0',
        }),
      })
      emit({ type: 'done', sessionId: 'session-1' })
      resolveTurn?.()
    })
  })

  it('does not offer a session rule for a command that always asks', async () => {
    const user = userEvent.setup()
    installBackend([session()])
    let resolveTurn: (() => void) | null = null
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'user', request.prompt),
      })
      onEvent({
        type: 'message',
        message: addMessage(request.sessionId, 'assistant', 'Pushing.', {
          toolCall: {
            id: 'call-push',
            name: 'run_command',
            arguments: { program: 'git', args: ['push'] },
            summary: 'Run git push',
          },
        }),
      })
      onEvent({
        type: 'approval_requested',
        callId: 'call-push',
        tool: 'run_command',
        summary: 'Run git push',
        details: {
          kind: 'runCommand',
          program: 'git',
          args: ['push'],
          cwd: '/repo',
          sessionRule: {
            eligible: false,
            blockedReason: 'git push always asks',
            sandbox: { backend: 'bubblewrap', available: true, detail: 'ready' },
          },
        },
        diff: null,
      })
      await new Promise<void>((resolve) => {
        resolveTurn = resolve
      })
    })
    renderPanel()
    const textarea = await waitForReady()
    await user.type(textarea, 'Push')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    expect(await screen.findByText('Always asks: git push always asks')).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Allow run_command in this session' }),
    ).toBeNull()
    await act(async () => {
      resolveTurn?.()
    })
  })

  it('keeps another session usable while one agent turn is running', async () => {
    const user = userEvent.setup()
    installBackend([
      session('session-1'),
      { ...session('session-2'), title: 'Second session' },
    ])
    const finishers: Array<() => void> = []
    mockSendAgentMessage.mockImplementation(async (request, onEvent) => {
      const message = addMessage(request.sessionId, 'user', request.prompt)
      onEvent({ type: 'message', message })
      await new Promise<void>((resolve) => {
        finishers.push(resolve)
      })
      onEvent({ type: 'done', sessionId: request.sessionId })
    })
    renderPanel()
    const textarea = await waitForReady()
    await user.type(textarea, 'First task')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    expect(await screen.findByRole('button', { name: 'Stop agent' })).toBeInTheDocument()
    expect(screen.getByLabelText('Agent session')).toBeEnabled()
    expect(screen.getByRole('button', { name: 'New agent session' })).toBeEnabled()
    await user.click(screen.getByRole('button', { name: 'New agent session' }))
    await waitFor(() => expect(mockCreateAgentSession).toHaveBeenCalled())
    expect(await screen.findByLabelText('Agent message')).toBeEnabled()
    const secondPrompt = screen.getByLabelText('Agent message')
    await user.type(secondPrompt, 'Second task')
    await user.click(screen.getByRole('button', { name: 'Send message' }))
    expect(
      await screen.findByText(
        '2 agents are running. Each extra session uses its own copy of the project.',
      ),
    ).toBeInTheDocument()
    await user.selectOptions(screen.getByLabelText('Agent session'), 'session-1')
    expect(await screen.findByRole('button', { name: 'Stop agent' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Stop agent' }))
    expect(mockCancelAgent).toHaveBeenCalledWith('session-1')
    await user.selectOptions(screen.getByLabelText('Agent session'), 'session-2')
    expect(await screen.findByLabelText('Agent message')).toBeEnabled()
    await act(async () => {
      for (const finish of finishers) finish()
    })
  })

  it('shows an isolated copy and applies it to the project', async () => {
    const user = userEvent.setup()
    installBackend([
      {
        ...session('session-copy'),
        title: 'Isolated session',
        isolated: true,
        workspaceBranch: 'elucid/agent-session',
        workspacePort: 43123,
        workspaceRoot: '/data/agent-workspaces/session-copy',
      },
    ])
    renderPanel()
    await waitForReady()
    expect(
      screen.getByText(/This session edits a separate copy on elucid\/agent-session, port 43123/),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Apply copy to project' }))
    expect(mockApplyAgentWorkspace).toHaveBeenCalledWith('session-copy')
    expect(await screen.findByText('Applied 1 file to the project.')).toBeInTheDocument()
  })
})
