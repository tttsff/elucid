import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  aiPreview,
  explainWithAi,
  getAiHistory,
  getAiProviders,
} from '../api'
import { AiSheet } from './AiSheet'
import type { AiPreview, AiProvider, AiStreamEvent } from '../types'

vi.mock('../api', () => ({
  getAiProviders: vi.fn(),
  getAiHistory: vi.fn(),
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

const mockProviders = vi.mocked(getAiProviders)
const mockHistory = vi.mocked(getAiHistory)
const mockPreview = vi.mocked(aiPreview)
const mockExplain = vi.mocked(explainWithAi)

const local: AiProvider = {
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

const remote: AiProvider = {
  ...local,
  id: 'remote',
  name: 'Remote model',
  kind: 'anthropic',
  baseUrl: 'https://api.anthropic.com',
  model: 'claude',
  isDefault: false,
  local: false,
  hasKey: true,
  keyPersisted: true,
}

const preview: AiPreview = {
  provider: local,
  targetLabel: 'File: src/lib.rs',
  context: 'Target: File: src/lib.rs\n[S1] code src/lib.rs',
  sources: [
    {
      id: 'S1',
      kind: 'code',
      label: 'src/lib.rs',
      path: 'src/lib.rs',
      startLine: 1,
      endLine: 2,
      actionId: null,
      stepId: null,
      detail: null,
    },
  ],
  estimatedTokens: 20,
  budgetTokens: 30000,
  valuesIncluded: false,
  remote: false,
  hasKey: false,
}

beforeEach(() => {
  vi.clearAllMocks()
  mockProviders.mockResolvedValue([local])
  mockHistory.mockResolvedValue([])
  mockPreview.mockResolvedValue(preview)
})

function renderSheet(overrides: Partial<Parameters<typeof AiSheet>[0]> = {}) {
  return render(
    <AiSheet
      open
      onOpenChange={() => undefined}
      target={{ kind: 'file', path: 'src/lib.rs' }}
      valuesMode={false}
      onOpenSource={() => undefined}
      onProvidersChanged={() => undefined}
      {...overrides}
    />,
  )
}

describe('AiSheet', () => {
  it('shows the evidence preview and streams a cited answer', async () => {
    mockExplain.mockImplementation(async (_request, onEvent) => {
      const events: AiStreamEvent[] = [
        { type: 'delta', text: 'The file uses [S1].' },
        {
          type: 'done',
          answerId: 'answer-1',
          answer: 'The file uses [S1].',
          citations: ['S1'],
          unmatched: [],
          provider: 'Local model',
          model: 'qwen',
        },
      ]
      for (const event of events) onEvent(event)
    })
    const onOpenSource = vi.fn()
    renderSheet({ onOpenSource })
    expect(await screen.findByText('File: src/lib.rs')).toBeInTheDocument()
    expect(await screen.findByText(/Context preview/)).toBeInTheDocument()
    expect(screen.getByText(/Sources in this brief/)).toBeInTheDocument()

    const user = userEvent.setup()
    const question = screen.getByLabelText('Question')
    await user.type(question, 'Why did it load?')
    const explain = screen.getByRole('button', { name: /Explain$/i })
    expect(explain).not.toBeDisabled()
    await user.click(explain)

    await waitFor(() => screen.getByTestId('ai-answer'))
    expect(screen.getByText(/The file uses/)).toBeInTheDocument()
    expect(screen.getByText('AI-generated')).toBeInTheDocument()
    const citation = screen.getByRole('button', { name: '[S1]' })
    await user.click(citation)
    expect(onOpenSource).toHaveBeenCalledWith('src/lib.rs', 1)
    expect(mockExplain).toHaveBeenCalledWith(
      expect.objectContaining({
        question: 'Why did it load?',
        profileId: 'local',
        consentRemote: false,
      }),
      expect.any(Function),
    )
  })

  it('requires consent before sending the preview to a remote provider', async () => {
    mockProviders.mockResolvedValue([remote])
    mockPreview.mockResolvedValue({ ...preview, provider: remote, remote: true })
    renderSheet()
    expect(await screen.findByText(/This provider is remote/)).toBeInTheDocument()
    const user = userEvent.setup()
    await user.type(screen.getByLabelText('Question'), 'Explain')
    const explain = screen.getByRole('button', { name: /Explain$/i })
    expect(explain).toBeDisabled()
    await user.click(screen.getByRole('checkbox', { name: /I consent to sending this preview/ }))
    expect(explain).not.toBeDisabled()
  })

  it('shows provider settings when none are configured', async () => {
    mockProviders.mockResolvedValue([])
    renderSheet()
    expect(await screen.findByText(/No provider is configured/)).toBeInTheDocument()
    expect(screen.getByRole('button', { name: /New provider/ })).toBeInTheDocument()
    expect(screen.getByLabelText('Base URL')).toHaveValue('http://127.0.0.1:11434/v1')
    expect(screen.getByLabelText('Name')).toHaveValue('')
  })
})
