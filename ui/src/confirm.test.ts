import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ask } from '@tauri-apps/plugin-dialog'
import { confirmAction } from './confirm'

vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: vi.fn() }))

const mockAsk = vi.mocked(ask)

beforeEach(() => {
  vi.clearAllMocks()
})

describe('confirmAction', () => {
  it('uses the native desktop dialog when the Tauri bridge answers', async () => {
    mockAsk.mockResolvedValueOnce(true)
    await expect(confirmAction('Close?')).resolves.toBe(true)
    expect(mockAsk).toHaveBeenCalledWith('Close?', {
      title: 'Elucid',
      kind: 'warning',
      okLabel: 'Confirm',
      cancelLabel: 'Cancel',
    })
    mockAsk.mockResolvedValueOnce(false)
    await expect(confirmAction('Close?')).resolves.toBe(false)
  })

  it('falls back to window.confirm when the bridge is unavailable', async () => {
    mockAsk.mockRejectedValueOnce(new Error('no tauri bridge'))
    const confirm = vi.spyOn(window, 'confirm').mockReturnValueOnce(true)
    await expect(confirmAction('Proceed?')).resolves.toBe(true)
    expect(confirm).toHaveBeenCalledWith('Proceed?')
    confirm.mockReturnValueOnce(false)
    mockAsk.mockRejectedValueOnce(new Error('no tauri bridge'))
    await expect(confirmAction('Proceed?')).resolves.toBe(false)
    confirm.mockRestore()
  })
})
