import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  agentProfile,
  memoryClear,
  memoryCreate,
  memoryDelete,
  memoryEntries,
  memoryExport,
  memoryImport,
  memoryImportBatches,
  memoryImportPreview,
  memoryImportUndo,
  memoryOverview,
  memoryProposals,
  memoryReview,
  memorySearch,
  memorySetPinned,
  memoryUpdate,
  pickMemoryExportDestination,
  pickMemoryImportSource,
  setAgentProfile,
} from '../api'
import type {
  AgentProfileRecord,
  MemoryEntryRecord,
  MemoryEntryView,
  MemoryExportResult,
  MemoryImportBatchView,
  MemoryImportEffects,
  MemoryImportPreview,
  MemoryImportResult,
  MemoryImportScopeEffect,
  MemoryImportUndoOutcome,
  MemoryOverview,
  MemoryProposalRecord,
} from '../types'
import { MemoryManager, type MemoryManagerProps } from './MemoryManager'

vi.mock('../api', () => ({
  agentProfile: vi.fn(),
  setAgentProfile: vi.fn(),
  memoryEntries: vi.fn(),
  memorySearch: vi.fn(),
  memoryOverview: vi.fn(),
  memoryCreate: vi.fn(),
  memoryUpdate: vi.fn(),
  memoryDelete: vi.fn(),
  memorySetPinned: vi.fn(),
  memoryProposals: vi.fn(),
  memoryReview: vi.fn(),
  memoryClear: vi.fn(),
  memoryExport: vi.fn(),
  memoryImportPreview: vi.fn(),
  memoryImport: vi.fn(),
  memoryImportBatches: vi.fn(),
  memoryImportUndo: vi.fn(),
  pickMemoryImportSource: vi.fn(),
  pickMemoryExportDestination: vi.fn(),
}))

const mockAgentProfile = vi.mocked(agentProfile)
const mockSetAgentProfile = vi.mocked(setAgentProfile)
const mockMemoryEntries = vi.mocked(memoryEntries)
const mockMemorySearch = vi.mocked(memorySearch)
const mockMemoryOverview = vi.mocked(memoryOverview)
const mockMemoryCreate = vi.mocked(memoryCreate)
const mockMemoryUpdate = vi.mocked(memoryUpdate)
const mockMemoryDelete = vi.mocked(memoryDelete)
const mockMemorySetPinned = vi.mocked(memorySetPinned)
const mockMemoryProposals = vi.mocked(memoryProposals)
const mockMemoryReview = vi.mocked(memoryReview)
const mockMemoryClear = vi.mocked(memoryClear)
const mockMemoryExport = vi.mocked(memoryExport)
const mockMemoryImportPreview = vi.mocked(memoryImportPreview)
const mockMemoryImport = vi.mocked(memoryImport)
const mockMemoryImportBatches = vi.mocked(memoryImportBatches)
const mockMemoryImportUndo = vi.mocked(memoryImportUndo)
const mockPickMemoryImport = vi.mocked(pickMemoryImportSource)
const mockPickMemoryExport = vi.mocked(pickMemoryExportDestination)

const PROJECT_ROOT = '/projects/demo'
const OTHER_ROOT = '/projects/other'
const DIGEST_A = 'a'.repeat(64)
const DIGEST_B = 'b'.repeat(64)
const DIGEST_C = 'c'.repeat(64)
const NOW = 1_700_000_000_000

function profileRecord(content: string): AgentProfileRecord {
  return {
    content,
    contentHash: DIGEST_C,
    updatedAtMs: NOW,
  }
}

function entryRecord(
  overrides: Partial<MemoryEntryRecord> = {},
): MemoryEntryRecord {
  return {
    id: 'entry-1',
    scope: 'global',
    projectRoot: null,
    category: 'preference',
    title: 'Preferred answer style',
    content: 'Prefer concise answers.',
    tags: ['style'],
    pinned: false,
    origin: 'user',
    sourceSessionId: null,
    sourceLabel: null,
    contentHash: DIGEST_B,
    importBatchId: null,
    createdAtMs: NOW,
    updatedAtMs: NOW,
    lastUsedAtMs: null,
    ...overrides,
  }
}

function entryView(overrides: Partial<MemoryEntryView> = {}): MemoryEntryView {
  return {
    ...entryRecord(),
    sourceSessionAvailable: null,
    redacted: false,
    ...overrides,
  }
}

function scopeOverview(
  overrides: Partial<MemoryOverview['global']> = {},
): MemoryOverview['global'] {
  return {
    entries: 0,
    entriesLimit: 2000,
    textBytes: 0,
    textBytesLimit: 8 * 1024 * 1024,
    pinned: 0,
    pinnedChars: 0,
    pinnedCharsLimit: 4000,
    pending: 0,
    ...overrides,
  }
}

function baseMemoryOverview(
  overrides: Partial<MemoryOverview> = {},
): MemoryOverview {
  return {
    profileChars: 0,
    profileLimitChars: 4000,
    pending: 0,
    pendingLimit: 50,
    global: scopeOverview(),
    project: scopeOverview({
      entriesLimit: 1000,
      textBytesLimit: 4 * 1024 * 1024,
      pinnedCharsLimit: 3000,
    }),
    ...overrides,
  }
}

function baseProposal(
  overrides: Partial<MemoryProposalRecord> = {},
): MemoryProposalRecord {
  return {
    id: 'proposal-1',
    action: 'add',
    targetId: null,
    baseHash: null,
    scope: 'global',
    projectRoot: null,
    category: 'preference',
    title: 'Proposed preference',
    content: 'Proposed content.',
    tags: ['proposal'],
    pinned: false,
    origin: 'agent',
    sourceSessionId: 'session-1',
    sourceLabel: 'Agent session',
    createdAtMs: NOW,
    expiresAtMs: NOW + 30 * 24 * 60 * 60 * 1000,
    ...overrides,
  }
}

function emptyScopeEffect(
  overrides: Partial<MemoryImportScopeEffect> = {},
): MemoryImportScopeEffect {
  return {
    entriesBefore: 0,
    entriesAfter: 0,
    entriesLimit: 2000,
    textBytesBefore: 0,
    textBytesAfter: 0,
    textBytesLimit: 8 * 1024 * 1024,
    pinnedCharsBefore: 0,
    pinnedCharsAfter: 0,
    pinnedCharsLimit: 4000,
    ...overrides,
  }
}

function importEffects(
  overrides: Partial<MemoryImportEffects> = {},
): MemoryImportEffects {
  return {
    sourceEntries: 2,
    importEntries: 1,
    duplicateEntries: 1,
    pinnedSource: 1,
    pinnedImport: 1,
    global: emptyScopeEffect({ entriesAfter: 1 }),
    project: emptyScopeEffect({
      entriesLimit: 1000,
      textBytesLimit: 4 * 1024 * 1024,
      pinnedCharsLimit: 3000,
    }),
    appEntriesBefore: 0,
    appEntriesAfter: 1,
    appEntriesLimit: 10_000,
    appTextBytesBefore: 0,
    appTextBytesAfter: 512,
    appTextBytesLimit: 40 * 1024 * 1024,
    liveBatches: 0,
    liveBatchLimit: 100,
    profileReplacement: true,
    profileCharsBefore: 5,
    profileCharsAfter: 12,
    ...overrides,
  }
}

function basePreview(
  overrides: Partial<MemoryImportPreview> = {},
): MemoryImportPreview {
  return {
    reviewToken: 'review-token',
    expiresAtMs: NOW + 15 * 60 * 1000,
    format: 'elucid.agent-memory',
    version: 1,
    exportedAtMs: NOW,
    sourceLabel: '/tmp/memory.json',
    sourceDigest: DIGEST_A,
    sourceBytes: 512,
    sourceProject: { label: 'Source project', root: '/projects/source' },
    currentProject: { label: 'demo', root: PROJECT_ROOT },
    options: {
      projectMapping: 'global',
      replaceProfile: true,
      preservePins: true,
    },
    entries: [
      {
        index: 1,
        scope: 'global',
        target: 'global',
        category: 'preference',
        title: 'Imported preference',
        tags: ['imported'],
        sourcePinned: true,
        pinnedApplied: true,
        contentHash: DIGEST_B,
        duplicate: false,
        duplicateOf: null,
      },
      {
        index: 2,
        scope: 'project',
        target: 'global',
        category: 'fact',
        title: 'Duplicate fact',
        tags: [],
        sourcePinned: false,
        pinnedApplied: false,
        contentHash: DIGEST_C,
        duplicate: true,
        duplicateOf: 1,
      },
    ],
    entryCount: 2,
    duplicateCount: 1,
    importCount: 1,
    pinnedSourceCount: 1,
    pinnedImportCount: 1,
    profilePresent: true,
    profileReplacement: true,
    profileDiff: {
      changed: true,
      currentChars: 5,
      importedChars: 12,
      lines: [
        { kind: 'removed', text: 'old profile' },
        { kind: 'added', text: 'new profile' },
      ],
    },
    effects: importEffects(),
    canImport: true,
    blockingReasons: [],
    warnings: ['Import files are plaintext JSON.'],
    ...overrides,
  }
}

function baseImportResult(
  overrides: Partial<MemoryImportResult> = {},
): MemoryImportResult {
  return {
    batchId: 'batch-1',
    sourceDigest: DIGEST_A,
    sourceLabel: '/tmp/memory.json',
    importedEntries: 1,
    skippedDuplicates: 1,
    pinnedEntries: 1,
    profileReplaced: true,
    profilePreviouslyPresent: true,
    pinsApplied: true,
    expiresAtMs: NOW + 90 * 24 * 60 * 60 * 1000,
    targetMapping: {
      projectMapping: 'global',
      globalEntries: 2,
      projectEntries: 0,
      sourceProject: { label: 'Source project', root: '/projects/source' },
    },
    entryIds: ['imported-entry'],
    warnings: ['Imported entries are archive-only unless pinned.'],
    ...overrides,
  }
}

function baseBatch(
  overrides: Partial<MemoryImportBatchView> = {},
): MemoryImportBatchView {
  return {
    id: 'batch-1',
    sourceFormat: 'elucid.agent-memory',
    sourceVersion: 1,
    sourceDigest: DIGEST_A,
    sourceLabel: '/tmp/memory.json',
    targetMapping: {
      projectMapping: 'global',
      globalEntries: 2,
      projectEntries: 0,
      sourceProject: { label: 'Source project', root: '/projects/source' },
    },
    sourceProject: { label: 'Source project', root: '/projects/source' },
    importedAtMs: NOW,
    expiresAtMs: NOW + 90 * 24 * 60 * 60 * 1000,
    status: 'applied',
    profileReplaced: true,
    profileRestoreAvailable: true,
    profilePreviousPresent: true,
    pinsApplied: true,
    entryCount: 2,
    ...overrides,
  }
}

function baseUndoOutcome(
  overrides: Partial<MemoryImportUndoOutcome> = {},
): MemoryImportUndoOutcome {
  return {
    batchId: 'batch-1',
    entriesRemoved: 2,
    entriesChanged: 1,
    entriesDeleted: 1,
    entriesPinChanged: 1,
    profileRestored: true,
    profileCleared: false,
    profileConflict: true,
    profileSnapshotDropped: false,
    itemsRemoved: 3,
    itemsRemaining: 0,
    batchDeleted: false,
    conflicts: [
      {
        kind: 'changed',
        entryId: 'entry-2',
        title: 'Changed entry',
      },
      {
        kind: 'profile',
        entryId: null,
        title: null,
      },
    ],
    ...overrides,
  }
}

function baseExportResult(
  overrides: Partial<MemoryExportResult> = {},
): MemoryExportResult {
  return {
    format: 'elucid.agent-memory',
    version: 1,
    destinationLabel: '/tmp/export.json',
    exportedAtMs: NOW,
    entries: 2,
    pinnedEntries: 1,
    profileIncluded: true,
    bytes: 1234,
    sha256: DIGEST_C,
    warnings: ['Memory exports are plaintext JSON.'],
    ...overrides,
  }
}

function token(purpose: 'memory_import' | 'memory_export', label: string) {
  return {
    token: `${purpose}-token`,
    label,
    purpose,
    expiresAtMs: Date.now() + 15 * 60 * 1000,
  } as const
}

function renderManager(overrides: Partial<MemoryManagerProps> = {}) {
  const props: MemoryManagerProps = {
    projectRoot: PROJECT_ROOT,
    ...overrides,
  }
  return { ...props, ...render(<MemoryManager {...props} />) }
}

async function showManager(overrides: Partial<MemoryManagerProps> = {}) {
  const result = renderManager(overrides)
  const profile = await screen.findByRole('textbox', {
    name: 'Global profile',
  })
  await waitFor(() => expect(profile).not.toBeDisabled())
  return { ...result, profile }
}

function deferred<T>() {
  let resolve!: (value: T) => void
  let reject!: (reason: unknown) => void
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise
    reject = rejectPromise
  })
  return { promise, resolve, reject }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockAgentProfile.mockResolvedValue(null)
  mockSetAgentProfile.mockImplementation(async (content) =>
    content ? profileRecord(content) : null,
  )
  mockMemoryOverview.mockResolvedValue(baseMemoryOverview())
  mockMemoryEntries.mockResolvedValue([])
  mockMemorySearch.mockResolvedValue([])
  mockMemoryProposals.mockResolvedValue([])
  mockMemoryImportBatches.mockResolvedValue([])
  mockMemoryCreate.mockImplementation(async (input) =>
    entryRecord({
      scope: input.scope,
      category: input.category,
      title: input.title,
      content: input.content,
      tags: input.tags ?? [],
      pinned: input.pinned ?? false,
    }),
  )
  mockMemoryUpdate.mockImplementation(async (patch) =>
    entryRecord({
      id: patch.id,
      category: patch.category ?? 'fact',
      title: patch.title ?? '',
      content: patch.content ?? '',
      tags: patch.tags ?? [],
      pinned: patch.pinned ?? false,
    }),
  )
  mockMemoryDelete.mockResolvedValue({
    id: 'entry-1',
    removed: true,
    proposalsRemoved: 0,
  })
  mockMemorySetPinned.mockImplementation(async (id, pinned) =>
    entryView({ id, pinned }),
  )
  mockMemoryReview.mockImplementation(async (decision) => ({
    proposalId: decision.proposalId,
    decision: decision.action,
    proposalAction: 'add',
    entryId: null,
  }))
  mockMemoryClear.mockImplementation(async (scope) => ({
    scope,
    entries: 0,
    proposals: 0,
    importBatchItems: 0,
    importBatches: 0,
    profileCleared: scope === 'profile',
  }))
  mockMemoryExport.mockResolvedValue(baseExportResult())
  mockMemoryImportPreview.mockResolvedValue(basePreview())
  mockMemoryImport.mockResolvedValue(baseImportResult())
  mockMemoryImportUndo.mockResolvedValue(baseUndoOutcome())
  mockPickMemoryImport.mockResolvedValue(null)
  mockPickMemoryExport.mockResolvedValue(null)
})

describe('MemoryManager', () => {
  it('shows budgets and privacy warnings and saves the profile with scalar counts and dirty state', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    mockAgentProfile
      .mockResolvedValueOnce(profileRecord('existing'))
      .mockResolvedValue(profileRecord('a😀'))
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({
        profileChars: 8,
        profileLimitChars: 10,
        pending: 3,
        global: scopeOverview({ entries: 3, pending: 1 }),
        project: scopeOverview({
          entries: 2,
          pending: 2,
          entriesLimit: 1000,
          textBytesLimit: 4 * 1024 * 1024,
          pinnedCharsLimit: 3000,
        }),
      }),
    )
    const { profile } = await showManager({ onDirtyChange })

    expect(profile).toHaveValue('existing')
    const warnings = screen.getByRole('note', {
      name: 'Memory privacy and project binding',
    })
    expect(warnings).toHaveTextContent(/Egress:/)
    expect(warnings).toHaveTextContent(/canonical project path/)
    expect(warnings).toHaveTextContent(PROJECT_ROOT)
    expect(warnings).toHaveTextContent(/Read barrier:/)
    expect(warnings).toHaveTextContent(/Secret scanning:/)
    const budgets = screen.getByRole('region', {
      name: 'Memory budgets and limits',
    })
    expect(within(budgets).getByText('Global entries').closest('div')).toHaveTextContent(
      '3 / 2000',
    )
    expect(
      within(budgets).getByText('Pending proposals').closest('div'),
    ).toHaveTextContent('3 / 50')
    expect(
      within(budgets).getByText('Profile characters').closest('div'),
    ).toHaveTextContent('8 / 10')

    fireEvent.change(profile, { target: { value: 'a😀' } })
    expect(
      screen.getByText(/2 \/ 10 Unicode characters/),
    ).toBeInTheDocument()
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(screen.getByRole('button', { name: 'Save profile' }))
    await waitFor(() =>
      expect(mockSetAgentProfile).toHaveBeenCalledWith('a😀'),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent('Profile saved.'),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
    await waitFor(() => expect(profile).toHaveFocus())
  })

  it('caps the profile with Unicode scalar counts and does not echo the draft in local errors', async () => {
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({ profileLimitChars: 4 }),
    )
    const { profile } = await showManager()
    fireEvent.change(profile, { target: { value: '😀'.repeat(5) } })
    expect(
      screen.getByText(/5 \/ 4 Unicode characters/),
    ).toBeInTheDocument()
    expect(
      screen.getByText('Profile is 5 characters; the limit is 4.'),
    ).toBeInTheDocument()
    expect(profile).toHaveAttribute('aria-invalid', 'true')
    expect(profile).toHaveAccessibleDescription(
      /Profile is 5 characters; the limit is 4\./,
    )
    expect(
      screen.getByRole('button', { name: 'Save profile' }),
    ).toBeDisabled()
    expect(
      screen.getByText('Profile is 5 characters; the limit is 4.'),
    ).not.toHaveTextContent('😀')
  })

  it('surfaces a profile scan error through a linked, focusable summary', async () => {
    const user = userEvent.setup()
    const fakeSecret = 'sk-test-secret-value'
    mockSetAgentProfile.mockRejectedValueOnce(
      new Error(
        'secret scan blocked memory storage: agent.profile: credential-like value; remove or replace the value before saving',
      ),
    )
    const { profile } = await showManager()
    fireEvent.change(profile, { target: { value: fakeSecret } })
    await user.click(screen.getByRole('button', { name: 'Save profile' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/secret scan blocked/)
    expect(alert).not.toHaveTextContent(fakeSecret)
    expect(alert).toHaveAttribute('tabindex', '-1')
    expect(profile).toHaveAttribute('aria-invalid', 'true')
    expect(profile.getAttribute('aria-describedby')).toContain(alert.id)
    await waitFor(() => expect(profile).toHaveFocus())
  })

  it('keeps the manager global-only when no project prop is bound', async () => {
    const user = userEvent.setup()
    mockMemoryEntries.mockResolvedValue([
      entryView(),
      entryView({
        id: 'foreign',
        scope: 'project',
        projectRoot: PROJECT_ROOT,
        title: 'Foreign project canary',
      }),
    ])
    mockMemoryProposals.mockResolvedValue([
      baseProposal({ id: 'global-proposal', title: 'Global proposal' }),
      baseProposal({
        id: 'project-proposal',
        scope: 'project',
        projectRoot: PROJECT_ROOT,
        title: 'Project proposal',
      }),
    ])
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({
        pending: 3,
        global: scopeOverview({ pending: 1 }),
        project: scopeOverview({
          pending: 2,
          entriesLimit: 1000,
          textBytesLimit: 4 * 1024 * 1024,
          pinnedCharsLimit: 3000,
        }),
      }),
    )
    mockMemoryImportBatches.mockResolvedValue([
      baseBatch({
        id: 'batch-global',
        targetMapping: {
          projectMapping: 'global',
          globalEntries: 1,
          projectEntries: 0,
          sourceProject: null,
        },
        sourceProject: null,
      }),
      baseBatch({
        id: 'batch-project',
        targetMapping: {
          projectMapping: 'currentProject',
          globalEntries: 0,
          projectEntries: 1,
          sourceProject: null,
        },
        sourceProject: null,
      }),
    ])
    await showManager({ projectRoot: null })
    expect(mockMemoryEntries).toHaveBeenCalledWith('global', null)
    expect(
      screen.getByText(/No project is open; only global memory is shown/),
    ).toBeInTheDocument()
    expect(screen.queryByText('This project entries')).toBeNull()
    expect(screen.queryByText('Foreign project canary')).toBeNull()
    expect(
      screen
        .getByText('Pending proposals')
        .closest('div'),
    ).toHaveTextContent('1 / 50')
    expect(
      screen.getByRole('heading', { name: 'Pending review (1)' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('article', { name: /Project proposal/ }),
    ).toBeNull()
    expect(
      screen.getByRole('article', { name: /Global proposal/ }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('article', {
        name: 'Memory import batch batch-project',
      }),
    ).toBeNull()
    expect(
      screen.getByRole('article', {
        name: 'Memory import batch batch-global',
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('heading', { name: 'Import batches (1)' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to this project/,
      }),
    ).toBeDisabled()
    expect(
      screen.getByRole('option', { name: 'This project (no project open)' }),
    ).toBeDisabled()
    expect(
      screen.getByRole('button', { name: /^Clear this project/ }),
    ).toBeDisabled()

    await user.click(
      screen.getByRole('button', { name: 'Add memory entry' }),
    )
    const scope = screen.getByLabelText('Entry scope')
    expect(scope).toHaveValue('global')
    expect(
      within(scope).getByRole('option', {
        name: 'This project (no project open)',
      }),
    ).toBeDisabled()
  })

  it('shows only global/current data and clears stale content on project switch', async () => {
    const demo = entryView({
      id: 'demo-entry',
      scope: 'project',
      projectRoot: PROJECT_ROOT,
      title: 'Demo project canary',
    })
    const other = entryView({
      id: 'other-entry',
      scope: 'project',
      projectRoot: OTHER_ROOT,
      title: 'Other project canary',
    })
    mockMemoryEntries
      // The first response deliberately includes a foreign-project canary to
      // prove the manager enforces its own display invariant as well as sending
      // the scoped engine query.
      .mockResolvedValueOnce([demo, other])
      .mockResolvedValue([other])
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({ pending: 3 }),
    )
    mockMemoryProposals.mockResolvedValue([
      baseProposal({ id: 'global-proposal', title: 'Global pending' }),
      baseProposal({
        id: 'demo-proposal',
        scope: 'project',
        projectRoot: PROJECT_ROOT,
        title: 'Demo pending',
      }),
      baseProposal({
        id: 'other-proposal',
        scope: 'project',
        projectRoot: OTHER_ROOT,
        title: 'Other pending',
      }),
    ])
    const { rerender } = await showManager()
    await screen.findByText('Demo project canary')
    expect(screen.queryByText('Other project canary')).toBeNull()
    expect(screen.getByText('Global pending')).toBeInTheDocument()
    expect(screen.getByText('Demo pending')).toBeInTheDocument()
    expect(screen.queryByText('Other pending')).toBeNull()

    rerender(<MemoryManager projectRoot={OTHER_ROOT} />)
    await screen.findByText('Other project canary')
    expect(screen.queryByText('Demo project canary')).toBeNull()
    expect(screen.getByText('Other pending')).toBeInTheDocument()
    expect(screen.queryByText('Demo pending')).toBeNull()
    expect(mockMemoryEntries).toHaveBeenLastCalledWith(null, null)
  })

  it('queries the selected scope and filters category and pinned values', async () => {
    const user = userEvent.setup()
    const globalEntry = entryView({
      id: 'global-entry',
      title: 'Global item',
      category: 'preference',
      pinned: true,
    })
    const projectEntry = entryView({
      id: 'project-entry',
      scope: 'project',
      projectRoot: PROJECT_ROOT,
      title: 'Project item',
      category: 'fact',
      pinned: false,
    })
    mockMemoryEntries.mockImplementation(async (scope) => {
      if (scope === 'global') return [globalEntry]
      if (scope === 'project') return [projectEntry]
      return [globalEntry, projectEntry]
    })
    await showManager()
    const firstEntry = await screen.findByRole('article', {
      name: /Global item/,
    })
    expect(firstEntry).toHaveTextContent('Prefer concise answers.')
    expect(firstEntry).toHaveTextContent('Preference')
    expect(firstEntry).toHaveTextContent('style')
    expect(firstEntry).toHaveTextContent('Pinned — always included')
    expect(firstEntry).toHaveTextContent('Never used')
    expect(firstEntry).toHaveTextContent('Created')
    expect(firstEntry).toHaveTextContent('Updated')
    expect(firstEntry).toHaveTextContent('Last used')
    expect(firstEntry).toHaveTextContent('Title characters')
    expect(firstEntry).toHaveTextContent('Content characters')
    expect(
      screen.getByRole('article', { name: /Project item/ }),
    ).toBeInTheDocument()

    await user.selectOptions(
      screen.getByLabelText('Filter by scope'),
      'global',
    )
    await waitFor(() =>
      expect(mockMemoryEntries).toHaveBeenCalledWith('global', null),
    )
    await screen.findByRole('article', { name: /Global item/ })
    expect(
      screen.queryByRole('article', { name: /Project item/ }),
    ).toBeNull()

    await user.selectOptions(
      screen.getByLabelText('Filter by scope'),
      'project',
    )
    await waitFor(() =>
      expect(mockMemoryEntries).toHaveBeenCalledWith('project', null),
    )
    await screen.findByRole('article', { name: /Project item/ })
    expect(
      screen.queryByRole('article', { name: /Global item/ }),
    ).toBeNull()

    await user.selectOptions(screen.getByLabelText('Filter by scope'), 'all')
    await screen.findByRole('article', { name: /Global item/ })

    await user.selectOptions(
      screen.getByLabelText('Filter by category'),
      'fact',
    )
    expect(
      screen.queryByRole('article', { name: /Global item/ }),
    ).toBeNull()
    expect(
      screen.getByRole('article', { name: /Project item/ }),
    ).toBeInTheDocument()
    await user.selectOptions(
      screen.getByLabelText('Filter by pinned'),
      'pinned',
    )
    expect(
      screen.getByText(/No memory entries match this view/),
    ).toBeInTheDocument()
    await user.selectOptions(screen.getByLabelText('Filter by category'), 'all')
    await user.selectOptions(screen.getByLabelText('Filter by pinned'), 'all')
    expect(
      screen.getByRole('article', { name: /Global item/ }),
    ).toBeInTheDocument()
  })

  it('searches with memory_search and never claims to update last-used', async () => {
    const user = userEvent.setup()
    const entry = entryView({
      id: 'regular',
      title: 'Regular entry',
      pinned: false,
    })
    const hit = entryView({
      id: 'search-hit',
      title: 'Search hit',
      redacted: true,
      lastUsedAtMs: null,
    })
    mockMemoryEntries.mockResolvedValue([entry])
    mockMemorySearch.mockResolvedValue([hit])
    await showManager()
    await screen.findByRole('article', { name: /Regular entry/ })

    await user.type(
      screen.getByLabelText('Search memory'),
      'needle',
    )
    await user.click(screen.getByRole('button', { name: 'Search' }))
    await waitFor(() =>
      expect(mockMemorySearch).toHaveBeenCalledWith('needle', null, null),
    )
    const article = await screen.findByRole('article', {
      name: /Search hit/,
    })
    expect(within(article).getByText('Never used')).toBeInTheDocument()
    expect(
      within(article).getByText('Display-redacted'),
    ).toBeInTheDocument()
    expect(
      screen.getByText(/last-used is not updated by this search/),
    ).toBeInTheDocument()
    expect(mockMemoryEntries).toHaveBeenCalledTimes(1)
  })

  it('surfaces memory search engine errors and links the query field to the error', async () => {
    const user = userEvent.setup()
    mockMemorySearch.mockRejectedValueOnce(
      new Error('the search query exceeds the allowed terms'),
    )
    await showManager()
    const input = screen.getByLabelText('Search memory')
    await user.type(input, 'too many terms')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      /Memory search failed: the search query exceeds/,
    )
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(input.getAttribute('aria-describedby')).toContain(alert.id)
  })

  it('adds an entry with scalar-capped validation and reports no field content in local errors', async () => {
    const user = userEvent.setup()
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Add memory entry' }),
    )
    const title = screen.getByLabelText('Entry title')
    const content = screen.getByLabelText('Entry content')
    const save = screen.getByRole('button', { name: 'Save memory entry' })
    expect(save).toBeDisabled()
    expect(screen.getByLabelText('Entry scope')).toHaveValue('project')

    fireEvent.change(title, { target: { value: 'x'.repeat(201) } })
    fireEvent.change(content, { target: { value: 'Valid content' } })
    const validation = await screen.findByText(
      /Title is 201 characters; the limit is 200\./,
    )
    expect(validation).not.toHaveTextContent('xxxxxxxx')
    expect(title).toHaveAttribute('aria-invalid', 'true')
    expect(save).toBeDisabled()

    fireEvent.change(title, { target: { value: 'Valid title' } })
    fireEvent.change(screen.getByLabelText('Entry tags'), {
      target: { value: 'one, two' },
    })
    await user.selectOptions(
      screen.getByLabelText('Entry category'),
      'lesson',
    )
    await user.click(screen.getByLabelText(/Pin this entry/))
    await user.click(save)
    await waitFor(() =>
      expect(mockMemoryCreate).toHaveBeenCalledWith({
        scope: 'project',
        category: 'lesson',
        title: 'Valid title',
        content: 'Valid content',
        tags: ['one', 'two'],
        pinned: true,
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Memory entry added.',
      ),
    )
    expect(screen.queryByLabelText('Entry title')).toBeNull()
  })

  it('surfaces an engine archive cap error on create and keeps the draft', async () => {
    const user = userEvent.setup()
    mockMemoryCreate.mockRejectedValueOnce(
      new Error(
        'global memory archive would exceed the 2000-entry limit; remove an entry first',
      ),
    )
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Add memory entry' }),
    )
    await user.selectOptions(screen.getByLabelText('Entry scope'), 'global')
    fireEvent.change(screen.getByLabelText('Entry title'), {
      target: { value: 'Capped title' },
    })
    fireEvent.change(screen.getByLabelText('Entry content'), {
      target: { value: 'Capped content' },
    })
    await user.click(
      screen.getByRole('button', { name: 'Save memory entry' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/would exceed the 2000-entry limit/)
    const title = screen.getByLabelText('Entry title')
    expect(title).toHaveValue('Capped title')
    expect(title).toHaveAttribute('aria-invalid', 'true')
    expect(title.getAttribute('aria-describedby')).toContain(alert.id)
    await waitFor(() =>
      expect(
        screen.getByRole('button', { name: 'Save memory entry' }),
      ).toBeEnabled(),
    )
    await waitFor(() => expect(title).toHaveFocus())
  })

  it('never allows a display-redacted search result to be edited or saved', async () => {
    const user = userEvent.setup()
    const redacted = entryView({
      id: 'entry-search',
      title: 'Search entry',
      content: 'REDACTED COPY THAT MUST NOT BE SAVED',
      redacted: true,
    })
    mockMemoryEntries.mockResolvedValue([])
    mockMemorySearch.mockResolvedValue([redacted])
    await showManager()
    await user.type(screen.getByLabelText('Search memory'), 'needle')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    const article = await screen.findByRole('article', {
      name: /Search entry/,
    })
    const edit = within(article).getByRole('button', { name: 'Edit' })
    expect(edit).toBeDisabled()
    expect(edit).toHaveAccessibleDescription(
      /display-redacted search result/,
    )
    expect(article).toHaveTextContent(
      /Clear the search and edit the entry from the unredacted browse list/,
    )
    fireEvent.click(edit)
    expect(mockMemoryUpdate).not.toHaveBeenCalled()
    expect(
      screen.queryByRole('form', { name: 'Edit memory entry' }),
    ).toBeNull()
  })

  it('does not prefill a partial proposal edit from a display-redacted search target', async () => {
    const user = userEvent.setup()
    const redactedTarget = entryView({
      id: 'target-redacted',
      title: 'REDACTED TARGET TITLE',
      content: 'REDACTED TARGET CONTENT',
      redacted: true,
    })
    const proposal = baseProposal({
      id: 'p-partial',
      action: 'update',
      targetId: 'target-redacted',
      baseHash: redactedTarget.contentHash,
      scope: 'project',
      projectRoot: PROJECT_ROOT,
      category: null,
      title: null,
      content: null,
      tags: [],
      pinned: null,
    })
    mockMemoryEntries.mockResolvedValue([])
    mockMemorySearch.mockResolvedValue([redactedTarget])
    mockMemoryProposals.mockResolvedValue([proposal])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 1 }))
    await showManager()
    await user.type(screen.getByLabelText('Search memory'), 'needle')
    await user.click(screen.getByRole('button', { name: 'Search' }))
    await screen.findByRole('article', { name: /REDACTED TARGET TITLE/ })
    const article = await screen.findByRole('article', {
      name: /Update proposal: target-redacted/,
    })
    await user.click(
      within(article).getByRole('button', { name: 'Edit & approve' }),
    )
    const form = screen.getByRole('form', {
      name: 'Edit and approve Update proposal',
    })
    expect(within(form).getByLabelText('Proposal title')).toHaveValue('')
    expect(within(form).getByLabelText('Proposal content')).toHaveValue('')
    expect(
      within(form).getByRole('button', { name: 'Approve edited proposal' }),
    ).toBeDisabled()
    expect(form).toHaveTextContent(/display-redacted search result/)
    expect(form).not.toHaveTextContent('REDACTED TARGET CONTENT')
    expect(mockMemoryReview).not.toHaveBeenCalled()
  })

  it('edits an entry with its loaded content hash', async () => {
    const user = userEvent.setup()
    const entry = entryView({
      id: 'entry-edit',
      contentHash: 'base-hash',
      title: 'Old title',
    })
    mockMemoryEntries.mockResolvedValue([entry])
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Old title/,
    })
    await user.click(within(article).getByRole('button', { name: 'Edit' }))
    const form = screen.getByRole('form', { name: 'Edit memory entry' })
    const title = within(form).getByLabelText('Entry title')
    await user.clear(title)
    await user.type(title, 'New title')
    await user.click(
      within(form).getByRole('button', { name: 'Save memory entry' }),
    )
    await waitFor(() =>
      expect(mockMemoryUpdate).toHaveBeenCalledWith({
        id: 'entry-edit',
        expectedContentHash: 'base-hash',
        category: 'preference',
        title: 'New title',
        content: 'Prefer concise answers.',
        tags: ['style'],
        pinned: false,
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Memory entry updated.',
      ),
    )
    expect(screen.queryByRole('form', { name: 'Edit memory entry' })).toBeNull()
  })

  it('pins and unpins entries', async () => {
    const user = userEvent.setup()
    mockMemoryEntries.mockResolvedValue([
      entryView({ id: 'pinned', title: 'Pinned entry', pinned: true }),
      entryView({ id: 'unpinned', title: 'Unpinned entry', pinned: false }),
    ])
    await showManager()
    const pinned = await screen.findByRole('article', {
      name: /Pinned entry/,
    })
    await user.click(within(pinned).getByRole('button', { name: 'Unpin' }))
    await waitFor(() =>
      expect(mockMemorySetPinned).toHaveBeenCalledWith('pinned', false),
    )
    const unpinned = await screen.findByRole('article', {
      name: /Unpinned entry/,
    })
    await waitFor(() =>
      expect(within(unpinned).getByRole('button', { name: 'Pin' })).toBeEnabled(),
    )
    await user.click(within(unpinned).getByRole('button', { name: 'Pin' }))
    await waitFor(() =>
      expect(mockMemorySetPinned).toHaveBeenCalledWith('unpinned', true),
    )
  })

  it('surfaces a pin budget error in a focused alert', async () => {
    const user = userEvent.setup()
    mockMemoryEntries.mockResolvedValue([entryView({ title: 'Budget entry' })])
    mockMemorySetPinned.mockRejectedValueOnce(
      new Error(
        'pinned global memory would exceed 4000 characters; unpin another entry first',
      ),
    )
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Budget entry/,
    })
    await user.click(within(article).getByRole('button', { name: 'Pin' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/pinned global memory would exceed 4000/)
    await waitFor(() => expect(alert).toHaveFocus())
  })

  it('deletes an entry only after confirmation and reports targeting proposals', async () => {
    const user = userEvent.setup()
    mockMemoryEntries
      .mockResolvedValueOnce([entryView({ title: 'Delete me' })])
      .mockResolvedValue([])
    mockMemoryDelete.mockResolvedValue({
      id: 'entry-1',
      removed: true,
      proposalsRemoved: 2,
    })
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Delete me/,
    })
    await user.click(
      within(article).getByRole('button', { name: 'Delete entry…' }),
    )
    const confirm = screen.getByRole('group', {
      name: 'Confirm delete memory entry Delete me',
    })
    expect(confirm).toHaveTextContent(/Pending proposals targeting it are removed too/)
    expect(confirm).toHaveTextContent(/cannot be undone/)
    expect(
      within(confirm).getByRole('button', { name: 'Confirm delete entry' }),
    ).toHaveFocus()
    await user.click(
      within(confirm).getByRole('button', { name: 'Confirm delete entry' }),
    )
    await waitFor(() =>
      expect(mockMemoryDelete).toHaveBeenCalledWith('entry-1'),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Deleted memory entry and 2 pending proposal\(s\)/,
      ),
    )
    await waitFor(() =>
      expect(screen.queryByRole('article', { name: /Delete me/ })).toBeNull(),
    )
  })

  it('surfaces a destructive active-turn error in a focused alert', async () => {
    const user = userEvent.setup()
    mockMemoryEntries.mockResolvedValue([entryView({ title: 'Busy entry' })])
    mockMemoryDelete.mockRejectedValueOnce(
      new Error(
        'a memory operation that deletes or reviews memory is not allowed while an agent turn is running; stop the agent turn first',
      ),
    )
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Busy entry/,
    })
    await user.click(
      within(article).getByRole('button', { name: 'Delete entry…' }),
    )
    await user.click(
      screen.getByRole('button', { name: 'Confirm delete entry' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/agent turn is running/)
    await waitFor(() => expect(alert).toHaveFocus())
  })

  it('shows proposed changes and supports approve, edit-and-approve and reject', async () => {
    const user = userEvent.setup()
    const target = entryView({
      id: 'target-1',
      title: 'Current target',
      contentHash: DIGEST_B,
    })
    const addProposal = baseProposal({
      id: 'p-add',
      title: 'Proposed title',
      content: 'Proposed content.',
    })
    const updateProposal = baseProposal({
      id: 'p-update',
      action: 'update',
      targetId: 'target-1',
      baseHash: DIGEST_B,
      scope: 'project',
      projectRoot: PROJECT_ROOT,
      category: 'fact',
      title: 'Updated title',
      content: 'Updated content.',
      tags: ['target-tag'],
      pinned: true,
    })
    const removeProposal = baseProposal({
      id: 'p-remove',
      action: 'remove',
      targetId: 'target-1',
      baseHash: DIGEST_B,
      category: null,
      title: null,
      content: null,
      tags: [],
      pinned: null,
    })
    mockMemoryEntries.mockResolvedValue([target])
    mockMemoryProposals.mockResolvedValue([
      addProposal,
      updateProposal,
      removeProposal,
    ])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 3 }))
    mockMemoryReview
      .mockResolvedValueOnce({
        proposalId: 'p-add',
        decision: 'approve',
        proposalAction: 'add',
        entryId: 'new-entry',
      })
      .mockResolvedValueOnce({
        proposalId: 'p-update',
        decision: 'approve',
        proposalAction: 'update',
        entryId: 'target-1',
      })
      .mockResolvedValueOnce({
        proposalId: 'p-remove',
        decision: 'reject',
        proposalAction: 'remove',
        entryId: null,
      })
    await showManager()

    const add = await screen.findByRole('article', {
      name: /Add proposal: Proposed title/,
    })
    expect(within(add).getByText('Proposed content.')).toBeInTheDocument()
    const update = screen.getByRole('article', {
      name: /Update proposal: Updated title/,
    })
    expect(within(update).getByText('Current target')).toBeInTheDocument()
    expect(within(update).getByText('Updated content.')).toBeInTheDocument()
    const remove = screen.getByRole('article', {
      name: /Remove proposal: target-1/,
    })
    expect(
      within(remove).queryByRole('button', { name: 'Edit & approve' }),
    ).toBeNull()
    expect(remove).toHaveTextContent(/removes the target entry/)

    await user.click(within(add).getByRole('button', { name: 'Approve' }))
    await waitFor(() =>
      expect(mockMemoryReview).toHaveBeenNthCalledWith(1, {
        proposalId: 'p-add',
        action: 'approve',
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Approved memory addition/,
      ),
    )

    const updateAgain = await screen.findByRole('article', {
      name: /Update proposal: Updated title/,
    })
    await user.click(
      within(updateAgain).getByRole('button', { name: 'Edit & approve' }),
    )
    const form = screen.getByRole('form', {
      name: 'Edit and approve Update proposal',
    })
    const title = within(form).getByLabelText('Proposal title')
    await user.clear(title)
    await user.type(title, 'Edited title')
    await user.click(
      within(form).getByRole('button', { name: 'Approve edited proposal' }),
    )
    await waitFor(() =>
      expect(mockMemoryReview).toHaveBeenNthCalledWith(2, {
        proposalId: 'p-update',
        action: 'approve',
        category: 'fact',
        title: 'Edited title',
        content: 'Updated content.',
        tags: ['target-tag'],
        pinned: true,
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Approved memory update/,
      ),
    )

    const removeAgain = await screen.findByRole('article', {
      name: /Remove proposal: target-1/,
    })
    await user.click(within(removeAgain).getByRole('button', { name: 'Reject' }))
    await waitFor(() =>
      expect(mockMemoryReview).toHaveBeenNthCalledWith(3, {
        proposalId: 'p-remove',
        action: 'reject',
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Memory proposal rejected and removed.',
      ),
    )
  })

  it('flags a stale base and surfaces the engine stale conflict in a focused alert', async () => {
    const user = userEvent.setup()
    const target = entryView({
      id: 'target-1',
      title: 'Current target',
      contentHash: DIGEST_B,
    })
    const proposal = baseProposal({
      id: 'p-stale',
      action: 'update',
      targetId: 'target-1',
      baseHash: DIGEST_C,
      title: 'Stale update',
      content: 'Stale content.',
    })
    mockMemoryEntries.mockResolvedValue([target])
    mockMemoryProposals.mockResolvedValue([proposal])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 1 }))
    mockMemoryReview.mockRejectedValueOnce(
      new Error(
        'the memory proposal is stale because its target changed; refresh and try again',
      ),
    )
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Update proposal: Stale update/,
    })
    expect(within(article).getByText('Stale base')).toBeInTheDocument()
    expect(article).toHaveTextContent(
      /target changed since this proposal was created/,
    )
    await user.click(within(article).getByRole('button', { name: 'Approve' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/stale because its target changed/)
    await waitFor(() => expect(alert).toHaveFocus())
  })

  it('surfaces a review scan error in a focused alert', async () => {
    const user = userEvent.setup()
    mockMemoryProposals.mockResolvedValue([baseProposal()])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 1 }))
    mockMemoryReview.mockRejectedValueOnce(
      new Error(
        'secret scan blocked memory storage: memory.content: credential-like value; remove or replace the value before saving',
      ),
    )
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Add proposal: Proposed preference/,
    })
    await user.click(within(article).getByRole('button', { name: 'Approve' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/secret scan blocked/)
    await waitFor(() => expect(alert).toHaveFocus())
  })

  it('previews and imports memory with fixed options, a review digest, profile diff and pin effects', async () => {
    const user = userEvent.setup()
    mockPickMemoryImport.mockResolvedValueOnce(
      token('memory_import', '/tmp/memory.json'),
    )
    const { profile } = await showManager()
    expect(profile).toBeEnabled()

    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    await waitFor(() => expect(mockPickMemoryImport).toHaveBeenCalled())
    expect(screen.getByText(/Selected source/)).toBeInTheDocument()
    expect(screen.getByText(/never overwrites existing entries/)).toBeInTheDocument()

    await user.click(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    )
    await user.click(
      screen.getByRole('checkbox', {
        name: /Replace the current profile with the imported profile/,
      }),
    )
    await user.click(
      screen.getByRole('checkbox', {
        name: /Preserve imported pins/,
      }),
    )
    await user.click(screen.getByRole('button', { name: 'Preview import' }))
    await waitFor(() =>
      expect(mockMemoryImportPreview).toHaveBeenCalledWith(
        'memory_import-token',
        {
          projectMapping: 'global',
          replaceProfile: true,
          preservePins: true,
        },
      ),
    )
    const preview = await screen.findByRole('region', {
      name: 'Memory import preview',
    })
    expect(preview).toHaveTextContent('elucid.agent-memory')
    expect(preview).toHaveTextContent(DIGEST_A)
    expect(preview).toHaveTextContent('Imported preference')
    expect(preview).toHaveTextContent('Duplicate skipped')
    expect(preview).toHaveTextContent('Source project')
    expect(preview).toHaveTextContent('1 pinned in source')
    expect(preview).toHaveTextContent('1 pins to apply')
    expect(preview).toHaveTextContent('old profile')
    expect(preview).toHaveTextContent('new profile')
    expect(preview).toHaveTextContent('2000')
    expect(preview).toHaveTextContent('1000')
    expect(preview).toHaveTextContent(/Import files are plaintext JSON/)
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    ).toBeDisabled()
    expect(
      screen.getByRole('checkbox', {
        name: /Replace the current profile with the imported profile/,
      }),
    ).toBeDisabled()
    expect(
      screen.getByRole('checkbox', { name: /Preserve imported pins/ }),
    ).toBeDisabled()
    const importButton = within(preview).getByRole('button', {
      name: 'Import memory',
    })
    expect(importButton).toBeEnabled()

    await user.click(importButton)
    await waitFor(() =>
      expect(mockMemoryImport).toHaveBeenCalledWith(
        'review-token',
        DIGEST_A,
        {
          projectMapping: 'global',
          replaceProfile: true,
          preservePins: true,
        },
      ),
    )
    const result = await screen.findByRole('region', {
      name: 'Memory import result',
    })
    expect(result).toHaveTextContent('Imported entries: 1')
    expect(result).toHaveTextContent('duplicates skipped: 1')
    expect(result).toHaveTextContent('batch-1')
    expect(result).toHaveTextContent('project entries → global memory')
    expect(
      screen.queryByRole('region', { name: 'Memory import preview' }),
    ).toBeNull()
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    ).toBeEnabled()
  })

  it('disables import for blocking reasons and requires a fresh file and preview to change options', async () => {
    const user = userEvent.setup()
    mockPickMemoryImport
      .mockResolvedValueOnce(token('memory_import', '/tmp/one.json'))
      .mockResolvedValueOnce(token('memory_import', '/tmp/two.json'))
    mockMemoryImportPreview
      .mockResolvedValueOnce(
        basePreview({
          canImport: false,
          blockingReasons: [
            'A secret finding blocks this import.',
            'The import would exceed the project archive entry limit.',
          ],
        }),
      )
      .mockResolvedValue(basePreview())
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    await user.click(screen.getByRole('button', { name: 'Preview import' }))
    const preview = await screen.findByRole('region', {
      name: 'Memory import preview',
    })
    expect(preview).toHaveTextContent('A secret finding blocks this import.')
    expect(preview).toHaveTextContent(
      'The import would exceed the project archive entry limit.',
    )
    expect(
      within(preview).getByRole('button', { name: 'Import memory' }),
    ).toBeDisabled()
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    ).toBeDisabled()

    await user.click(
      screen.getByRole('button', {
        name: 'Discard preview and change options',
      }),
    )
    expect(
      screen.queryByRole('region', { name: 'Memory import preview' }),
    ).toBeNull()
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    ).toBeEnabled()
    expect(
      screen.queryByRole('button', { name: 'Preview import' }),
    ).toBeNull()

    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    await waitFor(() =>
      expect(screen.getByText(/\/tmp\/two\.json/)).toBeInTheDocument(),
    )
    await user.click(
      screen.getByRole('checkbox', {
        name: /Replace the current profile with the imported profile/,
      }),
    )
    await user.click(screen.getByRole('button', { name: 'Preview import' }))
    await waitFor(() =>
      expect(mockMemoryImportPreview).toHaveBeenNthCalledWith(
        2,
        'memory_import-token',
        {
          projectMapping: 'currentProject',
          replaceProfile: true,
          preservePins: false,
        },
      ),
    )
  })

  it('discards an import preview after a failed import and surfaces the focused error', async () => {
    const user = userEvent.setup()
    mockPickMemoryImport.mockResolvedValueOnce(
      token('memory_import', '/tmp/memory.json'),
    )
    mockMemoryImport.mockRejectedValueOnce(
      new Error(
        'the source digest does not match the reviewed memory import preview; preview the import again',
      ),
    )
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    await user.click(screen.getByRole('button', { name: 'Preview import' }))
    const preview = await screen.findByRole('region', {
      name: 'Memory import preview',
    })
    await user.click(
      within(preview).getByRole('button', { name: 'Import memory' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/source digest does not match/)
    await waitFor(() => expect(alert).toHaveFocus())
    expect(
      screen.queryByRole('region', { name: 'Memory import preview' }),
    ).toBeNull()
    expect(
      screen.getByRole('radio', {
        name: /Map project entries to global memory/,
      }),
    ).toBeEnabled()
    expect(
      screen.getByRole('button', { name: 'Choose import file…' }),
    ).toBeInTheDocument()
  })

  it('rejects picker tokens minted for another purpose', async () => {
    const user = userEvent.setup()
    mockPickMemoryImport.mockResolvedValueOnce({
      token: 'skill-token',
      label: '/tmp/skill-folder',
      purpose: 'skill_import',
      expiresAtMs: Date.now() + 15 * 60 * 1000,
    })
    mockPickMemoryExport.mockResolvedValueOnce({
      token: 'skill-destination-token',
      label: '/tmp/skill-export',
      purpose: 'skill_export',
      expiresAtMs: Date.now() + 15 * 60 * 1000,
    })
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/not a memory import selection/)
    expect(mockMemoryImportPreview).not.toHaveBeenCalled()
    expect(
      screen.queryByRole('button', { name: 'Preview import' }),
    ).toBeNull()

    await user.click(
      screen.getByRole('button', { name: 'Choose export destination…' }),
    )
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent(
        /not a memory export destination/,
      ),
    )
    expect(mockMemoryExport).not.toHaveBeenCalled()
    expect(
      screen.queryByRole('button', { name: 'Export memory' }),
    ).toBeNull()
  })

  it.each([
    [
      'finding refusal',
      'secret scan blocked memory export: memory-export: private-key; remove the value before exporting',
    ],
    [
      'scanner failure',
      'secret scanner failed while exporting memory; no file was written',
    ],
  ])(
    'surfaces a memory export %s in a focused summary without a success panel or secret echo',
    async (_label, message) => {
      const user = userEvent.setup()
      const fakeSecret = 'sk-export-secret-value'
      mockMemoryEntries.mockResolvedValue([
        entryView({
          content: `Stored content mentions ${fakeSecret} and must not echo it in diagnostics.`,
        }),
      ])
      mockPickMemoryExport.mockResolvedValueOnce(
        token('memory_export', '/tmp/export.json'),
      )
      mockMemoryExport.mockRejectedValueOnce(new Error(message))
      await showManager()
      await user.click(
        screen.getByRole('button', { name: 'Choose export destination…' }),
      )
      await user.click(screen.getByRole('button', { name: 'Export memory' }))
      const alert = await screen.findByRole('alert')
      expect(alert).toHaveTextContent(/secret scan|secret scanner/)
      expect(alert).not.toHaveTextContent(fakeSecret)
      await waitFor(() => expect(alert).toHaveFocus())
      expect(screen.queryByText('Memory export complete')).toBeNull()
      expect(screen.queryByText(/SHA-256:/)).toBeNull()
    },
  )

  it('shows the live import batch cap in the preview and disables import at 100 live batches', async () => {
    const user = userEvent.setup()
    mockPickMemoryImport.mockResolvedValueOnce(
      token('memory_import', '/tmp/memory.json'),
    )
    mockMemoryImportPreview.mockResolvedValueOnce(
      basePreview({
        effects: importEffects({ liveBatches: 100, liveBatchLimit: 100 }),
        canImport: false,
        blockingReasons: [
          'The app-wide live import batch limit (100) has been reached; expired batches must be swept before importing.',
        ],
      }),
    )
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose import file…' }),
    )
    await user.click(screen.getByRole('button', { name: 'Preview import' }))
    const preview = await screen.findByRole('region', {
      name: 'Memory import preview',
    })
    expect(
      within(preview).getByText('Live import batches').closest('div'),
    ).toHaveTextContent('100 / 100')
    expect(preview).toHaveTextContent(
      /live import batch limit \(100\) has been reached/,
    )
    expect(
      within(preview).getByRole('button', { name: 'Import memory' }),
    ).toBeDisabled()
  })

  it('warns before export, sends the destination token and displays the result hash and warnings', async () => {
    const user = userEvent.setup()
    mockPickMemoryExport.mockResolvedValueOnce(
      token('memory_export', '/tmp/export.json'),
    )
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose export destination…' }),
    )
    expect(mockPickMemoryExport).toHaveBeenCalled()
    expect(screen.getByText('/tmp/export.json')).toBeInTheDocument()
    expect(
      screen.getByText(/This will write plaintext JSON to that destination/),
    ).toBeInTheDocument()
    expect(mockMemoryExport).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Export memory' }))
    await waitFor(() =>
      expect(mockMemoryExport).toHaveBeenCalledWith('memory_export-token'),
    )
    expect(
      await screen.findByText('Memory export complete'),
    ).toBeInTheDocument()
    expect(screen.getByText(DIGEST_C)).toBeInTheDocument()
    expect(
      screen.getByText(/Memory exports are plaintext JSON/),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: 'Export memory' }),
    ).toBeNull()
  })

  it('surfaces a no-overwrite export error in a focused alert', async () => {
    const user = userEvent.setup()
    mockPickMemoryExport.mockResolvedValueOnce(
      token('memory_export', '/tmp/existing.json'),
    )
    mockMemoryExport.mockRejectedValueOnce(
      new Error(
        'the memory export destination already exists; choose a new file name',
      ),
    )
    await showManager()
    await user.click(
      screen.getByRole('button', { name: 'Choose export destination…' }),
    )
    await user.click(screen.getByRole('button', { name: 'Export memory' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(/already exists/)
    await waitFor(() => expect(alert).toHaveFocus())
    expect(
      screen.queryByRole('button', { name: 'Export memory' }),
    ).toBeNull()
  })

  it('clears global, project and profile memory with warnings, focus and accurate counts', async () => {
    const user = userEvent.setup()
    mockAgentProfile
      .mockResolvedValueOnce(profileRecord('hello'))
      .mockResolvedValue(null)
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({
        profileChars: 5,
        pending: 3,
        global: scopeOverview({ entries: 3, pending: 1 }),
        project: scopeOverview({
          entries: 2,
          pending: 2,
          entriesLimit: 1000,
          textBytesLimit: 4 * 1024 * 1024,
          pinnedCharsLimit: 3000,
        }),
      }),
    )
    mockMemoryClear.mockImplementation(async (scope) => {
      if (scope === 'global') {
        return {
          scope,
          entries: 3,
          proposals: 1,
          importBatchItems: 2,
          importBatches: 1,
          profileCleared: false,
        }
      }
      if (scope === 'project') {
        return {
          scope,
          entries: 2,
          proposals: 2,
          importBatchItems: 0,
          importBatches: 0,
          profileCleared: false,
        }
      }
      return {
        scope,
        entries: 0,
        proposals: 0,
        importBatchItems: 0,
        importBatches: 0,
        profileCleared: true,
      }
    })
    const { profile } = await showManager()
    expect(profile).toHaveValue('hello')

    await user.click(
      screen.getByRole('button', { name: 'Clear global memory…' }),
    )
    const globalConfirm = screen.getByRole('group', {
      name: 'Confirm clear global memory',
    })
    expect(globalConfirm).toHaveTextContent(/3 global entries and 1 pending global proposals/)
    expect(globalConfirm).toHaveTextContent(/cannot be undone/)
    expect(
      within(globalConfirm).getByRole('button', {
        name: 'Confirm clear global memory',
      }),
    ).toHaveFocus()
    await user.click(
      within(globalConfirm).getByRole('button', {
        name: 'Confirm clear global memory',
      }),
    )
    await waitFor(() =>
      expect(mockMemoryClear).toHaveBeenCalledWith('global'),
    )
    const report = await screen.findByRole('group', {
      name: 'Last clear result',
    })
    expect(report).toHaveTextContent(
      /3 entries removed · 1 pending proposals removed · 2 import items removed · 1 import batches removed/,
    )

    await user.click(
      screen.getByRole('button', { name: /^Clear this project/ }),
    )
    const projectConfirm = screen.getByRole('group', {
      name: 'Confirm clear this project’s memory',
    })
    expect(projectConfirm).toHaveTextContent(PROJECT_ROOT)
    expect(projectConfirm).toHaveTextContent(
      /2 project entries and 2 pending project proposals/,
    )
    await user.click(
      within(projectConfirm).getByRole('button', {
        name: 'Confirm clear this project’s memory',
      }),
    )
    await waitFor(() =>
      expect(mockMemoryClear).toHaveBeenCalledWith('project'),
    )

    await user.click(screen.getByRole('button', { name: 'Clear profile…' }))
    const profileConfirm = screen.getByRole('group', {
      name: 'Confirm clear profile',
    })
    expect(profileConfirm).toHaveTextContent(/5 characters/)
    expect(profileConfirm).toHaveTextContent(/prior-profile/)
    await user.click(
      within(profileConfirm).getByRole('button', {
        name: 'Confirm clear profile',
      }),
    )
    await waitFor(() =>
      expect(mockMemoryClear).toHaveBeenCalledWith('profile'),
    )
    await waitFor(() => expect(profile).toHaveValue(''))
  })

  it('restores focus to the clear trigger when a clear confirmation is cancelled', async () => {
    const user = userEvent.setup()
    await showManager()
    const clear = screen.getByRole('button', { name: 'Clear global memory…' })
    await user.click(clear)
    const confirm = screen.getByRole('group', {
      name: 'Confirm clear global memory',
    })
    await waitFor(() =>
      expect(
        within(confirm).getByRole('button', {
          name: 'Confirm clear global memory',
        }),
      ).toHaveFocus(),
    )
    await user.click(within(confirm).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(clear).toHaveFocus())
  })

  it('clears a non-empty profile, reports the result and returns focus to the editor', async () => {
    const user = userEvent.setup()
    mockAgentProfile
      .mockResolvedValueOnce(profileRecord('hello'))
      .mockResolvedValue(null)
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({ profileChars: 5 }),
    )
    mockMemoryClear.mockResolvedValueOnce({
      scope: 'profile',
      entries: 0,
      proposals: 0,
      importBatchItems: 0,
      importBatches: 0,
      profileCleared: true,
    })
    const { profile } = await showManager()
    expect(profile).toHaveValue('hello')
    const clear = screen.getByRole('button', { name: 'Clear profile…' })
    expect(clear).toBeEnabled()
    await user.click(clear)
    const confirm = screen.getByRole('group', {
      name: 'Confirm clear profile',
    })
    expect(confirm).toHaveTextContent(/5 characters/)
    await user.click(
      within(confirm).getByRole('button', { name: 'Confirm clear profile' }),
    )
    await waitFor(() =>
      expect(mockMemoryClear).toHaveBeenCalledWith('profile'),
    )
    await waitFor(() => expect(profile).toHaveValue(''))
    await waitFor(() => expect(profile).toHaveFocus())
  })

  it('lists applied and undone batches and undoes with exact removal and conflict counts', async () => {
    const user = userEvent.setup()
    mockMemoryImportBatches.mockResolvedValue([
      baseBatch(),
      baseBatch({
        id: 'batch-2',
        status: 'undone',
        profileRestoreAvailable: false,
      }),
    ])
    await showManager()
    const applied = await screen.findByRole('article', {
      name: 'Memory import batch batch-1',
    })
    expect(within(applied).getByText('Applied')).toBeInTheDocument()
    expect(
      within(applied).getByText('Profile restore available'),
    ).toBeInTheDocument()
    expect(applied).toHaveTextContent(
      'Project entries → global memory · 2 global entries · 0 project entries',
    )
    const undone = screen.getByRole('article', {
      name: 'Memory import batch batch-2',
    })
    expect(within(undone).getByText('Undone')).toBeInTheDocument()
    expect(
      within(undone).getByText('Profile restore unavailable'),
    ).toBeInTheDocument()

    await user.click(
      within(applied).getByRole('button', { name: 'Undo import…' }),
    )
    const confirm = screen.getByRole('group', {
      name: 'Confirm undo import batch batch-1',
    })
    expect(confirm).toHaveTextContent(
      /profile is restored only if it still matches the post-import hash/,
    )
    expect(
      within(confirm).getByRole('button', { name: 'Confirm undo import' }),
    ).toHaveFocus()
    await user.click(
      within(confirm).getByRole('button', { name: 'Confirm undo import' }),
    )
    await waitFor(() =>
      expect(mockMemoryImportUndo).toHaveBeenCalledWith('batch-1'),
    )
    const heading = await screen.findByRole('heading', {
      name: /Undo result for batch/,
    })
    const panel = heading.closest('.skills-panel')
    expect(panel).not.toBeNull()
    expect(panel).toHaveTextContent('Removed 2 entries')
    expect(panel).toHaveTextContent('changed 1')
    expect(panel).toHaveTextContent('deleted 1')
    expect(panel).toHaveTextContent('pin changed 1')
    expect(panel).toHaveTextContent('Profile restored: yes')
    expect(panel).toHaveTextContent('conflict: yes')
    expect(panel).toHaveTextContent('conflicts: 2')
    expect(panel).toHaveTextContent('Entry changed since import')
    expect(panel).toHaveTextContent('Changed entry')
    expect(panel).toHaveTextContent('Profile changed since import')
  })

  it('tracks profile, entry and review form dirtiness and confirms discards', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    mockMemoryProposals.mockResolvedValue([baseProposal()])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 1 }))
    const { profile } = await showManager({ onDirtyChange })
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))

    await user.type(profile, 'draft')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    expect(
      screen.getByRole('button', { name: 'Revert profile changes' }),
    ).toBeEnabled()
    await user.click(
      screen.getByRole('button', { name: 'Revert profile changes' }),
    )
    expect(profile).toHaveValue('')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))

    await user.click(
      screen.getByRole('button', { name: 'Add memory entry' }),
    )
    await user.type(screen.getByLabelText('Entry title'), 'draft entry')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    let discard = screen.getByRole('group', {
      name: 'Discard unsaved memory entry changes',
    })
    await user.click(
      within(discard).getByRole('button', { name: 'Keep editing' }),
    )
    expect(screen.getByLabelText('Entry title')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    discard = screen.getByRole('group', {
      name: 'Discard unsaved memory entry changes',
    })
    await user.click(
      within(discard).getByRole('button', { name: 'Discard changes' }),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))

    const proposal = await screen.findByRole('article', {
      name: /Add proposal: Proposed preference/,
    })
    await user.click(
      within(proposal).getByRole('button', { name: 'Edit & approve' }),
    )
    await user.type(screen.getByLabelText('Proposal title'), ' edited')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    const proposalDiscard = screen.getByRole('group', {
      name: 'Discard unsaved proposal edits',
    })
    await user.click(
      within(proposalDiscard).getByRole('button', {
        name: 'Discard changes',
      }),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('shows a pending status and disables the profile form while saving', async () => {
    const user = userEvent.setup()
    const pendingSave = deferred<AgentProfileRecord | null>()
    mockAgentProfile
      .mockResolvedValueOnce(null)
      .mockResolvedValue(profileRecord('saved profile'))
    mockSetAgentProfile.mockReturnValueOnce(pendingSave.promise)
    const { profile } = await showManager()
    fireEvent.change(profile, { target: { value: 'saved profile' } })
    await user.click(screen.getByRole('button', { name: 'Save profile' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Saving profile…',
      ),
    )
    expect(
      screen.getByRole('button', { name: 'Save profile' }),
    ).toBeDisabled()
    expect(profile).toBeDisabled()
    pendingSave.resolve(profileRecord('saved profile'))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent('Profile saved.'),
    )
    await waitFor(() => expect(profile).toBeEnabled())
  })

  it('shows source labels, an unavailable state and an optional App-owned source open action', async () => {
    const user = userEvent.setup()
    const onOpenSourceSession = vi.fn()
    mockMemoryEntries.mockResolvedValue([
      entryView({
        id: 'linked',
        title: 'Session-linked',
        sourceSessionId: 'session-1',
        sourceSessionAvailable: true,
        sourceLabel: 'Earlier session',
      }),
      entryView({
        id: 'orphan',
        title: 'Orphaned',
        sourceSessionId: 'session-2',
        sourceSessionAvailable: false,
        sourceLabel: 'Pruned session',
      }),
    ])
    await showManager({ onOpenSourceSession })
    const linked = await screen.findByRole('article', {
      name: /Session-linked/,
    })
    expect(linked).toHaveTextContent('Earlier session')
    await user.click(
      within(linked).getByRole('button', { name: 'Open source session' }),
    )
    expect(onOpenSourceSession).toHaveBeenCalledWith('session-1')
    const orphan = screen.getByRole('article', { name: /Orphaned/ })
    expect(orphan).toHaveTextContent(/Source session no longer available/)
    expect(
      within(orphan).queryByRole('button', { name: 'Open source session' }),
    ).toBeNull()
  })

  it('renders memory content as text and never executes injected HTML', async () => {
    const script = '<script>window.__memoryPwned = true</script>'
    const image = '<img src=x onerror="window.__memoryPwned = true">'
    mockMemoryEntries.mockResolvedValue([
      entryView({
        title: `Unsafe ${script}`,
        content: `Body ${script} ${image}`,
      }),
    ])
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Unsafe/,
    })
    expect(document.querySelector('script')).toBeNull()
    expect(document.querySelector('img')).toBeNull()
    expect(
      (globalThis as { __memoryPwned?: boolean }).__memoryPwned,
    ).toBeUndefined()
    expect(article).toHaveTextContent(script)
  })

  it('focuses the first editor field and returns focus on cancel and save', async () => {
    const user = userEvent.setup()
    const entry = entryView({ id: 'entry-focus', title: 'Focus target' })
    const updated = entryView({
      id: 'entry-focus',
      title: 'Focus target updated',
    })
    mockMemoryEntries.mockResolvedValueOnce([entry]).mockResolvedValue([updated])
    await showManager()
    const add = screen.getByRole('button', { name: 'Add memory entry' })
    await user.click(add)
    const createTitle = screen.getByLabelText('Entry title')
    await waitFor(() => expect(createTitle).toHaveFocus())
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(add).toHaveFocus())

    const article = await screen.findByRole('article', {
      name: /Focus target/,
    })
    const edit = within(article).getByRole('button', { name: 'Edit' })
    await user.click(edit)
    const editTitle = screen.getByLabelText('Entry title')
    await waitFor(() => expect(editTitle).toHaveFocus())
    await user.clear(editTitle)
    await user.type(editTitle, 'Focus target updated')
    await user.click(
      screen.getByRole('button', { name: 'Save memory entry' }),
    )
    await waitFor(() => expect(mockMemoryUpdate).toHaveBeenCalled())
    await waitFor(() => expect(edit).toHaveFocus())
  })

  it('focuses the proposal edit field and returns to its trigger on cancel', async () => {
    const user = userEvent.setup()
    mockMemoryProposals.mockResolvedValue([baseProposal()])
    mockMemoryOverview.mockResolvedValue(baseMemoryOverview({ pending: 1 }))
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Add proposal: Proposed preference/,
    })
    const edit = within(article).getByRole('button', { name: 'Edit & approve' })
    await user.click(edit)
    const title = screen.getByLabelText('Proposal title')
    await waitFor(() => expect(title).toHaveFocus())
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(edit).toHaveFocus())
  })

  it('restores focus to the pin action after an async pin', async () => {
    const user = userEvent.setup()
    const entry = entryView({
      id: 'entry-pin-focus',
      title: 'Pin focus',
      pinned: false,
    })
    mockMemoryEntries.mockResolvedValue([entry])
    const pendingPin = deferred<MemoryEntryView>()
    mockMemorySetPinned.mockReturnValueOnce(pendingPin.promise)
    await showManager()
    const article = await screen.findByRole('article', { name: /Pin focus/ })
    const pin = within(article).getByRole('button', { name: 'Pin' })
    await user.click(pin)
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Updating pin…',
      ),
    )
    pendingPin.resolve(
      entryView({ id: 'entry-pin-focus', title: 'Pin focus', pinned: true }),
    )
    await waitFor(() => expect(pin).toHaveFocus())
  })

  it('restores focus when a delete confirmation is cancelled and anchors after success', async () => {
    const user = userEvent.setup()
    const entry = entryView({
      id: 'entry-confirm-focus',
      title: 'Confirm focus',
    })
    mockMemoryEntries.mockResolvedValueOnce([entry]).mockResolvedValue([])
    await showManager()
    const article = await screen.findByRole('article', {
      name: /Confirm focus/,
    })
    const deleteButton = within(article).getByRole('button', {
      name: 'Delete entry…',
    })
    await user.click(deleteButton)
    let confirm = screen.getByRole('group', {
      name: 'Confirm delete memory entry Confirm focus',
    })
    await waitFor(() =>
      expect(
        within(confirm).getByRole('button', { name: 'Confirm delete entry' }),
      ).toHaveFocus(),
    )
    await user.click(within(confirm).getByRole('button', { name: 'Cancel' }))
    await waitFor(() => expect(deleteButton).toHaveFocus())

    await user.click(deleteButton)
    confirm = screen.getByRole('group', {
      name: 'Confirm delete memory entry Confirm focus',
    })
    await user.click(
      within(confirm).getByRole('button', { name: 'Confirm delete entry' }),
    )
    await waitFor(() =>
      expect(
        screen.getByRole('heading', { name: 'Memory manager' }),
      ).toHaveFocus(),
    )
  })

  it('supports keyboard activation for search, pin and destructive confirmation', async () => {
    const user = userEvent.setup()
    const entry = entryView({ title: 'Keyboard entry' })
    mockMemoryEntries.mockResolvedValue([entry])
    mockMemorySearch.mockResolvedValue([entry])
    await showManager()

    const search = screen.getByLabelText('Search memory')
    search.focus()
    await user.keyboard('needle{Enter}')
    await waitFor(() =>
      expect(mockMemorySearch).toHaveBeenCalledWith('needle', null, null),
    )
    const article = await screen.findByRole('article', {
      name: /Keyboard entry/,
    })
    const pin = within(article).getByRole('button', { name: 'Pin' })
    pin.focus()
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(mockMemorySetPinned).toHaveBeenCalledWith('entry-1', true),
    )

    const clear = screen.getByRole('button', { name: 'Clear global memory…' })
    clear.focus()
    await user.keyboard('{Enter}')
    const confirm = screen.getByRole('group', {
      name: 'Confirm clear global memory',
    })
    const confirmButton = within(confirm).getByRole('button', {
      name: 'Confirm clear global memory',
    })
    await waitFor(() => expect(confirmButton).toHaveFocus())
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(mockMemoryClear).toHaveBeenCalledWith('global'),
    )
  })

  it('has no axe violations outside color contrast (jsdom cannot paint)', async () => {
    mockAgentProfile.mockResolvedValue(profileRecord('hello'))
    mockMemoryEntries.mockResolvedValue([entryView()])
    mockMemoryProposals.mockResolvedValue([baseProposal()])
    mockMemoryImportBatches.mockResolvedValue([baseBatch()])
    mockMemoryOverview.mockResolvedValue(
      baseMemoryOverview({ profileChars: 5, pending: 1 }),
    )
    const user = userEvent.setup()
    await showManager()
    await screen.findByRole('article', { name: /Preferred answer style/ })
    await user.click(
      screen.getByRole('button', { name: 'Add memory entry' }),
    )
    await screen.findByLabelText('Entry title')
    const results = await axe.run(document.body, {
      rules: {
        // jsdom has no layout or paint engine, so axe cannot compute painted
        // colours here. This is a truthful exclusion, not a pass: colour
        // contrast for these shared dialog tokens is checked separately by the
        // SkillsMemoryDialog theme-token contrast test.
        'color-contrast': { enabled: false },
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
})
