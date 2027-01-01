import type { Stage, StepKind } from '../types'

export const stepKindLabel: Record<StepKind, string> = {
  ui_event: 'UI event',
  http_client: 'HTTP client',
  http_server: 'HTTP server',
  method: 'Method',
  db_query: 'DB query',
  process: 'Process',
  web_socket: 'WebSocket',
  navigation: 'Navigation',
  console: 'Console',
  cache: 'Cache',
  queue_publish: 'Queue publish',
  queue_consume: 'Queue consume',
  cloud_call: 'Cloud call',
  log: 'Log',
  error: 'Error',
  other: 'Other',
}

export const stageLabel: Record<Stage, string> = {
  ui: 'UI',
  network: 'Network',
  backend: 'Backend',
  data: 'Data',
  external: 'External',
  cloud: 'Cloud',
  process: 'Process',
  unknown: 'Unknown',
}

export function formatDuration(durationMs: number): string {
  if (durationMs < 1000) return `${durationMs} ms`
  if (durationMs < 60_000) {
    return `${(durationMs / 1000).toFixed(durationMs % 1000 === 0 ? 0 : 1)} s`
  }
  const minutes = Math.floor(durationMs / 60_000)
  const seconds = Math.round((durationMs % 60_000) / 1000)
  return `${minutes}m ${seconds}s`
}
