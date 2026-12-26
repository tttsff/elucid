export function normalizeRelativePath(path: string): string | null {
  if (!path || path.startsWith('/') || path.startsWith('\\') || path.includes('\\')) {
    return null
  }
  const parts = path.split('/')
  if (parts.some((part) => !part || part === '.' || part === '..')) return null
  return parts.join('/')
}

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const digest = await globalThis.crypto.subtle.digest('SHA-256', bytes.buffer as ArrayBuffer)
  return [...new Uint8Array(digest)]
    .map((byte) => byte.toString(16).padStart(2, '0'))
    .join('')
}

export function bytesFromText(text: string): Uint8Array {
  return new TextEncoder().encode(text)
}
