import { lazy, memo, Suspense } from 'react'

const MarkdownPreview = lazy(() =>
  import('./MarkdownPreview').then((module) => ({ default: module.MarkdownPreview })),
)

const imageAlt = (path: string) => <code>{path}</code>

/**
 * A finished reply, formatted. Memoized because the transcript re-renders on
 * every composer keystroke; the plain text shows until the formatter loads.
 */
export const AgentReply = memo(function AgentReply({ content }: { content: string }) {
  return (
    <Suspense fallback={<span className="agent-reply-plain">{content}</span>}>
      <MarkdownPreview content={content} renderProjectImage={imageAlt} />
    </Suspense>
  )
})
