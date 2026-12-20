import type { ApiAddressClass } from './types'

export function errorMessage(error: unknown, fallback: string): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return fallback
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`
  return `${(bytes / (1024 * 1024)).toFixed(2)} MiB`
}

export function formatTimestamp(milliseconds: number): string {
  try {
    return new Intl.DateTimeFormat(undefined, {
      dateStyle: 'short',
      timeStyle: 'medium',
    }).format(new Date(milliseconds))
  } catch {
    return new Date(milliseconds).toLocaleString()
  }
}

export function statusTone(status: number | null): 'ok' | 'redirect' | 'error' | 'none' {
  if (status === null) return 'none'
  if (status >= 200 && status < 300) return 'ok'
  if (status >= 300 && status < 400) return 'redirect'
  return 'error'
}

export function addressClassLabel(value: ApiAddressClass): string {
  switch (value) {
    case 'public':
      return 'public internet'
    case 'private':
      return 'private network'
    case 'loopback':
      return 'loopback'
    case 'shared':
      return 'shared address space'
  }
}
