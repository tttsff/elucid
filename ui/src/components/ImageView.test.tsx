import { render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { ImageView } from './ImageView'
import { mediaOpen, mediaRead, mediaRevoke } from '../api'
import { mediaContextMenu } from '../agent/media'

vi.mock('../api', () => ({
  mediaOpen: vi.fn(),
  mediaRead: vi.fn(),
  mediaRevoke: vi.fn(),
  mediaRevokeProject: vi.fn(),
}))

const png = [0x89, 0x50, 0x4e, 0x47]

describe('ImageView', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(mediaOpen).mockResolvedValue({
      token: 'media-1',
      mime: 'image/png',
      width: 1,
      height: 1,
      frames: 1,
      size: png.length,
    })
    vi.mocked(mediaRead).mockResolvedValue(png)
    vi.mocked(mediaRevoke).mockResolvedValue(true)
  })

  it('loads a local data URL and revokes on unmount', async () => {
    const { unmount } = render(<ImageView path="src/a.png" />)
    const image = await screen.findByRole('img', { name: 'src/a.png' })
    expect(image.getAttribute('src')).toMatch(/^data:image\/png;base64,/)
    expect(mediaOpen).toHaveBeenCalledWith('src/a.png')
    unmount()
    await waitFor(() => expect(mediaRevoke).toHaveBeenCalledWith('media-1'))
  })

  it('registers Open image without auto-running it', async () => {
    const opened: string[] = []
    const listener = (event: Event) => opened.push((event as CustomEvent).detail.path)
    window.addEventListener('elucid:open-image', listener)
    expect(opened).toEqual([])
    await mediaContextMenu.executeForSource('media.open-image', { path: 'src/a.png' })
    expect(opened).toEqual(['src/a.png'])
    expect(await mediaContextMenu.executeForSource('media.open-image', { path: 'src/a.txt' })).toBe(false)
    window.removeEventListener('elucid:open-image', listener)
  })
})
