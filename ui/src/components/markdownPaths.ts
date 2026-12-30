export function isMdxPath(path: string): boolean {
  return path.toLowerCase().endsWith('.mdx')
}

export function isMarkdownPath(path: string): boolean {
  const lower = path.toLowerCase()
  return lower.endsWith('.md') || lower.endsWith('.mdx')
}

function directoryOf(path: string): string {
  const index = path.lastIndexOf('/')
  return index < 0 ? '' : path.slice(0, index)
}

/**
 * Resolve a Markdown link or image target to a project-relative path.
 * External URLs, data URLs and pure anchors return null. `..` segments are
 * collapsed; targets that escape the project root return null.
 */
export function resolveMarkdownPath(
  target: string,
  basePath?: string | null,
): string | null {
  const trimmed = target.trim()
  if (!trimmed || trimmed.startsWith('#')) return null
  if (/^[a-z][a-z0-9+.-]*:/i.test(trimmed) || trimmed.startsWith('//')) return null
  const withoutSuffix = trimmed.split(/[?#]/, 1)[0] ?? ''
  if (!withoutSuffix) return null
  const base = withoutSuffix.startsWith('/')
    ? []
    : (basePath ? directoryOf(basePath) : '').split('/').filter(Boolean)
  const segments = withoutSuffix.startsWith('/')
    ? withoutSuffix.slice(1).split('/')
    : withoutSuffix.split('/')
  const resolved: string[] = [...base]
  for (const segment of segments) {
    if (!segment || segment === '.') continue
    if (segment === '..') {
      if (resolved.length === 0) return null
      resolved.pop()
      continue
    }
    resolved.push(segment)
  }
  if (resolved.length === 0) return null
  return resolved.join('/')
}
