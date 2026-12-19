import { render, screen } from '@testing-library/react'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import { AiSheet } from './components/AiSheet'
import { CommandPalette } from './components/CommandPalette'
import { DesignDialog } from './components/DesignDialog'
import { KeymapDialog } from './components/KeymapDialog'
import { STANDARD_KEYMAP } from './keymap'
import type { AiPreview, AiProvider } from './types'

vi.mock('./api', () => ({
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

async function expectNoViolations(container: HTMLElement) {
  const results = await axe.run(container, {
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
    const { container } = render(
      <DesignDialog open onOpenChange={() => undefined} theme="dark" onCycleTheme={() => undefined} />,
    )
    await screen.findByText('Design & components')
    await expectNoViolations(container)
  })

  it('finds no axe violations in the command palette', async () => {
    const { container } = render(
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
    await expectNoViolations(container)
  })

  it('finds no axe violations in the keymap help', async () => {
    const { container } = render(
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
    await expectNoViolations(container)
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
    const { container } = render(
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
    await expectNoViolations(container)
  })
})
