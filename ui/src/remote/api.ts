import { invoke } from '@tauri-apps/api/core'

export type RemoteApi = {
  pinHost: (host: string, algorithm: string, key: string) => Promise<void>
  revokeHost: (host: string) => Promise<void>
  status: (host: string) => Promise<boolean>
}

export const tauriRemoteApi: RemoteApi = {
  pinHost: (host, algorithm, key) =>
    invoke<void>('pin_remote_host', { host, algorithm, key }),
  revokeHost: (host) => invoke<void>('revoke_remote_host', { host }),
  status: (host) => invoke<boolean>('remote_status', { host }),
}
