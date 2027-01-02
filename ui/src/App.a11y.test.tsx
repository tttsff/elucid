import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import App from './App'
import { getSessionStatus, getStructureOverview, openProject, startManual } from './api'
import { sessionFixture } from './test/fixtures'

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn().mockResolvedValue(null),
}))

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    onCloseRequested: vi.fn(async () => () => {}),
  }),
}))

vi.mock('./syntax', () => ({
  shikiLanguageFor: vi.fn(() => 'tsx'),
  highlightCode: vi.fn(async () => null),
}))

vi.mock('./api', () => ({
  cancelIndex: vi.fn(),
  confirmRunPlan: vi.fn(),
  createFolder: vi.fn(),
  deleteIndex: vi.fn(),
  deleteFolder: vi.fn(),
  getFileOutline: vi.fn(),
  getIndexReport: vi.fn(),
  gitGutter: vi.fn().mockResolvedValue({ path: '', documentVersion: 1, savedHash: '', output: { stdout: '', stderr: '', code: 0 }, suppressed: true, reason: null }),
  getLanguageServers: vi.fn(),
  getSearchStatus: vi.fn(),
  getStructureOverview: vi.fn(),
  getSymbolContext: vi.fn(),
  prepareSearchModel: vi.fn(),
  rebuildIndex: vi.fn(),
  searchProject: vi.fn(),
  setIncludeExcluded: vi.fn(),
  setLanguageServer: vi.fn(),
  useSearchModelDirectory: vi.fn(),
  getCapabilities: vi.fn().mockResolvedValue(null),
  getNodeTracing: vi.fn().mockResolvedValue(true),
  setNodeTracing: vi.fn().mockResolvedValue(true),
  getPythonTracing: vi.fn().mockResolvedValue(true),
  setPythonTracing: vi.fn().mockResolvedValue(true),
  getIndexStatus: vi.fn().mockResolvedValue(null),
  getRunPlan: vi.fn().mockResolvedValue({
    saved: null,
    detected: { fingerprint: 'detected', candidates: [], warnings: [] },
    changed: false,
    confirmationRequired: false,
    diff: [],
  }),
  getSessionLogs: vi.fn().mockResolvedValue([]),
  getSessionStatus: vi.fn().mockResolvedValue(null),
  getStartupStatus: vi.fn().mockResolvedValue({ error: null }),
  getAiProviders: vi.fn().mockResolvedValue([]),
  getLaunchProjectPath: vi.fn().mockResolvedValue(null),
  clearLaunchProjectPath: vi.fn().mockResolvedValue(undefined),
  onProjectOpenRequest: vi.fn().mockResolvedValue(() => undefined),
  getMcpServers: vi.fn().mockResolvedValue([]),
  getWebStatus: vi.fn().mockResolvedValue({
    enabled: false,
    searchEnabled: false,
    obscuraPath: null,
    resolvedPath: null,
    version: null,
    available: true,
    error: null,
    searchProvider: 'Keenable via Obscura MCP',
  }),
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
  getAgentSessions: vi.fn().mockResolvedValue([]),
  getAgentSession: vi.fn(),
  createAgentSession: vi.fn(),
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
  deleteAgentSession: vi.fn(),
  sendAgentMessage: vi.fn(),
  approveAgentTool: vi.fn(),
  restoreAgentFileChange: vi.fn(),
  restoreAgentSessionChanges: vi.fn(),
  cancelAgent: vi.fn(),
  getStory: vi.fn().mockResolvedValue(null),
  listActions: vi.fn().mockResolvedValue([]),
  openExternal: vi.fn(),
  setValuesMode: vi.fn(),
  openProject: vi.fn(),
  openTerminal: vi.fn(),
  readFile: vi.fn(),
  deleteFile: vi.fn(),
  renameFile: vi.fn(),
  renameFolder: vi.fn(),
  readSource: vi.fn(),
  resizeTerminal: vi.fn(),
  restartSessionNode: vi.fn(),
  runTerminalCommand: vi.fn(),
  saveRunPlan: vi.fn(),
  startManual: vi.fn(),
  startPlan: vi.fn(),
  stopSession: vi.fn(),
  closeTerminal: vi.fn(),
  writeFile: vi.fn(),
  writeTerminal: vi.fn(),
  testDiscover: vi.fn(),
  testStartRun: vi.fn(),
  testCancelRun: vi.fn(),
  testStartWatch: vi.fn(),
  testStopWatch: vi.fn(),
  testRecentRuns: vi.fn().mockResolvedValue([]),
  testResults: vi.fn().mockResolvedValue(null),
}))

// Keep the first-run Models & AI dialog out of the base shell accessibility runs.
window.localStorage.setItem('elucid.models.intro.v1', '1')

describe('full App accessibility', () => {
  it('has no axe violations on the first-run shell', async () => {
    render(<App />)
    expect(await screen.findByText('Start with a local project')).toBeInTheDocument()
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    const messages = results.violations.map(
      (violation) =>
        `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
          .slice(0, 2)
          .map((node) => node.html)
          .join(' | ')}`,
    )
    expect(messages, messages.join('\n')).toEqual([])
  })

  it('has no axe violations with a project open', async () => {
    const user = userEvent.setup()
    vi.mocked(openProject).mockResolvedValue({
      root: '/repo',
      files: 2,
      ucmNodes: 4,
      ucmEdges: 3,
    })
    vi.mocked(getStructureOverview).mockResolvedValue({
      root: '/repo',
      architecture: [],
      files: [],
      totalSymbols: 0,
    })
    render(<App />)
    await user.type(screen.getByLabelText('Project path'), '/repo{Enter}')
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()
    expect(await screen.findByRole('region', { name: 'Launch' })).toBeInTheDocument()
    await waitFor(() => expect(screen.getByText('No actions yet')).toBeInTheDocument())
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    const messages = results.violations.map(
      (violation) =>
        `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
          .slice(0, 2)
          .map((node) => node.html)
          .join(' | ')}`,
    )
    expect(messages, messages.join('\n')).toEqual([])
  })

  it('has no axe violations while a manual session is live', async () => {
    const user = userEvent.setup()
    const session = sessionFixture()
    vi.mocked(openProject).mockResolvedValue({
      root: '/repo',
      files: 2,
      ucmNodes: 4,
      ucmEdges: 3,
    })
    vi.mocked(getStructureOverview).mockResolvedValue({
      root: '/repo',
      architecture: [],
      files: [],
      totalSymbols: 0,
    })
    vi.mocked(startManual).mockResolvedValue(session)
    vi.mocked(getSessionStatus).mockResolvedValue(session)
    render(<App />)
    await user.type(screen.getByLabelText('Project path'), '/repo{Enter}')
    expect(await screen.findByTitle('/repo')).toBeInTheDocument()
    await user.click(await screen.findByRole('button', { name: 'Set up launch' }))
    const dialog = await screen.findByRole('dialog', { name: 'Customize launch' })
    await user.click(within(dialog).getByRole('tab', { name: 'Manual command' }))
    const panel = within(dialog).getByRole('tabpanel', { name: 'Manual command' })
    await user.type(within(panel).getByLabelText('Program'), 'node')
    await user.type(within(panel).getByLabelText('Arguments'), 'server.mjs')
    await user.type(within(panel).getByLabelText('Port'), '8787')
    await user.click(within(dialog).getByRole('button', { name: 'Done' }))
    await waitFor(() =>
      expect(
        screen.queryByRole('dialog', { name: 'Customize launch' }),
      ).not.toBeInTheDocument(),
    )
    await user.click(screen.getByRole('button', { name: 'Start' }))
    await screen.findByTitle('Application preview')
    const results = await axe.run(document.body, {
      iframes: false,
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    const messages = results.violations.map(
      (violation) =>
        `${violation.id}: ${violation.help} (${violation.nodes.length} node(s)) ${violation.nodes
          .slice(0, 2)
          .map((node) => node.html)
          .join(' | ')}`,
    )
    expect(messages, messages.join('\n')).toEqual([])
  })

  it('keeps the instrument-strip controls named, ordered and tooltipped', async () => {
    render(<App />)
    const topbar = await screen.findByRole('banner', { name: 'Elucid workspace' })
    const controls = within(topbar).getAllByRole('button')
    const names = controls.map(
      (control) => control.getAttribute('aria-label') ?? control.textContent?.trim(),
    )

    expect(names.slice(0, 4)).toEqual([
      'Search project',
      'Voice Code',
      'Voice mode',
      'AI explanations and settings',
    ])
    expect(names[4]).toMatch(/^Cycle theme \(current: /)
    expect(names.slice(5)).toEqual([
      'Tools and settings',
      'Open command palette',
      'Index',
    ])
    for (const control of controls) {
      expect(control).toHaveAttribute('title')
    }
    expect(screen.getByRole('contentinfo', { name: 'Status bar' })).toBeInTheDocument()
  })
})
