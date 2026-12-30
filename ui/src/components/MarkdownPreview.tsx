import { useState, type ReactNode } from 'react'
import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { openValidatedLink } from '../api'
import { LinkConfirmDialog } from './LinkConfirmDialog'
import { resolveMarkdownPath } from './markdownPaths'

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
