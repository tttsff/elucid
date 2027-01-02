import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  approveAgentTool,
  createAgentSession,
  createVoiceCodeSnapshot,
  evaluateForm,
  exportForm,
  getAiProviders,
  getVoiceCodePreview,
  getVoiceStatus,
  listAiModels,
  listVoiceCodeSnapshots,
  sendVoiceCodeMessage,
  voiceCodeNewProject,
} from '../api'
import { VoiceCodeMode } from './VoiceCodeMode'
import type {
  AiProvider,
  FormPreview,
  ProjectSummary,
  VoiceCodePreview,
} from '../types'

vi.mock('../api', () => ({
  approveAgentTool: vi.fn(),
  cancelAgent: vi.fn().mockResolvedValue(undefined),
  createAgentSession: vi.fn(),
  createVoiceCodeSnapshot: vi.fn(),
  evaluateForm: vi.fn(),
  exportForm: vi.fn(),
  getAiProviders: vi.fn(),
  getVoiceCodePreview: vi.fn(),
  getVoiceStatus: vi.fn(),
  listAiModels: vi.fn(),
  listVoiceCodeSnapshots: vi.fn(),
  hushVoiceLive: vi.fn().mockResolvedValue(undefined),
  openExternal: vi.fn().mockResolvedValue(undefined),
  openProject: vi.fn(),
  readVoiceCodeFile: vi.fn(),
  restoreVoiceCodeSnapshot: vi.fn(),
  saveAiProvider: vi.fn(),
  sayVoiceLive: vi.fn().mockResolvedValue(undefined),
  sendVoiceCodeMessage: vi.fn(),
  startVoiceLive: vi.fn().mockResolvedValue(undefined),
  stopVoiceLive: vi.fn().mockResolvedValue(undefined),
  voiceCodeNewProject: vi.fn(),
  writeVoiceCodeForm: vi.fn(),
}))

const provider: AiProvider = {
  id: 'local',
  name: 'Local test model',
  kind: 'open_ai_compatible',
  baseUrl: 'http://127.0.0.1:11434/v1',
  model: 'qwen-coder',
  timeoutMs: 120000,
  contextTokens: 32000,
  isDefault: true,
  local: true,
  hasKey: false,
  keyPersisted: false,
}

const project: ProjectSummary = { root: '/home/elam/Elucid Projects/my-app', files: 3, ucmNodes: 0, ucmEdges: 0 }

const preview: VoiceCodePreview = {
  url: 'http://127.0.0.1:41234/',
  revision: 'abc123def456',
  files: [
    { path: 'index.html', bytes: 1200, modifiedMs: 1, kind: 'html' },
    { path: 'model.form', bytes: 90, modifiedMs: 2, kind: 'form' },
  ],
  indexHtml: true,
  formFile: 'model.form',
  formScript: 'box(2, 2, 0.5)',
}

const formPreview: FormPreview = {
  ok: true,
  error: null,
  renderPng: 'iVBORw0KGgo=',
  blueprintSvg: '<svg xmlns="http://www.w3.org/2000/svg"></svg>',
  observation: 'WT=ok NM=0',
  stats: {},
  lint: null,
  warnings: [],
  view: 'quad',
  mode: 'shaded',
  parts: [
    { name: 'part', verts: 8, faces: 6, tris: 12, watertight: true, nonManifoldEdges: 0, volume: 2, size: [2, 2, 0.5], genus: 0 },
  ],
}

beforeEach(() => {
  vi.clearAllMocks()
  localStorage.clear()
  vi.mocked(getAiProviders).mockResolvedValue([provider])
  vi.mocked(getVoiceStatus).mockResolvedValue({
    settings: {},
    inputBackends: [],
    sttConfigured: true,
    sttLocal: true,
    sttHasKey: false,
    ttsConfigured: true,
    ttsLocal: true,
    ttsHasKey: false,
    recording: false,
    maxSeconds: 60,
  } as never)
  vi.mocked(listAiModels).mockResolvedValue(['qwen-coder', 'qwen-max'])
  vi.mocked(getVoiceCodePreview).mockResolvedValue(preview)
  vi.mocked(listVoiceCodeSnapshots).mockResolvedValue([])
  vi.mocked(evaluateForm).mockResolvedValue(formPreview)
  vi.mocked(createAgentSession).mockResolvedValue({ id: 'session-1' } as never)
  vi.mocked(createVoiceCodeSnapshot).mockResolvedValue({
    id: 'snap-1',
    label: 'Build a page',
    createdAtMs: 1,
    files: 2,
  })
  vi.mocked(sendVoiceCodeMessage).mockResolvedValue(undefined)
  vi.mocked(approveAgentTool).mockResolvedValue(undefined)
  vi.mocked(voiceCodeNewProject).mockResolvedValue(project)
  vi.mocked(exportForm).mockResolvedValue({ format: 'glb', path: '/home/elam/Elucid Projects/my-app/exports/model.glb', bytes: 2048 })
})

function renderWith(projectValue: ProjectSummary | null = project, onProjectChange = vi.fn()) {
  return {
    onProjectChange,
    ...render(
      <VoiceCodeMode
        onExit={() => undefined}
        project={projectValue}
        onProjectChange={onProjectChange}
      />,
    ),
  }
}

describe('VoiceCodeMode', () => {
  it('creates a new project from the empty state', async () => {
    const { onProjectChange } = renderWith(null)
    expect(await screen.findByText('What should we build?')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /New project/ }))
    fireEvent.change(screen.getByLabelText('Project name'), { target: { value: 'Bakery Site' } })
    fireEvent.click(screen.getByRole('button', { name: /Create project/ }))
    await waitFor(() => expect(voiceCodeNewProject).toHaveBeenCalledWith('Bakery Site'))
    expect(onProjectChange).toHaveBeenCalledWith(project)
  })

  it('streams a prompt, auto-approves writes and refreshes the live preview', async () => {
    vi.mocked(sendVoiceCodeMessage).mockImplementation(async (_request, onEvent) => {
      onEvent({ type: 'delta', text: 'Building it.' })
      onEvent({
        type: 'message',
        message: {
          id: 'm1',
          sessionId: 'session-1',
          role: 'assistant',
          content: 'I will write index.html.',
          metadata: { toolCall: { id: 'c1', name: 'write_file', arguments: {}, summary: 'Write index.html' } },
          createdAtMs: 1,
        },
      })
      onEvent({
        type: 'approval_requested',
        callId: 'write-1',
        tool: 'write_file',
        summary: 'Write index.html',
        details: { kind: 'writeFile', path: 'index.html', create: true, beforeHash: null, afterHash: '' },
        diff: null,
      })
      onEvent({
        type: 'message',
        message: {
          id: 'm2',
          sessionId: 'session-1',
          role: 'assistant',
          content: 'Done: the page is ready.',
          metadata: {},
          createdAtMs: 2,
        },
      })
      onEvent({ type: 'done', sessionId: 'session-1' })
    })
    renderWith()
    await waitFor(() => expect(screen.getByLabelText('Voice Code AI provider')).toHaveValue('local'))
    const input = await screen.findByLabelText('Voice Code message')
    fireEvent.change(input, { target: { value: 'Build a bakery landing page' } })
    fireEvent.click(screen.getByRole('button', { name: /^Send$/ }))
    await waitFor(() => expect(sendVoiceCodeMessage).toHaveBeenCalledTimes(1))
    const request = vi.mocked(sendVoiceCodeMessage).mock.calls[0][0]
    expect(request.prompt).toBe('Build a bakery landing page')
    expect(request.profileId).toBe('local')
    await waitFor(() => expect(approveAgentTool).toHaveBeenCalledWith('write-1', 'approve'))
    await waitFor(() => expect(screen.getByText('Done: the page is ready.')).toBeInTheDocument())
    expect(await screen.findByTitle('Voice Code live preview')).toHaveAttribute(
      'src',
      expect.stringContaining('http://127.0.0.1:41234/'),
    )
    expect(createVoiceCodeSnapshot).toHaveBeenCalledWith('Build a bakery landing page')
    await waitFor(() => expect(getVoiceCodePreview).toHaveBeenCalled())
  })

  it('asks for approval on commands and lets you approve them', async () => {
    let finish: () => void = () => undefined
    vi.mocked(sendVoiceCodeMessage).mockImplementation(async (_request, onEvent) => {
      onEvent({
        type: 'approval_requested',
        callId: 'cmd-1',
        tool: 'run_command',
        summary: 'Run npm test',
        details: { kind: 'runCommand', program: 'npm', args: ['test'], cwd: project.root },
        diff: null,
      })
      await new Promise<void>((resolve) => {
        finish = resolve
      })
      onEvent({
        type: 'message',
        message: {
          id: 'm2',
          sessionId: 'session-1',
          role: 'assistant',
          content: 'Tests pass.',
          metadata: {},
          createdAtMs: 2,
        },
      })
      onEvent({ type: 'done', sessionId: 'session-1' })
    })
    renderWith()
    await waitFor(() => expect(screen.getByLabelText('Voice Code AI provider')).toHaveValue('local'))
    const input = await screen.findByLabelText('Voice Code message')
    fireEvent.change(input, { target: { value: 'Run the tests' } })
    fireEvent.click(screen.getByRole('button', { name: /^Send$/ }))
    expect(await screen.findByText('Run npm test')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Approve' }))
    await waitFor(() => expect(approveAgentTool).toHaveBeenCalledWith('cmd-1', 'approve'))
    finish()
    expect(await screen.findByText('Tests pass.')).toBeInTheDocument()
  })


  it('shows the preview toggle on by default for the local MiniCPM vision model', async () => {
    vi.mocked(getAiProviders).mockResolvedValue([
      { ...provider, id: 'omni', name: 'Local MiniCPM-o 5.5', model: 'minicpm-o-5.5' },
    ])
    renderWith()
    await waitFor(() =>
      expect(screen.getByLabelText('Voice Code AI provider')).toHaveValue('omni'),
    )
    const toggle = screen.getByRole('button', { name: /See preview/ })
    expect(toggle).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(toggle)
    expect(toggle).toHaveAttribute('aria-pressed', 'false')
  })

  it('shows the 3D render, stats and exports the model', async () => {
    renderWith()
    fireEvent.click(await screen.findByRole('tab', { name: /3D/ }))
    const image = await screen.findByAltText('3D model render')
    expect(image.getAttribute('src')).toContain('data:image/png;base64,')
    expect(await screen.findByText(/part · 12 tris/)).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: /GLB/ }))
    await waitFor(() => expect(exportForm).toHaveBeenCalledWith('box(2, 2, 0.5)', 'glb', 'model'))
    expect(await screen.findByText(/Saved exports\/model.glb/)).toBeInTheDocument()
  })

  it('shows project files when opened', async () => {
    renderWith()
    fireEvent.click(await screen.findByRole('tab', { name: /Files/ }))
    expect(await screen.findByText('index.html')).toBeInTheDocument()
    expect(screen.getByText('model.form')).toBeInTheDocument()
  })
})
