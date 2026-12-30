import { useState, type ReactNode } from 'react'
import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { openValidatedLink } from '../api'
import { LinkConfirmDialog } from './LinkConfirmDialog'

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

export type MarkdownPreviewProps = {
  content: string
  basePath?: string | null
  onOpenProjectLink?: (path: string) => void
  renderProjectImage?: (path: string) => ReactNode
  onError?: (message: string) => void
}

export function MarkdownPreview({
  content,
  basePath,
  onOpenProjectLink,
  renderProjectImage,
  onError,
}: MarkdownPreviewProps) {
  const [pending, setPending] = useState<string | null>(null)
  return (
    <div className="markdown-preview">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        skipHtml
        components={{
          a: ({ href, children }) => {
            const target = href ?? ''
            if (target.startsWith('http://') || target.startsWith('https://')) {
              return (
                <a
                  href={target}
                  onClick={(event) => {
                    event.preventDefault()
                    setPending(target)
                  }}
                >
                  {children}
                </a>
              )
            }
            const resolved = resolveMarkdownPath(target, basePath)
            return (
              <a
                href={href}
                onClick={(event) => {
                  event.preventDefault()
                  if (resolved) onOpenProjectLink?.(resolved)
                }}
              >
                {children}
              </a>
            )
          },
          img: ({ src, alt }) => {
            const target = src ?? ''
            if (/^(https?:|data:)/.test(target)) {
              onError?.(`Blocked remote image: ${target}`)
              return null
            }
            const resolved = resolveMarkdownPath(target, basePath)
            if (resolved && renderProjectImage) {
              return renderProjectImage(resolved)
            }
            return <img src={src} alt={alt ?? ''} />
          },
        }}
      >
        {content}
      </ReactMarkdown>
      {pending ? (
        <LinkConfirmDialog
          url={pending}
          onCancel={() => setPending(null)}
          onConfirm={() => {
            const target = pending
            setPending(null)
            void openValidatedLink(target).catch((error) =>
              onError?.(error instanceof Error ? error.message : String(error)),
            )
          }}
        />
      ) : null}
    </div>
  )
}
