import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { toolCallStatus } from '../agent/toolStatus'
import { AgentCommandRules, SessionRuleApproval } from './AgentCommandRules'
import {
  Bot,
  CircleAlert,
  Clock,
  FilePenLine,
  FileText,
  FlaskConical,
  FolderTree,
  Globe2,
  ListChecks,
  Plug,
  LoaderCircle,
  Mic,
  Monitor,
  Check,
  Copy,
  Plus,
  RotateCcw,
  Search,
  Send,
  Settings2,
  Square,
  Terminal,
  Trash2,
  Wrench,
} from 'lucide-react'
import {
  agentStoryContext,
  allowAgentCommandForSession,
  applyAgentWorkspace,
  approveAgentTool,
  cancelAgent,
  cancelVoiceRecording,
  createAgentSession,
  deleteAgentSession,
  restoreAgentFileChange,
  restoreAgentSessionChanges,
  getAgentSession,
  getAgentSessions,
  getAiProviders,
  getMcpServers,
  getVoiceStatus,
  getWebStatus,
  sendAgentMessage,
  skillsOverview,
  setAgentMode,
  setAgentPermissionMode,
  startVoiceRecording,
  stopVoiceRecording,
} from '../api'
import type {
  AgentApprovalDecision,
  AgentApprovalDetails,
  AgentDiscoverTestsDetails,
  AgentFileChangeView,
  AgentRunTestsDetails,
  AgentTestCommandDetails,
  AgentTestProviderDetails,
  AgentTestRootDetails,
  AgentContextItem,
  AgentMessageView,
  AgentMode,
  AgentPermissionMode,
  AgentSessionView,
  AgentStreamEvent,
  AgentTestScopeDetails,
  AgentUsage,
  AiProvider,
  StoryTarget,
  VoiceCaptureInfo,
  VoiceStatus,
  VoiceTranscript,
  WebStatus,
  McpServerView,
  SkillsOverview,
} from '../types'
import { Button } from './ui/button'
import { stopActiveSpeech } from '../voice'
import { SpeakButton } from './SpeakButton'
import { VoiceSettingsDialog } from './VoiceSettingsDialog'
import { WebAccessDialog } from './WebAccessDialog'
import { McpServersDialog } from './McpServersDialog'
import { ScheduledTasksDialog } from './ScheduledTasksDialog'
import { SkillPicker } from './SkillPicker'
import { AgentReply } from './AgentReply'
import { AgentSentStory } from './AgentStoryContext'
import { AgentTurnEvidence } from './AgentTurnEvidence'
import { AgentUsageMeter } from './AgentUsageMeter'
import { ProjectActionsBar } from './ProjectActionsBar'
import { ElucidPanel } from './ElucidPanel'
import { contextExtensions } from '../agent/contextExtensions'
import { isImeKey } from '../imeComposition'

export type AgentPanelProps = {
  projectRoot: string | null
  active: boolean
  providerRevision: number
  onOpenAiSettings: () => void
  onWorkspaceFilesChanged?: () => void
  onOpenMemory?: () => void
  skillsRevision?: number
  initialSessionId?: string
  onInitialSessionHandled?: () => void
  storyTarget?: StoryTarget | null
  onStoryTargetHandled?: () => void
}

type ApprovalRequest = Extract<
  AgentStreamEvent,
  { type: 'approval_requested' }
>

type ToolCall = {
  id: string
  name: string
  arguments: unknown
  summary: string
}

type ToolResult = {
  content: string
  metadata: Record<string, unknown>
}

function asRecord(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null
}

function errorMessage(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The agent request failed.'
}

function toolCallOf(message: AgentMessageView): ToolCall | null {
  const metadata = asRecord(message.metadata)
  const raw = asRecord(metadata?.toolCall)
  if (
    !raw ||
    typeof raw.id !== 'string' ||
    typeof raw.name !== 'string'
  ) {
    return null
  }
  return {
    id: raw.id,
    name: raw.name,
    arguments: raw.arguments,
    summary: typeof raw.summary === 'string' ? raw.summary : raw.name,
  }
}

function toolResultOf(message: AgentMessageView): ToolResult {
  return {
    content: message.content,
    metadata: asRecord(message.metadata) ?? {},
  }
}

function toolCallIdOf(message: AgentMessageView): string | null {
  const metadata = asRecord(message.metadata)
  return typeof metadata?.toolCallId === 'string' ? metadata.toolCallId : null
}

function toolLabel(name: string): string {
  switch (name) {
    case 'read_file':
      return 'Read file'
    case 'list_files':
      return 'List files'
    case 'search_project':
      return 'Search project'
    case 'write_file':
      return 'Write file'
    case 'run_command':
      return 'Run command'
    case 'list_tests':
      return 'List tests'
    case 'run_tests':
      return 'Run tests'
    case 'get_test_results':
      return 'Read test results'
    case 'web_search':
      return 'Search the web'
    case 'web_open':
      return 'Open web page'
    case 'web_snapshot':
      return 'Read web page'
    case 'web_action':
      return 'Web page action'
    case 'list_stories':
      return 'List Stories'
    case 'read_story':
      return 'Read Story'
    case 'read_run_logs':
      return 'Read run logs'
    default:
      return name.startsWith('mcp:') ? 'MCP tool' : name
  }
}

function toolIcon(name: string) {
  switch (name) {
    case 'read_file':
      return <FileText size={13} aria-hidden="true" />
    case 'list_files':
      return <FolderTree size={13} aria-hidden="true" />
    case 'search_project':
      return <Search size={13} aria-hidden="true" />
    case 'write_file':
      return <FilePenLine size={13} aria-hidden="true" />
    case 'run_command':
      return <Terminal size={13} aria-hidden="true" />
    case 'list_tests':
    case 'run_tests':
      return <FlaskConical size={13} aria-hidden="true" />
    case 'get_test_results':
      return <ListChecks size={13} aria-hidden="true" />
    case 'web_search':
    case 'web_open':
    case 'web_snapshot':
    case 'web_action':
      return <Globe2 size={13} aria-hidden="true" />
    case 'list_stories':
    case 'read_story':
      return <ListChecks size={13} aria-hidden="true" />
    case 'read_run_logs':
      return <Terminal size={13} aria-hidden="true" />
    default:
      return name.startsWith('mcp:') ? (
        <Plug size={13} aria-hidden="true" />
      ) : (
        <Wrench size={13} aria-hidden="true" />
      )
  }
}

function statusLabel(status: string): string {
  switch (status) {
    case 'ok':
      return 'Done'
    case 'error':
      return 'Error'
    case 'denied':
      return 'Denied'
    case 'cancelled':
      return 'Cancelled'
    case 'awaiting':
      return 'Awaiting approval'
    case 'interrupted':
      return 'Interrupted by application exit'
    default:
      return 'Pending'
  }
}

function jsonText(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2)
  } catch {
    return String(value)
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isNullableString(value: unknown): value is string | null {
  return typeof value === 'string' || value === null
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((item) => typeof item === 'string')
}

function isTestScope(value: unknown): value is AgentTestScopeDetails {
  if (!isRecord(value) || typeof value.type !== 'string') {
    return false
  }
  if (value.type === 'all') {
    return true
  }
  if (value.type === 'file') {
    return typeof value.rootId === 'string' && typeof value.file === 'string'
  }
  if (value.type === 'items' || value.type === 'failed') {
    return typeof value.rootId === 'string' && isStringArray(value.itemIds)
  }
  return false
}

function isTestCommand(value: unknown): value is AgentTestCommandDetails {
  return (
    isRecord(value) &&
    typeof value.program === 'string' &&
    isStringArray(value.args) &&
    typeof value.cwd === 'string' &&
    isStringArray(value.envKeys)
  )
}

function isTestProvider(
  value: unknown,
): value is AgentTestProviderDetails {
  return (
    isRecord(value) &&
    typeof value.providerId === 'string' &&
    typeof value.label === 'string' &&
    typeof value.available === 'boolean' &&
    isNullableString(value.reason) &&
    typeof value.rootCount === 'number' &&
    typeof value.discoveryRequiresTooling === 'boolean' &&
    (value.fileScopeFallback === undefined ||
      typeof value.fileScopeFallback === 'boolean')
  )
}

function isTestRoot(value: unknown): value is AgentTestRootDetails {
  return (
    isRecord(value) &&
    typeof value.id === 'string' &&
    typeof value.providerId === 'string' &&
    typeof value.label === 'string' &&
    typeof value.cwd === 'string'
  )
}

function isRunTestsDetails(value: unknown): value is AgentRunTestsDetails {
  return (
    isRecord(value) &&
    value.kind === 'runTests' &&
    typeof value.previewId === 'string' &&
    typeof value.runId === 'string' &&
    typeof value.label === 'string' &&
    typeof value.providerId === 'string' &&
    typeof value.rootId === 'string' &&
    typeof value.profileId === 'string' &&
    isTestScope(value.scope) &&
    typeof value.expiresAtMs === 'number' &&
    Array.isArray(value.commands) &&
    value.commands.every(isTestCommand)
  )
}

function isDiscoverTestsDetails(
  value: unknown,
): value is AgentDiscoverTestsDetails {
  return (
    isRecord(value) &&
    value.kind === 'discoverTests' &&
    typeof value.projectRoot === 'string' &&
    typeof value.discoveryMayExecuteTooling === 'boolean' &&
    Array.isArray(value.providers) &&
    value.providers.every(isTestProvider) &&
    Array.isArray(value.roots) &&
    value.roots.every(isTestRoot) &&
    typeof value.notice === 'string'
  )
}

type WriteFileApprovalDetails = Extract<
  AgentApprovalDetails,
  { kind: 'writeFile' }
>
type RunCommandApprovalDetails = Extract<
  AgentApprovalDetails,
  { kind: 'runCommand' }
>
type WebActionApprovalDetails = Extract<
  AgentApprovalDetails,
  { kind: 'webAction' }
>
type McpCallApprovalDetails = Extract<
  AgentApprovalDetails,
  { kind: 'mcpCall' }
>

function isWriteFileDetails(
  value: unknown,
): value is WriteFileApprovalDetails {
  return (
    isRecord(value) &&
    value.kind === 'writeFile' &&
    typeof value.path === 'string' &&
    typeof value.create === 'boolean' &&
    isNullableString(value.beforeHash) &&
    typeof value.afterHash === 'string'
  )
}

function isRunCommandDetails(
  value: unknown,
): value is RunCommandApprovalDetails {
  return (
    isRecord(value) &&
    value.kind === 'runCommand' &&
    typeof value.program === 'string' &&
    isStringArray(value.args) &&
    typeof value.cwd === 'string'
  )
}

function isMcpCallDetails(value: unknown): value is McpCallApprovalDetails {
  return (
    isRecord(value) &&
    value.kind === 'mcpCall' &&
    typeof value.serverName === 'string' &&
    typeof value.tool === 'string' &&
    typeof value.description === 'string' &&
    typeof value.parameters === 'string' &&
    typeof value.transport === 'string'
  )
}

function isWebActionDetails(
  value: unknown,
): value is WebActionApprovalDetails {
  return (
    isRecord(value) &&
    value.kind === 'webAction' &&
    typeof value.action === 'string' &&
    [
      'click',
      'fill',
      'select',
      'check',
      'uncheck',
      'press',
    ].includes(value.action) &&
    isNullableString(value.ref) &&
    isNullableString(value.value) &&
    isNullableString(value.key) &&
    isNullableString(value.url) &&
    isNullableString(value.title)
  )
}

function TestScopeSummary({ scope }: { scope: AgentTestScopeDetails }) {
  if (scope.type === 'all') {
    return (
      <p className="agent-approval-summary">
        <strong>Scope:</strong> All tests
      </p>
    )
  }
  if (scope.type === 'file') {
    return (
      <p className="agent-approval-summary">
        <strong>Scope:</strong> File <code>{scope.file}</code> (root{' '}
        <code>{scope.rootId}</code>)
      </p>
    )
  }
  const count = scope.itemIds.length
  const noun = scope.type === 'failed' ? 'failed test' : 'selected test'
  // A root item in an Items scope means "the whole root" (CTRF accepts only
  // this shape). Say so instead of presenting it as one selected test.
  const rootItemOnly =
    scope.type === 'items' &&
    count === 1 &&
    scope.itemIds[0] === scope.rootId
  return (
    <div className="agent-test-scope">
      <p className="agent-approval-summary">
        <strong>Scope:</strong> {count} {noun}
        {count === 1 ? '' : 's'} (root <code>{scope.rootId}</code>)
        {rootItemOnly
          ? ' — root item selected; this runs all tests in the root'
          : ''}
      </p>
      <ul>
        {scope.itemIds.map((itemId, index) => (
          <li key={`${itemId}-${index}`}>
            <code>{itemId}</code>
          </li>
        ))}
      </ul>
    </div>
  )
}

function TestApprovalDetails({
  details,
}: {
  details: AgentRunTestsDetails | AgentDiscoverTestsDetails
}) {
  if (details.kind === 'discoverTests') {
    return (
      <div className="agent-test-approval">
        <p className="agent-approval-summary">
          <strong>Not a test run.</strong> {details.notice}
        </p>
        <p className="agent-approval-summary">
          <strong>Project root:</strong> <code>{details.projectRoot}</code>
        </p>
        <p className="agent-approval-summary">
          <strong>Discovery:</strong>{' '}
          {details.discoveryMayExecuteTooling
            ? 'may execute project test tooling.'
            : 'reads existing reports only.'}
        </p>
        <section>
          <h4>Providers</h4>
          {details.providers.length === 0 ? (
            <p>No providers were reported.</p>
          ) : (
            <ul>
              {details.providers.map((provider) => (
                <li key={provider.providerId}>
                  <strong>{provider.label}</strong>{' '}
                  <code>{provider.providerId}</code>{' · '}
                  <span>{provider.available ? 'available' : 'unavailable'}</span>
                  {provider.reason ? (
                    <>
                      {' — '}
                      <span>{provider.reason}</span>
                    </>
                  ) : null}
                  {' · '}
                  <span>
                    {provider.rootCount} root
                    {provider.rootCount === 1 ? '' : 's'}
                  </span>
                  {' · '}
                  <span>
                    {provider.discoveryRequiresTooling
                      ? 'requires project tooling'
                      : 'reads reports only'}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </section>
        <section>
          <h4>Discovery roots</h4>
          {details.roots.length === 0 ? (
            <p>No discovery roots were reported.</p>
          ) : (
            <ul>
              {details.roots.map((root) => (
                <li key={root.id}>
                  <strong>{root.label}</strong> <code>{root.id}</code> —{' '}
                  <code>{root.cwd}</code> (provider{' '}
                  <code>{root.providerId}</code>)
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    )
  }

  const expiry = new Date(details.expiresAtMs)
  const expiryIsValid =
    Number.isFinite(details.expiresAtMs) && !Number.isNaN(expiry.getTime())

  return (
    <div className="agent-test-approval">
      <p className="agent-approval-summary">
        <strong>{details.label}</strong>
      </p>
      <p className="agent-approval-summary">
        <strong>Preview:</strong> <code>{details.previewId}</code>
      </p>
      <p className="agent-approval-summary">
        <strong>Run:</strong> <code>{details.runId}</code>
      </p>
      <p className="agent-approval-summary">
        <strong>Provider:</strong> <code>{details.providerId}</code>{' · '}
        <strong>Root:</strong> <code>{details.rootId}</code>{' · '}
        <strong>Profile:</strong> <code>{details.profileId}</code>
      </p>
      <TestScopeSummary scope={details.scope} />
      <p className="agent-approval-summary">
        <strong>Expires:</strong>{' '}
        {expiryIsValid ? (
          <time dateTime={expiry.toISOString()}>{expiry.toLocaleString()}</time>
        ) : (
          <span>Invalid expiry</span>
        )}
      </p>
      <section>
        <h4>Commands ({details.commands.length})</h4>
        {details.commands.length === 0 ? (
          <p>No command was disclosed. Do not approve this request.</p>
        ) : null}
        <ol>
          {details.commands.map((command, index) => (
            <li key={index}>
              <pre className="agent-command">
                {[command.program, ...command.args]
                  .map((part) => JSON.stringify(part))
                  .join(' ')}
              </pre>
              <p className="agent-approval-summary">
                <strong>Working directory:</strong> <code>{command.cwd}</code>
              </p>
              {command.envKeys.length > 0 ? (
                <p className="agent-approval-summary">
                  <strong>Environment keys (values hidden):</strong>{' '}
                  <code>{command.envKeys.join(', ')}</code>
                </p>
              ) : (
                <p className="agent-approval-summary">
                  No extra environment keys.
                </p>
              )}
            </li>
          ))}
        </ol>
      </section>
    </div>
  )
}

function ApprovalDetails({ details }: { details: AgentApprovalDetails }) {
  const raw: unknown = details
  if (isWriteFileDetails(raw)) {
    return (
      <p className="agent-approval-summary">
        <strong>{raw.create ? 'Create' : 'Overwrite'}</strong>{' '}
        <code>{raw.path}</code>
      </p>
    )
  }
  if (isRunCommandDetails(raw)) {
    return (
      <div className="agent-approval-summary">
        <p>
          Run in <code>{raw.cwd}</code>
        </p>
        <pre className="agent-command">
          {raw.program}{' '}
          {raw.args.map((argument) => JSON.stringify(argument)).join(' ')}
        </pre>
        {raw.resolvedProgram ? (
          <p>
            Resolved program: <code>{raw.resolvedProgram}</code>
          </p>
        ) : null}
        {raw.skillRoot ? (
          <p>
            Skill root: <code>{raw.skillRootPath ?? 'inside a skill directory'}</code>
          </p>
        ) : null}
      </div>
    )
  }
  if (isWebActionDetails(raw)) {
    const label =
      raw.action === 'click'
        ? 'Click'
        : raw.action === 'fill'
          ? 'Fill'
          : raw.action === 'select'
            ? 'Select'
            : raw.action === 'check'
              ? 'Check'
              : raw.action === 'uncheck'
                ? 'Uncheck'
                : 'Press key'
    const target = raw.action === 'press' ? raw.key : raw.ref
    return (
      <div className="agent-approval-summary">
        <p>
          {label} <code>{target ?? 'unknown'}</code>{' '}
          {raw.url ? (
            <>
              on <code>{raw.url}</code>
            </>
          ) : (
            'on the current web page'
          )}
        </p>
        {raw.title ? (
          <p className="agent-web-approval-page">{raw.title}</p>
        ) : null}
        {raw.value !== null ? (
          <pre className="agent-command">{raw.value}</pre>
        ) : null}
      </div>
    )
  }
  if (isMcpCallDetails(raw)) {
    return (
      <div className="agent-approval-summary">
        <p>
          Call <code>{raw.tool}</code> on <code>{raw.serverName}</code>
        </p>
        <p className="agent-web-approval-page">{raw.transport}</p>
        <p>{raw.description || 'No description.'}</p>
        <pre className="agent-command">{raw.parameters}</pre>
        <pre className="agent-command">{jsonText(raw.arguments)}</pre>
      </div>
    )
  }
  if (isRunTestsDetails(raw) || isDiscoverTestsDetails(raw)) {
    return <TestApprovalDetails details={raw} />
  }
  return <pre className="agent-command">{jsonText(details)}</pre>
}

function DiffBlock({ diff }: { diff: string }) {
  const lines = diff.split('\n')
  return (
    <pre className="agent-diff">
      {lines.map((line, index) => {
        const className =
          line.startsWith('@@')
            ? 'is-hunk'
            : line.startsWith('+') && !line.startsWith('+++')
              ? 'is-add'
              : line.startsWith('-') && !line.startsWith('---')
                ? 'is-remove'
                : undefined
        return (
          <span key={`${index}-${line.slice(0, 8)}`} className={className}>
            {line}
            {index < lines.length - 1 ? '\n' : null}
          </span>
        )
      })}
    </pre>
  )
}

function sentToLabel(metadata: Record<string, unknown>): string | null {
  const sentTo = metadata.sentTo
  if (!isRecord(sentTo) || typeof sentTo.provider !== 'string') return null
  return sentTo.remote === true
    ? `Masked text sent to the remote provider ${sentTo.provider}`
    : `Masked text sent to ${sentTo.provider} on this computer`
}

function ToolCard({
  call,
  result,
  approval,
  approvalBusy,
  interrupted = false,
  onDecision,
  onAllowForSession,
}: {
  call: ToolCall
  result: ToolResult | undefined
  approval: ApprovalRequest | null
  approvalBusy: boolean
  interrupted?: boolean
  onDecision: (decision: AgentApprovalDecision) => void
  onAllowForSession?: () => void
}) {
  const status =
    typeof result?.metadata.status === 'string'
      ? result.metadata.status
      : interrupted && !approval
        ? toolCallStatus({ hasResult: false, hasLiveApproval: false, agentBusy: false })
        : approval
          ? 'awaiting'
          : 'pending'
  const summary =
    typeof result?.metadata.summary === 'string'
      ? result.metadata.summary
      : approval?.summary ?? call.summary
  const diff =
    typeof result?.metadata.diff === 'string'
      ? result.metadata.diff
      : approval?.diff ?? null
  const sentTo = result ? sentToLabel(result.metadata) : null
  const showApproval = !result && approval !== null
  const contentAsText =
    Boolean(result) &&
    (call.name === 'write_file' ||
      (status !== 'ok' && (result?.content.length ?? 0) < 500))

  return (
    <article className={`agent-tool-card is-${status}`} aria-label={`${toolLabel(call.name)} tool call`}>
      <header className="agent-tool-head">
        <span className="agent-tool-icon">{toolIcon(call.name)}</span>
        <div className="agent-tool-heading">
          <span className="agent-tool-name">{toolLabel(call.name)}</span>
          <span className="agent-tool-summary">{summary}</span>
        </div>
        <span className={`agent-tool-status is-${status}`}>
          {statusLabel(status)}
        </span>
      </header>
      {showApproval ? (
        <div className="agent-approval">
          <ApprovalDetails details={approval.details} />
          {approval.diff ? (
            <div className="agent-diff-frame">
              <p className="agent-diff-label">Proposed change</p>
              <DiffBlock diff={approval.diff} />
            </div>
          ) : null}
          <div className="agent-approval-actions">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={approvalBusy}
              aria-label={`Deny ${call.name}`}
              onClick={() => onDecision('deny')}
            >
              Deny
            </Button>
            <Button
              type="button"
              size="sm"
              disabled={approvalBusy}
              aria-label={`Approve ${call.name}`}
              onClick={() => onDecision('approve')}
            >
              Approve
            </Button>
          </div>
          {onAllowForSession ? (
            <SessionRuleApproval
              details={approval.details}
              busy={approvalBusy}
              toolName={call.name}
              onAllowForSession={onAllowForSession}
            />
          ) : null}
        </div>
      ) : null}
      {result ? (
        <>
          {diff ? (
            <details className="agent-tool-detail">
              <summary>Diff</summary>
              <DiffBlock diff={diff} />
            </details>
          ) : null}
          {result.content ? (
            contentAsText ? (
              <p className="agent-tool-result-text">{result.content}</p>
            ) : (
              <details className="agent-tool-detail">
                <summary>
                  {sentTo ?? (call.name === 'run_command' ? 'Command output' : 'Result')}
                </summary>
                <pre className="agent-tool-output">{result.content}</pre>
              </details>
            )
          ) : null}
        </>
      ) : null}
      {!result && !showApproval && !interrupted ? (
        <p className="agent-tool-pending">Waiting for the tool result…</p>
      ) : null}
      {interrupted && !result && !showApproval ? (
        <p className="agent-tool-pending">Interrupted by application exit</p>
      ) : null}
    </article>
  )
}

function MessageBubble({
  role,
  children,
}: {
  role: 'user' | 'assistant'
  children: ReactNode
}) {
  return (
    <div className={`agent-message is-${role}`}>
      <div className="agent-message-role">
        {role === 'user' ? 'You' : <><Bot size={12} aria-hidden="true" /> Agent</>}
      </div>
      <div className="agent-bubble">{children}</div>
    </div>
  )
}

function mcpServersLabel(
  servers: McpServerView[] | null,
  checked: boolean,
): string {
  if (!servers) {
    return checked ? 'MCP servers: unavailable' : 'MCP servers: checking…'
  }
  if (servers.length === 0) return 'MCP servers: none'
  const on = servers.filter((server) => server.enabled).length
  return on === 0
    ? `MCP servers: ${servers.length} saved · off`
    : `MCP servers: ${on} on`
}

function webAccessLabel(status: WebStatus): string {
  if (!status.enabled) {
    return status.available ? 'Web access off · Obscura ready' : 'Web access off'
  }
  if (!status.available) return 'Web access enabled · Obscura unavailable'
  if (status.searchEnabled) return 'Web access ready · search via Keenable'
  return 'Web access ready · search off'
}

function voiceStatusLabel(
  status: VoiceStatus | null,
  checked: boolean,
  starting: boolean,
  recording: boolean,
  transcribing: boolean,
): string {
  if (starting) return 'Voice: opening microphone…'
  if (recording) return 'Voice: recording'
  if (transcribing) return 'Voice: transcribing'
  if (!status) {
    return checked ? 'Voice: unavailable' : 'Voice: checking…'
  }
  if (!status.sttConfigured && !status.ttsConfigured) return 'Voice: not configured'
  const parts: string[] = []
  parts.push(
    status.sttConfigured
      ? `STT ${status.sttLocal ? 'local' : 'remote'}`
      : 'STT off',
  )
  parts.push(
    status.ttsConfigured
      ? `TTS ${status.ttsLocal ? 'local' : 'remote'}`
      : 'TTS off',
  )
  return `Voice: ${parts.join(' · ')}`
}

function formatVoiceTime(milliseconds: number): string {
  const totalSeconds = Math.max(0, Math.floor(milliseconds / 1000))
  const minutes = Math.floor(totalSeconds / 60)
  const seconds = totalSeconds % 60
  return `${minutes}:${seconds.toString().padStart(2, '0')}`
}

function voiceErrorText(reason: unknown, fallback: string): string {
  if (typeof reason === 'string') return reason
  if (reason instanceof Error) return reason.message
  return fallback
}

function modeDescription(mode: AgentMode): string {
  switch (mode) {
    case 'ask':
      return 'Reads and searches the project; cannot edit files or run commands.'
    case 'plan':
      return 'Reads and searches, then proposes a plan without making changes.'
    case 'build':
      return 'Can edit files and run commands, but every call needs your approval.'
  }
}

const MODES: AgentMode[] = ['ask', 'plan', 'build']

function permissionDescription(mode: AgentPermissionMode): string {
  switch (mode) {
    case 'auto_accept_edits':
      return 'File writes save automatically; commands and other tools still ask for approval.'
    case 'full_access':
      return 'Every tool runs without approval prompts. Use only in projects and providers you trust.'
    default:
      return 'Every file write, command and other tool call asks for your approval.'
  }
}

export function AgentPanel({
  projectRoot,
  active,
  providerRevision,
  onOpenAiSettings,
  onWorkspaceFilesChanged,
  onOpenMemory,
  skillsRevision = 0,
  initialSessionId,
  onInitialSessionHandled,
  storyTarget = null,
  onStoryTargetHandled,
}: AgentPanelProps) {
  const [sessions, setSessions] = useState<AgentSessionView[]>([])
  const [sessionsLoaded, setSessionsLoaded] = useState(false)
  const [selectedId, setSelectedId] = useState<string | null>(null)
  const [session, setSession] = useState<AgentSessionView | null>(null)
  const [messages, setMessages] = useState<AgentMessageView[]>([])
  const [fileChanges, setFileChanges] = useState<AgentFileChangeView[]>([])
  const [usage, setUsage] = useState<AgentUsage | null>(null)
  const [mode, setMode] = useState<AgentMode>('build')
  const [permissionMode, setPermissionMode] = useState<AgentPermissionMode>('supervised')
  const [providers, setProviders] = useState<AiProvider[]>([])
  const [providersLoaded, setProvidersLoaded] = useState(false)
  const [providerError, setProviderError] = useState<string | null>(null)
  const [loadedDetailId, setLoadedDetailId] = useState<string | null>(null)
  const [detailRevision, setDetailRevision] = useState(0)
  const [restoreBusyId, setRestoreBusyId] = useState<string | null>(null)
  const [restoreAllBusy, setRestoreAllBusy] = useState(false)
  const [restoreAllConfirm, setRestoreAllConfirm] = useState(false)
  const [runningIds, setRunningIds] = useState<string[]>([])
  const [cancelling, setCancelling] = useState(false)
  const [prompt, setPrompt] = useState('')
  const [skills, setSkills] = useState<SkillsOverview | null>(null)
  const [skillsError, setSkillsError] = useState<string | null>(null)
  const [skillActivations, setSkillActivations] = useState<string[]>([])
  const [contextItems, setContextItems] = useState<AgentContextItem[]>([])
  const [streamingText, setStreamingText] = useState('')
  const [pendingApproval, setPendingApproval] = useState<ApprovalRequest | null>(
    null,
  )
  const [approvalBusyId, setApprovalBusyId] = useState<string | null>(null)
  const [rulesRevision, setRulesRevision] = useState(0)
  const [consentRemote, setConsentRemote] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [notice, setNotice] = useState<string | null>(null)
  const [creating, setCreating] = useState(false)
  const [modeBusy, setModeBusy] = useState(false)
  const [permissionBusy, setPermissionBusy] = useState(false)
  const [deleteConfirm, setDeleteConfirm] = useState(false)
  const [copiedMessageId, setCopiedMessageId] = useState<string | null>(null)
  const [copiedSession, setCopiedSession] = useState(false)
  const [deleting, setDeleting] = useState(false)
  const [sessionListRevision, setSessionListRevision] = useState(0)
  const [webStatus, setWebStatus] = useState<WebStatus | null>(null)
  const [webStatusChecked, setWebStatusChecked] = useState(false)
  const [webDialogOpen, setWebDialogOpen] = useState(false)
  const [mcpServers, setMcpServers] = useState<McpServerView[] | null>(null)
  const [mcpServersChecked, setMcpServersChecked] = useState(false)
  const [mcpDialogOpen, setMcpDialogOpen] = useState(false)
  const [scheduledDialogOpen, setScheduledDialogOpen] = useState(false)
  const [voiceStatus, setVoiceStatus] = useState<VoiceStatus | null>(null)
  const [voiceStatusChecked, setVoiceStatusChecked] = useState(false)
  const [voiceDialogOpen, setVoiceDialogOpen] = useState(false)
  const [voiceStarting, setVoiceStarting] = useState(false)
  const [voiceRecording, setVoiceRecording] = useState(false)
  const [voiceTranscribing, setVoiceTranscribing] = useState(false)
  const [voiceInfo, setVoiceInfo] = useState<VoiceCaptureInfo | null>(null)
  const [voiceElapsedMs, setVoiceElapsedMs] = useState(0)
  const [voiceTranscript, setVoiceTranscript] = useState<
    (VoiceTranscript & { sessionId: string }) | null
  >(null)
  const [voiceError, setVoiceError] = useState<string | null>(null)
  const [sttRemoteConsent, setSttRemoteConsent] = useState(false)
  const voiceRequestRef = useRef(0)
  const voiceSessionIdRef = useRef<string | null>(null)
  const detailRequestRef = useRef(0)
  const listRequestRef = useRef(0)
  const modeRequestRef = useRef(0)
  const messagesEndRef = useRef<HTMLDivElement | null>(null)
  const panelRef = useRef<HTMLElement | null>(null)
  const composerRef = useRef<HTMLTextAreaElement | null>(null)
  const stopRef = useRef<HTMLButtonElement | null>(null)
  const previousRunningRef = useRef(false)
  const initialSessionHandledRef = useRef(false)
  const selectedIdRef = useRef<string | null>(null)
  const liveRef = useRef(
    new Map<string, { streaming: string; approval: ApprovalRequest | null }>(),
  )
  const selectSessionRef = useRef<(id: string) => void>(() => undefined)
  const attachStoryRef = useRef<(target: StoryTarget) => Promise<void>>(
    async () => undefined,
  )
  const contextItemsRef = useRef<AgentContextItem[]>([])
  const storyTargetHandledRef = useRef<StoryTarget | null>(null)

  useEffect(() => {
    if (!active || !projectRoot) return
    let cancelled = false
    void skillsOverview()
      .then((next) => {
        if (cancelled) return
        setSkillsError(null)
        if (!next.master) setSkillActivations([])
        setSkills(next)
      })
      .catch((reason: unknown) => {
        if (!cancelled) setSkillsError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot, skillsRevision])

  const staleSkillKeys =
    skills?.master === true
      ? skillActivations.filter(
          (key) => !skills.userChoices.some((choice) => choice.key === key),
        )
      : []
  const staleSkillSelection = staleSkillKeys.length > 0

  const selectedProvider =
    providers.find((provider) => provider.isDefault) ?? providers[0] ?? null
  const providerNeedsKey =
    selectedProvider !== null &&
    (selectedProvider.kind === 'anthropic' ||
      selectedProvider.kind === 'gemini') &&
    !selectedProvider.hasKey
  const providerRemote = selectedProvider !== null && !selectedProvider.local
  const providerReady =
    providersLoaded &&
    selectedProvider !== null &&
    !providerNeedsKey
  selectedIdRef.current = selectedId
  const running = selectedId !== null && runningIds.includes(selectedId)
  const detailLoading =
    active && selectedId !== null && loadedDetailId !== selectedId

  useEffect(() => {
    if (!active || !projectRoot) return
    const request = ++listRequestRef.current
    let cancelled = false
    void getAgentSessions()
      .then((next) => {
        if (cancelled || listRequestRef.current !== request) return
        setSessions(next)
        setRunningIds((current) => {
          const backend = next
            .filter((item) => item.running)
            .map((item) => item.id)
          return Array.from(new Set([...current, ...backend]))
        })
        setSession((current) => {
          if (!current) return current
          return next.find((item) => item.id === current.id) ?? current
        })
        setSessionsLoaded(true)
        setSelectedId((current) => {
          if (current && next.some((item) => item.id === current)) {
            return current
          }
          return next[0]?.id ?? null
        })
        if (next.length === 0) {
          setSession(null)
          setMessages([])
          setFileChanges([])
          setPrompt('')
          setStreamingText('')
          setPendingApproval(null)
        }
      })
      .catch((reason: unknown) => {
        if (cancelled || listRequestRef.current !== request) return
        setSessionsLoaded(true)
        setError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot, sessionListRevision])

  useEffect(() => {
    if (!active) return
    let cancelled = false
    void getAiProviders()
      .then((next) => {
        if (cancelled) return
        setProviders(next)
        setProvidersLoaded(true)
        setProviderError(null)
        setConsentRemote(false)
      })
      .catch((reason: unknown) => {
        if (cancelled) return
        setProvidersLoaded(true)
        setProviderError(errorMessage(reason))
      })
    return () => {
      cancelled = true
    }
  }, [active, providerRevision])

  useEffect(() => {
    if (!active || !projectRoot) return
    let cancelled = false
    void getWebStatus()
      .then((next) => {
        if (!cancelled) setWebStatus(next)
      })
      .catch(() => {
        if (!cancelled) setWebStatus(null)
      })
      .finally(() => {
        if (!cancelled) setWebStatusChecked(true)
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot])

  useEffect(() => {
    if (!active || !projectRoot) return
    let cancelled = false
    void getMcpServers()
      .then((next) => {
        if (!cancelled) setMcpServers(next)
      })
      .catch(() => {
        if (!cancelled) setMcpServers(null)
      })
      .finally(() => {
        if (!cancelled) setMcpServersChecked(true)
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot])

  useEffect(() => {
    if (!active || !projectRoot) return
    let cancelled = false
    void getVoiceStatus()
      .then((next) => {
        if (!cancelled) setVoiceStatus(next)
      })
      .catch(() => {
        if (!cancelled) setVoiceStatus(null)
      })
      .finally(() => {
        if (!cancelled) setVoiceStatusChecked(true)
      })
    return () => {
      cancelled = true
    }
  }, [active, projectRoot])

  useEffect(() => {
    if (!voiceRecording) return
    const maxMs = (voiceStatus?.maxSeconds ?? 60) * 1000
    const interval = window.setInterval(() => {
      setVoiceElapsedMs((current) => Math.min(current + 250, maxMs))
    }, 250)
    return () => window.clearInterval(interval)
  }, [voiceRecording, voiceStatus?.maxSeconds])

  useEffect(() => {
    if (!active) stopActiveSpeech()
  }, [active])

  useEffect(() => {
    if (active) return
    if (!voiceStarting && !voiceRecording && !voiceTranscribing) return
    voiceRequestRef.current += 1
    stopActiveSpeech()
    // oxlint-disable-next-line react/set-state-in-effect -- resetting the UI after cancelling an external recorder
    setVoiceStarting(false)
    setVoiceRecording(false)
    setVoiceTranscribing(false)
    setVoiceInfo(null)
    setVoiceElapsedMs(0)
    setSttRemoteConsent(false)
    void cancelVoiceRecording().catch(() => undefined)
  }, [active, voiceStarting, voiceRecording, voiceTranscribing])

  useEffect(() => {
    return () => {
      voiceRequestRef.current += 1
      stopActiveSpeech()
      void cancelVoiceRecording().catch(() => undefined)
    }
  }, [])

  useEffect(() => {
    if (!active || !selectedId) return
    if (running && loadedDetailId === selectedId) return
    const request = ++detailRequestRef.current
    const modeRequest = modeRequestRef.current
    void getAgentSession(selectedId)
      .then((detail) => {
        if (detailRequestRef.current !== request) return
        setSession(detail.session)
        setMessages(detail.messages)
        setFileChanges(detail.fileChanges)
        setUsage(detail.usage ?? null)
        if (modeRequestRef.current === modeRequest) setMode(detail.session.mode)
        setPermissionMode(detail.session.permissionMode ?? 'supervised')
        setLoadedDetailId(selectedId)
        setDeleteConfirm(false)
        setRestoreAllConfirm(false)
      })
      .catch((reason: unknown) => {
        if (detailRequestRef.current !== request) return
        setLoadedDetailId(selectedId)
        setError(errorMessage(reason))
      })
    return () => {
      if (detailRequestRef.current === request) detailRequestRef.current += 1
    }
  }, [active, selectedId, running, loadedDetailId, detailRevision])

  useEffect(() => {
    const end = messagesEndRef.current
    if (end && typeof end.scrollIntoView === 'function') {
      end.scrollIntoView({ block: 'end' })
    }
  }, [
    messages,
    streamingText,
    pendingApproval,
    fileChanges,
    session?.id,
    restoreAllConfirm,
  ])

  useEffect(() => {
    if (!active) {
      previousRunningRef.current = running
      return
    }
    if (running && !previousRunningRef.current) stopRef.current?.focus()
    else if (!running && previousRunningRef.current) composerRef.current?.focus()
    previousRunningRef.current = running
  }, [active, running])

  useEffect(() => {
    if (!active || !pendingApproval) return
    const approve = panelRef.current?.querySelector<HTMLButtonElement>(
      '.agent-approval button[aria-label^="Approve "]',
    )
    approve?.focus()
  }, [active, pendingApproval, messages.length])

  const { resultsByCallId, assistantCallIds, evidenceByCallId } = useMemo(() => {
    const results = new Map<string, ToolResult>()
    const evidence = new Map<string, AgentMessageView>()
    const callIds = new Set<string>()
    for (const message of messages) {
      if (message.role === 'assistant') {
        const call = toolCallOf(message)
        if (call) callIds.add(call.id)
      } else if (message.role === 'tool') {
        const callId = toolCallIdOf(message)
        if (callId) {
          results.set(callId, toolResultOf(message))
          evidence.set(callId, message)
        }
      }
    }
    return { resultsByCallId: results, assistantCallIds: callIds, evidenceByCallId: evidence }
  }, [messages])

  useEffect(() => {
    selectSessionRef.current = selectSession
    attachStoryRef.current = attachStory
    contextItemsRef.current = contextItems
  })

  useEffect(() => {
    initialSessionHandledRef.current = false
  }, [initialSessionId])

  useEffect(() => {
    if (!initialSessionId || !sessionsLoaded || initialSessionHandledRef.current) {
      return
    }
    const target = sessions.find((item) => item.id === initialSessionId)
    if (!target) return
    initialSessionHandledRef.current = true
    selectSessionRef.current(target.id)
    onInitialSessionHandled?.()
  }, [initialSessionId, sessionsLoaded, sessions, onInitialSessionHandled])

  const readyForStory =
    active && sessionsLoaded && !running && !creating && !detailLoading

  useEffect(() => {
    if (!storyTarget || !readyForStory) return
    if (storyTargetHandledRef.current === storyTarget) return
    storyTargetHandledRef.current = storyTarget
    void attachStoryRef.current(storyTarget)
    onStoryTargetHandled?.()
  }, [storyTarget, readyForStory, onStoryTargetHandled])

  async function startSession(): Promise<boolean> {
    if (!projectRoot || creating) return false
    setCreating(true)
    setError(null)
    setNotice(null)
    try {
      const created = await createAgentSession(mode)
      listRequestRef.current += 1
      setSessions((current) => [
        created,
        ...current.filter((item) => item.id !== created.id),
      ])
      setSelectedId(created.id)
      setSession(created)
      setPermissionMode(created.permissionMode ?? 'supervised')
      setVoiceTranscript(null)
      setVoiceError(null)
      setMessages([])
      setFileChanges([])
      setPendingApproval(null)
      setStreamingText('')
      setPrompt('')
      setSkillActivations([])
      setContextItems([])
      setDeleteConfirm(false)
      setRestoreAllConfirm(false)
      setSessionsLoaded(true)
      return true
    } catch (reason: unknown) {
      setError(errorMessage(reason))
      return false
    } finally {
      setCreating(false)
    }
  }

  async function attachStory(target: StoryTarget) {
    if (!selectedId && !(await startSession())) return
    setError(null)
    try {
      const item = await agentStoryContext(
        target.actionId,
        target.kind === 'step' ? target.stepId : null,
      )
      const next = [
        ...contextItemsRef.current.filter(
          (current) => current.contextId !== item.contextId,
        ),
        item,
      ]
      const scalars = next.reduce(
        (total, current) => total + Array.from(current.retainedText).length,
        0,
      )
      if (next.length > 8 || scalars > 16_000) {
        setError(
          'The Story does not fit in this message. Remove other context and try again.',
        )
        return
      }
      setContextItems(next)
      const suggestion =
        Number(item.descriptor.errors) > 0
          ? 'Find out why this failed and suggest a fix.'
          : 'Explain what happens in this Story.'
      setPrompt((current) => (current.trim() ? current : suggestion))
      composerRef.current?.focus()
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    }
  }

  function selectSession(id: string) {
    if (voiceStarting || voiceRecording || voiceTranscribing) return
    const next = sessions.find((item) => item.id === id) ?? null
    const live = liveRef.current.get(id)
    setSelectedId(id)
    setSession(next)
    setVoiceTranscript(null)
    setVoiceError(null)
    setMode(next?.mode ?? mode)
    setPermissionMode(next?.permissionMode ?? 'supervised')
    setMessages([])
    setFileChanges([])
    setLoadedDetailId(null)
    setPendingApproval(live?.approval ?? null)
    setStreamingText(live?.streaming ?? '')
    setCancelling(false)
    setSkillActivations([])
    setContextItems([])
    setError(null)
    setNotice(null)
    setDeleteConfirm(false)
  }

  async function chooseMode(nextMode: AgentMode) {
    if (running || detailLoading || modeBusy || nextMode === mode) return
    if (!session) {
      setMode(nextMode)
      return
    }
    const previous = mode
    modeRequestRef.current += 1
    setMode(nextMode)
    setModeBusy(true)
    setError(null)
    try {
      const updated = await setAgentMode(session.id, nextMode)
      setSession(updated)
      setSessions((current) =>
        current.map((item) => (item.id === updated.id ? updated : item)),
      )
    } catch (reason: unknown) {
      setMode(previous)
      setError(errorMessage(reason))
    } finally {
      setModeBusy(false)
    }
  }

  async function choosePermissionMode(nextMode: AgentPermissionMode) {
    if (
      running ||
      detailLoading ||
      permissionBusy ||
      nextMode === permissionMode
    ) {
      return
    }
    if (!session) {
      setPermissionMode(nextMode)
      return
    }
    const previous = permissionMode
    setPermissionMode(nextMode)
    setPermissionBusy(true)
    setError(null)
    try {
      const updated = await setAgentPermissionMode(session.id, nextMode)
      setSession(updated)
      setPermissionMode(updated.permissionMode ?? nextMode)
      setSessions((current) =>
        current.map((item) => (item.id === updated.id ? updated : item)),
      )
    } catch (reason: unknown) {
      setPermissionMode(previous)
      setError(errorMessage(reason))
    } finally {
      setPermissionBusy(false)
    }
  }

  async function toggleVoice() {
    if (voiceStarting || voiceTranscribing) return
    if (voiceRecording) {
      await finishVoice()
      return
    }
    if (!selectedId) return
    if (!voiceStatus?.sttConfigured) {
      setVoiceDialogOpen(true)
      return
    }
    if (!voiceStatus.sttLocal && !sttRemoteConsent) {
      setVoiceError(
        'Allow remote speech-to-text for this recording before using the microphone.',
      )
      return
    }
    voiceRequestRef.current += 1
    const request = voiceRequestRef.current
    stopActiveSpeech()
    setVoiceError(null)
    setVoiceTranscript(null)
    setVoiceStarting(true)
    try {
      const info = await startVoiceRecording(
        !voiceStatus.sttLocal && sttRemoteConsent,
      )
      if (voiceRequestRef.current !== request) {
        void cancelVoiceRecording().catch(() => undefined)
        return
      }
      voiceSessionIdRef.current = selectedId
      setVoiceInfo(info)
      setVoiceElapsedMs(0)
      setVoiceRecording(true)
    } catch (reason: unknown) {
      if (voiceRequestRef.current === request) {
        setVoiceError(voiceErrorText(reason, 'The microphone could not be opened.'))
      }
    } finally {
      if (voiceRequestRef.current === request) setVoiceStarting(false)
    }
  }

  async function finishVoice() {
    if (!voiceRecording) return
    const request = voiceRequestRef.current
    setVoiceRecording(false)
    setVoiceTranscribing(true)
    setVoiceError(null)
    try {
      const transcript = await stopVoiceRecording()
      if (voiceRequestRef.current !== request) return
      const sessionId = voiceSessionIdRef.current ?? selectedId ?? ''
      setVoiceTranscript({ ...transcript, sessionId })
    } catch (reason: unknown) {
      if (voiceRequestRef.current === request) {
        setVoiceError(
          voiceErrorText(reason, 'The recording could not be transcribed.'),
        )
      }
    } finally {
      if (voiceRequestRef.current === request) {
        setVoiceTranscribing(false)
        setVoiceInfo(null)
        setVoiceElapsedMs(0)
        setSttRemoteConsent(false)
      }
    }
  }

  async function cancelVoice() {
    if (!voiceRecording) return
    voiceRequestRef.current += 1
    setVoiceRecording(false)
    setVoiceElapsedMs(0)
    setVoiceInfo(null)
    setSttRemoteConsent(false)
    setVoiceError(null)
    try {
      await cancelVoiceRecording()
    } catch (reason: unknown) {
      setVoiceError(
        voiceErrorText(reason, 'The recording could not be cancelled.'),
      )
    }
  }

  function insertVoiceTranscript() {
    if (!activeVoiceTranscript) return
    const text = activeVoiceTranscript.text.trim()
    if (!text) return
    setPrompt((current) => (current.trim() ? `${current.trimEnd()}\n${text}` : text))
    setVoiceTranscript(null)
    setVoiceError(null)
    window.requestAnimationFrame(() => composerRef.current?.focus())
  }

  function discardVoiceTranscript() {
    setVoiceTranscript(null)
    setVoiceError(null)
    window.requestAnimationFrame(() => composerRef.current?.focus())
  }

  async function sendPrompt() {
    if (
      !session ||
      running ||
      cancelling ||
      detailLoading ||
      !providerReady ||
      !selectedProvider
    ) {
      return
    }
    const value = prompt.trim()
    if (!value) return
    if (providerRemote && !consentRemote) {
      setError('Allow remote use for this message before sending it.')
      return
    }
    const turnId = session.id
    setRunningIds((current) =>
      current.includes(turnId) ? current : [...current, turnId],
    )
    setSessionListRevision((current) => current + 1)
    liveRef.current.set(turnId, { streaming: '', approval: null })
    setCancelling(false)
    setError(null)
    setNotice(null)
    setStreamingText('')
    setPendingApproval(null)
    setApprovalBusyId(null)
    detailRequestRef.current += 1
    try {
      let completed = false
      await sendAgentMessage(
        {
          sessionId: turnId,
          prompt: value,
          profileId: selectedProvider.id,
          consentRemote: providerRemote ? consentRemote : false,
          skillActivations,
          contextItems,
        },
        (event: AgentStreamEvent) => {
          const viewing = selectedIdRef.current === turnId
          if (event.type === 'delta') {
            const live = liveRef.current.get(turnId) ?? {
              streaming: '',
              approval: null,
            }
            live.streaming += event.text
            liveRef.current.set(turnId, live)
            if (viewing) setStreamingText(live.streaming)
          } else if (event.type === 'message') {
            const message = event.message
            if (message.role === 'tool') {
              const callId = toolCallIdOf(message)
              const live = liveRef.current.get(turnId)
              if (callId && live?.approval?.callId === callId) {
                live.approval = null
              }
            }
            if (!viewing) return
            setMessages((current) => {
              const index = current.findIndex((item) => item.id === message.id)
              if (index < 0) return [...current, message]
              const next = [...current]
              next[index] = message
              return next
            })
            if (message.role === 'user') {
              setPrompt('')
              setSkillActivations([])
              setContextItems([])
            }
            if (message.role === 'assistant' || message.role === 'tool') {
              setStreamingText('')
            }
            if (message.role === 'tool') {
              const metadata = asRecord(message.metadata)
              const toolName =
                typeof metadata?.toolName === 'string' ? metadata.toolName : ''
              const status =
                typeof metadata?.status === 'string' ? metadata.status : ''
              if (
                toolName === 'run_command' ||
                (toolName === 'write_file' && status === 'ok')
              ) {
                onWorkspaceFilesChanged?.()
              }
              const callId = toolCallIdOf(message)
              if (callId) {
                setPendingApproval((current) =>
                  current?.callId === callId ? null : current,
                )
              }
            }
          } else if (event.type === 'approval_requested') {
            const live = liveRef.current.get(turnId) ?? {
              streaming: '',
              approval: null,
            }
            live.approval = event
            liveRef.current.set(turnId, live)
            if (viewing) setPendingApproval(event)
            setSessionListRevision((current) => current + 1)
          } else if (event.type === 'usage') {
            if (viewing) setUsage(event.usage)
          } else if (event.type === 'done') {
            completed = true
          } else if (event.type === 'cancelled') {
            completed = true
            if (viewing) setNotice('The agent turn was cancelled.')
          } else if (event.type === 'error') {
            completed = true
            if (viewing) setError(event.message)
          }
        },
      )
      if (!completed && selectedIdRef.current === turnId) {
        setError('The agent turn ended without a completion event.')
      }
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      liveRef.current.delete(turnId)
      setRunningIds((current) => current.filter((id) => id !== turnId))
      if (selectedIdRef.current === turnId) {
        setCancelling(false)
        setStreamingText('')
        setPendingApproval(null)
        setApprovalBusyId(null)
        setConsentRemote(false)
        setDetailRevision((current) => current + 1)
      }
      setSessionListRevision((current) => current + 1)
    }
  }

  async function stopAgent() {
    if (!running || cancelling) return
    setCancelling(true)
    setError(null)
    try {
      await cancelAgent(selectedId ?? undefined)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
      setCancelling(false)
    }
  }

  async function decideApproval(decision: AgentApprovalDecision) {
    if (!pendingApproval || approvalBusyId === pendingApproval.callId) return
    const callId = pendingApproval.callId
    setApprovalBusyId(callId)
    setError(null)
    try {
      await approveAgentTool(callId, decision)
      setPendingApproval((current) =>
        current?.callId === callId ? null : current,
      )
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setApprovalBusyId((current) => (current === callId ? null : current))
    }
  }

  async function allowForSession() {
    if (!pendingApproval || approvalBusyId === pendingApproval.callId) return
    const callId = pendingApproval.callId
    setApprovalBusyId(callId)
    setError(null)
    try {
      await allowAgentCommandForSession(callId)
      setPendingApproval((current) =>
        current?.callId === callId ? null : current,
      )
      setRulesRevision((current) => current + 1)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setApprovalBusyId((current) => (current === callId ? null : current))
    }
  }

  async function restoreChange(changeId: string) {
    if (running || restoreBusyId || restoreAllBusy) return
    setRestoreBusyId(changeId)
    setError(null)
    setNotice(null)
    try {
      const restored = await restoreAgentFileChange(changeId)
      setNotice(`Restored ${restored.path}.`)
      onWorkspaceFilesChanged?.()
      setDetailRevision((current) => current + 1)
      setSessionListRevision((current) => current + 1)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setRestoreBusyId(null)
    }
  }

  async function restoreAllChanges() {
    if (!session || running || restoreBusyId || restoreAllBusy) return
    setRestoreAllBusy(true)
    setError(null)
    setNotice(null)
    try {
      const restored = await restoreAgentSessionChanges(session.id)
      const paths = new Set(restored.map((change) => change.path))
      if (paths.size === 0) {
        setNotice('No recorded file changes needed restoring.')
      } else {
        setNotice(
          `Restored ${paths.size} ${paths.size === 1 ? 'file' : 'files'} to the state before this session.`,
        )
        onWorkspaceFilesChanged?.()
        setDetailRevision((current) => current + 1)
        setSessionListRevision((current) => current + 1)
      }
      setRestoreAllConfirm(false)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setRestoreAllBusy(false)
    }
  }

  async function confirmDelete() {
    if (!session || running || deleting) return
    setDeleting(true)
    setError(null)
    try {
      await deleteAgentSession(session.id)
      // Invalidate any list/detail response that was requested before this
      // deletion, then reload the authoritative list and select afresh.
      listRequestRef.current += 1
      detailRequestRef.current += 1
      setDeleteConfirm(false)
      setRestoreAllConfirm(false)
      setSelectedId(null)
      setSession(null)
      setMessages([])
      setFileChanges([])
      setPrompt('')
      setStreamingText('')
      setPendingApproval(null)
      setSessions((current) => current.filter((item) => item.id !== session.id))
      setSessionListRevision((current) => current + 1)
    } catch (reason: unknown) {
      setError(errorMessage(reason))
    } finally {
      setDeleting(false)
    }
  }

  if (!projectRoot) {
    return (
      <section className="agent-panel agent-panel-empty" aria-label="Agent">
        <div className="empty-state">
          <span className="empty-icon" aria-hidden="true">
            <Bot size={18} />
          </span>
          <h3>No project open</h3>
          <p>Open a project to start an agent session.</p>
        </div>
      </section>
    )
  }

  const composerDisabled =
    !session ||
    !providerReady ||
    running ||
    detailLoading ||
    creating ||
    modeBusy ||
    deleting
  const voiceBusy = voiceStarting || voiceRecording || voiceTranscribing
  const activeVoiceTranscript =
    voiceTranscript && voiceTranscript.sessionId === selectedId
      ? voiceTranscript
      : null
  const voiceRemote = Boolean(voiceStatus?.sttConfigured && !voiceStatus.sttLocal)
  const maxVoiceMs = (voiceStatus?.maxSeconds ?? 60) * 1000
  const voiceAtMax = voiceRecording && voiceElapsedMs >= maxVoiceMs
  const dictationDisabled =
    !voiceRecording &&
    (composerDisabled ||
      voiceStarting ||
      voiceTranscribing ||
      !voiceStatus?.sttConfigured ||
      activeVoiceTranscript !== null ||
      (voiceRemote && !sttRemoteConsent))
  const sendDisabled =
    composerDisabled ||
    prompt.trim().length === 0 ||
    (providerRemote && !consentRemote) ||
    voiceBusy ||
    activeVoiceTranscript !== null ||
    staleSkillSelection

  return (
    <section
      ref={panelRef}
      className="agent-panel"
      aria-label="Agent workspace"
      aria-busy={running}
    >
      <header className="agent-toolbar">
        <div className="agent-toolbar-row">
          <label className="agent-session-label" htmlFor="agent-session-select">
            Session
          </label>
          <select
            id="agent-session-select"
            className="agent-session-select"
            aria-label="Agent session"
            value={selectedId ?? ''}
            disabled={
              deleting ||
              modeBusy ||
              voiceBusy ||
              sessions.length === 0
            }
            onChange={(event) => selectSession(event.target.value)}
          >
            {sessions.length === 0 ? (
              <option value="">No sessions yet</option>
            ) : (
              sessions.map((item) => (
                <option key={item.id} value={item.id}>
                  {item.title}
                  {runningIds.includes(item.id) || item.running ? ' · running' : ''}
                  {item.isolated ? ' · copy' : ''}
                </option>
              ))
            )}
          </select>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={creating || deleting || modeBusy || voiceBusy}
            aria-label="New agent session"
            onClick={() => void startSession()}
          >
            {creating ? (
              <LoaderCircle className="spin" size={13} aria-hidden="true" />
            ) : (
              <Plus size={13} aria-hidden="true" />
            )}
            New
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="agent-export-button"
            disabled={!session || messages.length === 0}
            aria-label={copiedSession ? 'Copied session transcript' : 'Copy session as Markdown'}
            title={copiedSession ? 'Copied transcript' : 'Copy session as Markdown'}
            onClick={() => {
              const md = messages
                .filter((m) => (m.role === 'user' || m.role === 'assistant') && m.content.trim())
                .map((m) => `### ${m.role === 'user' ? 'You' : 'Elucid'}\n\n${m.content.trim()}`)
                .join('\n\n---\n\n')
              if (!md) return
              void navigator.clipboard?.writeText(md).catch(() => undefined)
              setCopiedSession(true)
              window.setTimeout(() => setCopiedSession(false), 1500)
            }}
          >
            {copiedSession ? (
              <Check size={13} aria-hidden="true" />
            ) : (
              <Copy size={13} aria-hidden="true" />
            )}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            className="agent-delete-button"
            disabled={
              !session || running || deleting || modeBusy || voiceBusy
            }
            aria-label="Delete agent session"
            onClick={() => setDeleteConfirm(true)}
          >
            <Trash2 size={13} aria-hidden="true" />
          </Button>
        </div>
        <div className="agent-toolbar-row agent-toolbar-secondary">
          <div className="agent-mode-group" role="group" aria-label="Agent mode">
            {MODES.map((item) => (
              <button
                key={item}
                type="button"
                className={`agent-mode-button${mode === item ? ' is-active' : ''}`}
                aria-pressed={mode === item}
                disabled={
                  running || detailLoading || creating || modeBusy || voiceBusy
                }
                onClick={() => void chooseMode(item)}
              >
                {item === 'ask' ? 'Ask' : item === 'plan' ? 'Plan' : 'Build'}
              </button>
            ))}
          </div>
          <label className="agent-permission-select">
            <span>Permissions</span>
            <select
              aria-label="Tool permissions"
              value={permissionMode}
              disabled={
                running ||
                detailLoading ||
                creating ||
                permissionBusy ||
                voiceBusy
              }
              onChange={(event) =>
                void choosePermissionMode(
                  event.target.value as AgentPermissionMode,
                )
              }
            >
              <option value="supervised">Supervised</option>
              <option value="auto_accept_edits">Auto-accept edits</option>
              <option value="full_access">Full access</option>
            </select>
          </label>
          <div className="agent-provider">
            {!providersLoaded ? (
              <span className="agent-provider-loading">
                <LoaderCircle className="spin" size={12} aria-hidden="true" />
                Loading providers…
              </span>
            ) : selectedProvider ? (
              <span
                className={`agent-provider-name${providerRemote ? ' is-remote' : ''}`}
                title={`${selectedProvider.name} · ${selectedProvider.model}`}
              >
                {providerRemote ? (
                  <Globe2 size={12} aria-hidden="true" />
                ) : (
                  <Monitor size={12} aria-hidden="true" />
                )}
                {selectedProvider.name}
                {providerRemote ? ' · remote' : ' · local'}
              </span>
            ) : (
              <span className="agent-provider-name">No provider</span>
            )}
            <button
              type="button"
              className="agent-settings-button"
              aria-label="Open AI settings"
              title="Open AI settings"
              onClick={onOpenAiSettings}
            >
              <Settings2 size={13} aria-hidden="true" />
            </button>
            <button
              type="button"
              className="agent-settings-button"
              aria-label="Scheduled agent tasks"
              title="Scheduled agent tasks"
              onClick={() => setScheduledDialogOpen(true)}
            >
              <Clock size={13} aria-hidden="true" />
            </button>
          </div>
        </div>
        <p className="agent-mode-help">{modeDescription(mode)}</p>
        <p className="agent-permission-help">
          {permissionDescription(permissionMode)}
        </p>
        <ProjectActionsBar
          projectRoot={projectRoot}
          disabled={running || creating}
        />
        {runningIds.length > 1 ? (
          <p className="agent-parallel-status" role="status">
            {runningIds.length} agents are running. Each extra session uses its
            own copy of the project.
          </p>
        ) : null}
        {session?.isolated ? (
          <div className="agent-workspace-copy">
            <p>
              This session edits a separate copy
              {session.workspaceBranch ? ` on ${session.workspaceBranch}` : ''}
              {session.workspacePort ? `, port ${session.workspacePort}` : ''}.
              The open project stays unchanged until you apply the copy.
            </p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={
                runningIds.length > 0 ||
                sessions.some((item) => item.running) ||
                !session
              }
              onClick={() => {
                if (!session) return
                void applyAgentWorkspace(session.id)
                  .then((paths) => {
                    setNotice(
                      paths.length === 0
                        ? 'The copy had no changes to apply.'
                        : `Applied ${paths.length} file${paths.length === 1 ? '' : 's'} to the project.`,
                    )
                    onWorkspaceFilesChanged?.()
                  })
                  .catch((reason: unknown) => setError(errorMessage(reason)))
              }}
            >
              Apply copy to project
            </Button>
          </div>
        ) : null}
        <div className="agent-capability-grid">
          <div className="agent-web-row">
            <span
              className={`agent-web-status${
                (webStatus?.enabled && !webStatus.available) ||
                (!webStatus && webStatusChecked)
                  ? ' is-warning'
                  : ''
              }`}
            >
              <Globe2 size={12} aria-hidden="true" />
              {webStatus
                ? webAccessLabel(webStatus)
                : webStatusChecked
                  ? 'Agent web access: unavailable'
                  : 'Agent web access: checking…'}
            </span>
            <button
              type="button"
              className="agent-web-configure"
              aria-label="Configure agent web access"
              onClick={() => setWebDialogOpen(true)}
            >
              Configure
            </button>
          </div>
          <div className="agent-web-row">
            <span
              className={`agent-web-status${
                !mcpServers && mcpServersChecked ? ' is-warning' : ''
              }`}
            >
              <Plug size={12} aria-hidden="true" />
              {mcpServersLabel(mcpServers, mcpServersChecked)}
            </span>
            <button
              type="button"
              className="agent-web-configure"
              aria-label="Configure agent MCP servers"
              onClick={() => setMcpDialogOpen(true)}
            >
              Configure
            </button>
          </div>
          <div className="agent-web-row agent-voice-row">
            <span
              className={`agent-web-status${
                voiceStatus &&
                ((voiceStatus.sttConfigured && !voiceStatus.sttLocal) ||
                  (voiceStatus.ttsConfigured && !voiceStatus.ttsLocal))
                  ? ' is-warning'
                  : !voiceStatus && voiceStatusChecked
                    ? ' is-warning'
                    : ''
              }`}
            >
              <Mic size={12} aria-hidden="true" />
              {voiceStatusLabel(
                voiceStatus,
                voiceStatusChecked,
                voiceStarting,
                voiceRecording,
                voiceTranscribing,
              )}
            </span>
            <button
              type="button"
              className="agent-web-configure"
              aria-label="Configure agent voice"
              onClick={() => setVoiceDialogOpen(true)}
            >
              Configure
            </button>
          </div>
        </div>
        {webDialogOpen ? (
          <WebAccessDialog
            open
            onOpenChange={setWebDialogOpen}
            onStatusChange={setWebStatus}
          />
        ) : null}
        {mcpDialogOpen ? (
          <McpServersDialog
            open
            onOpenChange={setMcpDialogOpen}
            onServersChange={setMcpServers}
          />
        ) : null}
        {scheduledDialogOpen ? (
          <ScheduledTasksDialog
            open
            onOpenChange={setScheduledDialogOpen}
            projectRoot={projectRoot}
          />
        ) : null}
        {voiceDialogOpen ? (
          <VoiceSettingsDialog
            open
            onOpenChange={setVoiceDialogOpen}
            onStatusChange={setVoiceStatus}
          />
        ) : null}
        {deleteConfirm ? (
          <div className="agent-delete-confirm" role="alert">
            <span>Delete this session and its message history?</span>
            <div className="agent-delete-confirm-actions">
              <Button
                type="button"
                variant="destructive"
                size="sm"
                disabled={deleting}
                onClick={() => void confirmDelete()}
              >
                Delete
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={deleting}
                onClick={() => setDeleteConfirm(false)}
              >
                Cancel
              </Button>
            </div>
          </div>
        ) : null}
      </header>

      {providerError ? (
        <div className="agent-banner is-warning" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{providerError}</span>
        </div>
      ) : !providersLoaded ? null : !selectedProvider ? (
        <div className="agent-banner is-warning" role="status">
          <CircleAlert size={14} aria-hidden="true" />
          <span>
            No AI provider is configured. Add a local or remote provider before
            sending an agent message.
          </span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onOpenAiSettings}
          >
            AI settings
          </Button>
        </div>
      ) : providerNeedsKey ? (
        <div className="agent-banner is-warning" role="status">
          <CircleAlert size={14} aria-hidden="true" />
          <span>The selected provider needs an API key.</span>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={onOpenAiSettings}
          >
            AI settings
          </Button>
        </div>
      ) : null}

      {staleSkillSelection ? (
        <div className="agent-banner is-warning" role="alert">
          Skill selection is stale: {staleSkillKeys.join(', ')}. Refresh the picker.
        </div>
      ) : null}
      {error ? (
        <div className="agent-error" role="alert">
          <CircleAlert size={14} aria-hidden="true" />
          <span>{error}</span>
        </div>
      ) : null}
      {notice ? (
        <div className="agent-notice" role="status">
          {notice}
        </div>
      ) : null}
      {session ? (
        <AgentCommandRules
          sessionId={session.id}
          revision={rulesRevision}
          onError={setError}
        />
      ) : null}
      {active && pendingApproval ? (
        <div className="visually-hidden" role="alert">
          Approval required: {pendingApproval.summary}
        </div>
      ) : null}

      <div className="agent-messages">
        {!sessionsLoaded ? (
          <div className="agent-state" role="status">
            <LoaderCircle className="spin" size={16} aria-hidden="true" />
            Loading sessions…
          </div>
        ) : sessions.length === 0 ? (
          <div className="agent-state">
            <span className="empty-icon" aria-hidden="true">
              <Bot size={18} />
            </span>
            <h3>Start an agent session</h3>
            <p>
              Pick Ask, Plan or Build above, then create a session. The agent
              reads this project through Elucid&apos;s tools; Build-mode writes
              and commands always wait for your approval.
            </p>
          </div>
        ) : !selectedId ? (
          <div className="agent-state" role="status">
            <LoaderCircle className="spin" size={16} aria-hidden="true" />
            Loading session…
          </div>
        ) : detailLoading && messages.length === 0 ? (
          <div className="agent-state" role="status">
            <LoaderCircle className="spin" size={16} aria-hidden="true" />
            Loading session…
          </div>
        ) : messages.length === 0 ? (
          <div className="agent-state">
            <span className="empty-icon" aria-hidden="true">
              <Bot size={18} />
            </span>
            <h3>Ready for a task</h3>
            <p>
              Ask the agent to inspect code, explain behavior or make a change.
              Build mode requires an explicit approval for each file write and
              command.
            </p>
          </div>
        ) : (
          <>
          <div className="agent-conversation">
            {messages.map((message) => {
              if (message.role === 'user') {
                return (
                  <div key={message.id} className="agent-user-message">
                    <MessageBubble role="user">{message.content}</MessageBubble>
                    <AgentTurnEvidence
                      message={message}
                      onOpenMemory={onOpenMemory}
                    />
                  </div>
                )
              }
              if (message.role === 'assistant') {
                const call = toolCallOf(message)
                const result = call ? resultsByCallId.get(call.id) : undefined
                return (
                  <div key={message.id} className="agent-step">
                    {message.content.trim() ? (
                      <MessageBubble role="assistant">
                        <AgentReply content={message.content} />
                      </MessageBubble>
                    ) : null}
                    {!call && message.content.trim() ? (
                      <div className="agent-message-actions">
                        <button
                          type="button"
                          className="agent-copy-button"
                          aria-label={copiedMessageId === message.id ? 'Copied reply' : 'Copy reply'}
                          title={copiedMessageId === message.id ? 'Copied' : 'Copy reply'}
                          onClick={() => {
                            void navigator.clipboard?.writeText(message.content).catch(() => undefined)
                            setCopiedMessageId(message.id)
                            window.setTimeout(
                              () => setCopiedMessageId((cur) => (cur === message.id ? null : cur)),
                              1500,
                            )
                          }}
                        >
                          {copiedMessageId === message.id ? (
                            <>
                              <Check size={12} aria-hidden="true" /> Copied
                            </>
                          ) : (
                            <>
                              <Copy size={12} aria-hidden="true" /> Copy
                            </>
                          )}
                        </button>
                        {voiceStatus?.ttsConfigured ? (
                          <SpeakButton
                            text={message.content}
                            voiceStatus={voiceStatus}
                            disabled={voiceBusy}
                            onOpenSettings={() => setVoiceDialogOpen(true)}
                          />
                        ) : null}
                      </div>
                    ) : null}
                    {call ? (
                      <ToolCard
                        call={call}
                        result={result}
                        approval={
                          pendingApproval?.callId === call.id
                            ? pendingApproval
                            : null
                        }
                        approvalBusy={approvalBusyId === call.id}
                        interrupted={!result && pendingApproval?.callId !== call.id && !running}
                        onDecision={(decision) => void decideApproval(decision)}
                        onAllowForSession={() => void allowForSession()}
                      />
                    ) : null}
                    {call && evidenceByCallId.get(call.id) ? (
                      <AgentTurnEvidence
                        message={evidenceByCallId.get(call.id)!}
                        onOpenMemory={onOpenMemory}
                      />
                    ) : null}
                  </div>
                )
              }
              if (message.role === 'context') {
                return (
                  <div key={message.id} className="agent-step">
                    <AgentTurnEvidence
                      message={message}
                      onOpenMemory={onOpenMemory}
                    />
                    <AgentSentStory message={message} />
                  </div>
                )
              }
              if (message.role === 'tool') {
                const callId = toolCallIdOf(message)
                if (callId && assistantCallIds.has(callId)) return null
                const metadata = asRecord(message.metadata) ?? {}
                const name =
                  typeof metadata.toolName === 'string'
                    ? metadata.toolName
                    : 'tool'
                return (
                  <div key={message.id} className="agent-step">
                    <ToolCard
                      call={{
                        id: callId ?? message.id,
                        name,
                        arguments: null,
                        summary:
                          typeof metadata.summary === 'string'
                            ? metadata.summary
                            : toolLabel(name),
                      }}
                      result={toolResultOf(message)}
                      approval={null}
                      approvalBusy={false}
                      interrupted={!toolResultOf(message) && !running}
                      onDecision={() => undefined}
                    />
                    <AgentTurnEvidence
                      message={message}
                      onOpenMemory={onOpenMemory}
                    />
                  </div>
                )
              }
              return null
            })}
            {streamingText ? (
              <MessageBubble role="assistant">
                {streamingText}
              </MessageBubble>
            ) : running ? (
              <div className="agent-working" role="status">
                <LoaderCircle className="spin" size={13} aria-hidden="true" />
                <span className="agent-working-label">Agent is working…</span>
              </div>
            ) : null}
            {fileChanges.length > 0 ? (
              <>
                <div className="agent-changes-toolbar">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    className="agent-restore-all-button"
                    disabled={
                      running ||
                      deleting ||
                      restoreBusyId !== null ||
                      restoreAllBusy
                    }
                    onClick={() => setRestoreAllConfirm(true)}
                  >
                    {restoreAllBusy ? (
                      <LoaderCircle
                        className="spin"
                        size={12}
                        aria-hidden="true"
                      />
                    ) : (
                      <RotateCcw size={12} aria-hidden="true" />
                    )}
                    Restore all changes
                  </Button>
                </div>
                {restoreAllConfirm ? (
                  <div className="agent-restore-all-confirm" role="alert">
                    <span>
                      Restore every recorded file change in this session to its
                      pre-session version? Shell command side effects are not
                      reverted.
                    </span>
                    <div className="agent-restore-all-actions">
                      <Button
                        type="button"
                        variant="destructive"
                        size="sm"
                        disabled={restoreAllBusy}
                        onClick={() => void restoreAllChanges()}
                      >
                        {restoreAllBusy ? (
                          <LoaderCircle
                            className="spin"
                            size={12}
                            aria-hidden="true"
                          />
                        ) : (
                          <RotateCcw size={12} aria-hidden="true" />
                        )}
                        Restore all
                      </Button>
                      <Button
                        type="button"
                        variant="outline"
                        size="sm"
                        disabled={restoreAllBusy}
                        onClick={() => setRestoreAllConfirm(false)}
                      >
                        Cancel
                      </Button>
                    </div>
                  </div>
                ) : null}
                <details className="agent-changes">
                  <summary>
                    {fileChanges.length} file{' '}
                    {fileChanges.length === 1 ? 'change' : 'changes'} in this
                    session
                  </summary>
                  <ul>
                    {fileChanges.map((change, index) => {
                      const action =
                        change.action === 'create'
                          ? 'Created'
                          : change.action === 'restore'
                            ? change.afterHash === null
                              ? 'Restored (removed)'
                              : 'Restored'
                            : 'Changed'
                      return (
                        <li key={change.id} className="agent-change-row">
                          <span>
                            <span
                              className={`agent-change-action is-${change.action}`}
                            >
                              {action}
                            </span>{' '}
                            <code>{change.path}</code>
                          </span>
                          <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            className="agent-restore-button"
                            disabled={
                              running ||
                              deleting ||
                              restoreBusyId !== null ||
                              restoreAllBusy
                            }
                            aria-label={`Restore ${change.path} (change ${index + 1})`}
                            title="Restore the file to the version before this change"
                            onClick={() => void restoreChange(change.id)}
                          >
                            {restoreBusyId === change.id ? (
                              <LoaderCircle
                                className="spin"
                                size={12}
                                aria-hidden="true"
                              />
                            ) : (
                              <RotateCcw size={12} aria-hidden="true" />
                            )}
                            Restore
                          </Button>
                        </li>
                      )
                    })}
                  </ul>
                </details>
              </>
            ) : null}
          </div>
          </>
        )}
        <div ref={messagesEndRef} />
      </div>

      <footer className="agent-composer">
        <label className="agent-composer-label" htmlFor="agent-prompt">
          Message the agent
        </label>
        <div className="agent-composer-box">
          <div className="agent-context-host">
            <SkillPicker
              choices={skills?.userChoices ?? []}
              selected={skillActivations}
              onChange={setSkillActivations}
              disabled={composerDisabled}
              master={skills?.master ?? false}
            />
            {contextExtensions.map((extension) => (
              <div className="agent-context-extension" key={extension.id}>
                {extension.renderControls({
                  items: contextItems,
                  addItems: (items) =>
                    setContextItems((current) => [...current, ...items]),
                  removeItem: (contextId) =>
                    setContextItems((current) =>
                      current.filter((item) => item.contextId !== contextId),
                    ),
                  disabled: composerDisabled,
                  budget: {
                    usedScalars: contextItems.reduce(
                      (total, item) =>
                        total + Array.from(item.retainedText).length,
                      0,
                    ),
                    limitScalars: 16_000,
                  },
                })}
              </div>
            ))}
            {contextExtensions.map((extension) => {
              const extensionProps = {
                items: contextItems,
                addItems: (items: AgentContextItem[]) =>
                  setContextItems((current) => [...current, ...items]),
                removeItem: (contextId: string) =>
                  setContextItems((current) =>
                    current.filter((item) => item.contextId !== contextId),
                  ),
                disabled: composerDisabled,
                budget: {
                  usedScalars: contextItems.reduce(
                    (total, item) => total + Array.from(item.retainedText).length,
                    0,
                  ),
                  limitScalars: 16_000,
                },
              }
              if (extension.renderChip) {
                const hasItems = contextItems.some(
                  (item) => item.source === extension.id,
                )
                return hasItems ? (
                  <div className="agent-context-chips" key={extension.id}>
                    {extension.renderChip(extensionProps)}
                  </div>
                ) : null
              }
              return contextItems
                .filter((item) => item.source === extension.id)
                .map((item) => (
                  <span className="agent-context-chip" key={item.contextId}>
                    {item.label}
                    <button
                      type="button"
                      aria-label={`Remove ${item.label}`}
                      disabled={composerDisabled}
                      onClick={() => extensionProps.removeItem(item.contextId)}
                    >
                      ×
                    </button>
                  </span>
                ))
            })}
            <div className="agent-context-budget" aria-live="polite">
              {contextItems.length} context item{contextItems.length === 1 ? '' : 's'}
              {skillsError ? ` · Skills unavailable: ${skillsError}` : ''}
            </div>
          </div>
          <textarea
            ref={composerRef}
            id="agent-prompt"
            className="agent-composer-input"
            aria-label="Agent message"
            placeholder={
              session
                ? 'Describe what to inspect, change or test…'
                : 'Start a new session to message the agent.'
            }
            value={prompt}
            rows={3}
            disabled={composerDisabled}
            onChange={(event) => setPrompt(event.target.value)}
            onKeyDown={(event) => {
              if (
                event.key === 'Enter' &&
                !event.shiftKey &&
                !isImeKey(event)
              ) {
                event.preventDefault()
                if (!sendDisabled) void sendPrompt()
              }
            }}
          />
          <div className="agent-composer-actions">
            {running ? (
              <Button
                ref={stopRef}
                type="button"
                variant="outline"
                size="sm"
                disabled={cancelling}
                aria-label="Stop agent"
                onClick={() => void stopAgent()}
              >
                {cancelling ? (
                  <LoaderCircle
                    className="spin"
                    size={13}
                    aria-hidden="true"
                  />
                ) : (
                  <Square size={12} aria-hidden="true" />
                )}
                {cancelling ? 'Stopping…' : 'Stop'}
              </Button>
            ) : (
              <>
                <Button
                  type="button"
                  variant="outline"
                  size="sm"
                  className="agent-dictate-button"
                  disabled={
                    voiceStarting || voiceTranscribing || dictationDisabled
                  }
                  aria-label={
                    voiceStarting
                      ? 'Opening microphone'
                      : voiceTranscribing
                        ? 'Transcribing recording'
                        : voiceRecording
                          ? 'Stop dictation and transcribe'
                          : 'Start dictation'
                  }
                  title={
                    voiceStatus?.sttConfigured
                      ? voiceRemote && !sttRemoteConsent
                        ? 'Allow remote speech-to-text for this recording first'
                        : activeVoiceTranscript
                          ? 'Insert or discard the transcript first'
                          : 'Record a dictation'
                      : 'Configure voice to dictate'
                  }
                  onClick={() => void toggleVoice()}
                >
                  {voiceStarting || voiceTranscribing ? (
                    <LoaderCircle
                      className="spin"
                      size={13}
                      aria-hidden="true"
                    />
                  ) : voiceRecording ? (
                    <Square size={12} aria-hidden="true" />
                  ) : (
                    <Mic size={13} aria-hidden="true" />
                  )}
                  {voiceStarting
                    ? 'Starting'
                    : voiceTranscribing
                      ? 'Transcribing'
                      : voiceRecording
                        ? 'Stop'
                        : 'Dictate'}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  className="agent-send-button"
                  disabled={sendDisabled}
                  aria-label="Send message"
                  onClick={() => void sendPrompt()}
                >
                  <Send size={13} aria-hidden="true" />
                  Send
                </Button>
              </>
            )}
          </div>
        </div>
        <AgentUsageMeter
          usage={usage && usage.sessionId === selectedId ? usage : null}
        />
        {voiceStarting ? (
          <p className="agent-voice-status" role="status">
            <LoaderCircle className="spin" size={12} aria-hidden="true" />
            Opening microphone…
          </p>
        ) : voiceRecording ? (
          <div className="agent-voice-recording" role="status">
            <span className="agent-voice-dot" aria-hidden="true" />
            <span className="agent-voice-recording-text">
              Recording
              {voiceInfo?.device ? ` from ${voiceInfo.device}` : ''} ·{' '}
              {formatVoiceTime(voiceElapsedMs)} / {formatVoiceTime(maxVoiceMs)}
              {voiceAtMax ? ' · maximum reached, stop to transcribe' : ''}.
              Leaving the Agent tab cancels.
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-label="Cancel recording"
              onClick={() => void cancelVoice()}
            >
              Cancel
            </Button>
          </div>
        ) : voiceTranscribing ? (
          <p className="agent-voice-status" role="status">
            <LoaderCircle className="spin" size={12} aria-hidden="true" />
            Transcribing…
          </p>
        ) : null}
        {activeVoiceTranscript ? (
          <div
            className="agent-voice-review"
            role="group"
            aria-label="Voice transcript review"
          >
            <div className="agent-voice-review-head">
              Transcript ·{' '}
              {activeVoiceTranscript.endpointLocal ? 'local' : 'remote'} ·{' '}
              {formatVoiceTime(activeVoiceTranscript.durationMs)} ·{' '}
              {activeVoiceTranscript.device}
              {activeVoiceTranscript.droppedFrames > 0
                ? ` · ${activeVoiceTranscript.droppedFrames} audio frames dropped`
                : ''}
            </div>
            <textarea
              className="agent-voice-review-input"
              aria-label="Voice transcript"
              value={activeVoiceTranscript.text}
              rows={2}
              onChange={(event) =>
                setVoiceTranscript((current) =>
                  current
                    ? { ...current, text: event.target.value }
                    : current,
                )
              }
            />
            <div className="agent-voice-review-actions">
              <Button
                type="button"
                size="sm"
                disabled={!activeVoiceTranscript.text.trim()}
                onClick={insertVoiceTranscript}
              >
                Insert
              </Button>
              <Button
                type="button"
                variant="outline"
                size="sm"
                onClick={discardVoiceTranscript}
              >
                Discard
              </Button>
              <span className="agent-voice-review-hint">
                Insert appends to the message. Nothing is sent automatically.
              </span>
            </div>
          </div>
        ) : null}
        {voiceRemote ? (
          <label className="agent-consent">
            <input
              type="checkbox"
              checked={sttRemoteConsent}
              disabled={voiceBusy}
              onChange={(event) => setSttRemoteConsent(event.target.checked)}
            />
            Send microphone audio to the remote speech-to-text endpoint for this
            recording.
          </label>
        ) : null}
        {voiceError ? (
          <div className="agent-error agent-voice-error" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{voiceError}</span>
          </div>
        ) : null}
        {providerRemote && selectedProvider ? (
          <label className="agent-consent">
            <input
              type="checkbox"
              checked={consentRemote}
              disabled={running}
              onChange={(event) => setConsentRemote(event.target.checked)}
            />
            Send this message and its workspace context to the remote provider{' '}
            <strong>{selectedProvider.name}</strong>. The agent can also read
            recorded Stories and run logs. Secrets are masked, and the chat
            shows each text that is sent.
          </label>
        ) : null}
        {!providerReady && providersLoaded ? (
          <p className="agent-hint">
            Configure an AI provider before sending an agent message.
          </p>
        ) : providerRemote && !consentRemote ? (
          <p className="agent-hint">
            Remote use requires consent for each message.
          </p>
        ) : (
          <p className="agent-hint">
            Enter sends; Shift+Enter adds a new line. Approved writes are
            checkpointed in this session.
          </p>
        )}
      </footer>
      <ElucidPanel />
    </section>
  )
}
