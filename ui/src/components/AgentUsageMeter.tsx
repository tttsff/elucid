import type { AgentUsage } from '../types'
import './agent-usage.css'

/** From here on the oldest messages may soon be left out of a request. */
const NEARLY_FULL_PERCENT = 80

function tokens(value: number): string {
  return value.toLocaleString('en-US')
}

/** A whole percentage that never rounds a used context down to zero. */
function fillPercent(used: number, limit: number): number {
  return Math.max(1, Math.round((used / limit) * 100))
}

function requests(count: number): string {
  return `${count} ${count === 1 ? 'request' : 'requests'}`
}

function SessionTokens({
  label,
  reported,
  estimated,
}: {
  label: string
  reported: number
  estimated: number
}) {
  const parts = [
    reported > 0 ? `${tokens(reported)} reported by the provider` : null,
    estimated > 0 ? `about ${tokens(estimated)} estimated by Elucid` : null,
  ].filter((part) => part !== null)
  return (
    <>
      <dt>{label}</dt>
      <dd>{parts.length > 0 ? parts.join(' + ') : 'Not known'}</dd>
    </>
  )
}

export function AgentUsageMeter({ usage }: { usage: AgentUsage | null }) {
  if (!usage || (usage.requests === 0 && usage.unrecordedReplies === 0)) return null
  if (usage.requests === 0) {
    return (
      <p className="agent-usage agent-usage-note">
        Token usage was not recorded for the earlier replies in this session.
      </p>
    )
  }

  const { latest } = usage
  const used = latest?.inputTokens ?? null
  const percent =
    latest && used !== null && latest.contextTokens > 0
      ? fillPercent(used, latest.contextTokens)
      : null
  const contextText =
    latest && used !== null && percent !== null
      ? `${latest.estimated ? 'about ' : ''}${percent}% full · ${tokens(used)} of ${tokens(latest.contextTokens)}${latest.estimated ? ' (estimate)' : ''}`
      : 'not known'

  const estimated = usage.estimatedInputTokens + usage.estimatedOutputTokens
  const total = usage.reportedInputTokens + usage.reportedOutputTokens + estimated
  const incomplete = usage.incompleteRequests > 0 || usage.unrecordedReplies > 0
  const notes = [
    estimated > 0 ? 'includes estimates' : null,
    incomplete ? 'incomplete' : null,
  ].filter((note) => note !== null)
  const sessionText =
    total > 0
      ? `${estimated > 0 ? 'about ' : ''}${tokens(total)} tokens${notes.length > 0 ? ` (${notes.join(', ')})` : ''}`
      : 'not known'

  return (
    <details className="agent-usage">
      <summary>
        <span className="agent-usage-item">
          Context {percent === null ? null : (
            <span
              className={`agent-usage-meter${percent >= NEARLY_FULL_PERCENT ? ' is-warning' : ''}`}
              aria-hidden="true"
            >
              <span style={{ width: `${Math.min(100, percent)}%` }} />
            </span>
          )}
          <span className="agent-usage-value">{contextText}</span>
        </span>
        <span className="agent-usage-item">
          Session <span className="agent-usage-value">{sessionText}</span>
        </span>
      </summary>
      <div className="agent-usage-details">
        <dl>
          {latest ? (
            <>
              <dt>Latest request</dt>
              <dd>
                {used === null
                  ? 'The provider sent no numbers, and images cannot be estimated.'
                  : latest.estimated
                    ? `About ${tokens(used)} tokens, estimated from the text length because the provider sent no numbers`
                    : `${tokens(used)} tokens, reported by the provider`}
              </dd>
              <dt>Context limit</dt>
              <dd>
                {tokens(latest.contextTokens)} tokens, from AI settings for{' '}
                <code>{latest.model}</code>
              </dd>
            </>
          ) : null}
          <SessionTokens
            label="Session input"
            reported={usage.reportedInputTokens}
            estimated={usage.estimatedInputTokens}
          />
          <SessionTokens
            label="Session output"
            reported={usage.reportedOutputTokens}
            estimated={usage.estimatedOutputTokens}
          />
        </dl>
        <p>
          {requests(usage.requests)} in this session. Every request sends the
          conversation again, so input adds up. Elucid leaves out the oldest
          messages when the context is full.
        </p>
        {usage.incompleteRequests > 0 ? (
          <p>
            Part of the usage is unknown for {requests(usage.incompleteRequests)}{' '}
            and not included.
          </p>
        ) : null}
        {usage.unrecordedReplies > 0 ? (
          <p>
            {usage.unrecordedReplies} earlier{' '}
            {usage.unrecordedReplies === 1 ? 'reply is' : 'replies are'} from
            before Elucid recorded usage and not included.
          </p>
        ) : null}
      </div>
    </details>
  )
}
