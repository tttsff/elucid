import { ChevronDown, ShieldCheck } from 'lucide-react'
import type { Capabilities } from '../types'

export type CapabilityBadgeProps = {
  capabilities: Capabilities | null
  error: string | null
}

function stateLabel(state: string): string {
  return state.replaceAll('_', ' ')
}

export function CapabilityBadge({ capabilities, error }: CapabilityBadgeProps) {
  if (error) {
    return (
      <span className="capability-badge capability-badge-error" role="status">
        <ShieldCheck size={13} aria-hidden="true" />
        Capabilities unavailable
      </span>
    )
  }
  if (!capabilities) {
    return (
      <span className="capability-badge" role="status">
        <ShieldCheck size={13} aria-hidden="true" />
        Capabilities loading
      </span>
    )
  }

  const launchLabel = `launch ${stateLabel(capabilities.launch.state)}`

  return (
    <details className="capability-badge">
      <summary
        aria-label={`Capabilities ${launchLabel}`}
        title={`Capabilities ${launchLabel}`}
      >
        <ShieldCheck size={13} aria-hidden="true" />
        <span className="capability-badge-label">Capabilities</span>
        <span className="capability-badge-summary">{launchLabel}</span>
        <ChevronDown
          size={11}
          className="capability-badge-chevron"
          aria-hidden="true"
        />
      </summary>
      <div className="capability-list" role="status">
        <p>
          <strong>Reading</strong> {stateLabel(capabilities.reading.state)}
          {capabilities.reading.reason ? ` — ${capabilities.reading.reason}` : ''}
          {' '}
          ({capabilities.reading.files} files, {capabilities.reading.ucmNodes} UCM nodes)
        </p>
        <p>
          <strong>Search</strong> {stateLabel(capabilities.search.state)}
          {capabilities.search.reason ? ` — ${capabilities.search.reason}` : ''}
          {' '}
          ({capabilities.search.embeddedChunks}/{capabilities.search.chunks} embedded, model{' '}
          {capabilities.search.modelState})
        </p>
        <p>
          <strong>Language servers</strong>{' '}
          {stateLabel(capabilities.languageServers.state)}
          {capabilities.languageServers.reason
            ? ` — ${capabilities.languageServers.reason}`
            : ''}
          {' '}
          ({capabilities.languageServers.ready} ready, {capabilities.languageServers.enabled}{' '}
          enabled of {capabilities.languageServers.total})
        </p>
        <p>
          <strong>Launch</strong> {stateLabel(capabilities.launch.state)}
          {capabilities.launch.reason ? ` — ${capabilities.launch.reason}` : ''}
        </p>
        <p>
          <strong>Preview</strong> {stateLabel(capabilities.preview.state)}
          {capabilities.preview.reason ? ` — ${capabilities.preview.reason}` : ''}
        </p>
        <p>
          <strong>Recorder</strong> {stateLabel(capabilities.recorder.state)}
          {capabilities.recorder.reason ? ` — ${capabilities.recorder.reason}` : ''}
        </p>
        <p>
          <strong>OTLP</strong> {stateLabel(capabilities.otlp.state)}
          {capabilities.otlp.reason ? ` — ${capabilities.otlp.reason}` : ''}
        </p>
        <p>
          <strong>Runtime adapters</strong>{' '}
          {capabilities.runtimeAdapters.length === 0
            ? 'none'
            : capabilities.runtimeAdapters
                .map(
                  (adapter) =>
                    `${adapter.adapterId}${adapter.version ? ` ${adapter.version}` : ''}: ${stateLabel(adapter.state)}${adapter.reason ? ` (${adapter.reason})` : ''}`,
                )
                .join(', ')}
        </p>
        <p>
          <strong>Browser adapters</strong>{' '}
          {capabilities.browserAdapters.length === 0
            ? 'none'
            : capabilities.browserAdapters
                .map(
                  (adapter) =>
                    `${adapter.adapterId}${adapter.version ? ` ${adapter.version}` : ''}: ${stateLabel(adapter.state)}${adapter.reason ? ` (${adapter.reason})` : ''}`,
                )
                .join(', ')}
        </p>
        <p>
          <strong>Agents</strong>{' '}
          {capabilities.agents.length === 0
            ? 'none attached'
            : capabilities.agents
                .map(
                  (agent) =>
                    `${agent.agentId} ${agent.agentVersion} (protocol ${agent.protocolVersion}${agent.pid !== null ? `, pid ${agent.pid}` : ''})`,
                )
                .join(', ')}
        </p>
        <p>
          <strong>Correlation</strong> {stateLabel(capabilities.correlation.state)}
          {capabilities.correlation.reason ? ` — ${capabilities.correlation.reason}` : ''}
        </p>
        <p>
          <strong>AI</strong> {stateLabel(capabilities.ai.state)}
          {capabilities.ai.reason ? ` — ${capabilities.ai.reason}` : ''}
        </p>
        <p>
          <strong>External fallback</strong>{' '}
          {capabilities.externalFallback ? 'available' : 'unavailable'}
        </p>
      </div>
    </details>
  )
}
