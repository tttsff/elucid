import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  pickSkillExportDestination,
  pickSkillImportSource,
  pickSkillRoot,
  skillCreate,
  skillDelete,
  skillDetail,
  skillExport,
  skillImport,
  skillImportPreview,
  skillPreview,
  skillReload,
  skillRootsUpdate,
  skillSetEnabled,
  skillsOverview,
  skillsSetMaster,
  skillTrustCurrent,
  skillUpdate,
  skillReveal,
  agentProfile,
  memoryEntries,
  memoryImportBatches,
  memoryOverview,
  memoryProposals,
  memorySearch,
  memorySettings,
  sessionRead,
  sessionSearch,
  setMemorySettings,
} from '../api'
import type {
  SkillCandidate,
  SkillDetail,
  SkillExportResult,
  SkillImportPreview,
  SkillPreview,
  SkillRootRecord,
  SkillRootSuggestion,
  SkillsOverview,
  MemoryOverview,
  MemoryEntryView,
  SessionSearchResponse,
} from '../types'
import {
  SkillsMemoryDialog,
  type SkillsMemoryDialogProps,
} from './SkillsMemoryDialog'

vi.mock('../api', () => ({
  skillsOverview: vi.fn(),
  skillsSetMaster: vi.fn(),
  skillDetail: vi.fn(),
  skillPreview: vi.fn(),
  skillSetEnabled: vi.fn(),
  skillReload: vi.fn(),
  skillImportPreview: vi.fn(),
  skillImport: vi.fn(),
  skillExport: vi.fn(),
  skillCreate: vi.fn(),
  skillUpdate: vi.fn(),
  skillDelete: vi.fn(),
  skillRoots: vi.fn(),
  skillRootsUpdate: vi.fn(),
  skillTrustCurrent: vi.fn(),
  skillReveal: vi.fn(),
  pickSkillImportSource: vi.fn(),
  pickSkillExportDestination: vi.fn(),
  pickSkillRoot: vi.fn(),
  agentProfile: vi.fn(),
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
  setAgentProfile: vi.fn(),
  memorySettings: vi.fn(),
  setMemorySettings: vi.fn(),
  sessionSearch: vi.fn(),
  sessionRead: vi.fn(),
}))

const mockOverview = vi.mocked(skillsOverview)
const mockSetMaster = vi.mocked(skillsSetMaster)
const mockDetail = vi.mocked(skillDetail)
const mockPreview = vi.mocked(skillPreview)
const mockSetEnabled = vi.mocked(skillSetEnabled)
const mockReload = vi.mocked(skillReload)
const mockImportPreview = vi.mocked(skillImportPreview)
const mockImport = vi.mocked(skillImport)
const mockExport = vi.mocked(skillExport)
const mockCreate = vi.mocked(skillCreate)
const mockUpdate = vi.mocked(skillUpdate)
const mockDelete = vi.mocked(skillDelete)
const mockRootsUpdate = vi.mocked(skillRootsUpdate)
const mockTrust = vi.mocked(skillTrustCurrent)
const mockReveal = vi.mocked(skillReveal)
const mockPickImport = vi.mocked(pickSkillImportSource)
const mockPickExport = vi.mocked(pickSkillExportDestination)
const mockPickRoot = vi.mocked(pickSkillRoot)
const mockAgentProfile = vi.mocked(agentProfile)
const mockMemoryEntries = vi.mocked(memoryEntries)
const mockMemorySearch = vi.mocked(memorySearch)
const mockMemoryOverview = vi.mocked(memoryOverview)
const mockMemoryProposals = vi.mocked(memoryProposals)
const mockMemoryImportBatches = vi.mocked(memoryImportBatches)
const mockMemorySettings = vi.mocked(memorySettings)
const mockSetMemorySettings = vi.mocked(setMemorySettings)
const mockSessionSearch = vi.mocked(sessionSearch)
const mockSessionRead = vi.mocked(sessionRead)

const DIGEST_ALPHA = 'a'.repeat(64)
const DIGEST_BETA = 'b'.repeat(64)
const DIGEST_GAMMA = 'c'.repeat(64)
const PROJECT_ROOT = '/projects/demo'

function emptyRisks() {
  return {
    scripts: [],
    externalUrls: [],
    commands: [],
    toolReferences: [],
    unknownExtensions: [],
    invocationRestrictions: [],
    allowedTools: [],
    secretFindingCount: 0,
    binaryAssets: 0,
  }
}

function baseCandidate(overrides: Partial<SkillCandidate> = {}): SkillCandidate {
  return {
    key: 'user-alpha',
    name: 'Alpha',
    description: 'Alpha description',
    scope: 'user_native',
    source: 'User skills',
    rootId: 'user-native',
    relativePath: 'alpha',
    baseDirectory: '/data/skills/alpha',
    status: 'disabled',
    winner: false,
    enabled: false,
    trusted: false,
    pinned: false,
    hardFailure: false,
    secretFindings: false,
    needsReview: false,
    specValid: true,
    loadable: true,
    readOnly: false,
    editable: true,
    deletable: true,
    modelExposed: false,
    userSelectable: false,
    deliveryLimitExceeded: false,
    shadowed: false,
    shadowedByKey: null,
    manifestDigest: DIGEST_ALPHA,
    bodyDigest: DIGEST_BETA,
    license: 'MIT',
    compatibility: null,
    invocation: {
      modelInvocable: true,
      userInvocable: true,
      restrictions: [],
    },
    risks: emptyRisks(),
    findings: [],
    resources: [
      {
        path: 'SKILL.md',
        name: 'SKILL.md',
        kind: 'text',
        size: 120,
        children: [],
      },
      {
        path: 'scripts',
        name: 'scripts',
        kind: 'directory',
        size: null,
        children: [
          {
            path: 'scripts/run.sh',
            name: 'run.sh',
            kind: 'text',
            size: 40,
            children: [],
          },
        ],
      },
    ],
    resourceCount: 2,
    binaryResourceCount: 0,
    ...overrides,
  }
}

function baseRoot(overrides: Partial<SkillRootRecord> = {}): SkillRootRecord {
  return {
    id: 'project-agents',
    scope: 'project',
    projectRoot: PROJECT_ROOT,
    kind: 'project_cross_client',
    label: 'Project .agents skills',
    path: '.agents/skills',
    readOnly: true,
    optional: false,
    available: true,
    skillCount: 1,
    trustedSkillCount: 0,
    error: null,
    ...overrides,
  }
}

function userRoot(overrides: Partial<SkillRootRecord> = {}): SkillRootRecord {
  return {
    id: 'user-native',
    scope: 'user',
    projectRoot: null,
    kind: 'user_native',
    label: 'User skills',
    path: '/data/skills',
    readOnly: false,
    optional: false,
    available: true,
    skillCount: 1,
    trustedSkillCount: 0,
    error: null,
    ...overrides,
  }
}

function suggestion(
  overrides: Partial<SkillRootSuggestion> = {},
): SkillRootSuggestion {
  return {
    id: 'suggestion-project',
    scope: 'project',
    kind: 'claude',
    label: '.claude/skills',
    path: '.claude/skills',
    available: true,
    added: false,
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
    global: {
      entries: 0,
      entriesLimit: 2000,
      textBytes: 0,
      textBytesLimit: 8 * 1024 * 1024,
      pinned: 0,
      pinnedChars: 0,
      pinnedCharsLimit: 4000,
      pending: 0,
    },
    project: {
      entries: 0,
      entriesLimit: 1000,
      textBytes: 0,
      textBytesLimit: 4 * 1024 * 1024,
      pinned: 0,
      pinnedChars: 0,
      pinnedCharsLimit: 3000,
      pending: 0,
    },
    ...overrides,
  }
}

function baseMemorySettings() {
  return {
    crossProjectRecallEnabled: false,
    crossProjectRecallDefault: false,
    crossProjectRecallSettingKey: 'memory.recall.cross_project.v1',
    crossProjectRecallRequiresExplicitAllProjects: true,
    crossProjectRecallWarning:
      'Agent cross-project session recall is off by default. When enabled, excerpts from other projects may be sent to the selected remote model and through enabled web/search tools. User History is not gated by this setting.',
    historySearchGated: false,
  }
}

function memoryEntryView(
  overrides: Partial<MemoryEntryView> = {},
): MemoryEntryView {
  return {
    id: 'memory-1',
    scope: 'global',
    projectRoot: null,
    category: 'preference',
    title: 'Memory entry',
    content: 'Memory content',
    tags: [],
    pinned: false,
    origin: 'user',
    sourceSessionId: 'session-1',
    sourceLabel: 'Earlier session',
    contentHash: 'd'.repeat(64),
    importBatchId: null,
    createdAtMs: 1_700_000_000_000,
    updatedAtMs: 1_700_000_000_000,
    lastUsedAtMs: null,
    sourceSessionAvailable: true,
    redacted: false,
    ...overrides,
  }
}

function sessionSearchResponse(
  overrides: Partial<SessionSearchResponse> = {},
): SessionSearchResponse {
  return {
    hits: [
      {
        messageId: 'message-1',
        sessionId: 'session-1',
        sessionTitle: 'History session',
        projectId: 'prj_demo',
        projectLabel: 'demo',
        projectRoot: PROJECT_ROOT,
        projectAvailable: true,
        role: 'user',
        snippet: 'A redacted history snippet.',
        redactionCount: 1,
        createdAtMs: 1_700_000_000_000,
      },
    ],
    redactionCount: 1,
    ...overrides,
  }
}

function baseOverview(overrides: Partial<SkillsOverview> = {}): SkillsOverview {
  return {
    master: true,
    projectRoot: PROJECT_ROOT,
    roots: [baseRoot(), userRoot()],
    rootSuggestions: [],
    candidates: [],
    modelCatalog: [],
    userChoices: [],
    warnings: [],
    operationLog: [],
    limits: {
      maxCatalogSkills: 64,
      maxCatalogCharacters: 12000,
      maxBodyCharacters: 12000,
      maxEnvelopeCharacters: 20000,
      maxResourceEntries: 200,
    },
    ...overrides,
  }
}

function basePreview(overrides: Partial<SkillPreview> = {}): SkillPreview {
  return {
    key: 'user-alpha',
    name: 'Alpha',
    scope: 'user_native',
    source: 'User skills',
    baseDirectory: '/data/skills/alpha',
    manifestDigest: 'preview-digest',
    bodyDigest: 'body-digest',
    manifest: {
      digest: 'preview-digest',
      files: [
        {
          path: 'SKILL.md',
          size: 128,
          sha256: 'file-digest-alpha',
          kind: 'text',
        },
      ],
      totalBytes: 128,
    },
    findings: [],
    risks: emptyRisks(),
    specValid: true,
    loadable: true,
    enableable: true,
    deliveryLimitExceeded: false,
    bodyCharacters: 42,
    envelopeCharacters: 100,
    ...overrides,
  }
}

function baseDetail(overrides: Partial<SkillDetail> = {}): SkillDetail {
  return {
    candidate: baseCandidate(),
    skillMd:
      '---\nname: alpha\ndescription: Alpha description\n---\n\nDo the alpha thing.',
    manifest: {
      digest: 'detail-digest',
      files: [
        {
          path: 'SKILL.md',
          size: 200,
          sha256: 'file-digest-alpha',
          kind: 'text',
        },
      ],
      totalBytes: 200,
    },
    resources: [
      {
        path: 'SKILL.md',
        name: 'SKILL.md',
        kind: 'text',
        size: 200,
        children: [],
      },
    ],
    findings: [],
    bodyCharacters: 90,
    envelopeCharacters: 150,
    ...overrides,
  }
}

function baseImportPreview(
  overrides: Partial<SkillImportPreview> = {},
): SkillImportPreview {
  return {
    reviewToken: 'review-token',
    expiresAtMs: Date.now() + 15 * 60 * 1000,
    sourceLabel: '/tmp/imported-skills',
    sourceDigest: 'source-digest',
    manifestDigest: 'stage-digest',
    destination: 'user',
    candidates: [
      {
        name: 'Imported',
        relativePath: 'imported',
        manifestDigest: 'import-digest',
        specValid: true,
        loadable: true,
        findings: [],
        resourceCount: 1,
      },
    ],
    findings: [],
    resources: [
      {
        path: 'SKILL.md',
        name: 'SKILL.md',
        kind: 'text',
        size: 42,
        children: [],
      },
    ],
    resourceCount: 1,
    binaryCount: 0,
    conflicts: [],
    occupiedDestination: false,
    canImport: true,
    blockingReasons: [],
    warnings: [],
    nestedLayouts: [],
    ...overrides,
  }
}

function baseExportResult(
  overrides: Partial<SkillExportResult> = {},
): SkillExportResult {
  return {
    status: 'review',
    key: 'user-alpha',
    destinationLabel: '/tmp/export',
    findings: [],
    binaryAssets: [],
    binaryCount: 0,
    requiresAcknowledgement: false,
    reviewToken: 'export-review-token',
    expiresAtMs: Date.now() + 15 * 60 * 1000,
    exportedFiles: 0,
    exportedBytes: 0,
    message: 'Export requires acknowledgement.',
    ...overrides,
  }
}

function selection(
  purpose: 'skill_import' | 'skill_export' | 'skill_root',
  token: string,
  label: string,
) {
  return {
    token,
    label,
    purpose,
    expiresAtMs: Date.now() + 15 * 60 * 1000,
  }
}

function renderDialog(overrides: Partial<SkillsMemoryDialogProps> = {}) {
  const props: SkillsMemoryDialogProps = {
    open: true,
    onOpenChange: vi.fn(),
    projectRoot: PROJECT_ROOT,
    ...overrides,
  }
  return { ...props, ...render(<SkillsMemoryDialog {...props} />) }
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

async function showManager(
  overview = baseOverview(),
  props: Partial<SkillsMemoryDialogProps> = {},
) {
  mockOverview.mockResolvedValue(overview)
  const rendered = renderDialog(props)
  await screen.findByRole('dialog', { name: 'Skills & memory' })
  await screen.findByRole('checkbox', { name: 'Agent skills' })
  return rendered
}

function candidateCard(name: string) {
  return screen.getByRole('article', { name: new RegExp(name) })
}

beforeEach(() => {
  vi.clearAllMocks()
  mockOverview.mockResolvedValue(baseOverview())
  mockReload.mockResolvedValue(baseOverview())
  mockSetMaster.mockImplementation(async (enabled) =>
    baseOverview({ master: enabled }),
  )
  mockRootsUpdate.mockResolvedValue(baseOverview())
  mockTrust.mockResolvedValue(baseOverview())
  mockSetEnabled.mockResolvedValue(baseOverview())
  mockDelete.mockResolvedValue(baseOverview())
  mockCreate.mockResolvedValue(baseOverview())
  mockUpdate.mockResolvedValue(baseOverview())
  mockImport.mockResolvedValue(baseOverview())
  mockAgentProfile.mockResolvedValue(null)
  mockMemoryOverview.mockResolvedValue(baseMemoryOverview())
  mockMemoryEntries.mockResolvedValue([])
  mockMemorySearch.mockResolvedValue([])
  mockMemoryProposals.mockResolvedValue([])
  mockMemoryImportBatches.mockResolvedValue([])
  mockMemorySettings.mockResolvedValue(baseMemorySettings())
  mockSessionSearch.mockResolvedValue(sessionSearchResponse())
  mockSessionRead.mockResolvedValue({
    sessionId: 'session-1',
    sessionTitle: 'History session',
    projectId: 'prj_demo',
    projectLabel: 'demo',
    projectRoot: PROJECT_ROOT,
    projectAvailable: true,
    sessionCreatedAtMs: 1_700_000_000_000,
    sessionUpdatedAtMs: 1_700_000_000_000,
    offset: 0,
    limit: 20,
    total: 1,
    hasMore: false,
    redactionCount: 1,
    messages: [
      {
        messageId: 'message-1',
        role: 'user',
        content: 'History message content.',
        truncated: false,
        redactionCount: 1,
        createdAtMs: 1_700_000_000_000,
      },
    ],
  })
  mockSetMemorySettings.mockImplementation(async (update) => ({
    ...baseMemorySettings(),
    crossProjectRecallEnabled: update.crossProjectRecallEnabled,
  }))
})

describe('SkillsMemoryDialog Skills manager', () => {
  it('shows the accessible tablist and mounts the Memory manager and Session history bodies on demand', async () => {
    const user = userEvent.setup()
    await showManager()
    expect(screen.getByRole('tab', { name: 'Skills' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
    expect(screen.getByRole('tab', { name: 'Memory' })).toHaveAttribute(
      'aria-selected',
      'false',
    )
    expect(screen.getByRole('tab', { name: 'History' })).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Memory manager' })).toBeNull()
    expect(screen.queryByRole('heading', { name: 'Session history' })).toBeNull()
    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    expect(screen.getByRole('tabpanel', { name: 'Memory' })).toBeInTheDocument()
    await screen.findByRole('heading', { name: 'Memory manager' })
    expect(screen.getByRole('region', { name: 'Memory manager' })).toBeInTheDocument()
    expect(screen.queryByRole('tabpanel', { name: 'History' })).toBeNull()
    expect(screen.getByRole('tab', { name: 'Memory' })).toHaveAttribute(
      'aria-selected',
      'true',
    )

    await user.click(screen.getByRole('tab', { name: 'History' }))
    expect(screen.getByRole('tabpanel', { name: 'History' })).toBeInTheDocument()
    await screen.findByRole('heading', { name: 'Session history' })
    expect(
      screen.getByRole('region', { name: 'History search' }),
    ).toBeInTheDocument()
    expect(screen.getByRole('tab', { name: 'History' })).toHaveAttribute(
      'aria-selected',
      'true',
    )
  })

  it('uses the built-in MemoryManager as the Memory tab body and forwards its dirty state', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    await showManager(baseOverview(), { onDirtyChange })
    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    const profile = await screen.findByRole('textbox', {
      name: 'Global profile',
    })
    await waitFor(() => expect(profile).not.toBeDisabled())
    await user.type(profile, 'Prefers short answers')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.clear(profile)
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('keeps a custom memoryTab prop as the Task 11 seam instead of mounting the default manager', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview(), {
      memoryTab: <div>Custom App-owned memory panel</div>,
    })
    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    expect(screen.getByText('Custom App-owned memory panel')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Memory manager' })).toBeNull()
    expect(mockMemoryOverview).not.toHaveBeenCalled()
  })

  it('mounts the built-in History body and forwards onOpenSession with session id and project root', async () => {
    const user = userEvent.setup()
    const onOpenSession = vi.fn()
    mockSessionSearch.mockResolvedValue(sessionSearchResponse())
    await showManager(baseOverview(), { onOpenSession })
    await user.click(screen.getByRole('tab', { name: 'History' }))
    await screen.findByRole('heading', { name: 'Session history' })
    await user.type(
      screen.getByLabelText('Search retained sessions'),
      'needle',
    )
    await user.click(screen.getByRole('button', { name: 'Search history' }))
    const article = await screen.findByRole('article', {
      name: 'History session in demo',
    })
    await user.click(
      within(article).getByRole('button', { name: 'Open session' }),
    )
    expect(onOpenSession).toHaveBeenCalledWith('session-1', PROJECT_ROOT)
  })

  it('forwards onOpenSourceSession to the built-in Memory manager', async () => {
    const user = userEvent.setup()
    const onOpenSourceSession = vi.fn()
    mockMemoryEntries.mockResolvedValue([memoryEntryView()])
    await showManager(baseOverview(), { onOpenSourceSession })
    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    const article = await screen.findByRole('article', {
      name: 'Memory entry (Global)',
    })
    await user.click(
      within(article).getByRole('button', { name: 'Open source session' }),
    )
    expect(onOpenSourceSession).toHaveBeenCalledWith('session-1')
  })

  it('keeps a custom historyTab prop as the Task 11 seam instead of mounting the default History', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview(), {
      historyTab: <div>Custom App-owned history panel</div>,
    })
    await user.click(screen.getByRole('tab', { name: 'History' }))
    expect(screen.getByText('Custom App-owned history panel')).toBeInTheDocument()
    expect(screen.queryByRole('heading', { name: 'Session history' })).toBeNull()
    expect(mockMemorySettings).not.toHaveBeenCalled()
  })

  it('reports History settings dirtiness through the dialog dirty callback', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    await showManager(baseOverview(), { onDirtyChange })
    await user.click(screen.getByRole('tab', { name: 'History' }))
    const checkbox = await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    await user.click(checkbox)
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(screen.getByRole('button', { name: 'Revert setting' }))
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('combines Skills and Memory dirty state with OR', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    await showManager(baseOverview(), { onDirtyChange })
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const skillEditor = screen.getByLabelText('SKILL.md content')
    await user.type(skillEditor, '\n# unsaved')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))

    await user.click(screen.getByRole('tab', { name: 'Memory' }))
    const profile = await screen.findByRole('textbox', {
      name: 'Global profile',
    })
    await waitFor(() => expect(profile).not.toBeDisabled())
    await user.type(profile, 'draft')
    await user.click(
      screen.getByRole('button', { name: 'Revert profile changes' }),
    )
    expect(profile).toHaveValue('')
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))

    await user.click(screen.getByRole('tab', { name: 'Skills' }))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    const discard = screen.getByRole('group', {
      name: 'Discard unsaved SKILL.md changes',
    })
    await user.click(
      within(discard).getByRole('button', { name: 'Discard changes' }),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('renders every candidate field, scope, licence, risk and lazily expanded resource tree', async () => {
    const user = userEvent.setup()
    const scriptText = '<script>window.__skillsPwned = true</script>'
    const candidate = baseCandidate({
      description: `Runs a script ${scriptText} 😀`,
      readOnly: true,
      risks: {
        scripts: ['scripts/run.sh'],
        externalUrls: ['https://example.com/help'],
        commands: ['git status'],
        toolReferences: ['run_command'],
        unknownExtensions: ['version'],
        invocationRestrictions: ['disable-model-invocation'],
        allowedTools: ['run_command'],
        secretFindingCount: 0,
        binaryAssets: 1,
      },
      findings: [
        {
          kind: 'spec',
          severity: 'warning',
          code: 'extension-version',
          message: 'Unknown top-level field version',
          path: 'SKILL.md',
          line: 2,
          column: 1,
        },
      ],
    })
    const overview = baseOverview({
      candidates: [candidate],
      modelCatalog: [
        {
          key: 'user-alpha',
          name: 'Alpha catalog',
          description: 'Alpha description',
          scope: 'user_native',
          descriptionTruncated: false,
        },
      ],
      userChoices: [
        { key: 'user-alpha', name: 'Alpha picker', scope: 'user_native' },
      ],
      operationLog: [
        {
          atMs: 1_700_000_000_000,
          action: 'skill_reload',
          outcome: 'ok',
          summary: 'Reloaded 1 skill',
          key: 'user-alpha',
        },
      ],
    })
    await showManager(overview)
    const card = candidateCard('Alpha')
    expect(within(card).getByText('user-alpha')).toBeInTheDocument()
    expect(within(card).getByText('User native')).toBeInTheDocument()
    expect(within(card).getByText('Manifest digest')).toBeInTheDocument()
    expect(within(card).getByText(DIGEST_ALPHA)).toBeInTheDocument()
    expect(within(card).getByText('Body digest')).toBeInTheDocument()
    expect(within(card).getByText(DIGEST_BETA)).toBeInTheDocument()
    expect(within(card).getByText('/data/skills/alpha')).toBeInTheDocument()
    expect(within(card).getByText('MIT')).toBeInTheDocument()
    expect(
      within(card).getByText('Informational — not permissions'),
    ).toBeInTheDocument()
    expect(within(card).getByText('scripts/run.sh')).toBeInTheDocument()
    expect(
      within(card).getByText('https://example.com/help'),
    ).toBeInTheDocument()
    expect(within(card).getByText('git status')).toBeInTheDocument()
    expect(within(card).getAllByText('run_command')).toHaveLength(2)
    expect(within(card).getByText('version')).toBeInTheDocument()
    expect(
      within(card).getByText('disable-model-invocation'),
    ).toBeInTheDocument()
    expect(within(card).getByText(/Unknown top-level field version/)).toBeInTheDocument()
    const expectedCharacters = Array.from(candidate.description).length
    expect(
      within(card).getByText(
        new RegExp(`\\(${expectedCharacters} Unicode characters\\)`),
      ),
    ).toBeInTheDocument()
    expect(screen.getByRole('dialog').querySelector('script')).toBeNull()
    expect(card.textContent).toContain(scriptText)

    // Directory branches are lazy: the file beneath scripts/ is absent until expanded.
    expect(within(card).queryByText('run.sh')).toBeNull()
    await user.click(within(card).getByRole('button', { name: /scripts/ }))
    expect(within(card).getByText('run.sh')).toBeInTheDocument()

    // Operation log content is lazy and value-free.
    expect(screen.queryByText('Reloaded 1 skill')).toBeNull()
    await user.click(screen.getByRole('button', { name: /Operation log/ }))
    expect(screen.getByText('Reloaded 1 skill')).toBeInTheDocument()

    // The exposure section shows engine-provided catalog and picker surfaces.
    expect(screen.getByText(/Model skill tool: available/)).toBeInTheDocument()
    expect(screen.getByText(/Model catalog: 1 skill/)).toBeInTheDocument()
    expect(screen.getByText(/User picker: 1 choice/)).toBeInTheDocument()
    expect(screen.getByText('Alpha catalog')).toBeInTheDocument()
    expect(screen.getByText('Alpha picker')).toBeInTheDocument()
  })

  it('folds engine safety notes into one collapsed disclosure', async () => {
    await showManager(
      baseOverview({
        warnings: ['First engine note.', 'Second engine note.'],
      }),
    )
    const summary = screen.getByText(/More safety notes \(2\)/)
    const details = summary.closest('details') as HTMLElement
    expect(details).not.toBeNull()
    expect(details).not.toHaveAttribute('open')
    expect(within(details).getByText('First engine note.')).toBeInTheDocument()
    expect(within(details).getByText('Second engine note.')).toBeInTheDocument()
  })

  it('shows the egress, read-barrier, project-binding and script warnings', async () => {
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    expect(
      screen.getByText(/enabled skills, profile and pinned memory/i),
    ).toBeInTheDocument()
    expect(screen.getByText(/Read barrier:/)).toBeInTheDocument()
    expect(screen.getByText(/Project binding:/)).toBeInTheDocument()
    expect(
      screen.getByText(/never executed by discovery, import, activation/i),
    ).toBeInTheDocument()
    expect(
      within(candidateCard('Alpha')).getByText(
        'Informational — not permissions',
      ),
    ).toBeInTheDocument()
  })

  it('keeps hard-failure and secret-finding candidates read-only and not enableable', async () => {
    const broken = baseCandidate({
      key: 'project-bad',
      name: 'Broken',
      scope: 'project_native',
      source: 'Project .engine skills',
      status: 'hard_failure',
      hardFailure: true,
      secretFindings: true,
      loadable: false,
      specValid: false,
      manifestDigest: null,
      editable: false,
      deletable: false,
      readOnly: true,
      risks: {
        ...emptyRisks(),
        secretFindingCount: 2,
      },
      findings: [
        {
          kind: 'secret',
          severity: 'error',
          code: 'secret-assignment',
          message: 'Possible secret assignment',
          path: 'SKILL.md',
          line: 9,
          column: 2,
        },
      ],
    })
    await showManager(baseOverview({ candidates: [broken] }))
    const card = candidateCard('Broken')
    expect(within(card).getByText(/Hard failure/)).toBeInTheDocument()
    expect(
      within(card).getAllByText(/Secret findings/).length,
    ).toBeGreaterThan(0)
    expect(within(card).getByText('Read-only')).toBeInTheDocument()
    expect(
      within(card).queryByRole('button', { name: 'Review skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Enable skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Delete skill…' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Export folder…' }),
    ).toBeNull()
    expect(within(card).queryByRole('checkbox')).toBeNull()
    expect(
      within(card).getByRole('button', { name: 'View SKILL.md' }),
    ).toBeInTheDocument()
  })

  it('keeps project .agents and .engine skills read-only in the manager even if flags are set', async () => {
    const projectAgents = baseCandidate({
      key: 'project-agents-skill',
      name: 'Project Agents',
      scope: 'project_cross_client',
      source: 'Project .agents skills',
      editable: true,
      deletable: true,
      readOnly: true,
    })
    const projectEngine = baseCandidate({
      key: 'project-engine-skill',
      name: 'Project Engine',
      scope: 'project_native',
      source: 'Project .engine skills',
      editable: true,
      deletable: true,
      readOnly: true,
    })
    await showManager(
      baseOverview({ candidates: [projectAgents, projectEngine] }),
    )
    expect(
      screen.getByText(/Project \.agents and \.engine skills, optional roots/),
    ).toBeInTheDocument()
    expect(
      screen.getByText(/Import destination for this project/),
    ).toBeInTheDocument()
    for (const name of ['Project Agents', 'Project Engine']) {
      const card = candidateCard(name)
      expect(
        within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
      ).toBeNull()
      expect(
        within(card).queryByRole('button', { name: 'Delete skill…' }),
      ).toBeNull()
      expect(
        within(card).getByRole('button', { name: 'Review skill' }),
      ).toBeInTheDocument()
      expect(
        within(card).getByRole('button', { name: 'Export folder…' }),
      ).toBeInTheDocument()
    }
  })

  it('lets a user-managed hard-failed skill be exported and deleted while staying unenableable', async () => {
    const user = userEvent.setup()
    const broken = baseCandidate({
      key: 'user-broken',
      name: 'Broken User',
      scope: 'user_native',
      source: 'User skills',
      status: 'hard_failure',
      hardFailure: true,
      secretFindings: true,
      loadable: false,
      specValid: false,
      manifestDigest: null,
      editable: false,
      deletable: true,
      readOnly: false,
    })
    await showManager(baseOverview({ candidates: [broken] }))
    const card = candidateCard('Broken User')
    expect(
      within(card).queryByRole('button', { name: 'Review skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Enable skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
    ).toBeNull()
    const exportButton = within(card).getByRole('button', {
      name: 'Export folder…',
    })
    const deleteButton = within(card).getByRole('button', {
      name: 'Delete skill…',
    })

    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport.mockRejectedValueOnce(
      'Scanner failed; export blocked. No files were copied.',
    )
    await user.click(exportButton)
    expect(
      await screen.findByText(/Scanner failed; export blocked/i),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Broken User' }),
    ).toBeNull()

    mockExport
      .mockResolvedValueOnce(
        baseExportResult({
          key: 'user-broken',
          destinationLabel: '/tmp/export',
          findings: [
            {
              kind: 'secret',
              severity: 'error',
              code: 'secret-assignment',
              message: 'Possible secret assignment',
              path: 'SKILL.md',
              line: 2,
              column: 1,
            },
          ],
          binaryAssets: ['assets/big.bin'],
          binaryCount: 1,
          requiresAcknowledgement: true,
        }),
      )
      .mockResolvedValueOnce(
        baseExportResult({
          status: 'exported',
          key: 'user-broken',
          destinationLabel: '/tmp/export',
          reviewToken: null,
          expiresAtMs: null,
          exportedFiles: 2,
          exportedBytes: 10,
          message: 'Exported.',
        }),
      )
    await user.click(exportButton)
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Broken User',
    })
    expect(
      within(exportRegion).getByText(/Possible secret assignment/),
    ).toBeInTheDocument()
    expect(within(exportRegion).getByText('assets/big.bin')).toBeInTheDocument()
    await user.click(
      within(exportRegion).getByRole('checkbox', {
        name: /I understand this export may contain secrets/i,
      }),
    )
    await user.click(
      within(exportRegion).getByRole('button', { name: 'Copy files now' }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Exported 2 files/),
    )

    mockDelete.mockResolvedValueOnce(baseOverview({ candidates: [] }))
    await user.click(deleteButton)
    expect(
      screen.getByText(/Transcripts already containing/i),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Confirm delete skill' }),
    )
    expect(mockDelete).toHaveBeenCalledWith({
      key: 'user-broken',
      expectedManifestDigest: null,
    })
    await waitFor(() =>
      expect(screen.queryByRole('article', { name: /Broken User/ })).toBeNull(),
    )
  })

  it('shows a load error and retries the overview', async () => {
    const user = userEvent.setup()
    mockOverview.mockRejectedValueOnce(new Error('Overview unavailable.'))
    mockOverview.mockResolvedValueOnce(
      baseOverview({ candidates: [baseCandidate()] }),
    )
    renderDialog()
    expect(await screen.findByText(/Overview unavailable/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Retry' }))
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    expect(screen.getByText('Alpha')).toBeInTheDocument()
    expect(mockOverview).toHaveBeenCalledTimes(2)
  })

  it('shows the empty state with a next action', async () => {
    await showManager(baseOverview({ candidates: [] }))
    expect(screen.getByText(/No skills found/)).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Import folder…' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'New SKILL.md' }),
    ).toBeInTheDocument()
  })

  it('guards discarding an unsaved SKILL.md draft', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    await showManager(baseOverview({ candidates: [] }), { onDirtyChange })
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const editor = screen.getByLabelText('SKILL.md content')
    fireEvent.change(editor, { target: { value: 'unsaved change' } })
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(
      screen.getByText('Discard unsaved SKILL.md changes?'),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Keep editing' }))
    expect(screen.getByLabelText('SKILL.md content')).toHaveValue(
      'unsaved change',
    )
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    await user.click(screen.getByRole('button', { name: 'Discard changes' }))
    expect(screen.queryByLabelText('SKILL.md content')).toBeNull()
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('clears the editor and detail and refetches on a project switch', async () => {
    const user = userEvent.setup()
    const overviewA = baseOverview({
      projectRoot: PROJECT_ROOT,
      candidates: [baseCandidate()],
    })
    const overviewB = baseOverview({
      projectRoot: '/projects/other',
      candidates: [
        baseCandidate({
          key: 'user-beta',
          name: 'Beta',
          manifestDigest: DIGEST_BETA,
        }),
      ],
    })
    mockOverview.mockReset()
    mockOverview.mockResolvedValueOnce(overviewA).mockResolvedValueOnce(overviewB)
    const { rerender } = render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    expect(screen.getByText('Alpha')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    mockDetail.mockResolvedValue(
      baseDetail({ skillMd: 'detail from the first project' }),
    )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'View SKILL.md',
      }),
    )
    expect(
      await screen.findByRole('region', { name: 'SKILL.md for Alpha' }),
    ).toBeInTheDocument()
    expect(screen.getByLabelText('SKILL.md content')).toBeInTheDocument()

    rerender(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/projects/other"
      />,
    )
    await screen.findByText('Beta')
    expect(screen.queryByLabelText('SKILL.md content')).toBeNull()
    expect(
      screen.queryByRole('region', { name: 'SKILL.md for Alpha' }),
    ).toBeNull()
    expect(screen.queryByText('Alpha')).toBeNull()
    expect(mockOverview).toHaveBeenCalledTimes(2)
  })

  it('clears preview, delete, import, export and trust transient state on a project switch', async () => {
    const user = userEvent.setup()
    const overviewA = baseOverview({
      projectRoot: PROJECT_ROOT,
      candidates: [baseCandidate()],
    })
    const overviewB = baseOverview({
      projectRoot: '/projects/other',
      candidates: [
        baseCandidate({
          key: 'user-beta',
          name: 'Beta',
          manifestDigest: DIGEST_BETA,
        }),
      ],
    })
    mockOverview.mockReset()
    mockOverview.mockResolvedValueOnce(overviewA).mockResolvedValueOnce(overviewB)
    mockPreview.mockResolvedValue(basePreview())
    mockPickImport.mockResolvedValue(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValue(
      baseImportPreview({ destination: 'project' }),
    )
    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport.mockResolvedValueOnce(
      baseExportResult({ requiresAcknowledgement: false }),
    )
    const { rerender } = render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })

    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Review skill',
      }),
    )
    expect(
      await screen.findByRole('region', { name: 'Preview of Alpha' }),
    ).toBeInTheDocument()
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Delete skill…',
      }),
    )
    expect(
      screen.getByRole('group', { name: 'Confirm skill deletion' }),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('radio', { name: 'This project (.agents/skills)' }),
    )
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    expect(
      await screen.findByRole('region', { name: 'Import preview' }),
    ).toBeInTheDocument()
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    expect(
      await screen.findByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (1)' }),
    )
    expect(
      await screen.findByRole('region', { name: 'Trust current skills' }),
    ).toBeInTheDocument()

    rerender(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/projects/other"
      />,
    )
    await screen.findByText('Beta')
    expect(
      screen.queryByRole('region', { name: 'Preview of Alpha' }),
    ).toBeNull()
    expect(
      screen.queryByRole('group', { name: 'Confirm skill deletion' }),
    ).toBeNull()
    expect(
      screen.queryByRole('region', { name: 'Import preview' }),
    ).toBeNull()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeNull()
    expect(
      screen.queryByRole('region', { name: 'Trust current skills' }),
    ).toBeNull()
    expect(
      screen.getByRole('radio', { name: 'User skills (app data)' }),
    ).toBeChecked()
    expect(mockOverview).toHaveBeenCalledTimes(2)
  })

  it('separates preview from enable and returns the previewed manifest digest', async () => {
    const user = userEvent.setup()
    const disabled = baseCandidate()
    const updated = baseCandidate({
      enabled: true,
      trusted: true,
      pinned: true,
      winner: true,
      status: 'active',
      modelExposed: true,
      userSelectable: true,
    })
    await showManager(baseOverview({ candidates: [disabled] }))
    mockPreview.mockResolvedValue(
      basePreview({
        findings: [
          {
            kind: 'spec',
            severity: 'warning',
            code: 'spec-extension',
            message: 'Unknown extension field',
            path: 'SKILL.md',
            line: 3,
            column: 1,
          },
        ],
      }),
    )
    mockSetEnabled.mockResolvedValue(
      baseOverview({ candidates: [updated] }),
    )
    const userEvents = user
    await userEvents.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Review skill',
      }),
    )
    expect(mockPreview).toHaveBeenCalledWith('user-alpha')
    const preview = await screen.findByRole('region', {
      name: 'Preview of Alpha',
    })
    expect(within(preview).getByText('preview-digest')).toBeInTheDocument()
    expect(
      within(preview).getByText(/Unknown extension field/),
    ).toBeInTheDocument()
    expect(mockSetEnabled).not.toHaveBeenCalled()
    await userEvents.click(
      within(preview).getByRole('button', { name: 'Enable skill' }),
    )
    expect(mockSetEnabled).toHaveBeenCalledWith({
      key: 'user-alpha',
      enabled: true,
      expectedManifestDigest: 'preview-digest',
    })
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Enabled Alpha/),
    )
  })

  it('imports as disabled, explains the delete path, and enables only in a later review', async () => {
    const user = userEvent.setup()
    const importedCandidate = baseCandidate({
      key: 'user-imported',
      name: 'Imported',
      baseDirectory: '/data/skills/imported',
      manifestDigest: 'import-digest',
    })
    await showManager(baseOverview({ candidates: [] }))
    mockPickImport.mockResolvedValue(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValue(baseImportPreview())
    mockImport.mockResolvedValue(
      baseOverview({ candidates: [importedCandidate] }),
    )
    mockPreview.mockResolvedValue(
      basePreview({
        key: 'user-imported',
        name: 'Imported',
        manifestDigest: 'import-digest',
      }),
    )
    mockSetEnabled.mockResolvedValue(
      baseOverview({
        candidates: [
          {
            ...importedCandidate,
            enabled: true,
            trusted: true,
            pinned: true,
            winner: true,
            status: 'active',
          },
        ],
      }),
    )

    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    expect(mockPickImport).toHaveBeenCalledTimes(1)
    expect(mockImportPreview).toHaveBeenCalledWith({
      sourceToken: 'source-token',
      destination: 'user',
    })
    const preview = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(within(preview).getByText(/Source digest:/)).toBeInTheDocument()
    expect(within(preview).getByText('source-digest')).toBeInTheDocument()
    expect(within(preview).getByText('stage-digest')).toBeInTheDocument()
    expect(screen.getByText(/no batch undo/i)).toBeInTheDocument()
    expect(
      screen.getByText(/delete the imported user-managed skill/i),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('button', { name: /undo/i }),
    ).toBeNull()
    expect(mockImport).not.toHaveBeenCalled()
    expect(mockSetEnabled).not.toHaveBeenCalled()

    await user.click(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    )
    expect(mockImport).toHaveBeenCalledWith({
      reviewToken: 'review-token',
      expectedDigest: 'stage-digest',
      destination: 'user',
    })
    expect(mockSetEnabled).not.toHaveBeenCalled()
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Imported 1 skill as disabled/i,
      ),
    )
    expect(
      within(candidateCard('Imported')).getByText('Disabled'),
    ).toBeInTheDocument()

    await user.click(
      within(candidateCard('Imported')).getByRole('button', {
        name: 'Review skill',
      }),
    )
    const importedPreview = await screen.findByRole('region', {
      name: 'Preview of Imported',
    })
    await user.click(
      within(importedPreview).getByRole('button', { name: 'Enable skill' }),
    )
    expect(mockSetEnabled).toHaveBeenCalledWith({
      key: 'user-imported',
      enabled: true,
      expectedManifestDigest: 'import-digest',
    })
  })

  it('disables import at an occupied destination and changing destination discards the preview', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [] }))
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValueOnce(
      baseImportPreview({
        destination: 'project',
        occupiedDestination: true,
        conflicts: [
          {
            name: 'Imported',
            path: '/projects/demo/.agents/skills/imported',
            existingKey: 'project-imported',
            reason: 'destination already exists',
          },
        ],
      }),
    )

    // The destination is chosen before the preview and is sent with it.
    await user.click(
      screen.getByRole('radio', { name: 'This project (.agents/skills)' }),
    )
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    expect(mockImportPreview).toHaveBeenCalledWith({
      sourceToken: 'source-token',
      destination: 'project',
    })
    const preview = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(
      within(preview).getByText(/selected destination is occupied/i),
    ).toBeInTheDocument()
    expect(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    ).toBeDisabled()
    expect(mockImport).not.toHaveBeenCalled()

    // Changing the destination discards the destination-bound preview/token.
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token-2', '/tmp/imported-again'),
    )
    mockImportPreview.mockResolvedValueOnce(
      baseImportPreview({
        destination: 'user',
        occupiedDestination: false,
        conflicts: [],
      }),
    )
    await user.click(
      screen.getByRole('radio', { name: 'User skills (app data)' }),
    )
    expect(screen.queryByRole('region', { name: /Import preview/ })).toBeNull()
    expect(mockImportPreview).toHaveBeenCalledTimes(1)
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    expect(mockPickImport).toHaveBeenCalledTimes(2)
    expect(mockImportPreview).toHaveBeenLastCalledWith({
      sourceToken: 'source-token-2',
      destination: 'user',
    })
    const fresh = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(
      within(fresh).getByRole('button', { name: 'Import as disabled' }),
    ).toBeEnabled()
  })

  it('discards the import preview and review token after a failed import', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [] }))
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValueOnce(baseImportPreview())
    mockImport.mockRejectedValueOnce(
      'Import review token expired. Choose the folder again.',
    )

    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    const preview = await screen.findByRole('region', {
      name: /Import preview/,
    })
    await user.click(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    )
    expect(
      await screen.findByText(/Import review token expired/i),
    ).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: /Import preview/ })).toBeNull()
    expect(mockSetEnabled).not.toHaveBeenCalled()

    // The failed import discarded the token; a fresh preview is required.
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token-2', '/tmp/imported-again'),
    )
    mockImportPreview.mockResolvedValueOnce(
      baseImportPreview({
        manifestDigest: 'stage-digest-2',
        reviewToken: 'review-token-2',
      }),
    )
    mockImport.mockResolvedValueOnce(baseOverview({ candidates: [] }))
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    expect(mockPickImport).toHaveBeenCalledTimes(2)
    const fresh = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(within(fresh).getByText('stage-digest-2')).toBeInTheDocument()
    await user.click(
      within(fresh).getByRole('button', { name: 'Import as disabled' }),
    )
    expect(mockImport).toHaveBeenLastCalledWith({
      reviewToken: 'review-token-2',
      expectedDigest: 'stage-digest-2',
      destination: 'user',
    })
  })

  it('sends picker tokens for roots, confirms revocation, and keeps suggested additions disabled', async () => {
    const user = userEvent.setup()
    const optionalRoot = baseRoot({
      id: 'root-claude',
      kind: 'claude',
      label: 'Claude project skills',
      path: '.claude/skills',
      optional: true,
      skillCount: 3,
      trustedSkillCount: 2,
    })
    const candidate = baseCandidate({
      key: 'project-optional-skill',
      name: 'Optional Skill',
      scope: 'project_optional',
      source: 'Claude project skills',
      manifestDigest: DIGEST_GAMMA,
    })
    const overview = baseOverview({
      roots: [baseRoot(), userRoot(), optionalRoot],
      rootSuggestions: [suggestion()],
      candidates: [candidate],
    })
    const withoutRoot = baseOverview({
      roots: [baseRoot(), userRoot()],
      rootSuggestions: [suggestion({ added: false })],
      candidates: [candidate],
    })
    const withAddedSuggestion = baseOverview({
      roots: [
        baseRoot(),
        userRoot(),
        baseRoot({
          id: 'root-suggested',
          kind: 'claude',
          label: '.claude/skills',
          path: '.claude/skills',
          optional: true,
          skillCount: 1,
          trustedSkillCount: 0,
        }),
      ],
      rootSuggestions: [suggestion({ added: true })],
      candidates: [candidate],
    })
    await showManager(overview)
    expect(screen.getByText('This project')).toBeInTheDocument()
    expect(screen.getByText('User-global')).toBeInTheDocument()
    expect(
      screen.getAllByText(/Bound to \/projects\/demo/).length,
    ).toBeGreaterThan(0)
    const rootRegion = screen.getByRole('region', {
      name: 'Claude project skills root',
    })

    await user.click(
      within(rootRegion).getByRole('button', { name: 'Remove root…' }),
    )
    expect(
      within(rootRegion).getByRole('button', {
        name: 'Confirm remove root',
      }),
    ).toHaveFocus()
    expect(
      within(rootRegion).getByText(/2 skill\(s\) lose trust and pins/),
    ).toBeInTheDocument()
    expect(mockRootsUpdate).not.toHaveBeenCalled()
    mockRootsUpdate.mockResolvedValueOnce(withoutRoot)
    await user.click(
      within(rootRegion).getByRole('button', {
        name: 'Confirm remove root',
      }),
    )
    expect(mockRootsUpdate).toHaveBeenCalledWith({
      action: 'remove',
      rootId: 'root-claude',
    })
    await waitFor(() =>
      expect(screen.queryByText('Claude project skills')).toBeNull(),
    )

    mockRootsUpdate.mockResolvedValueOnce(withAddedSuggestion)
    await user.click(
      within(screen.getByRole('region', { name: /project roots/i })).getByRole(
        'button',
        { name: 'Add suggested root' },
      ),
    )
    expect(mockRootsUpdate).toHaveBeenCalledWith({
      action: 'add',
      scope: 'project',
      suggestionId: 'suggestion-project',
    })
    expect(mockSetEnabled).not.toHaveBeenCalled()
    await waitFor(() =>
      expect(screen.getByText('Optional Skill')).toBeInTheDocument(),
    )
    expect(within(candidateCard('Optional Skill')).getByText('Disabled')).toBeInTheDocument()

    mockPickRoot.mockResolvedValue(
      selection('skill_root', 'root-token', '/home/user/.claude/skills'),
    )
    mockRootsUpdate.mockResolvedValueOnce(overview)
    await user.click(
      within(screen.getByRole('region', { name: /project roots/i })).getByRole(
        'button',
        { name: 'Add project root…' },
      ),
    )
    expect(mockPickRoot).toHaveBeenCalledWith('project')
    expect(mockRootsUpdate).toHaveBeenLastCalledWith({
      action: 'add',
      scope: 'project',
      selectionToken: 'root-token',
    })
    await waitFor(() =>
      expect(screen.getByText('Claude project skills')).toBeInTheDocument(),
    )
    expect(
      within(candidateCard('Optional Skill')).getByText('Disabled'),
    ).toBeInTheDocument()
  })

  it('turns the master switch off and hides catalog, tool and picker exposure', async () => {
    const user = userEvent.setup()
    const enabled = baseCandidate({
      enabled: true,
      trusted: true,
      pinned: true,
      winner: true,
      status: 'active',
      modelExposed: true,
      userSelectable: true,
    })
    const overview = baseOverview({
      candidates: [enabled],
      modelCatalog: [
        {
          key: 'user-alpha',
          name: 'Catalog Alpha',
          description: 'Alpha description',
          scope: 'user_native',
          descriptionTruncated: false,
        },
      ],
      userChoices: [
        { key: 'user-alpha', name: 'Picker Alpha', scope: 'user_native' },
      ],
    })
    await showManager(overview)
    mockSetMaster.mockResolvedValue(
      baseOverview({
        master: false,
        candidates: [
          {
            ...enabled,
            modelExposed: false,
            userSelectable: false,
          },
        ],
      }),
    )
    expect(screen.getByText('Catalog Alpha')).toBeInTheDocument()
    expect(screen.getByText('Picker Alpha')).toBeInTheDocument()
    const master = screen.getByRole('checkbox', { name: 'Agent skills' })
    master.focus()
    await user.keyboard(' ')
    expect(mockSetMaster).toHaveBeenCalledWith(false)
    await waitFor(() =>
      expect(screen.getByText(/Agent skills are off/)).toBeInTheDocument(),
    )
    expect(screen.queryByText('Catalog Alpha')).toBeNull()
    expect(screen.queryByText('Picker Alpha')).toBeNull()
    expect(screen.queryByText(/Model skill tool: available/)).toBeNull()
    expect(
      screen.getByText(/model skill catalog, skill tool and user picker are unavailable/i),
    ).toBeInTheDocument()
  })

  it('keeps enable, pin and trust operations available while the master switch is off', async () => {
    const user = userEvent.setup()
    const pinned = baseCandidate({
      enabled: true,
      trusted: true,
      pinned: true,
      winner: true,
      status: 'active',
    })
    await showManager(
      baseOverview({ master: false, candidates: [pinned] }),
    )
    expect(within(candidateCard('Alpha')).getByText('Pinned digest')).toBeInTheDocument()
    expect(within(candidateCard('Alpha')).getByText('Trusted')).toBeInTheDocument()

    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (1)' }),
    )
    const trustRegion = await screen.findByRole('region', {
      name: 'Trust current skills',
    })
    mockTrust.mockResolvedValueOnce(
      baseOverview({ master: false, candidates: [pinned] }),
    )
    await user.click(
      within(trustRegion).getByRole('button', {
        name: 'Confirm trust current skills',
      }),
    )
    expect(mockTrust).toHaveBeenCalledWith([
      { key: 'user-alpha', manifestDigest: DIGEST_ALPHA },
    ])

    mockPreview.mockResolvedValue(basePreview())
    mockSetEnabled.mockResolvedValue(
      baseOverview({ master: false, candidates: [pinned] }),
    )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Review skill',
      }),
    )
    const preview = await screen.findByRole('region', {
      name: 'Preview of Alpha',
    })
    const enable = within(preview).getByRole('button', {
      name: 'Re-pin with this digest',
    })
    expect(enable).toBeEnabled()
    await user.click(enable)
    expect(mockSetEnabled).toHaveBeenCalledWith({
      key: 'user-alpha',
      enabled: true,
      expectedManifestDigest: 'preview-digest',
    })
  })

  it('does not force enable false when saving a new skill while the master switch is off', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ master: false, candidates: [] }))
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const enable = screen.getByRole('checkbox', {
      name: 'Enable and pin this saved skill',
    })
    expect(enable).toBeEnabled()
    await user.click(enable)
    mockCreate.mockResolvedValueOnce(
      baseOverview({ master: false, candidates: [baseCandidate()] }),
    )
    await user.click(screen.getByRole('button', { name: 'Save as new skill' }))
    expect(mockCreate).toHaveBeenCalledWith({
      scope: 'user',
      content: expect.stringContaining('name: my-skill'),
      enable: true,
    })
  })

  it('sends every displayed digest to bulk trust and surfaces an all-or-nothing mismatch', async () => {
    const user = userEvent.setup()
    const alpha = baseCandidate()
    const beta = baseCandidate({
      key: 'user-beta',
      name: 'Beta',
      manifestDigest: DIGEST_BETA,
    })
    await showManager(baseOverview({ candidates: [alpha, beta] }))
    mockTrust.mockRejectedValueOnce(
      new Error('Digest mismatch for user-beta; review the skill again.'),
    )
    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (2)' }),
    )
    const confirm = await screen.findByRole('region', {
      name: 'Trust current skills',
    })
    expect(confirm).toHaveTextContent(/Trust 2 displayed skill\(s\)\?/)
    expect(confirm).toHaveTextContent(
      /Non-bundled entries are pinned to the exact digests shown; bundled entries validate under package trust and are not individually pinned\./,
    )
    expect(confirm).toHaveTextContent(
      /Enablement follows each non-bundled skill's stored preference: a skill that was previously enabled and is awaiting review becomes enabled again when its new manifest is trusted, while a skill without an enabled preference stays disabled\./,
    )
    expect(confirm).toHaveTextContent(
      /nothing is pinned or trusted/,
    )
    expect(confirm).not.toHaveTextContent(/Disabled skills stay disabled/)
    expect(confirm).not.toHaveTextContent(/Trust and pin/)
    expect(within(confirm).getByText(DIGEST_ALPHA)).toBeInTheDocument()
    expect(within(confirm).getByText(DIGEST_BETA)).toBeInTheDocument()
    expect(mockTrust).not.toHaveBeenCalled()
    await user.click(
      within(confirm).getByRole('button', {
        name: 'Confirm trust current skills',
      }),
    )
    expect(mockTrust).toHaveBeenCalledWith([
      { key: 'user-alpha', manifestDigest: DIGEST_ALPHA },
      { key: 'user-beta', manifestDigest: DIGEST_BETA },
    ])
    expect(
      await screen.findByText(/Digest mismatch for user-beta/),
    ).toBeInTheDocument()
    expect(within(candidateCard('Alpha')).getByText('Disabled')).toBeInTheDocument()
    expect(within(candidateCard('Beta')).getByText('Disabled')).toBeInTheDocument()
  })

  it('runs export preflight, requires acknowledgement for findings and binaries, and copies only with the review token', async () => {
    const user = userEvent.setup()
    const readOnly = baseCandidate({
      scope: 'user_cross_client',
      readOnly: true,
      editable: false,
      deletable: false,
      source: '~/.agents/skills',
    })
    await showManager(baseOverview({ candidates: [readOnly] }))
    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport
      .mockResolvedValueOnce(
        baseExportResult({
          findings: [
            {
              kind: 'secret',
              severity: 'error',
              code: 'secret-assignment',
              message: 'Possible secret assignment',
              path: 'SKILL.md',
              line: 2,
              column: 1,
            },
          ],
          binaryAssets: ['assets/logo.png'],
          binaryCount: 1,
          requiresAcknowledgement: true,
        }),
      )
      .mockResolvedValueOnce(
        baseExportResult({
          status: 'exported',
          findings: [],
          binaryAssets: [],
          binaryCount: 0,
          requiresAcknowledgement: false,
          reviewToken: null,
          expiresAtMs: null,
          exportedFiles: 3,
          exportedBytes: 1024,
          message: 'Exported.',
        }),
      )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    expect(mockPickExport).toHaveBeenCalledTimes(1)
    expect(mockExport).toHaveBeenCalledWith({
      key: 'user-alpha',
      destinationToken: 'export-token',
      acknowledge: false,
    })
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Alpha',
    })
    expect(
      within(exportRegion).getByText(/Possible secret assignment/),
    ).toBeInTheDocument()
    expect(within(exportRegion).getByText('assets/logo.png')).toBeInTheDocument()
    expect(
      within(exportRegion).getByText(/byte-for-byte/i),
    ).toBeInTheDocument()
    expect(
      within(exportRegion).getByText(/never overwrites existing files/i),
    ).toBeInTheDocument()
    const ack = within(exportRegion).getByRole('checkbox', {
      name: /I understand this export may contain secrets/i,
    })
    const copy = within(exportRegion).getByRole('button', {
      name: 'Copy files now',
    })
    expect(copy).toBeDisabled()
    await user.click(ack)
    expect(copy).toBeEnabled()
    await user.click(copy)
    expect(mockExport).toHaveBeenLastCalledWith({
      key: 'user-alpha',
      reviewToken: 'export-review-token',
      acknowledge: true,
    })
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Exported 3 files/),
    )
  })

  it('keeps the export in review instead of reporting success when the confirm call is still review', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport
      .mockResolvedValueOnce(baseExportResult({ requiresAcknowledgement: false }))
      .mockResolvedValueOnce(
        baseExportResult({
          status: 'review',
          reviewToken: 'export-review-token-2',
          requiresAcknowledgement: true,
          findings: [
            {
              kind: 'secret',
              severity: 'error',
              code: 'secret-assignment',
              message: 'Possible secret assignment',
              path: 'SKILL.md',
              line: 2,
              column: 1,
            },
          ],
          message: 'Still awaiting acknowledgement.',
        }),
      )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Alpha',
    })
    await user.click(
      within(exportRegion).getByRole('button', { name: 'Copy files now' }),
    )
    expect(
      await screen.findByText(/Still awaiting acknowledgement/i),
    ).toBeInTheDocument()
    expect(within(candidateCard('Alpha')).queryByText(/Exported/)).toBeNull()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeNull()
  })

  it('discards the export review token on a token-expiry error', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport
      .mockResolvedValueOnce(baseExportResult({ requiresAcknowledgement: false }))
      .mockRejectedValueOnce(
        'Export review token expired. Choose the destination again.',
      )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Alpha',
    })
    await user.click(
      within(exportRegion).getByRole('button', { name: 'Copy files now' }),
    )
    expect(
      await screen.findByText(/Export review token expired/i),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeNull()
  })

  it('blocks export when the export scanner fails', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    mockPickExport.mockResolvedValue(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport.mockRejectedValueOnce(
      'Scanner failed; export blocked. No files were copied.',
    )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    expect(
      await screen.findByText(/Scanner failed; export blocked/i),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeNull()
  })

  it('creates raw SKILL.md, reports dirty state and astral counts, and preserves text on an invalid save', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    await showManager(baseOverview({ candidates: [] }), { onDirtyChange })
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const editorRegion = screen.getByRole('region', {
      name: 'New skill editor',
    })
    expect(
      within(editorRegion).queryByRole('radio', { name: /This project/ }),
    ).toBeNull()
    expect(
      within(editorRegion).getByText(/User skills \(app data\)/),
    ).toBeInTheDocument()
    const editor = screen.getByLabelText('SKILL.md content')
    const content =
      '---\nname: demo\ndescription: Demo skill\n---\n\n<script>alert(1)</script> 😀'
    fireEvent.change(editor, { target: { value: content } })
    const count = Array.from(content).length
    expect(
      screen.getByText(
        new RegExp(`Raw SKILL.md: ${count} Unicode characters`),
      ),
    ).toBeInTheDocument()
    expect(screen.getByRole('dialog').querySelector('script')).toBeNull()
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    mockCreate.mockRejectedValueOnce(
      new Error('Frontmatter is invalid; the original file was not replaced.'),
    )
    await user.click(screen.getByRole('button', { name: 'Save as new skill' }))
    expect(mockCreate).toHaveBeenCalledWith({
      scope: 'user',
      content,
      enable: false,
    })
    expect(
      await screen.findByText(/original file was not replaced/i),
    ).toBeInTheDocument()
    const errorSummary = screen.getByRole('alert')
    expect(editor).toHaveAttribute('aria-invalid', 'true')
    expect(editor).toHaveAttribute('aria-describedby', errorSummary.id)
    expect(screen.getByLabelText('SKILL.md content')).toHaveValue(content)
    expect(onDirtyChange).toHaveBeenLastCalledWith(true)

    mockCreate.mockResolvedValueOnce(
      baseOverview({ candidates: [baseCandidate()] }),
    )
    await user.click(screen.getByRole('button', { name: 'Save as new skill' }))
    await waitFor(() =>
      expect(screen.queryByLabelText('SKILL.md content')).toBeNull(),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
  })

  it('keeps focus in the editor while typing or toggling after a save failure', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [] }))
    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const editor = screen.getByLabelText('SKILL.md content')
    mockCreate.mockRejectedValueOnce(
      new Error('Frontmatter is invalid; the original file was not replaced.'),
    )
    await user.click(screen.getByRole('button', { name: 'Save as new skill' }))
    const summary = await screen.findByRole('alert')
    expect(editor).toHaveAttribute('aria-invalid', 'true')
    expect(editor).toHaveAttribute('aria-describedby', summary.id)

    editor.focus()
    await user.keyboard('x')
    expect(editor).toHaveFocus()
    expect(summary).not.toHaveFocus()
    expect(screen.getByRole('alert')).toHaveTextContent(
      /original file was not replaced/i,
    )
    expect(editor).toHaveAttribute('aria-invalid', 'true')
    expect(editor).toHaveAttribute('aria-describedby', summary.id)

    const enable = screen.getByRole('checkbox', {
      name: 'Enable and pin this saved skill',
    })
    enable.focus()
    await user.click(enable)
    expect(enable).toHaveFocus()
    expect(summary).not.toHaveFocus()
    expect(editor).toHaveAttribute('aria-invalid', 'true')
    expect(editor).toHaveAttribute('aria-describedby', summary.id)
  })

  it('edits raw SKILL.md with the displayed digest and does not drop unknown content', async () => {
    const user = userEvent.setup()
    const editable = baseCandidate({
      enabled: true,
      pinned: true,
      trusted: true,
      winner: true,
      status: 'active',
      license: 'Apache-2.0',
    })
    const detail = baseDetail({
      candidate: editable,
      skillMd:
        '---\nname: alpha\ndescription: Alpha description\nversion: 1.2.3\n---\n\nOriginal body.',
      manifest: {
        digest: 'detail-digest',
        files: [
          {
            path: 'SKILL.md',
            size: 200,
            sha256: 'file-digest-alpha',
            kind: 'text',
          },
        ],
        totalBytes: 200,
      },
    })
    await showManager(baseOverview({ candidates: [editable] }))
    mockDetail.mockResolvedValue(detail)
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Edit SKILL.md',
      }),
    )
    const editor = await screen.findByLabelText('SKILL.md content')
    const changed = `${detail.skillMd}\n\nAdditional instruction.`
    fireEvent.change(editor, { target: { value: changed } })
    expect(screen.getByRole('button', { name: 'Save SKILL.md' })).toBeEnabled()
    mockUpdate.mockResolvedValueOnce(baseOverview({ candidates: [editable] }))
    await user.click(screen.getByRole('button', { name: 'Save SKILL.md' }))
    expect(mockUpdate).toHaveBeenCalledWith({
      key: 'user-alpha',
      content: changed,
      expectedManifestDigest: 'detail-digest',
      enable: true,
    })
    await waitFor(() =>
      expect(screen.queryByLabelText('SKILL.md content')).toBeNull(),
    )
  })

  it('deletes only user-managed skills after a transcript and export warning', async () => {
    const user = userEvent.setup()
    const userCandidate = baseCandidate()
    const projectCandidate = baseCandidate({
      key: 'project-readonly',
      name: 'Project Readonly',
      scope: 'project_native',
      source: 'Project .engine skills',
      manifestDigest: DIGEST_BETA,
      editable: false,
      deletable: false,
      readOnly: true,
    })
    await showManager(
      baseOverview({ candidates: [userCandidate, projectCandidate] }),
    )
    expect(
      within(candidateCard('Project Readonly')).queryByRole('button', {
        name: 'Delete skill…',
      }),
    ).toBeNull()
    mockDelete.mockResolvedValueOnce(
      baseOverview({ candidates: [projectCandidate] }),
    )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Delete skill…',
      }),
    )
    const confirmText = screen.getByText(/Transcripts already containing/i)
    expect(confirmText).toBeInTheDocument()
    expect(
      screen.getByText(/Existing exports keep their own copies/i),
    ).toBeInTheDocument()
    expect(mockDelete).not.toHaveBeenCalled()
    await user.click(
      screen.getByRole('button', { name: 'Confirm delete skill' }),
    )
    expect(mockDelete).toHaveBeenCalledWith({
      key: 'user-alpha',
      expectedManifestDigest: DIGEST_ALPHA,
    })
    await waitFor(() =>
      expect(screen.queryByRole('article', { name: /Alpha/ })).toBeNull(),
    )
  })

  it('shows full SKILL.md as escaped text, reveals the folder, and reloads on request', async () => {
    const user = userEvent.setup()
    const raw =
      '---\nname: alpha\ndescription: Alpha description\n---\n\n<script>alert(1)</script>\n<img src=x onerror=alert(1)>\n😀'
    const candidate = baseCandidate()
    await showManager(baseOverview({ candidates: [candidate] }))
    mockDetail.mockResolvedValue(baseDetail({ candidate, skillMd: raw }))
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'View SKILL.md',
      }),
    )
    const detail = await screen.findByRole('region', {
      name: 'SKILL.md for Alpha',
    })
    const content = detail.querySelector('pre')
    expect(content).not.toBeNull()
    expect(content?.textContent).toContain('alert(1)')
    expect(content?.textContent).toContain('<script>')
    expect(content?.textContent).toContain('😀')
    const dialog = screen.getByRole('dialog')
    expect(dialog.querySelector('script')).toBeNull()
    expect(dialog.querySelector('img')).toBeNull()
    await user.click(
      within(detail).getByRole('button', { name: 'Reveal in folder' }),
    )
    expect(mockReveal).toHaveBeenCalledWith('user-alpha')
    mockReload.mockResolvedValueOnce(baseOverview({ candidates: [candidate] }))
    await user.click(screen.getByRole('button', { name: 'Reload skills' }))
    expect(mockReload).toHaveBeenCalledTimes(1)
  })

  it('keeps focus inside the dialog when a project switch removes the focused control', async () => {
    const overviewA = baseOverview({
      projectRoot: PROJECT_ROOT,
      candidates: [baseCandidate()],
    })
    const overviewB = baseOverview({
      projectRoot: '/projects/other',
      candidates: [
        baseCandidate({
          key: 'user-beta',
          name: 'Beta',
          manifestDigest: DIGEST_BETA,
        }),
      ],
    })
    const pendingOverview = deferred<SkillsOverview>()
    mockOverview.mockReset()
    mockOverview.mockResolvedValueOnce(overviewA)
    mockOverview.mockReturnValueOnce(pendingOverview.promise)

    const { rerender } = render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    const dialog = screen.getByRole('dialog', { name: 'Skills & memory' })
    const control = screen.getByRole('button', { name: 'Reload skills' })
    control.focus()
    expect(control).toHaveFocus()

    rerender(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/projects/other"
      />,
    )

    await waitFor(() =>
      expect(
        screen.getByRole('heading', { name: 'Skills manager' }),
      ).toHaveFocus(),
    )
    expect(dialog.contains(document.activeElement)).toBe(true)
    expect(document.activeElement).not.toBe(document.body)

    pendingOverview.resolve(overviewB)
    await screen.findByText('Beta')
    await waitFor(() =>
      expect(
        screen.getByRole('heading', { name: 'Skills manager' }),
      ).toHaveFocus(),
    )
    expect(dialog.contains(document.activeElement)).toBe(true)
    expect(document.activeElement).not.toBe(document.body)
  })

  it('keeps focus on the manager heading when that element survives a project switch', async () => {
    const overviewA = baseOverview({
      projectRoot: PROJECT_ROOT,
      candidates: [baseCandidate()],
    })
    const overviewB = baseOverview({
      projectRoot: '/projects/other',
      candidates: [
        baseCandidate({
          key: 'user-beta',
          name: 'Beta',
          manifestDigest: DIGEST_BETA,
        }),
      ],
    })
    mockOverview.mockReset()
    mockOverview.mockResolvedValueOnce(overviewA).mockResolvedValueOnce(overviewB)

    const { rerender } = render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    const heading = screen.getByRole('heading', { name: 'Skills manager' })
    heading.focus()
    expect(heading).toHaveFocus()

    rerender(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/projects/other"
      />,
    )
    await screen.findByText('Beta')
    expect(heading).toBeInTheDocument()
    expect(heading).toHaveFocus()
  })

  it.each(['Memory', 'History'] as const)(
    'leaves focus on the %s tab when the project switches',
    async (tabName) => {
      const overviewA = baseOverview({
        projectRoot: PROJECT_ROOT,
        candidates: [baseCandidate()],
      })
      const overviewB = baseOverview({
        projectRoot: '/projects/other',
        candidates: [
          baseCandidate({
            key: 'user-beta',
            name: 'Beta',
            manifestDigest: DIGEST_BETA,
          }),
        ],
      })
      const pendingOverview = deferred<SkillsOverview>()
      mockOverview.mockReset()
      mockOverview.mockResolvedValueOnce(overviewA)
      mockOverview.mockReturnValueOnce(pendingOverview.promise)

      const { rerender } = render(
        <SkillsMemoryDialog
          open
          onOpenChange={() => undefined}
          projectRoot={PROJECT_ROOT}
        />,
      )
      await screen.findByRole('checkbox', { name: 'Agent skills' })
      // Arm the manager focus tracker, then deliberately move focus to a
      // dialog control outside the manager.
      screen.getByRole('button', { name: 'Reload skills' }).focus()
      const tab = screen.getByRole('tab', { name: tabName })
      tab.focus()
      expect(tab).toHaveFocus()

      rerender(
        <SkillsMemoryDialog
          open
          onOpenChange={() => undefined}
          projectRoot="/projects/other"
        />,
      )
      expect(tab).toHaveFocus()
      expect(
        screen.getByRole('heading', { name: 'Skills manager', hidden: true }),
      ).not.toHaveFocus()

      pendingOverview.resolve(overviewB)
      await screen.findByText('Beta')
      expect(tab).toHaveFocus()
      expect(document.activeElement).not.toBe(document.body)
    },
  )

  it('leaves focus on the dialog close button when the project switches', async () => {
    const overviewA = baseOverview({
      projectRoot: PROJECT_ROOT,
      candidates: [baseCandidate()],
    })
    const overviewB = baseOverview({
      projectRoot: '/projects/other',
      candidates: [
        baseCandidate({
          key: 'user-beta',
          name: 'Beta',
          manifestDigest: DIGEST_BETA,
        }),
      ],
    })
    const pendingOverview = deferred<SkillsOverview>()
    mockOverview.mockReset()
    mockOverview.mockResolvedValueOnce(overviewA)
    mockOverview.mockReturnValueOnce(pendingOverview.promise)

    const { rerender } = render(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot={PROJECT_ROOT}
      />,
    )
    await screen.findByRole('checkbox', { name: 'Agent skills' })
    screen.getByRole('button', { name: 'Reload skills' }).focus()
    const close = screen.getByRole('button', {
      name: 'Close skills and memory',
    })
    close.focus()
    expect(close).toHaveFocus()

    rerender(
      <SkillsMemoryDialog
        open
        onOpenChange={() => undefined}
        projectRoot="/projects/other"
      />,
    )
    expect(close).toHaveFocus()
    expect(
      screen.getByRole('heading', { name: 'Skills manager' }),
    ).not.toHaveFocus()

    pendingOverview.resolve(overviewB)
    await screen.findByText('Beta')
    expect(close).toHaveFocus()
    expect(document.activeElement).not.toBe(document.body)
  })

  it('focuses the error summary and links it from the manager for non-editor failures', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    mockSetMaster.mockRejectedValueOnce(
      new Error('The engine could not change the master switch.'),
    )
    await user.click(screen.getByRole('checkbox', { name: 'Agent skills' }))
    const summary = await screen.findByRole('alert')
    expect(summary).toHaveTextContent(/could not change the master switch/)
    expect(summary).toHaveAttribute('tabindex', '-1')
    await waitFor(() => expect(summary).toHaveFocus())
    const manager = screen.getByRole('region', { name: 'Skills manager' })
    expect(manager).toHaveAttribute('aria-describedby', summary.id)
    expect(document.activeElement).not.toBe(document.body)
  })

  it('updates an existing skill while the master switch is off and keeps its pin', async () => {
    const user = userEvent.setup()
    const pinned = baseCandidate({
      enabled: true,
      trusted: true,
      pinned: true,
      winner: true,
      status: 'active',
    })
    const detail = baseDetail({ candidate: pinned })
    const updated = { ...pinned, manifestDigest: DIGEST_GAMMA }
    await showManager(baseOverview({ master: false, candidates: [pinned] }))
    mockDetail.mockResolvedValueOnce(detail)
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Edit SKILL.md',
      }),
    )
    const editor = await screen.findByLabelText('SKILL.md content')
    const changed = `${detail.skillMd}\n\nUpdated while agent skills are off.`
    fireEvent.change(editor, { target: { value: changed } })
    expect(
      screen.getByRole('checkbox', { name: 'Enable and pin this saved skill' }),
    ).toBeChecked()
    mockUpdate.mockResolvedValueOnce(
      baseOverview({ master: false, candidates: [updated] }),
    )
    await user.click(screen.getByRole('button', { name: 'Save SKILL.md' }))
    expect(mockUpdate).toHaveBeenCalledWith({
      key: 'user-alpha',
      content: changed,
      expectedManifestDigest: 'detail-digest',
      enable: true,
    })
    await waitFor(() =>
      expect(screen.queryByLabelText('SKILL.md content')).toBeNull(),
    )
    expect(screen.getByRole('status')).toHaveTextContent(/Saved and enabled/)
    const card = candidateCard('Alpha')
    expect(within(card).getByText('Active winner')).toBeInTheDocument()
    expect(within(card).getByText('Trusted')).toBeInTheDocument()
    expect(within(card).getByText('Pinned digest')).toBeInTheDocument()
    expect(within(card).getByText(DIGEST_GAMMA)).toBeInTheDocument()
    expect(
      screen.getByRole('checkbox', { name: 'Agent skills' }),
    ).not.toBeChecked()
  })

  it('keeps a disabled skill disabled after a successful bulk trust', async () => {
    const user = userEvent.setup()
    const disabled = baseCandidate()
    const trustedButDisabled = baseCandidate({
      trusted: true,
      pinned: true,
    })
    await showManager(baseOverview({ candidates: [disabled] }))
    mockTrust.mockResolvedValueOnce(
      baseOverview({ candidates: [trustedButDisabled] }),
    )
    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (1)' }),
    )
    const confirm = await screen.findByRole('region', {
      name: 'Trust current skills',
    })
    expect(confirm).toHaveTextContent(/Trust 1 displayed skill\(s\)\?/)
    expect(confirm).toHaveTextContent(
      /Enablement follows each non-bundled skill's stored preference/,
    )
    expect(confirm).not.toHaveTextContent(/Disabled skills stay disabled/)
    expect(confirm).not.toHaveTextContent(/Trust and pin/)
    await user.click(
      within(confirm).getByRole('button', {
        name: 'Confirm trust current skills',
      }),
    )
    expect(mockTrust).toHaveBeenCalledWith([
      { key: 'user-alpha', manifestDigest: DIGEST_ALPHA },
    ])
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Trusted and pinned 1 current skill/,
      ),
    )
    const status = screen.getByRole('status')
    expect(status.textContent).toContain(
      "Enablement follows each non-bundled skill's stored preference.",
    )
    expect(status).not.toHaveTextContent(/Disabled skills stay disabled/)
    const card = candidateCard('Alpha')
    expect(within(card).getByText('Disabled')).toBeInTheDocument()
    expect(within(card).getByText('Trusted')).toBeInTheDocument()
    expect(within(card).getByText('Pinned digest')).toBeInTheDocument()
    expect(within(card).queryByText('Enabled')).toBeNull()
    expect(mockSetEnabled).not.toHaveBeenCalled()
  })

  it('reports accurate trust semantics for a needs-review skill and a bundled skill', async () => {
    const user = userEvent.setup()
    const needsReview = baseCandidate({
      key: 'user-needs-review',
      name: 'Needs Review',
      status: 'needs_review',
      needsReview: true,
      enabled: false,
      trusted: false,
      pinned: false,
      manifestDigest: DIGEST_ALPHA,
    })
    const bundled = baseCandidate({
      key: 'bundled-skill',
      name: 'Bundled Skill',
      scope: 'bundled',
      source: 'Bundled skills',
      status: 'active',
      winner: true,
      enabled: true,
      trusted: true,
      pinned: false,
      manifestDigest: DIGEST_BETA,
    })
    const trustedNeedsReview = baseCandidate({
      key: 'user-needs-review',
      name: 'Needs Review',
      status: 'active',
      winner: true,
      enabled: true,
      trusted: true,
      pinned: true,
      manifestDigest: DIGEST_ALPHA,
    })
    await showManager(
      baseOverview({ candidates: [needsReview, bundled] }),
    )
    mockTrust.mockResolvedValueOnce(
      baseOverview({ candidates: [trustedNeedsReview, bundled] }),
    )
    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (2)' }),
    )
    const confirm = await screen.findByRole('region', {
      name: 'Trust current skills',
    })
    expect(confirm).toHaveTextContent(/Trust 2 displayed skill\(s\)\?/)
    expect(confirm).toHaveTextContent(
      /Non-bundled entries are pinned to the exact digests shown; bundled entries validate under package trust and are not individually pinned\./,
    )
    expect(confirm).toHaveTextContent(
      /Enablement follows each non-bundled skill's stored preference: a skill that was previously enabled and is awaiting review becomes enabled again when its new manifest is trusted, while a skill without an enabled preference stays disabled\./,
    )
    expect(confirm).not.toHaveTextContent(/Trust and pin/)
    const trustList = within(confirm).getByRole('list')
    const trustItems = within(trustList).getAllByRole('listitem')
    expect(trustItems).toHaveLength(2)
    expect(trustItems[0]).toHaveTextContent('user-needs-review')
    expect(trustItems[0]).not.toHaveTextContent(
      /bundled \(package trust, not individually pinned\)/,
    )
    expect(trustItems[1]).toHaveTextContent('bundled-skill')
    expect(trustItems[1]).toHaveTextContent(
      /bundled \(package trust, not individually pinned\)/,
    )
    await user.click(
      within(confirm).getByRole('button', {
        name: 'Confirm trust current skills',
      }),
    )
    expect(mockTrust).toHaveBeenCalledWith([
      { key: 'user-needs-review', manifestDigest: DIGEST_ALPHA },
      { key: 'bundled-skill', manifestDigest: DIGEST_BETA },
    ])
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Trusted 2 current skills/,
      ),
    )
    const status = screen.getByRole('status')
    expect(status).toHaveTextContent(
      /1 digest pinned; 1 bundled entry validated under package trust and is not individually pinned\./,
    )
    expect(status).toHaveTextContent(
      /Enablement follows each non-bundled skill's stored preference\./,
    )
    expect(status).not.toHaveTextContent(/Disabled skills stay disabled/)

    const reviewCard = candidateCard('Needs Review')
    expect(within(reviewCard).getByText('Active winner')).toBeInTheDocument()
    expect(within(reviewCard).getByText('Trusted')).toBeInTheDocument()
    expect(within(reviewCard).getByText('Pinned digest')).toBeInTheDocument()
    expect(within(reviewCard).queryByText('Disabled')).toBeNull()

    const bundledCard = candidateCard('Bundled Skill')
    expect(within(bundledCard).getByText('Trusted')).toBeInTheDocument()
    expect(within(bundledCard).queryByText('Pinned digest')).toBeNull()
    expect(mockSetEnabled).not.toHaveBeenCalled()
  })

  it('starts a re-added removed root disabled with no pin or trust', async () => {
    const user = userEvent.setup()
    const optionalRoot = baseRoot({
      id: 'root-claude',
      kind: 'claude',
      label: 'Claude project skills',
      path: '.claude/skills',
      optional: true,
      skillCount: 1,
      trustedSkillCount: 1,
    })
    const readdedRoot = { ...optionalRoot, trustedSkillCount: 0 }
    const enabled = baseCandidate({
      key: 'project-claude-skill',
      name: 'Claude Skill',
      scope: 'project_optional',
      source: 'Claude project skills',
      enabled: true,
      trusted: true,
      pinned: true,
      winner: true,
      status: 'active',
      manifestDigest: DIGEST_GAMMA,
    })
    const disabled = baseCandidate({
      key: 'project-claude-skill',
      name: 'Claude Skill',
      scope: 'project_optional',
      source: 'Claude project skills',
      manifestDigest: DIGEST_GAMMA,
    })
    const withRoot = baseOverview({
      roots: [baseRoot(), userRoot(), optionalRoot],
      rootSuggestions: [suggestion({ added: true })],
      candidates: [enabled],
    })
    const withoutRoot = baseOverview({
      roots: [baseRoot(), userRoot()],
      rootSuggestions: [suggestion()],
      candidates: [],
    })
    const reAdded = baseOverview({
      roots: [baseRoot(), userRoot(), readdedRoot],
      rootSuggestions: [suggestion({ added: true })],
      candidates: [disabled],
    })
    await showManager(withRoot)
    const initialCard = candidateCard('Claude Skill')
    expect(within(initialCard).getByText('Trusted')).toBeInTheDocument()
    expect(within(initialCard).getByText('Pinned digest')).toBeInTheDocument()

    const rootRegion = screen.getByRole('region', {
      name: 'Claude project skills root',
    })
    await user.click(
      within(rootRegion).getByRole('button', { name: 'Remove root…' }),
    )
    mockRootsUpdate.mockResolvedValueOnce(withoutRoot)
    await user.click(
      within(rootRegion).getByRole('button', {
        name: 'Confirm remove root',
      }),
    )
    expect(mockRootsUpdate).toHaveBeenLastCalledWith({
      action: 'remove',
      rootId: 'root-claude',
    })
    await waitFor(() =>
      expect(screen.queryByText('Claude Skill')).toBeNull(),
    )

    mockRootsUpdate.mockResolvedValueOnce(reAdded)
    const projectRegion = screen.getByRole('region', {
      name: /project roots/i,
    })
    await user.click(
      within(projectRegion).getByRole('button', { name: 'Add suggested root' }),
    )
    expect(mockRootsUpdate).toHaveBeenLastCalledWith({
      action: 'add',
      scope: 'project',
      suggestionId: 'suggestion-project',
    })
    await screen.findByText('Claude Skill')
    const card = candidateCard('Claude Skill')
    expect(within(card).getByText('Disabled')).toBeInTheDocument()
    expect(within(card).queryByText('Trusted')).toBeNull()
    expect(within(card).queryByText('Pinned digest')).toBeNull()
    expect(within(card).queryByText('Enabled')).toBeNull()
    const readdedRegion = screen.getByRole('region', {
      name: 'Claude project skills root',
    })
    expect(within(readdedRegion).getByText(/0 trusted/)).toBeInTheDocument()
    expect(mockSetEnabled).not.toHaveBeenCalled()
  })

  it('blocks enable, trust and selection for a hard-failure-only candidate', async () => {
    const hardOnly = baseCandidate({
      key: 'user-hard-only',
      name: 'Hard Only',
      status: 'hard_failure',
      hardFailure: true,
      secretFindings: false,
      loadable: true,
      specValid: true,
      manifestDigest: DIGEST_GAMMA,
      editable: false,
      deletable: true,
      readOnly: false,
      modelExposed: true,
      userSelectable: true,
    })
    await showManager(baseOverview({ candidates: [hardOnly] }))
    const card = candidateCard('Hard Only')
    expect(within(card).getByText('Hard failure')).toBeInTheDocument()
    expect(within(card).queryByText('Secret findings')).toBeNull()
    expect(within(card).getByText('Not in model catalog')).toBeInTheDocument()
    expect(within(card).getByText('Not in user picker')).toBeInTheDocument()
    expect(
      within(card).queryByRole('button', { name: 'Review skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Enable skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
    ).toBeNull()
    expect(
      within(card).getByRole('button', { name: 'Export folder…' }),
    ).toBeInTheDocument()
    expect(
      within(card).getByRole('button', { name: 'Delete skill…' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Trust current skills (0)' }),
    ).toBeDisabled()
  })

  it('blocks enable, trust and selection for a secret-finding-only candidate', async () => {
    const secretOnly = baseCandidate({
      key: 'user-secret-only',
      name: 'Secret Only',
      status: 'needs_review',
      needsReview: true,
      hardFailure: false,
      secretFindings: true,
      loadable: true,
      specValid: true,
      manifestDigest: DIGEST_GAMMA,
      editable: false,
      deletable: true,
      readOnly: false,
      modelExposed: true,
      userSelectable: true,
      risks: { ...emptyRisks(), secretFindingCount: 1 },
      findings: [
        {
          kind: 'secret',
          severity: 'error',
          code: 'secret-assignment',
          message: 'Possible secret assignment',
          path: 'SKILL.md',
          line: 1,
          column: 1,
        },
      ],
    })
    await showManager(baseOverview({ candidates: [secretOnly] }))
    const card = candidateCard('Secret Only')
    expect(within(card).getByText('Secret findings')).toBeInTheDocument()
    expect(within(card).queryByText('Hard failure')).toBeNull()
    expect(within(card).getByText('Read-only')).toBeInTheDocument()
    expect(within(card).getByText('Not in model catalog')).toBeInTheDocument()
    expect(within(card).getByText('Not in user picker')).toBeInTheDocument()
    expect(
      within(card).queryByRole('button', { name: 'Review skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Enable skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
    ).toBeNull()
    expect(
      within(card).getByRole('button', { name: 'Export folder…' }),
    ).toBeInTheDocument()
    expect(
      within(card).getByRole('button', { name: 'Delete skill…' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Trust current skills (0)' }),
    ).toBeDisabled()
  })

  it('lets a user-managed hard-failure-only skill be exported with acknowledgement and deleted', async () => {
    const user = userEvent.setup()
    const broken = baseCandidate({
      key: 'user-broken-only',
      name: 'Broken Only',
      status: 'hard_failure',
      hardFailure: true,
      secretFindings: false,
      loadable: false,
      specValid: false,
      manifestDigest: null,
      editable: false,
      deletable: true,
      readOnly: false,
    })
    await showManager(baseOverview({ candidates: [broken] }))
    const card = candidateCard('Broken Only')
    expect(within(card).getByText('Hard failure')).toBeInTheDocument()
    expect(within(card).queryByText('Secret findings')).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Review skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Enable skill' }),
    ).toBeNull()
    expect(
      within(card).queryByRole('button', { name: 'Edit SKILL.md' }),
    ).toBeNull()
    expect(
      within(card).getByRole('button', { name: 'Export folder…' }),
    ).toBeInTheDocument()

    mockPickExport.mockResolvedValueOnce(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport
      .mockResolvedValueOnce(
        baseExportResult({
          key: 'user-broken-only',
          destinationLabel: '/tmp/export',
          findings: [
            {
              kind: 'spec',
              severity: 'error',
              code: 'hard-failure',
              message: 'Skill cannot be parsed',
              path: 'SKILL.md',
              line: 1,
              column: 1,
            },
          ],
          requiresAcknowledgement: true,
        }),
      )
      .mockResolvedValueOnce(
        baseExportResult({
          status: 'exported',
          key: 'user-broken-only',
          destinationLabel: '/tmp/export',
          reviewToken: null,
          expiresAtMs: null,
          exportedFiles: 1,
          exportedBytes: 12,
          message: 'Exported.',
        }),
      )
    await user.click(
      within(card).getByRole('button', { name: 'Export folder…' }),
    )
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Broken Only',
    })
    const copy = within(exportRegion).getByRole('button', {
      name: 'Copy files now',
    })
    expect(copy).toBeDisabled()
    await user.click(
      within(exportRegion).getByRole('checkbox', {
        name: /I understand this export may contain secrets/i,
      }),
    )
    expect(copy).toBeEnabled()
    await user.click(copy)
    expect(mockExport).toHaveBeenLastCalledWith({
      key: 'user-broken-only',
      reviewToken: 'export-review-token',
      acknowledge: true,
    })
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(/Exported 1 files/),
    )

    mockDelete.mockResolvedValueOnce(baseOverview({ candidates: [] }))
    await user.click(
      within(candidateCard('Broken Only')).getByRole('button', {
        name: 'Delete skill…',
      }),
    )
    await user.click(
      screen.getByRole('button', { name: 'Confirm delete skill' }),
    )
    expect(mockDelete).toHaveBeenCalledWith({
      key: 'user-broken-only',
      expectedManifestDigest: null,
    })
    await waitFor(() =>
      expect(screen.queryByRole('article', { name: /Broken Only/ })).toBeNull(),
    )
  })

  it('disables import when only the destination is occupied', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [] }))
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValueOnce(
      baseImportPreview({
        destination: 'project',
        occupiedDestination: true,
        conflicts: [],
        canImport: true,
      }),
    )
    await user.click(
      screen.getByRole('radio', { name: 'This project (.agents/skills)' }),
    )
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    const preview = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(
      within(preview).getByText(/selected destination is occupied/i),
    ).toBeInTheDocument()
    expect(
      within(preview).queryByText(/destination already exists/i),
    ).toBeNull()
    expect(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    ).toBeDisabled()
    expect(mockImport).not.toHaveBeenCalled()
  })

  it('disables import when only conflicts are present', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [] }))
    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    mockImportPreview.mockResolvedValueOnce(
      baseImportPreview({
        occupiedDestination: false,
        conflicts: [
          {
            name: 'Imported',
            path: '/data/imported/imported',
            existingKey: 'user-imported',
            reason: 'destination already exists',
          },
        ],
        canImport: true,
      }),
    )
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    const preview = await screen.findByRole('region', {
      name: /Import preview/,
    })
    expect(
      within(preview).getByText(/destination already exists/i),
    ).toBeInTheDocument()
    expect(
      within(preview).queryByText(/selected destination is occupied/i),
    ).toBeNull()
    expect(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    ).toBeDisabled()
    expect(mockImport).not.toHaveBeenCalled()
  })

  it('disables suggested project roots when no project is open', async () => {
    const user = userEvent.setup()
    const overview = baseOverview({
      projectRoot: null,
      roots: [],
      rootSuggestions: [
        suggestion(),
        suggestion({
          id: 'suggestion-user',
          scope: 'user',
          kind: 'claude',
          label: '~/.claude/skills',
          path: '~/.claude/skills',
          available: true,
          added: false,
        }),
      ],
      candidates: [],
    })
    await showManager(overview, { projectRoot: null })
    const projectSection = screen.getByRole('region', {
      name: /project roots/i,
    })
    const userSection = screen.getByRole('region', {
      name: /user-global roots/i,
    })
    expect(
      within(projectSection).getByText(/No project is open/),
    ).toBeInTheDocument()
    expect(
      within(projectSection).getByRole('button', {
        name: 'Add project root…',
      }),
    ).toBeDisabled()
    expect(
      within(projectSection).getByRole('button', {
        name: 'Add suggested root',
      }),
    ).toBeDisabled()
    expect(
      within(userSection).getByRole('button', {
        name: 'Add suggested root',
      }),
    ).toBeEnabled()
    await user.click(
      within(projectSection).getByRole('button', {
        name: 'Add suggested root',
      }),
    )
    expect(mockRootsUpdate).not.toHaveBeenCalled()
  })

  it('shows visible pending labels for reload, save and trust', async () => {
    const user = userEvent.setup()
    const candidate = baseCandidate()
    await showManager(baseOverview({ candidates: [candidate] }))

    const reloadPending = deferred<SkillsOverview>()
    mockReload.mockReturnValueOnce(reloadPending.promise)
    await user.click(screen.getByRole('button', { name: 'Reload skills' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Reloading skills…',
      ),
    )
    expect(screen.getByRole('button', { name: 'Reload skills' })).toBeDisabled()
    reloadPending.resolve(baseOverview({ candidates: [candidate] }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Reloaded skills from disk.',
      ),
    )

    await user.click(screen.getByRole('button', { name: 'New SKILL.md' }))
    const createPending = deferred<SkillsOverview>()
    mockCreate.mockReturnValueOnce(createPending.promise)
    await user.click(screen.getByRole('button', { name: 'Save as new skill' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Saving SKILL.md…',
      ),
    )
    createPending.resolve(baseOverview({ candidates: [candidate] }))
    await waitFor(() =>
      expect(screen.queryByLabelText('SKILL.md content')).toBeNull(),
    )

    await user.click(
      screen.getByRole('button', { name: 'Trust current skills (1)' }),
    )
    const confirm = await screen.findByRole('region', {
      name: 'Trust current skills',
    })
    const trustPending = deferred<SkillsOverview>()
    mockTrust.mockReturnValueOnce(trustPending.promise)
    await user.click(
      within(confirm).getByRole('button', {
        name: 'Confirm trust current skills',
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Trusting current skills…',
      ),
    )
    trustPending.resolve(baseOverview({ candidates: [candidate] }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Trusted and pinned 1 current skill/,
      ),
    )
  })

  it('shows visible pending labels for import preview, import, export preflight and export', async () => {
    const user = userEvent.setup()
    const candidate = baseCandidate()
    await showManager(baseOverview({ candidates: [candidate] }))

    mockPickImport.mockResolvedValueOnce(
      selection('skill_import', 'source-token', '/tmp/imported-skills'),
    )
    const previewPending = deferred<SkillImportPreview>()
    mockImportPreview.mockReturnValueOnce(previewPending.promise)
    await user.click(screen.getByRole('button', { name: 'Import folder…' }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Preparing import preview…',
      ),
    )
    previewPending.resolve(baseImportPreview())
    const preview = await screen.findByRole('region', {
      name: 'Import preview',
    })

    const importPending = deferred<SkillsOverview>()
    mockImport.mockReturnValueOnce(importPending.promise)
    await user.click(
      within(preview).getByRole('button', { name: 'Import as disabled' }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Importing skills…',
      ),
    )
    importPending.resolve(baseOverview({ candidates: [candidate] }))
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Imported 1 skill as disabled/,
      ),
    )

    mockPickExport.mockResolvedValueOnce(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    const preflightPending = deferred<SkillExportResult>()
    mockExport.mockReturnValueOnce(preflightPending.promise)
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Preparing export preview…',
      ),
    )
    preflightPending.resolve(
      baseExportResult({ requiresAcknowledgement: false }),
    )
    const exportRegion = await screen.findByRole('region', {
      name: 'Export preview for Alpha',
    })

    const exportPending = deferred<SkillExportResult>()
    mockExport.mockReturnValueOnce(exportPending.promise)
    await user.click(
      within(exportRegion).getByRole('button', { name: 'Copy files now' }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Exporting files…',
      ),
    )
    exportPending.resolve(
      baseExportResult({
        status: 'exported',
        reviewToken: null,
        expiresAtMs: null,
        exportedFiles: 3,
        exportedBytes: 1024,
        message: 'Exported.',
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        /Exported 3 files/,
      ),
    )
  })

  it('does not open the export preview without a review token', async () => {
    const user = userEvent.setup()
    await showManager(baseOverview({ candidates: [baseCandidate()] }))
    mockPickExport.mockResolvedValueOnce(
      selection('skill_export', 'export-token', '/tmp/export'),
    )
    mockExport.mockResolvedValueOnce(
      baseExportResult({ reviewToken: null, expiresAtMs: null }),
    )
    await user.click(
      within(candidateCard('Alpha')).getByRole('button', {
        name: 'Export folder…',
      }),
    )
    expect(
      await screen.findByText(/did not return an export review token/i),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('region', { name: 'Export preview for Alpha' }),
    ).toBeNull()
  })
})
