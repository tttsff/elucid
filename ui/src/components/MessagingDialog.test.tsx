import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { tauriMessagingApi, type MessagingStatusView } from '../messaging/api'
import { MessagingDialog } from './MessagingDialog'

vi.mock('../messaging/api', () => ({
  tauriMessagingApi: {
    status: vi.fn(),
    savePlatform: vi.fn(),
    setEnabled: vi.fn(),
    restart: vi.fn(),
    decidePairing: vi.fn(),
    revokeUser: vi.fn(),
  },
}))

const mockApi = vi.mocked(tauriMessagingApi)

function baseStatus(
  overrides: Partial<MessagingStatusView> = {},
): MessagingStatusView {
  return {
    enabled: false,
    running: false,
    platforms: [
      {
        id: 'telegram',
        label: 'Telegram',
        description: 'Chat through a Telegram bot.',
        setupUrl: 'https://t.me/BotFather',
        trustedInbound: false,
        fields: [
          {
            key: 'bot_token',
            label: 'Bot token',
            placeholder: '123:ABC',
            secret: true,
            required: true,
            help: 'Create a bot with BotFather.',
          },
          {
            key: 'allowed_users',
            label: 'Allowed Telegram user IDs',
            placeholder: '123',
            secret: false,
            required: false,
            help: 'Optional.',
          },
        ],
        enabled: false,
        configured: false,
        running: false,
        state: 'stopped',
        detail: null,
        lastError: null,
        lastEventAtMs: null,
        settings: {},
        secretsSaved: {},
      },
    ],
    pairing: {
      pending: [
        {
          code: 'ABCD2345',
          platform: 'telegram',
          platformLabel: 'Telegram',
          userId: '42',
          userName: 'alice',
          conversationId: '42',
          createdAtMs: 1,
          expiresAtMs: 2,
        },
      ],
      allowed: [],
    },
    logs: [],
    ...overrides,
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  mockApi.status.mockResolvedValue(baseStatus())
  mockApi.setEnabled.mockResolvedValue(
    baseStatus({ enabled: true, running: true }),
  )
  mockApi.decidePairing.mockResolvedValue(
    baseStatus({
      enabled: true,
      running: true,
      pairing: { pending: [], allowed: [] },
    }),
  )
  mockApi.savePlatform.mockResolvedValue(
    baseStatus({
      platforms: [
        {
          ...baseStatus().platforms[0],
          enabled: true,
          configured: true,
          secretsSaved: { bot_token: true },
        },
      ],
    }),
  )
})

describe('MessagingDialog', () => {
  it('starts the gateway and approves a pending pairing', async () => {
    const user = userEvent.setup()
    render(<MessagingDialog open onOpenChange={vi.fn()} />)
    expect(await screen.findByRole('article', { name: 'Platform Telegram' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Start gateway' }))
    await waitFor(() => expect(mockApi.setEnabled).toHaveBeenCalledWith(true))
    const pending = screen.getByRole('region', { name: 'Pending pairings' })
    await user.click(within(pending).getByRole('button', { name: 'Approve alice' }))
    await waitFor(() =>
      expect(mockApi.decidePairing).toHaveBeenCalledWith('ABCD2345', true),
    )
  })

  it('saves a platform token and enabled state', async () => {
    const user = userEvent.setup()
    render(<MessagingDialog open onOpenChange={vi.fn()} />)
    const card = await screen.findByRole('article', { name: 'Platform Telegram' })
    await user.type(within(card).getByLabelText(/Bot token/), '123:secret')
    await user.click(within(card).getByLabelText('Enable Telegram'))
    await user.click(within(card).getByRole('button', { name: 'Save Telegram' }))
    await waitFor(() =>
      expect(mockApi.savePlatform).toHaveBeenCalledWith('telegram', {
        enabled: true,
        settings: {
          bot_token: '123:secret',
          allowed_users: '',
        },
      }),
    )
  })
})
