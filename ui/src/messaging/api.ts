import { invoke } from '@tauri-apps/api/core'

export type MessagingFieldSpec = {
  key: string
  label: string
  placeholder: string
  secret: boolean
  required: boolean
  help: string
}

export type MessagingPlatformView = {
  id: string
  label: string
  description: string
  setupUrl: string
  trustedInbound: boolean
  fields: MessagingFieldSpec[]
  enabled: boolean
  configured: boolean
  running: boolean
  state: string
  detail: string | null
  lastError: string | null
  lastEventAtMs: number | null
  settings: Record<string, string>
  secretsSaved: Record<string, boolean>
}

export type PendingPairingView = {
  code: string
  platform: string
  platformLabel: string
  userId: string
  userName: string
  conversationId: string
  createdAtMs: number
  expiresAtMs: number
}

export type AllowedUserView = {
  platform: string
  platformLabel: string
  userId: string
  userName: string
  approvedAtMs: number
}

export type MessagingLogView = {
  atMs: number
  platform: string
  level: string
  message: string
}

export type MessagingStatusView = {
  enabled: boolean
  running: boolean
  platforms: MessagingPlatformView[]
  pairing: {
    pending: PendingPairingView[]
    allowed: AllowedUserView[]
  }
  logs: MessagingLogView[]
}

export type MessagingPlatformInput = {
  enabled: boolean
  settings: Record<string, string>
}

export type MessagingApi = {
  status: () => Promise<MessagingStatusView>
  savePlatform: (
    platform: string,
    input: MessagingPlatformInput,
  ) => Promise<MessagingStatusView>
  setEnabled: (enabled: boolean) => Promise<MessagingStatusView>
  restart: () => Promise<MessagingStatusView>
  decidePairing: (
    code: string,
    approve: boolean,
  ) => Promise<MessagingStatusView>
  revokeUser: (
    platform: string,
    userId: string,
  ) => Promise<MessagingStatusView>
}

export const tauriMessagingApi: MessagingApi = {
  status: () => invoke<MessagingStatusView>('messaging_status'),
  savePlatform: (platform, input) =>
    invoke<MessagingStatusView>('messaging_save_platform', {
      platform,
      input,
    }),
  setEnabled: (enabled) =>
    invoke<MessagingStatusView>('messaging_set_enabled', { enabled }),
  restart: () => invoke<MessagingStatusView>('messaging_restart'),
  decidePairing: (code, approve) =>
    invoke<MessagingStatusView>('messaging_decide_pairing', { code, approve }),
  revokeUser: (platform, userId) =>
    invoke<MessagingStatusView>('messaging_revoke_user', {
      platform,
      userId,
    }),
}
