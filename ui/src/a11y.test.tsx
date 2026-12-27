import { render, screen } from '@testing-library/react'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import { AiSheet } from './components/AiSheet'
import { CommandPalette } from './components/CommandPalette'
import { DataDialog } from './components/DataDialog'
import { DesignDialog } from './components/DesignDialog'
import { KeymapDialog } from './components/KeymapDialog'
import { STANDARD_KEYMAP } from './keymap'
import type { AiPreview, AiProvider } from './types'

vi.mock('./api', () => ({
  deleteAllEvidence: vi.fn(),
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
  getDiagnostics: vi.fn().mockResolvedValue({ appVersion: '0.1.0' }),
  getEvidenceUsage: vi.fn().mockResolvedValue({
    actions: 1,
    steps: 2,
    payloads: 0,
    payloadBytes: 0,
    answers: 0,
    agentSessions: 0,
    agentMessages: 0,
    agentFileChanges: 0,
    agentBytes: 0,
    evidenceBytes: 0,
    databaseBytes: 0,
  }),
  getRetentionPolicy: vi.fn().mockResolvedValue({ days: 30, maxBytes: 2 * 1024 ** 3 }),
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
  pruneEvidence: vi.fn(),
  setRetentionPolicy: vi.fn(),
  getAiProviders: vi.fn().mockResolvedValue([]),
  getAiHistory: vi.fn().mockResolvedValue([]),
  aiPreview: vi.fn(),
  explainWithAi: vi.fn(),
  saveAiProvider: vi.fn(),
  deleteAiProvider: vi.fn(),
  setDefaultAiProvider: vi.fn(),
  setAiKey: vi.fn(),
  clearAiKey: vi.fn(),
  testAiProvider: vi.fn(),
  listAiModels: vi.fn(),
  deleteAiAnswer: vi.fn(),
  clearAiHistory: vi.fn(),
  cancelAi: vi.fn(),
}))

async function expectNoViolations() {
  // Dialog portals render under document.body, outside the RTL render container.
  // Audit the whole body so the dialog content is actually in scope.
  const results = await axe.run(document.body, {
    rules: {
      // jsdom has no layout/paint engine, so colour contrast cannot be computed here.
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
}

describe('accessibility audit', () => {
  it('finds no axe violations in the design gallery', async () => {
    render(
      <DesignDialog open onOpenChange={() => undefined} theme="dark" onCycleTheme={() => undefined} />,
    )
    await screen.findByText('Design & components')
    await expectNoViolations()
  })

  it('finds no axe violations in the data and diagnostics dialog', async () => {
    render(<DataDialog open onOpenChange={() => undefined} />)
    await screen.findByText('Retention')
    await expectNoViolations()
  })

  it('finds no axe violations in the command palette', async () => {
    render(
      <CommandPalette
        open
        onOpenChange={() => undefined}
        commands={[
          { id: 'search.open', label: 'Search the project', shortcut: 'Mod+K', run: () => undefined },
        ]}
        keymap={{ 'search.open': 'Mod+K' }}
      />,
    )
    await screen.findByText('Search the project')
    await expectNoViolations()
  })

  it('finds no axe violations in the keymap help', async () => {
    render(
      <KeymapDialog
        open
        onOpenChange={() => undefined}
        keymap={STANDARD_KEYMAP}
        capturingId={null}
        onStartCapture={() => undefined}
        onCancelCapture={() => undefined}
        onReset={() => undefined}
      />,
    )
    await screen.findByText('Keyboard shortcuts')
    await expectNoViolations()
  })

  it('finds no axe violations in the AI sheet', async () => {
    const provider: AiProvider = {
      id: 'local',
      name: 'Local model',
      kind: 'open_ai_compatible',
      baseUrl: 'http://127.0.0.1:11434/v1',
      model: 'qwen',
      timeoutMs: 60000,
      contextTokens: 32000,
      isDefault: true,
      local: true,
      hasKey: false,
      keyPersisted: false,
    }
    const preview: AiPreview = {
      provider,
      targetLabel: 'File: src/lib.rs',
      context: 'context',
      sources: [],
      estimatedTokens: 1,
      budgetTokens: 100,
      valuesIncluded: false,
      remote: false,
      hasKey: false,
    }
    const api = await import('./api')
    vi.mocked(api.getAiProviders).mockResolvedValue([provider])
    vi.mocked(api.aiPreview).mockResolvedValue(preview)
    render(
      <AiSheet
        open
        onOpenChange={() => undefined}
        target={{ kind: 'file', path: 'src/lib.rs' }}
        valuesMode={false}
        onOpenSource={() => undefined}
        onProvidersChanged={() => undefined}
      />,
    )
    await screen.findByText('File: src/lib.rs')
    await expectNoViolations()
  })
})
