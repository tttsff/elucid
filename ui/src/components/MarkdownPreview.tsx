import { useState } from 'react'
import ReactMarkdown from 'react-markdown'
import remarkGfm from 'remark-gfm'
import { openValidatedLink } from '../api'
import { LinkConfirmDialog } from './LinkConfirmDialog'

export function isMdxPath(path: string): boolean {
  return path.toLowerCase().endsWith('.mdx')
}

export function MarkdownPreview({
  content,
  onOpenProjectLink,
  onError,
}: {
  content: string
  onOpenProjectLink?: (path: string) => void
  onError?: (message: string) => void
}) {
  const [pending, setPending] = useState<string | null>(null)
  return (
    <div className="markdown-preview">
      {isMdxPath('preview.mdx') ? null : null}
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
            return (
              <a
                href={target}
                onClick={(event) => {
                  event.preventDefault()
                  onOpenProjectLink?.(target)
                }}
              >
                {children}
              </a>
            )
          },
          img: ({ src, alt }) => {
            if (src && /^(https?:|data:)/.test(src)) {
              onError?.(`Blocked remote image: ${src}`)
              return null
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
