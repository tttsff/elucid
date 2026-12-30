import { invoke } from '@tauri-apps/api/core'

export type RemoteHostView = {
  host: string
  paired: boolean
}

export type RemoteApi = {
  pinHost: (host: string, algorithm: string, key: string) => Promise<void>
  revokeHost: (host: string) => Promise<void>
  status: (host: string) => Promise<boolean>
  connect: (host: string) => Promise<void>
  list: () => Promise<RemoteHostView[]>
}

export const tauriRemoteApi: RemoteApi = {
  pinHost: (host, algorithm, key) =>
    invoke<void>('pin_remote_host', { host, algorithm, key }),
  revokeHost: (host) => invoke<void>('revoke_remote_host', { host }),
  status: (host) => invoke<boolean>('remote_status', { host }),
  connect: (host) => invoke<void>('connect_remote_host', { host }),
  list: () => invoke<RemoteHostView[]>('list_remote_hosts'),
}
