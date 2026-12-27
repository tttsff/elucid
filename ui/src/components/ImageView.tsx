import { useEffect, useState } from 'react'
import { mediaOpen, mediaRead, mediaRevoke } from '../api'

function dataUrl(mime: string, bytes: number[]): string {
  let binary = ''
  for (let index = 0; index < bytes.length; index += 8192) {
    binary += String.fromCharCode(...bytes.slice(index, index + 8192))
  }
  return `data:${mime};base64,${btoa(binary)}`
}

export function ImageView({ path, onError }: { path: string; onError?: (error: string) => void }) {
  const [src, setSrc] = useState<string | null>(null)
  const [token, setToken] = useState<string | null>(null)

  useEffect(() => {
    let active = true
    let openedToken: string | null = null
    setSrc(null)
    void (async () => {
      try {
        const opened = await mediaOpen(path)
        openedToken = opened.token
        if (!active) return
        setToken(opened.token)
        const bytes = await mediaRead(opened.token)
        if (active) setSrc(dataUrl(opened.mime, bytes))
      } catch (cause) {
        if (active) onError?.(cause instanceof Error ? cause.message : String(cause))
      }
    })()
    return () => {
      active = false
      if (openedToken) void mediaRevoke(openedToken)
    }
  }, [path, onError])

  return src ? <img src={src} alt={path} data-media-token={token ?? undefined} /> : null
}
