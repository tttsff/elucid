export type ActionKind = 'ui' | 'inbound_request' | 'command' | 'background' | 'other'

export type ActionStatus = 'running' | 'completed' | 'failed'

export type StepKind =
  | 'ui_event'
  | 'http_client'
  | 'http_server'
  | 'method'
  | 'db_query'
  | 'process'
  | 'other'

export type Stage =
  | 'ui'
  | 'network'
  | 'backend'
  | 'data'
  | 'external'
  | 'process'
  | 'unknown'

export type StepStatus = 'unset' | 'ok' | 'error'

export type SourceResolution = 'direct' | 'mapped' | 'inferred' | 'unknown'

export type SourceRef = {
  path: string
  startLine: number
  startColumn: number
  endLine: number | null
  endColumn: number | null
  symbol: string | null
  language: string | null
  resolution: SourceResolution
  resolvedBy: string | null
  fileHash: string | null
}

export type Frame = {
  function: string | null
  file: string
  line: number
  column: number
  isApplication: boolean
}

export type Action = {
  id: string
  sessionId: string
  kind: ActionKind
  label: string
  trigger: string | null
  rootTraceIds: string[]
  startedAtMs: number
  endedAtMs: number | null
  durationMs: number | null
  status: ActionStatus
  sourceRefs: SourceRef[]
}

export type Step = {
  id: string
  traceId: string
  actionId: string | null
  parentId: string | null
  kind: StepKind
  stage: Stage
  name: string
  service: string | null
  status: StepStatus
  error: string | null
  startedAtMs: number
  durationMs: number
  attributes: Record<string, unknown>
  source: SourceRef | null
  sourceResolution: SourceResolution
  callSite: SourceRef | null
  frames: Frame[]
}

export type StoryStep = {
  step: Step
  title: string
  depth: number
}

export type Story = {
  action: Action
  steps: StoryStep[]
}

export type ManualStart = {
  program: string
  args: string[]
  port: number
}

export type SessionInfo = {
  sessionId: string
  previewUrl: string
  ingestUrl: string
}

export type ProjectSummary = {
  root: string
  files: number
  ucmNodes: number
  ucmEdges: number
}

export type SourceContent = {
  path: string
  content: string
}
