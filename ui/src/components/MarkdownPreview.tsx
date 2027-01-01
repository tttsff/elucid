import { useState, type ReactNode } from 'react'
import ReactMarkdown, { type ExtraProps } from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { openValidatedLink } from '../api'
import { LinkConfirmDialog } from './LinkConfirmDialog'
import { resolveMarkdownPath } from './markdownPaths'
import { MermaidDiagram } from './MermaidDiagram'

export type MarkdownPreviewProps = {
  content: string
  basePath?: string | null
  onOpenProjectLink?: (path: string) => void
  renderProjectImage?: (path: string) => ReactNode
  onError?: (message: string) => void
}

/** Module-level, so a diagram is not remounted and redrawn on every preview render. */
function MarkdownPre({ node, children }: { children?: ReactNode } & ExtraProps) {
  const code = node?.children[0]
  if (code?.type === 'element' && code.tagName === 'code') {
    const classes = code.properties.className
    if (Array.isArray(classes) && classes.includes('language-mermaid')) {
      const text = code.children[0]
      return <MermaidDiagram source={text?.type === 'text' ? text.value : ''} />
    }
  }
  return <pre>{children}</pre>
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
          pre: MarkdownPre,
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
