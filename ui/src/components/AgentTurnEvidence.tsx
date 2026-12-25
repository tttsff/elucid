import type { ReactNode } from 'react'
import type { AgentMessageView } from '../types'

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null
}

function list(value: unknown): unknown[] {
  return Array.isArray(value) ? value : []
}

function text(value: unknown, fallback = ''): string {
  return typeof value === 'string' ? value : fallback
}

function shortDigest(value: unknown): string {
  const digest = text(value)
  return digest.length > 16 ? `${digest.slice(0, 12)}…` : digest
}

function EvidenceCard({
  title,
  children,
}: {
  title: string
  children: ReactNode
}) {
  return (
    <section className="agent-skill-evidence" aria-label={title}>
      <strong>{title}</strong>
      {children}
    </section>
  )
}

function SkillEvidenceEntry({ entry }: { entry: unknown }) {
  const value = record(entry) ?? {}
  const resources = list(value.resourceReads)
  return (
    <EvidenceCard title={`Skill: ${text(value.name, text(value.key, 'unknown'))}`}>
      <p>
        {text(value.actor, 'unknown')} · {text(value.status, 'active')}
        {value.deduplicated === true ? ' · deduplicated' : ''}
      </p>
      <p>
        <code>{text(value.key)}</code>{' '}
        <span title={text(value.bodyDigest)}>
          body {shortDigest(value.bodyDigest)}
        </span>{' '}
        <span title={text(value.manifestDigest)}>
          manifest {shortDigest(value.manifestDigest)}
        </span>
      </p>
      {text(value.baseDirectory) ? (
        <p>
          Base: <code>{text(value.baseDirectory)}</code>
        </p>
      ) : null}
      {text(value.reason) ? <p role="status">{text(value.reason)}</p> : null}
      {resources.length > 0 ? (
        <ul aria-label="Skill resource reads">
          {resources.map((resource, index) => {
            const read = record(resource) ?? {}
            return (
              <li key={`${text(read.path)}-${index}`}>
                <code>{text(read.path)}</code> · offset {String(read.offset ?? 0)}
              </li>
            )
          })}
        </ul>
      ) : null}
      <p className="agent-skill-metadata-note">
        Informational — not permissions
      </p>
    </EvidenceCard>
  )
}

export type AgentTurnEvidenceProps = {
  message: AgentMessageView
  onOpenMemory?: () => void
}

export function AgentTurnEvidence({
  message,
  onOpenMemory,
}: AgentTurnEvidenceProps) {
  const metadata = record(message.metadata) ?? {}
  const evidence = record(metadata.skillEvidence)
  const activations = list(evidence?.activations)
  const block = record(metadata.skillBlock)
  const reference = record(metadata.skillReference)
  const toolName = text(metadata.toolName)
  if (
    activations.length === 0 &&
    !block &&
    !reference &&
    toolName !== 'write_memory'
  ) {
    return null
  }

  return (
    <div className="agent-turn-evidence">
      {activations.map((entry, index) => (
        <SkillEvidenceEntry key={index} entry={entry} />
      ))}
      {block ? <SkillEvidenceEntry entry={block} /> : null}
      {reference ? <SkillEvidenceEntry entry={reference} /> : null}
      {toolName === 'write_memory' && onOpenMemory ? (
        <button type="button" onClick={onOpenMemory}>
          Open Memory
        </button>
      ) : null}
    </div>
  )
}
