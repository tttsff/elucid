import {
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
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
  SessionReadMessage,
  SessionSearchHit,
  SessionSearchResponse,
} from '../types'
import {
  SessionHistory,
  type SessionHistoryProps,
} from './SessionHistory'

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
const OTHER_ROOT = '/projects/other'
const NOW = 1_700_000_000_000

function baseSettings(
  overrides: Partial<MemorySettings> = {},
): MemorySettings {
  return {
    crossProjectRecallEnabled: false,
    crossProjectRecallDefault: false,
    crossProjectRecallSettingKey: 'memory.recall.cross_project.v1',
    crossProjectRecallRequiresExplicitAllProjects: true,
    crossProjectRecallWarning:
      'Agent cross-project session recall is off by default. When enabled, the agent must still pass all_projects explicitly, and excerpts from other projects may be sent to the selected remote model and, if web access is enabled, through existing web/search tools. The user-driven History search is not gated by this setting.',
    historySearchGated: false,
    ...overrides,
  }
}

function baseHit(
  overrides: Partial<SessionSearchHit> = {},
): SessionSearchHit {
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

function baseSearchResponse(
  overrides: Partial<SessionSearchResponse> = {},
): SessionSearchResponse {
  return {
    hits: [baseHit()],
    redactionCount: 1,
    ...overrides,
  }
}

function baseReadMessage(
  overrides: Partial<SessionReadMessage> = {},
): SessionReadMessage {
  return {
    messageId: 'message-1',
    role: 'user',
    content: 'First message content.',
    truncated: false,
    redactionCount: 1,
    createdAtMs: NOW,
    ...overrides,
  }
}

function baseRead(overrides: Partial<SessionRead> = {}): SessionRead {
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
    total: 2,
    hasMore: false,
    redactionCount: 2,
    messages: [
      baseReadMessage(),
      baseReadMessage({
        messageId: 'message-2',
        role: 'assistant',
        content: 'Assistant reply content.',
        redactionCount: 1,
      }),
    ],
    ...overrides,
  }
}

async function showHistory(props: SessionHistoryProps = {}) {
  const result = render(<SessionHistory {...props} />)
  await screen.findByRole('checkbox', {
    name: 'Enable agent cross-project recall',
  })
  return result
}

async function searchHistory(query = 'needle') {
  const user = userEvent.setup()
  await user.type(
    screen.getByLabelText('Search retained sessions'),
    query,
  )
  await user.click(screen.getByRole('button', { name: 'Search history' }))
}

beforeEach(() => {
  vi.clearAllMocks()
  mockMemorySettings.mockResolvedValue(baseSettings())
  mockSetMemorySettings.mockImplementation(async (update) =>
    baseSettings({
      crossProjectRecallEnabled: update.crossProjectRecallEnabled,
    }),
  )
  mockSessionSearch.mockResolvedValue(baseSearchResponse())
  mockSessionRead.mockResolvedValue(baseRead())
})

describe('SessionHistory', () => {
  it('shows the off-by-default recall setting, warning and metadata, and saves with dirty tracking', async () => {
    const user = userEvent.setup()
    const onDirtyChange = vi.fn()
    const warning =
      'Agent cross-project session recall is off by default. Enabling it can send excerpts from other projects to a remote model and through enabled web tools. User History is not gated by this setting.'
    mockMemorySettings.mockResolvedValue(
      baseSettings({ crossProjectRecallWarning: warning }),
    )
    const { unmount } = await showHistory({ onDirtyChange })
    const checkbox = screen.getByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    expect(checkbox).not.toBeChecked()
    expect(
      screen.getByRole('note', { name: 'Cross-project recall warning' }),
    ).toHaveTextContent(warning)
    const settingsSection = screen.getByRole('region', {
      name: 'Agent cross-project recall setting',
    })
    expect(
      within(settingsSection).getByText('Setting key').closest('div'),
    ).toHaveTextContent('memory.recall.cross_project.v1')
    expect(
      within(settingsSection)
        .getByText('Requires explicit all_projects')
        .closest('div'),
    ).toHaveTextContent('Yes')
    expect(
      within(settingsSection)
        .getByText('History search gated by this setting')
        .closest('div'),
    ).toHaveTextContent('No')
    expect(
      within(settingsSection).getByText('Default').closest('div'),
    ).toHaveTextContent('Disabled')
    expect(
      screen.getByLabelText('Search retained sessions'),
    ).toBeEnabled()
    expect(
      screen.getByRole('button', { name: 'Search history' }),
    ).toBeEnabled()
    expect(
      screen.getByRole('button', { name: 'Save memory settings' }),
    ).toBeDisabled()

    await user.click(checkbox)
    expect(checkbox).toBeChecked()
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(true))
    await user.click(
      screen.getByRole('button', { name: 'Save memory settings' }),
    )
    await waitFor(() =>
      expect(mockSetMemorySettings).toHaveBeenCalledWith({
        crossProjectRecallEnabled: true,
      }),
    )
    await waitFor(() =>
      expect(screen.getByRole('status')).toHaveTextContent(
        'Memory settings saved.',
      ),
    )
    await waitFor(() => expect(onDirtyChange).toHaveBeenLastCalledWith(false))
    await waitFor(() => expect(checkbox).toHaveFocus())
    unmount()
    expect(onDirtyChange).toHaveBeenLastCalledWith(false)
  })

  it('surfaces a memory settings load error while History search remains available', async () => {
    const user = userEvent.setup()
    mockMemorySettings.mockRejectedValueOnce(
      new Error('settings store unavailable'),
    )
    mockSessionSearch.mockResolvedValue(baseSearchResponse())
    render(<SessionHistory />)
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Memory settings could not be loaded: settings store unavailable',
    )
    expect(
      screen.queryByRole('checkbox', {
        name: 'Enable agent cross-project recall',
      }),
    ).toBeNull()

    await searchHistory()
    await waitFor(() =>
      expect(mockSessionSearch).toHaveBeenCalledWith({
        query: 'needle',
        projectId: null,
      }),
    )
    expect(
      await screen.findByRole('article', {
        name: 'Session one in demo',
      }),
    ).toBeInTheDocument()

    await user.click(
      screen.getByRole('button', { name: 'Retry memory settings' }),
    )
    await screen.findByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
  })

  it('shows memory settings save errors, keeps the draft and focuses the error', async () => {
    const user = userEvent.setup()
    mockSetMemorySettings.mockRejectedValueOnce(
      new Error('settings store unavailable'),
    )
    await showHistory()
    const checkbox = screen.getByRole('checkbox', {
      name: 'Enable agent cross-project recall',
    })
    await user.click(checkbox)
    await user.click(
      screen.getByRole('button', { name: 'Save memory settings' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Memory settings save failed: settings store unavailable',
    )
    await waitFor(() => expect(alert).toHaveFocus())
    expect(checkbox).toBeChecked()
    expect(
      screen.getByRole('button', { name: 'Save memory settings' }),
    ).toBeEnabled()
  })

  it('searches all projects, shows labels, snippets and counts, and filters by opaque project id', async () => {
    const user = userEvent.setup()
    const demoHit = baseHit({
      messageId: 'message-demo',
      sessionTitle: 'Demo session',
      projectId: 'prj_demo',
      projectLabel: 'demo',
      projectRoot: PROJECT_ROOT,
      snippet: 'Demo snippet mentioning needle.',
      redactionCount: 2,
    })
    const otherHit = baseHit({
      messageId: 'message-other',
      sessionId: 'session-other',
      sessionTitle: 'Other session',
      projectId: 'prj_other',
      projectLabel: 'other',
      projectRoot: OTHER_ROOT,
      snippet: 'Other snippet mentioning needle.',
      redactionCount: 1,
    })
    mockSessionSearch.mockImplementation(async (request) =>
      request.projectId === 'prj_demo'
        ? { hits: [demoHit], redactionCount: 2 }
        : { hits: [demoHit, otherHit], redactionCount: 3 },
    )
    await showHistory()
    await searchHistory()
    await waitFor(() =>
      expect(mockSessionSearch).toHaveBeenNthCalledWith(1, {
        query: 'needle',
        projectId: null,
      }),
    )
    const demoArticle = await screen.findByRole('article', {
      name: 'Demo session in demo',
    })
    expect(demoArticle).toHaveTextContent(
      'Demo snippet mentioning needle.',
    )
    expect(demoArticle).toHaveTextContent('2 redactions')
    expect(demoArticle).toHaveTextContent('demo')
    expect(demoArticle).toHaveTextContent('Date')
    expect(
      screen.getByText(/2 hits · 3 redactions across titles and snippets/),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('article', { name: 'Other session in other' }),
    ).toBeInTheDocument()
    const filter = screen.getByLabelText('Project filter')
    expect(
      within(filter).getByRole('option', {
        name: `${'demo'} — ${PROJECT_ROOT}`,
      }),
    ).toBeInTheDocument()
    expect(
      within(filter).getByRole('option', {
        name: `other — ${OTHER_ROOT}`,
      }),
    ).toBeInTheDocument()

    await user.selectOptions(filter, 'prj_demo')
    await user.click(screen.getByRole('button', { name: 'Search history' }))
    await waitFor(() =>
      expect(mockSessionSearch).toHaveBeenNthCalledWith(2, {
        query: 'needle',
        projectId: 'prj_demo',
      }),
    )
    await waitFor(() =>
      expect(
        screen.queryByRole('article', { name: 'Other session in other' }),
      ).toBeNull(),
    )
    expect(
      screen.getByRole('article', { name: 'Demo session in demo' }),
    ).toBeInTheDocument()
  })

  it('shows search errors and leaves the query and search controls available', async () => {
    const user = userEvent.setup()
    mockSessionSearch.mockRejectedValueOnce(
      new Error('the retained-session search could not run'),
    )
    await showHistory()
    const input = screen.getByLabelText('Search retained sessions')
    await user.type(input, 'needle')
    await user.click(screen.getByRole('button', { name: 'Search history' }))
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Session history search failed: the retained-session search could not run',
    )
    await waitFor(() => expect(alert).toHaveFocus())
    expect(input).toHaveAttribute('aria-invalid', 'true')
    expect(input.getAttribute('aria-describedby')).toContain(alert.id)
    expect(
      screen.getByRole('button', { name: 'Search history' }),
    ).toBeEnabled()
  })

  it('reads bounded session pages with content, truncation and redaction counts, and returns focus on close', async () => {
    const user = userEvent.setup()
    mockSessionSearch.mockResolvedValue(baseSearchResponse())
    mockSessionRead.mockResolvedValueOnce(
      baseRead({
        total: 2,
        hasMore: false,
        redactionCount: 4,
        messages: [
          baseReadMessage({ content: 'First message content.' }),
          baseReadMessage({
            messageId: 'message-2',
            role: 'assistant',
            content: 'Second message content.',
            truncated: true,
            redactionCount: 3,
          }),
        ],
      }),
    )
    await showHistory()
    await searchHistory()
    const hit = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    const readTrigger = within(hit).getByRole('button', {
      name: 'Read messages',
    })
    await user.click(readTrigger)
    await waitFor(() =>
      expect(mockSessionRead).toHaveBeenCalledWith({
        sessionId: 'session-1',
      }),
    )
    const readPanel = await screen.findByRole('region', {
      name: 'Session read',
    })
    expect(readPanel).toHaveTextContent('Session read: Session one')
    expect(viewText(readPanel, 'First message content.')).toBeInTheDocument()
    expect(viewText(readPanel, 'Second message content.')).toBeInTheDocument()
    expect(within(readPanel).getByText('Truncated')).toBeInTheDocument()
    expect(
      within(readPanel).getByText(/redacted and then truncated/),
    ).toBeInTheDocument()
    expect(
      within(readPanel)
        .getByText('Redactions (title and this page)')
        .closest('div'),
    ).toHaveTextContent('4')
    expect(readPanel).toHaveTextContent('2 of 2')
    const heading = within(readPanel).getByRole('heading', {
      name: 'Session read: Session one',
    })
    await waitFor(() => expect(heading).toHaveFocus())

    await user.click(
      within(readPanel).getByRole('button', { name: 'Close session read' }),
    )
    expect(
      screen.queryByRole('region', { name: 'Session read' }),
    ).toBeNull()
    await waitFor(() => expect(readTrigger).toHaveFocus())
  })

  it('pages a bounded session read forward and back', async () => {
    const user = userEvent.setup()
    const firstPage = Array.from({ length: 20 }, (_, index) =>
      baseReadMessage({
        messageId: `message-${index}`,
        role: index % 2 === 0 ? 'user' : 'assistant',
        content: `Page one message ${index}.`,
      }),
    )
    mockSessionSearch.mockResolvedValue(baseSearchResponse())
    mockSessionRead
      .mockResolvedValueOnce(
        baseRead({
          messages: firstPage,
          offset: 0,
          limit: 20,
          total: 40,
          hasMore: true,
          redactionCount: 20,
        }),
      )
      .mockResolvedValueOnce(
        baseRead({
          messages: [
            baseReadMessage({
              messageId: 'message-20',
              content: 'Page two message.',
            }),
          ],
          offset: 20,
          limit: 20,
          total: 40,
          hasMore: false,
          redactionCount: 1,
        }),
      )
      .mockResolvedValueOnce(
        baseRead({
          messages: firstPage,
          offset: 0,
          limit: 20,
          total: 40,
          hasMore: true,
          redactionCount: 20,
        }),
      )
    await showHistory()
    await searchHistory()
    const hit = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    await user.click(
      within(hit).getByRole('button', { name: 'Read messages' }),
    )
    const readPanel = await screen.findByRole('region', {
      name: 'Session read',
    })
    await user.click(
      within(readPanel).getByRole('button', { name: 'Next messages' }),
    )
    await waitFor(() =>
      expect(mockSessionRead).toHaveBeenNthCalledWith(2, {
        sessionId: 'session-1',
        offset: 20,
        limit: 20,
      }),
    )
    await waitFor(() =>
      expect(
        viewText(
          screen.getByRole('region', { name: 'Session read' }),
          'Page two message.',
        ),
      ).toBeInTheDocument(),
    )
    await user.click(
      screen.getByRole('button', { name: 'Previous messages' }),
    )
    await waitFor(() =>
      expect(mockSessionRead).toHaveBeenNthCalledWith(3, {
        sessionId: 'session-1',
        offset: 0,
        limit: 20,
      }),
    )
  })

  it('surfaces session read errors without removing the search results', async () => {
    const user = userEvent.setup()
    mockSessionSearch.mockResolvedValue(baseSearchResponse())
    mockSessionRead.mockRejectedValueOnce(
      new Error(
        'the session is no longer available; it may have been pruned or deleted',
      ),
    )
    await showHistory()
    await searchHistory()
    const hit = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    await user.click(
      within(hit).getByRole('button', { name: 'Read messages' }),
    )
    const alert = await screen.findByRole('alert')
    expect(alert).toHaveTextContent(
      'Session read failed: the session is no longer available',
    )
    await waitFor(() => expect(alert).toHaveFocus())
    expect(
      screen.queryByRole('region', { name: 'Session read' }),
    ).toBeNull()
    expect(
      screen.getByRole('article', { name: 'Session one in demo' }),
    ).toBeInTheDocument()
  })

  it('opens a session through the parent callback and disables unavailable project opens with a reason', async () => {
    const user = userEvent.setup()
    const onOpenSession = vi.fn()
    const available = baseHit({
      messageId: 'message-available',
      sessionId: 'session-available',
      sessionTitle: 'Available session',
      projectLabel: 'demo',
      projectRoot: PROJECT_ROOT,
      projectAvailable: true,
    })
    const unavailable = baseHit({
      messageId: 'message-unavailable',
      sessionId: 'session-unavailable',
      sessionTitle: 'Unavailable session',
      projectLabel: 'other',
      projectRoot: OTHER_ROOT,
      projectAvailable: false,
    })
    const noRoot = baseHit({
      messageId: 'message-no-root',
      sessionId: 'session-no-root',
      sessionTitle: 'No-root session',
      projectLabel: 'unknown',
      projectRoot: undefined,
      projectAvailable: true,
    })
    mockSessionSearch.mockResolvedValue({
      hits: [available, unavailable, noRoot],
      redactionCount: 0,
    })
    await showHistory({ onOpenSession })
    await searchHistory()

    const availableArticle = await screen.findByRole('article', {
      name: 'Available session in demo',
    })
    const availableOpen = within(availableArticle).getByRole('button', {
      name: 'Open session',
    })
    expect(availableOpen).toBeEnabled()
    await user.click(availableOpen)
    expect(onOpenSession).toHaveBeenCalledWith(
      'session-available',
      PROJECT_ROOT,
    )

    const unavailableArticle = screen.getByRole('article', {
      name: 'Unavailable session in other',
    })
    const unavailableOpen = within(unavailableArticle).getByRole('button', {
      name: 'Open session',
    })
    expect(unavailableOpen).toBeDisabled()
    expect(unavailableOpen).toHaveAccessibleDescription(
      /project folder is unavailable at \/projects\/other/,
    )
    expect(unavailableArticle).toHaveTextContent(
      /project folder is unavailable at \/projects\/other/,
    )
    expect(
      within(unavailableArticle).getByRole('button', {
        name: 'Read messages',
      }),
    ).toBeEnabled()

    const noRootArticle = screen.getByRole('article', {
      name: 'No-root session in unknown',
    })
    const noRootOpen = within(noRootArticle).getByRole('button', {
      name: 'Open session',
    })
    expect(noRootOpen).toBeDisabled()
    expect(noRootOpen).toHaveAccessibleDescription(
      /project folder location was not recorded/,
    )
  })

  it('explains that opening is unavailable when no parent callback is wired', async () => {
    mockSessionSearch.mockResolvedValue(baseSearchResponse())
    await showHistory()
    await searchHistory()
    const article = await screen.findByRole('article', {
      name: 'Session one in demo',
    })
    const open = within(article).getByRole('button', {
      name: 'Open session',
    })
    expect(open).toBeDisabled()
    expect(open).toHaveAccessibleDescription(
      /Opening a session is not available in this build/,
    )
  })

  it('does not render hit snippets, titles or read content as HTML', async () => {
    const script = '<script>window.__historyPwned = true</script>'
    const image = '<img src=x onerror="window.__historyPwned = true">'
    mockSessionSearch.mockResolvedValue({
      hits: [
        baseHit({
          sessionTitle: `Unsafe ${script}`,
          snippet: `Snippet ${script} ${image}`,
        }),
      ],
      redactionCount: 0,
    })
    mockSessionRead.mockResolvedValue(
      baseRead({
        sessionTitle: `Unsafe ${script}`,
        messages: [baseReadMessage({ content: `Message ${image}` })],
      }),
    )
    const user = userEvent.setup()
    await showHistory()
    await searchHistory()
    const hit = await screen.findByRole('article', {
      name: /Unsafe/,
    })
    expect(hit).toHaveTextContent(script)
    expect(document.querySelector('script')).toBeNull()
    expect(document.querySelector('img')).toBeNull()
    expect(
      (globalThis as { __historyPwned?: boolean }).__historyPwned,
    ).toBeUndefined()
    await user.click(
      within(hit).getByRole('button', { name: 'Read messages' }),
    )
    const readPanel = await screen.findByRole('region', {
      name: 'Session read',
    })
    expect(readPanel).toHaveTextContent(`Message ${image}`)
    expect(document.querySelector('script')).toBeNull()
    expect(document.querySelector('img')).toBeNull()
    expect(
      (globalThis as { __historyPwned?: boolean }).__historyPwned,
    ).toBeUndefined()
  })
})

function viewText(container: HTMLElement, text: string) {
  return within(container).getByText(text)
}
