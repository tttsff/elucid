import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  memorySettings,
  sessionRead,
  sessionSearch,
  setMemorySettings,
} from '../api'
import type {
  MemorySettings,
  SessionRead,
  SessionSearchHit,
  SessionSearchResponse,
} from '../types'
import { SessionHistory } from './SessionHistory'

vi.mock('../api', () => ({
  memorySettings: vi.fn(),
  setMemorySettings: vi.fn(),
  sessionSearch: vi.fn(),
  sessionRead: vi.fn(),
}))

const mockMemorySettings = vi.mocked(memorySettings)
const mockSetMemorySettings = vi.mocked(setMemorySettings)
const mockSessionSearch = vi.mocked(sessionSearch)
const mockSessionRead = vi.mocked(sessionRead)

const PROJECT_ROOT = '/projects/demo'
const NOW = 1_700_000_000_000

function settings(
  overrides: Partial<MemorySettings> = {},
): MemorySettings {
  return {
    crossProjectRecallEnabled: false,
    crossProjectRecallDefault: false,
    crossProjectRecallSettingKey: 'memory.recall.cross_project.v1',
    crossProjectRecallRequiresExplicitAllProjects: true,
    crossProjectRecallWarning:
      'Agent cross-project session recall is off by default. When enabled, excerpts from other projects may be sent to the selected remote model and through enabled web/search tools. User History is not gated by this setting.',
    historySearchGated: false,
    ...overrides,
  }
}

function hit(overrides: Partial<SessionSearchHit> = {}): SessionSearchHit {
  return {
    messageId: 'message-1',
    sessionId: 'session-1',
    sessionTitle: 'Session one',
    projectId: 'prj_demo',
    projectLabel: 'demo',
    projectRoot: PROJECT_ROOT,
    projectAvailable: true,
    role: 'user',
    snippet: 'A retained redacted snippet.',
    redactionCount: 1,
    createdAtMs: NOW,
    ...overrides,
  }
}

function searchResponse(
  overrides: Partial<SessionSearchResponse> = {},
): SessionSearchResponse {
  return {
    hits: [hit()],
    redactionCount: 1,
    ...overrides,
  }
}

function read(): SessionRead {
  return {
    sessionId: 'session-1',
    sessionTitle: 'Session one',
    projectId: 'prj_demo',
    projectLabel: 'demo',
    projectRoot: PROJECT_ROOT,
    projectAvailable: true,
    sessionCreatedAtMs: NOW,
    sessionUpdatedAtMs: NOW,
    offset: 0,
    limit: 20,
    total: 1,
    hasMore: false,
    redactionCount: 1,
    messages: [
      {
        messageId: 'message-1',
        role: 'user',
        content: 'First message content.',
        truncated: false,
        redactionCount: 1,
        createdAtMs: NOW,
      },
    ],
  }
}

async function expectNoRemainingAxeViolations() {
  const results = await axe.run(document.body, {
    rules: {
      // jsdom has no layout/paint engine, so axe cannot compute painted
      // colours. This is an honest exclusion, not a pass: colour contrast is
      // verified by the SkillsMemoryDialog theme-token contrast test, which
      // includes the History snippet/message classes.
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
}

beforeEach(() => {
  vi.clearAllMocks()
  mockMemorySettings.mockResolvedValue(settings())
  mockSetMemorySettings.mockImplementation(async (update) =>
    settings({ crossProjectRecallEnabled: update.crossProjectRecallEnabled }),
  )
  mockSessionSearch.mockResolvedValue(searchResponse())
  mockSessionRead.mockResolvedValue(read())
})

describe('SessionHistory accessibility', () => {
  it('has no axe violations in a populated History state outside color contrast', async () => {
    const user = userEvent.setup()
    render(<SessionHistory onOpenSession={vi.fn()} />)
    await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    await user.type(
      screen.getByLabelText('Search retained sessions'),
      'needle',
    )
    await user.click(screen.getByRole('button', { name: 'Search history' }))
    const article = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    await user.click(
      within(article).getByRole('button', { name: 'Read messages' }),
    )
    await screen.findByRole('region', { name: 'Session read' })
    await expectNoRemainingAxeViolations()
  })

  it('supports keyboard search, settings save and reading without a pointer', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    render(<SessionHistory onDirtyChange={onDirtyChange} onOpenSession={vi.fn()} />)
    const checkbox = await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    checkbox.focus()
    await user.keyboard(' ')
    expect(checkbox).toBeChecked()
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    const save = screen.getByRole('button', { name: 'Save memory settings' })
    save.focus()
    await user.keyboard('{Enter}')
    await waitFor(() =>
      expect(mockSetMemorySettings).toHaveBeenCalledWith({
        crossProjectRecallEnabled: true,
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Save memory settings' })).toBeDisabled(),
    )

    const query = screen.getByLabelText('Search retained sessions')
    query.focus()
    await user.keyboard('needle{Enter}')
    await waitFor(() =>
      expect(mockSessionSearch).toHaveBeenCalledWith({
        query: 'needle',
        projectId: null,
      }),
    )
    const article = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    const readButton = within(article).getByRole('button', {
      name: 'Read messages',
    })
    readButton.focus()
    await user.keyboard('{Enter}')
    const readHeading = await screen.findByRole('heading', {
      name: 'Session read: Session one',
    })
    await waitFor(() => expect(readHeading).toHaveFocus())
  })

  it('associates the disabled open reason with the Open session button', async () => {
    mockSessionSearch.mockResolvedValue(
      searchResponse({
        hits: [
          hit({
            projectAvailable: false,
            projectRoot: '/projects/gone',
            projectLabel: 'gone',
          }),
        ],
        redactionCount: 0,
      }),
    )
    const user = userEvent.setup()
    render(<SessionHistory onOpenSession={vi.fn()} />)
    await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    await user.type(
      screen.getByLabelText('Search retained sessions'),
      'needle',
    )
    await user.click(screen.getByRole('button', { name: 'Search history' }))
    const article = await screen.findByRole('article', {
      name: 'Session one in gone',
    })
    const open = within(article).getByRole('button', { name: 'Open session' })
    expect(open).toBeDisabled()
    expect(open).toHaveAccessibleDescription(
      /project folder is unavailable at \/projects\/gone/,
    )
  })
})
