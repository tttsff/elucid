import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  deleteAllAgentData,
  deleteAllAgentMemory,
  deleteAllEvidence,
  getDiagnostics,
  getEvidenceUsage,
  getRetentionPolicy,
  workspacePreferences,
  workspaceSetPreferences,
  pruneEvidence,
  setRetentionPolicy,
} from '../api'
import { DataDialog } from './DataDialog'

vi.mock('../api', () => ({
  getRetentionPolicy: vi.fn(),
  localDataStatus: vi.fn().mockResolvedValue({
    rawCheckpointCount: 0,
    rawCheckpointBytes: 0,
    keepRawFileCheckpoints: false,
  }),
  purgeRawCheckpoints: vi.fn().mockResolvedValue(0),
  workspacePreferences: vi.fn().mockResolvedValue({
    rememberWorkspace: true,
    rememberTerminalHistory: false,
    keepRawFileCheckpoints: false,
  }),
  workspaceSetPreferences: vi.fn().mockResolvedValue({ snapshots: 0, history: 0 }),
  setRetentionPolicy: vi.fn(),
  getEvidenceUsage: vi.fn(),
  pruneEvidence: vi.fn(),
  deleteAllEvidence: vi.fn(),
  getDiagnostics: vi.fn(),
  agentDataUsage: vi.fn().mockResolvedValue({
      actions: 0,
      steps: 0,
      payloads: 0,
      runSessions: 0,
      answers: 0,
      agentSessions: 0,
      agentMessages: 0,
      agentFileChanges: 0,
      memoryProfiles: 0,
      memoryEntries: 0,
      memoryProposals: 0,
      importBatches: 0,
      importBatchItems: 0,
      memoryIndexRows: 0,
      sessionIndexRows: 0,
      skillPreferences: 0,
      skillPins: 0,
      skillRoots: 0,
      stagedPreviews: 0,
      stagedTokens: 0,
    }),
  deleteAllAgentMemory: vi.fn().mockResolvedValue({}),
  deleteAllAgentData: vi.fn().mockResolvedValue({}),
}))

const mockPolicy = vi.mocked(getRetentionPolicy)
const mockWorkspacePreferences = vi.mocked(workspacePreferences)
const mockSetWorkspacePreferences = vi.mocked(workspaceSetPreferences)
const mockSetPolicy = vi.mocked(setRetentionPolicy)
const mockUsage = vi.mocked(getEvidenceUsage)
const mockPrune = vi.mocked(pruneEvidence)
const mockDelete = vi.mocked(deleteAllEvidence)
const mockDiagnostics = vi.mocked(getDiagnostics)
const mockDeleteAgentData = vi.mocked(deleteAllAgentData)
const mockDeleteAgentMemory = vi.mocked(deleteAllAgentMemory)

beforeEach(() => {
  vi.clearAllMocks()
  mockWorkspacePreferences.mockResolvedValue({
    rememberWorkspace: true,
    rememberTerminalHistory: false,
    keepRawFileCheckpoints: false,
  })
  mockSetWorkspacePreferences.mockResolvedValue({ snapshots: 0, history: 0 })
  mockPolicy.mockResolvedValue({ days: 30, maxBytes: 2 * 1024 ** 3 })
  mockUsage.mockResolvedValue({
    actions: 3,
    steps: 5,
    payloads: 2,
    payloadBytes: 2048,
    answers: 1,
    agentSessions: 2,
    agentMessages: 4,
    agentFileChanges: 1,
    agentBytes: 1024,
    evidenceBytes: 4096,
    databaseBytes: 8192,
  })
  mockDiagnostics.mockResolvedValue({
    appVersion: '0.1.0',
    providers: [],
    notes: [],
  })
  mockSetPolicy.mockResolvedValue({ days: 14, maxBytes: 1024 ** 3 })
  mockPrune.mockResolvedValue({
    actions: 1,
    steps: 2,
    payloads: 1,
    answers: 0,
    agentSessions: 1,
    sessions: 0,
    freedBytes: 1024,
  })
  mockDelete.mockResolvedValue(undefined)
})

describe('DataDialog', () => {
  it('shows retention policy, usage and prunes', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    expect(await screen.findByText('Retention')).toBeInTheDocument()
    expect(await screen.findByText(/Current local data/)).toBeInTheDocument()
    expect(screen.getByText('3 / 5')).toBeInTheDocument()
    expect(screen.getByText('2 / 4')).toBeInTheDocument()
    expect(screen.getByLabelText('Days')).toHaveValue(30)
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: /Prune now/ }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Pruned 1 actions/,
      ),
    )
    expect(mockPrune).toHaveBeenCalled()
  })

  it('saves a changed policy and guards evidence deletion', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    expect(await screen.findByLabelText('Days')).toBeInTheDocument()
    const user = userEvent.setup()
    await user.clear(screen.getByLabelText('Days'))
    await user.type(screen.getByLabelText('Days'), '14')
    await user.click(screen.getByRole('button', { name: 'Save policy' }))
    await waitFor(() =>
      expect(mockSetPolicy).toHaveBeenCalledWith({
        days: 14,
        maxBytes: expect.any(Number),
      }),
    )
    await user.click(screen.getByRole('button', { name: /Delete all evidence and history/ }))
    expect(mockDelete).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Confirm delete evidence' }))
    await waitFor(() => expect(mockDelete).toHaveBeenCalledWith(true))
  })

  it('shows diagnostics without keys or values', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    expect(await screen.findByText(/Diagnostics/)).toBeInTheDocument()
    expect(screen.getByText(/Excludes API keys|excludes API keys/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /Export JSON/ })).toBeInTheDocument()
  })

  it('enumerates and confirms the full agent-data wipe separately', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    expect(await screen.findByText('Agent data')).toBeInTheDocument()
    const user = userEvent.setup()
    await user.click(screen.getByRole('button', { name: 'Delete all agent data' }))
    expect(screen.getByText(/broader than Delete all evidence/)).toBeInTheDocument()
    expect(screen.getByText(/Skill files and roots/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /Confirm full agent-data wipe/ }))
    await waitFor(() => expect(mockDeleteAgentData).toHaveBeenCalled())
    expect(mockDeleteAgentMemory).not.toHaveBeenCalled()
  })


  it('updates workspace retention preferences', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    const checkbox = await screen.findByRole('checkbox', {
      name: 'Remember terminal history',
    })
    const user = userEvent.setup()
    await user.click(checkbox)
    await waitFor(() =>
      expect(mockSetWorkspacePreferences).toHaveBeenCalledWith(
        expect.objectContaining({ rememberTerminalHistory: true }),
      ),
    )
  })

})
