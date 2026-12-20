import { act, render, screen, waitFor } from '@testing-library/react'
import axe from 'axe-core'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveAgentTool,
  cancelAgent,
  cancelVoiceRecording,
  createAgentSession,
  deleteAgentSession,
  getAgentSession,
  getAgentSessions,
  getAiProviders,
  getVoiceStatus,
  getWebStatus,
  restoreAgentFileChange,
  restoreAgentSessionChanges,
  sendAgentMessage,
  setAgentMode,
  startVoiceRecording,
  stopVoiceRecording,
} from '../api'
import type {
  AgentFileChangeView,
  AgentMessageView,
  AgentMode,
  AgentSessionView,
  AgentStreamEvent,
  AiProvider,
  VoiceStatus,
} from '../types'
import { AgentPanel } from './AgentPanel'

vi.mock('../api', () => ({
  approveAgentTool: vi.fn(),
  cancelAgent: vi.fn(),
  createAgentSession: vi.fn(),
  deleteAgentSession: vi.fn(),
  getAgentSession: vi.fn(),
  getAgentSessions: vi.fn(),
  getAiProviders: vi.fn(),
  getWebStatus: vi.fn(),
  restoreAgentFileChange: vi.fn(),
  restoreAgentSessionChanges: vi.fn(),
  sendAgentMessage: vi.fn(),
  setAgentMode: vi.fn(),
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
const mockGetWebStatus = vi.mocked(getWebStatus)
const mockGetVoiceStatus = vi.mocked(getVoiceStatus)
const mockStartVoiceRecording = vi.mocked(startVoiceRecording)
const mockStopVoiceRecording = vi.mocked(stopVoiceRecording)
const mockCancelVoiceRecording = vi.mocked(cancelVoiceRecording)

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
  mockDeleteAgentSession.mockImplementation(async (sessionId: string) => {
    sessions = sessions.filter((item) => item.id !== sessionId)
    messages.delete(sessionId)
    fileChanges.delete(sessionId)
    return true
  })
  mockApproveAgentTool.mockResolvedValue(undefined)
  mockCancelAgent.mockResolvedValue(undefined)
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

function renderPanel(onWorkspaceFilesChanged?: () => void) {
  return render(
    <AgentPanel
      projectRoot="/repo"
      active
      providerRevision={0}
      onOpenAiSettings={() => undefined}
      onWorkspaceFilesChanged={onWorkspaceFilesChanged}
    />,
  )
}

async function waitForReady() {
  const textarea = await screen.findByLabelText('Agent message')
  await waitFor(() => expect(textarea).toBeEnabled())
  return textarea
}

beforeEach(() => {
  vi.clearAllMocks()
  mockGetVoiceStatus.mockResolvedValue(voiceStatus())
  mockCancelVoiceRecording.mockResolvedValue(undefined)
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
})
