import type { RemoteApi, RemoteHostView } from './api'

export class RemoteController {
  private readonly api: RemoteApi

  constructor(api: RemoteApi) {
    this.api = api
  }

  pinHost(host: string, algorithm: string, key: string) {
    return this.api.pinHost(host, algorithm, key)
  }

  revokeHost(host: string) {
    return this.api.revokeHost(host)
  }

  status(host: string) {
    return this.api.status(host)
  }

  connect(host: string) {
    return this.api.connect(host)
  }

  list(): Promise<RemoteHostView[]> {
    return this.api.list()
  }
}
