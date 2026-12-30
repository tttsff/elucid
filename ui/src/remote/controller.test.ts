import { describe, expect, it, vi } from 'vitest'
import { RemoteController } from './controller'
import type { RemoteApi } from './api'

describe('RemoteController', () => {
  it('forwards pin, status and revoke operations', async () => {
    const api: RemoteApi = {
      pinHost: vi.fn().mockResolvedValue(undefined),
      revokeHost: vi.fn().mockResolvedValue(undefined),
      status: vi.fn().mockResolvedValueOnce(true).mockResolvedValueOnce(false),
      connect: vi.fn().mockResolvedValue(undefined),
      list: vi.fn().mockResolvedValue([{ host: 'example.test', paired: true }]),
    }
    const controller = new RemoteController(api)
    await controller.pinHost('example.test', 'ssh-ed25519', 'key')
    await expect(controller.status('example.test')).resolves.toBe(true)
    await controller.connect('example.test')
    await controller.revokeHost('example.test')
    await expect(controller.status('example.test')).resolves.toBe(false)
    expect(api.pinHost).toHaveBeenCalledWith('example.test', 'ssh-ed25519', 'key')
    expect(api.connect).toHaveBeenCalledWith('example.test')
    expect(api.revokeHost).toHaveBeenCalledWith('example.test')
    await expect(controller.list()).resolves.toEqual([
      { host: 'example.test', paired: true },
    ])
  })
})
