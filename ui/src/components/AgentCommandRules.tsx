import { useCallback, useEffect, useState } from 'react'
import { ShieldCheck } from 'lucide-react'
import {
  getAgentSandboxStatus,
  getAgentSessionCommandRules,
  revokeAgentSessionCommandRule,
} from '../api'
import { Button } from '@/components/ui/button'
import type {
  AgentSandboxStatus,
  AgentSessionRuleOffer,
  SessionCommandRule,
} from '../types'

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null
}

/** Reads the session-rule offer from run_command approval details. */
export function sessionRuleOffer(details: unknown): AgentSessionRuleOffer | null {
  if (!isRecord(details) || details.kind !== 'runCommand') return null
  const offer = details.sessionRule
  if (!isRecord(offer) || typeof offer.eligible !== 'boolean') return null
  const sandbox = isRecord(offer.sandbox) ? offer.sandbox : {}
  return {
    eligible: offer.eligible,
    blockedReason:
      typeof offer.blockedReason === 'string' ? offer.blockedReason : null,
    sandbox: {
      backend: typeof sandbox.backend === 'string' ? sandbox.backend : 'none',
      available: sandbox.available === true,
      detail: typeof sandbox.detail === 'string' ? sandbox.detail : '',
    },
  }
}

export function describeRule(rule: { program: string; args: string[] }): string {
  return [rule.program, ...rule.args.map((argument) => JSON.stringify(argument))].join(' ')
}

/** Extra approval actions and explanation for a run_command card. */
export function SessionRuleApproval({
  details,
  busy,
  toolName,
  onAllowForSession,
}: {
  details: unknown
  busy: boolean
  toolName: string
  onAllowForSession: () => void
}) {
  const offer = sessionRuleOffer(details)
  if (!offer) return null
  if (!offer.eligible) {
    return offer.blockedReason ? (
      <p className="agent-rule-note">Always asks: {offer.blockedReason}</p>
    ) : null
  }
  return (
    <div className="agent-rule-offer">
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={busy}
        aria-label={`Allow ${toolName} in this session`}
        onClick={onAllowForSession}
      >
        Allow in this session
      </Button>
      <p className="agent-rule-note">
        Later identical calls in this session run without asking
        {offer.sandbox.available ? ', inside the sandbox' : ''}. Only this exact
        command matches. Deletion, git push and network commands always ask.
      </p>
    </div>
  )
}

/** Sandbox status line and the list of rules for the selected session. */
export function AgentCommandRules({
  sessionId,
  revision,
  onError,
}: {
  sessionId: string | null
  revision: number
  onError: (message: string) => void
}) {
  const [sandbox, setSandbox] = useState<AgentSandboxStatus | null>(null)
  const [rules, setRules] = useState<SessionCommandRule[]>([])
  const [busyId, setBusyId] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    getAgentSandboxStatus()
      .then((status) => {
        if (!cancelled) setSandbox(status)
      })
      .catch(() => {
        if (!cancelled) setSandbox(null)
      })
    return () => {
      cancelled = true
    }
  }, [])

  const reload = useCallback(() => {
    if (!sessionId) {
      setRules([])
      return
    }
    getAgentSessionCommandRules(sessionId)
      .then(setRules)
      .catch(() => setRules([]))
  }, [sessionId])

  useEffect(() => {
    reload()
  }, [reload, revision])

  async function revoke(rule: SessionCommandRule) {
    if (!sessionId || busyId) return
    setBusyId(rule.id)
    try {
      await revokeAgentSessionCommandRule(sessionId, rule.id)
      reload()
    } catch (reason: unknown) {
      onError(typeof reason === 'string' ? reason : 'The rule could not be revoked.')
    } finally {
      setBusyId(null)
    }
  }

  if (!sandbox && rules.length === 0) return null
  return (
    <div className="agent-command-rules">
      {sandbox ? (
        <span
          className={`agent-web-status${sandbox.available ? '' : ' is-warning'}`}
          title={sandbox.detail}
        >
          <ShieldCheck size={12} aria-hidden="true" />
          {sandbox.available
            ? `Command sandbox: ${sandbox.backend}`
            : 'Command sandbox unavailable'}
        </span>
      ) : null}
      {sandbox && !sandbox.available ? (
        <p className="agent-rule-note">{sandbox.detail}</p>
      ) : null}
      {rules.length > 0 ? (
        <details className="agent-rules-list" open>
          <summary>
            {rules.length} command {rules.length === 1 ? 'rule' : 'rules'} in this
            session
          </summary>
          <ul>
            {rules.map((rule) => (
              <li key={rule.id} className="agent-rule-row">
                <code>{describeRule(rule)}</code>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  disabled={busyId !== null}
                  aria-label={`Revoke rule ${describeRule(rule)}`}
                  onClick={() => void revoke(rule)}
                >
                  Revoke
                </Button>
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </div>
  )
}
