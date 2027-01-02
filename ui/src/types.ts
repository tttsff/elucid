export type ActionKind = 'ui' | 'inbound_request' | 'command' | 'background' | 'other'

export type ActionStatus = 'running' | 'completed' | 'failed'

export type StepKind =
  | 'ui_event'
  | 'http_client'
  | 'http_server'
  | 'method'
  | 'db_query'
  | 'process'
  | 'web_socket'
  | 'navigation'
  | 'console'
  | 'cache'
  | 'queue_publish'
  | 'queue_consume'
  | 'cloud_call'
  | 'log'
  | 'error'
  | 'other'

export type Stage =
  | 'ui'
  | 'network'
  | 'backend'
  | 'data'
  | 'external'
  | 'cloud'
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
  ucmNodeId?: string | null
}

export type Frame = {
  function: string | null
  file: string
  line: number
  column: number
  module?: string | null
  isApplication: boolean
}

export type LinkProvenance = 'propagated' | 'inferred' | 'related'

export type StepLink = {
  traceId: string
  spanId: string
  provenance: LinkProvenance
  reason: string | null
  confidence: number | null
}

export type AdapterProvenance = {
  adapterId: string
  version: string
  agentId: string | null
  agentVersion: string | null
}

export type RawEvidence = {
  source: string
  receivedAtMs: number
  payload: unknown
  truncated: boolean
}

export type RedactionState = 'clean' | 'redacted' | 'partial'

export type ValueRef = {
  hash: string
  mediaType: string | null
  size: number
  truncated: boolean
  redaction: RedactionState
  label?: string | null
  binary?: boolean
}

export type ActionSource = 'browser' | 'otlp' | 'command' | 'engine' | 'other'

export type ActionProvenance = {
  source: ActionSource
  adapter: AdapterProvenance | null
}

export type AgentSummary = {
  agentId: string
  agentVersion: string
  protocolVersion: number
  pid: number | null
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
  rootProvenance?: ActionProvenance | null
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
  links?: StepLink[]
  language?: string | null
  processId?: string | null
  adapter?: AdapterProvenance | null
  rawEvidence?: RawEvidence | null
  values?: ValueRef[]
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

export type RepeatedQuery = {
  id: string
  statement: string
  count: number
  totalDurationMs: number
  locations: { stepId: string; source: SourceRef | null; count: number }[]
}

export type TimingChange = 'unchanged' | 'slower' | 'faster'

export type StepRuns = {
  stepId: string
  source: SourceRef | null
  count: number
  totalDurationMs: number
  errors: string[]
}

export type ComparedStep = {
  kind: StepKind
  stage: Stage
  title: string
  before: StepRuns | null
  after: StepRuns | null
  timing: TimingChange
  newErrors: string[]
  goneErrors: string[]
}

export type StoryComparison = {
  before: { action: Action; queries: number }
  after: { action: Action; queries: number }
  timing: TimingChange
  rows: ComparedStep[]
  timingMinDeltaMs: number
  timingMinPercent: number
}

export type ManualStart = {
  program: string
  args: string[]
  port: number
}

export type RunCommand = {
  program: string
  args: string[]
}

export type PlanSource = 'manual' | 'generic_launcher' | 'compose' | 'adapter'

export type NodeKind = 'app' | 'service' | 'database' | 'compose' | 'other'

export type Ownership = 'engine_owned' | 'pre_existing'

export type PortSpec = {
  name: string
  preferred: number
  env: string
}

export type ReadinessCheck =
  | { kind: 'tcp'; port: string; timeoutMs: number }
  | { kind: 'http'; port: string; path: string; wantStatus: number | null; timeoutMs: number }
  | { kind: 'log'; pattern: string; timeoutMs: number }
  | { kind: 'process'; timeoutMs: number }

export type PlanEvidence = {
  path: string
  line: number | null
  summary: string
}

export type PrepStep = {
  label: string
  command: RunCommand
  cwd: string
  env: Record<string, string>
}

export type PreviewSpec = {
  nodeId: string
  port: string
  path: string
}

export type RunNode = {
  id: string
  label: string
  kind: NodeKind
  command: RunCommand
  cwd: string
  env: Record<string, string>
  ports: PortSpec[]
  readiness: ReadinessCheck[]
  dependsOn: string[]
  ownership: Ownership
  evidence: PlanEvidence[]
}

export type RunPlan = {
  schemaVersion: number
  title: string
  source: PlanSource
  preview: PreviewSpec | null
  prep: PrepStep[]
  nodes: RunNode[]
  detectedFingerprint: string | null
  confirmedFingerprint: string | null
  createdAtMs: number
  updatedAtMs: number
}

export type DetectionOutcome = {
  fingerprint: string
  candidates: RunPlan[]
  warnings: string[]
}

export type PlanDiffEntry = {
  field: string
  saved: string | null
  detected: string | null
}

export type RunPlanView = {
  saved: RunPlan | null
  detected: DetectionOutcome | null
  changed: boolean
  confirmationRequired: boolean
  diff: PlanDiffEntry[]
}

export type NodeState = 'pending' | 'starting' | 'ready' | 'failed' | 'crashed' | 'stopped'

export type SessionNodeInfo = {
  id: string
  label: string
  kind: NodeKind
  state: NodeState
  ports: Record<string, number>
  readiness: ReadinessCheck[]
  pid: number | null
  error: string | null
  exitCode: number | null
  restartable: boolean
}

export type Capability = {
  state: string
  reason: string | null
}

export type RuntimeCapability = {
  adapterId: string
  version: string | null
  state: string
  reason: string | null
}

export type ReadingCapability = {
  state: string
  reason: string | null
  files: number
  ucmNodes: number
  ucmEdges: number
}

export type SearchCapability = {
  state: string
  reason: string | null
  chunks: number
  embeddedChunks: number
  modelState: string
  modelLoaded: boolean
}

export type LanguageServersCapability = {
  state: string
  reason: string | null
  enabled: number
  ready: number
  total: number
}

export type Capabilities = {
  reading: ReadingCapability
  search: SearchCapability
  languageServers: LanguageServersCapability
  launch: Capability
  preview: Capability
  recorder: Capability
  externalFallback: boolean
  otlp: Capability
  runtimeAdapters: RuntimeCapability[]
  browserAdapters: RuntimeCapability[]
  agents: AgentSummary[]
  correlation: Capability
  ai: Capability
}

export type RunSessionState = 'running' | 'stopped' | 'failed' | 'interrupted'

export type RecorderInjection =
  | 'injected'
  | 'missing_head'
  | 'non_html'
  | 'failed'

export type TerminalCommand = {
  program: string
  args: string[]
}

export type TerminalResult = {
  actionId: string
  exitCode: number | null
  output: string[]
  durationMs: number
  status: ActionStatus
  error: string | null
}

export type TerminalOpenRequest = {
  cols: number
  rows: number
  shell?: string
  cwd?: string
  shellIntegration?: boolean
}

export type TerminalInfo = {
  id: string
  shell: string
  cwd: string
  shellIntegration?: boolean
}

export type TerminalEvent =
  | { type: 'output'; data: string }
  | { type: 'exit'; code: number | null; signal: string | null }

export type StartupStatus = {
  error: string | null
}

export type SessionInfo = {
  sessionId: string
  previewUrl: string
  previewPath: string | null
  ingestUrl: string
  state: RunSessionState
  planFingerprint: string
  nodes: SessionNodeInfo[]
  prepLogs: string[]
  capabilities: Capabilities
  recorderInjection: RecorderInjection | null
  valuesMode: boolean
}

export type Payload = {
  hash: string
  mediaType: string | null
  content: number[]
  truncated: boolean
  redaction: RedactionState
}

export type ProjectSummary = {
  root: string
  files: number
  ucmNodes: number
  ucmEdges: number
  workspaceGeneration?: number
}

export type SourceContent = {
  path: string
  content: string
  fileHash: string
}

export type FileWriteRequest = {
  path: string
  content: string
  expectedHash: string | null
  create: boolean
}

export type SavedFile = {
  path: string
  fileHash: string
}

export type SavedFolder = {
  path: string
}

export type FileState =
  | 'parsed'
  | 'indexed_text'
  | 'catalogued'
  | 'excluded'
  | 'error'

export type FileReasonCode =
  | 'binary'
  | 'media'
  | 'archive'
  | 'oversized'
  | 'unsupported'
  | 'vcs_ignore'
  | 'vendor'
  | 'user_exclusion'
  | 'read_error'
  | 'decode_error'
  | 'parse_error'

export type FileReason = {
  code: FileReasonCode
  detail: string | null
}

export type ProjectFileInfo = {
  relativePath: string
  language: string | null
  state: FileState
  reason: FileReason | null
  size: number
  fileHash: string | null
  encoding: string | null
}

export type ScanError = {
  path: string | null
  message: string
}

export type ProviderCapabilities = {
  structure: boolean
  symbols: boolean
  references: boolean
  calls: boolean
  types: boolean
  docs: boolean
}

export type UcmOrigin = 'grammar' | 'lsp' | 'text' | 'enrichment'

export type UcmConfidence = 'resolved' | 'syntactic' | 'heuristic'

export type ProviderStatus = {
  id: string
  version: string
  origin: UcmOrigin
  languages: string[]
  capabilities: ProviderCapabilities
  nodes: number
  edges: number
}

export type IndexRunState = 'idle' | 'running' | 'ready' | 'cancelled' | 'error'

export type IndexStage =
  | 'discovering'
  | 'extracting'
  | 'resolving'
  | 'persisting'

export type IndexStatus = {
  root: string | null
  state: IndexRunState
  stage: IndexStage | null
  completed: number
  total: number
  files: number
  ucmNodes: number
  ucmEdges: number
  indexedAtMs: number | null
  startedAtMs: number | null
  finishedAtMs: number | null
  error: string | null
  watcherError: string | null
  includeExcluded: boolean
}

export type LanguageServerState =
  | 'disabled'
  | 'missing'
  | 'idle'
  | 'starting'
  | 'ready'
  | 'failed'

export type LanguageServerStatus = {
  id: string
  name: string
  languages: string[]
  enabled: boolean
  defaultCommand: string
  configuredCommand: string | null
  effectiveCommand: string
  executable: string | null
  state: LanguageServerState
  reason: string | null
  capabilities: ProviderCapabilities | null
}

export type LanguageServerUpdate = {
  id: string
  enabled: boolean
  command: string | null
}

export type EditorLspCommand =
  | {
      open: {
        path: string
        languageId: string
        version: number
        text: string
      }
    }
  | {
      change: {
        path: string
        version: number
        changes: Array<{
          range?: {
            start: { line: number; character: number }
            end: { line: number; character: number }
          }
          text: string
        }>
      }
    }
  | { close: { path: string } }
  | { save: { path: string } }
  | { notify: { method: string; params: unknown } }
  | { request: { requestId: number; method: string; params: unknown } }
  | { cancel: { requestId: number } }
  | 'shutdown'

export type EditorLspTrustDecision = 'granted' | 'declined'

export type EditorLspDiagnosticSnapshot = {
  serverId: string
  uri: string
  diagnostics: unknown[]
  truncated: boolean
}

export type EditorLspEventEnvelope = {
  serverId: string
  event: unknown
}

export type WorkspaceSnapshotSummary = {
  id: string
  projectRoot: string
  savedAtMs: number
  tabCount: number
  hasHistory: boolean
}

/** The complete v1 record is validated by Engine; the UI treats it as data. */
export type WorkspaceSnapshotV1 = Record<string, unknown>

export type WorkspacePreferences = {
  rememberWorkspace: boolean
  rememberTerminalHistory: boolean
  keepRawFileCheckpoints: boolean
}

export type WorkspacePurgeReport = {
  snapshots: number
  history: number
  checkpoints?: number
}

export type LocalDataStatus = {
  rawCheckpointCount: number
  rawCheckpointBytes: number
  keepRawFileCheckpoints: boolean
}

export type WorkspaceDirtyProbe = {
  requestId: string
  generation: number
  paths: string[]
}

export type WorkspaceDirtyProbeResponse = {
  requestId: string
  generation: number
  dirtyPaths: string[]
}

export type WorkspaceEventEnvelope = {
  event: { dirtyProbeRequested: WorkspaceDirtyProbe } | 'streamOverflow'
}

export type IndexReport = {
  root: string
  indexedAtMs: number | null
  includeExcluded: boolean
  files: ProjectFileInfo[]
  directories: string[]
  errors: ScanError[]
  providers: ProviderStatus[]
  ucmNodes: number
  ucmEdges: number
}

export type UcmNodeKind =
  | 'file'
  | 'module'
  | 'namespace'
  | 'type'
  | 'function'
  | 'method'
  | 'field'
  | 'doc_section'
  | 'config_entity'
  | 'other'

export type UcmEdgeKind =
  | 'contains'
  | 'defines'
  | 'imports'
  | 'references'
  | 'calls'
  | 'extends'
  | 'implements'
  | 'documents'
  | 'config_reference'
  | 'other'

export type UcmNode = {
  id: string
  kind: UcmNodeKind
  name: string
  qualifiedName: string | null
  file: string
  startLine: number
  startColumn: number
  endLine: number
  endColumn: number
  language: string
  origin: UcmOrigin
  confidence: UcmConfidence
  attributes: Record<string, unknown>
}

export type UcmEdge = {
  from: string
  to: string
  kind: UcmEdgeKind
  origin: UcmOrigin
  confidence: UcmConfidence
  attributes: Record<string, unknown>
}

export type RelatedNode = {
  node: UcmNode
  edge: UcmEdge | null
}

export type ArchitectureGroup = {
  key: string
  language: string | null
  nodes: number
  files: number
}

export type StructureFile = {
  path: string
  language: string | null
  state: FileState
  symbols: number
  fileHash: string | null
}

export type StructureOverview = {
  root: string
  architecture: ArchitectureGroup[]
  files: StructureFile[]
  totalSymbols: number
}

export type SymbolContext = {
  node: UcmNode
  definitions: UcmNode[]
  references: RelatedNode[]
  callers: RelatedNode[]
  callees: RelatedNode[]
  imports: RelatedNode[]
  types: RelatedNode[]
  dependencies: RelatedNode[]
  dependents: RelatedNode[]
  impact: UcmNode[]
}

export type SearchMode = 'hybrid' | 'literal' | 'regex'

export type SearchRequest = {
  query: string
  mode?: SearchMode
  limit?: number
}

export type SearchResult = {
  chunkId: string
  path: string
  language: string | null
  kind: string
  symbol: string | null
  qualifiedName: string | null
  origin: string | null
  confidence: string | null
  fileHash: string | null
  startLine: number
  endLine: number
  title: string
  snippet: string
  score: number
  matchedBy: string[]
  lexicalScore: number | null
  semanticScore: number | null
  exact: boolean
}

export type SearchResponse = {
  query: string
  requestedMode: SearchMode
  effectiveMode: SearchMode
  results: SearchResult[]
  total: number
  tookMs: number
  semanticUsed: boolean
  warnings: string[]
}

export type ModelAssetState =
  | 'missing'
  | 'downloading'
  | 'verifying'
  | 'ready'
  | 'failed'

export type EmbeddingModelInfo = {
  id: string
  version: string
  dimension: number
  promptVersion: string
  maxTokens: number
  source: string
  license: string
}

export type ModelAssetStatus = {
  state: ModelAssetState
  bytesDownloaded: number
  totalBytes: number
  error: string | null
  directory: string | null
  model: EmbeddingModelInfo
}

export type EmbeddingJobStatus = {
  running: boolean
  pending: boolean
  error: string | null
  embedded: number
  total: number
}

export type SearchStatus = {
  projectRoot: string | null
  indexed: boolean
  indexing: boolean
  revision: number | null
  chunks: number
  embeddedChunks: number
  model: ModelAssetStatus
  modelLoaded: boolean
  embedding: EmbeddingJobStatus
  message: string | null
}

export type AiProviderKind = 'open_ai_compatible' | 'anthropic' | 'gemini'

export type AiProvider = {
  id: string
  name: string
  kind: AiProviderKind
  baseUrl: string
  model: string
  timeoutMs: number
  contextTokens: number
  isDefault: boolean
  local: boolean
  hasKey: boolean
  keyPersisted: boolean
}

export type AiProviderInput = {
  id?: string | null
  name: string
  kind: AiProviderKind
  baseUrl: string
  model: string
  timeoutMs: number
  contextTokens: number
  isDefault: boolean
}

export type AiKeyStatus = {
  present: boolean
  persisted: boolean
}

export type StoryTarget =
  | { kind: 'action'; actionId: string }
  | { kind: 'step'; actionId: string; stepId: string }

export type AiTarget =
  | StoryTarget
  | {
      kind: 'file'
      path: string
      startLine?: number | null
      endLine?: number | null
    }
  | { kind: 'search'; query: string }
  | { kind: 'selection'; path: string; startLine: number; endLine: number }

export type AiSource = {
  id: string
  kind: string
  label: string
  path: string | null
  startLine: number | null
  endLine: number | null
  actionId: string | null
  stepId: string | null
  detail: string | null
}

export type AiPreviewRequest = {
  target: AiTarget
  includeValues: boolean
}

export type AiPreview = {
  provider: AiProvider
  targetLabel: string
  context: string
  sources: AiSource[]
  estimatedTokens: number
  budgetTokens: number
  valuesIncluded: boolean
  remote: boolean
  hasKey: boolean
}

export type AiStreamEvent =
  | { type: 'delta'; text: string }
  | {
      type: 'done'
      answerId: string
      answer: string
      citations: string[]
      unmatched: string[]
      provider: string
      model: string
    }
  | { type: 'error'; message: string; code: string }

export type AiAnswer = {
  id: string
  targetKind: string
  targetId: string | null
  question: string
  answer: string
  providerId: string
  providerName: string
  model: string
  citations: string[]
  sources: AiSource[]
  createdAtMs: number
}

export type AiExplainRequest = {
  target: AiTarget
  question: string
  profileId: string | null
  includeValues: boolean
  consentRemote: boolean
  history: Array<{ role: 'user' | 'assistant'; content: string }>
  images?: string[]
}

export type RetentionPolicy = {
  days: number
  maxBytes: number
}

export type EvidenceUsage = {
  actions: number
  steps: number
  payloads: number
  payloadBytes: number
  answers: number
  agentSessions: number
  agentMessages: number
  agentFileChanges: number
  agentBytes: number
  evidenceBytes: number
  databaseBytes: number
}

export type PruneReport = {
  actions: number
  steps: number
  payloads: number
  answers: number
  agentSessions: number
  sessions: number
  freedBytes: number
}

export type Diagnostics = Record<string, unknown>


export type AgentMode = 'ask' | 'plan' | 'build'

export type AgentPermissionMode =
  | 'supervised'
  | 'auto_accept_edits'
  | 'full_access'

export type AgentSessionView = {
  id: string
  projectRoot: string
  title: string
  mode: AgentMode
  permissionMode?: AgentPermissionMode
  providerId: string | null
  model: string | null
  createdAtMs: number
  updatedAtMs: number
  workspaceRoot?: string | null
  workspaceBranch?: string | null
  workspacePort?: number | null
  isolated?: boolean
  running?: boolean
}

export type AgentMessageView = {
  id: string
  sessionId: string
  role: 'user' | 'assistant' | 'tool' | string
  content: string
  metadata: unknown
  createdAtMs: number
}

export type AgentFileChangeView = {
  id: string
  sessionId: string
  toolCallId: string
  path: string
  action: string
  beforeHash: string | null
  afterHash: string | null
  createdAtMs: number
}

export type AgentSessionDetail = {
  session: AgentSessionView
  messages: AgentMessageView[]
  fileChanges: AgentFileChangeView[]
  usage?: AgentUsage
}

/** Token use in one agent session. Estimates are never part of `reported*`. */
export type AgentUsage = {
  sessionId: string
  requests: number
  reportedInputTokens: number
  reportedOutputTokens: number
  estimatedInputTokens: number
  estimatedOutputTokens: number
  /** Requests where part of the usage is unknown and not in the sums. */
  incompleteRequests: number
  /** Replies from before Elucid recorded usage; not in the sums. */
  unrecordedReplies: number
  latest: {
    model: string
    contextTokens: number
    inputTokens: number | null
    estimated: boolean
  } | null
}

export type AttachmentKind = 'file' | 'selection' | 'symbol' | 'directory'

export type AttachmentRange = {
  startLine: number
  startColumn: number
  endLine: number
  endColumn: number
}

export type AgentAttachmentRequest = {
  kind: AttachmentKind
  path: string
  range?: AttachmentRange | null
  symbol?: string | null
  unsavedContent?: string | null
}

export type AgentContextItem = {
  contextId: string
  source: string
  label: string
  descriptor: Record<string, unknown>
  providerText: string
  providerDigest: string
  retainedText: string
  retainedDigest: string
  truncated: boolean
  omitted: boolean
}

export type TextEditInput = {
  old: string
  new: string
}

export type PatchFileRequest = {
  path: string
  baseHash?: string | null
  create: boolean
  edits: TextEditInput[]
  replacement?: string | null
}

export type ChangeHunkView = {
  id: string
  old: string
  new: string
}

export type AgentChangeSetView = {
  proposalId: string
  path: string
  baseHash: string
  create: boolean
  format: {
    bom: boolean
    lineEnding: 'lf' | 'crlf' | 'cr'
    finalNewline: boolean
  }
  hunks: ChangeHunkView[]
  secretWarning: boolean
}

export type AgentChangeSetDecision =
  | 'deny'
  | { apply: { hunkIds: string[] } }

export type AgentChangeSetResult = {
  status: string
  applied: number
  rejected: number
  fileHash?: string | null
  format?: AgentChangeSetView['format'] | null
  secretWarning: boolean
}

export type AgentChangeSetDecisionOutcome = {
  status: string
  apply?: {
    applyId: string
    kind: 'hunk' | 'replace'
    paths: string[]
    probe: WorkspaceDirtyProbe
  } | null
  result?: AgentChangeSetResult | null
}

export type ApplyCommitRequest = {
  applyId: string
  kind: 'hunk' | 'replace'
  paths: string[]
  probe: WorkspaceDirtyProbe
}

export type ReplaceQuery = {
  query: string
  caseSensitive: boolean
  wholeWord: boolean
}

export type ReplaceMatch = {
  path: string
  start: number
  end: number
}

export type ReplacePlan = {
  id: string
  query: ReplaceQuery
  replacement: string
  matches: ReplaceMatch[]
  baseHashes: Record<string, string>
  baseDocuments: Record<string, string>
  afterHashes: Record<string, string>
}

export type ReplaceOutcome = {
  documents: Record<string, string>
  applied: number
  skipped: number
}

export type ReplacePrepareRequest = {
  paths: string[]
  query: ReplaceQuery
  replacement: string
}

export type GitCommandOutput = {
  stdout: string
  stderr: string
  code: number
}

export type GitTrustPreview = {
  projectRoot: string
  executable: string
  argvDigest: string
}

export type GitTrustRecord = GitTrustPreview & {
  grantedAtMs: number
}

export type GitIdentity = {
  name: string | null
  email: string | null
}

export type GitStagedEntry = {
  path: string
  originalPath: string | null
  status: string
}

export type GitWriteState = {
  allowed: boolean
  token: string
  branch: string | null
  staged: GitStagedEntry[]
  conflicts: number
  operation: string | null
  identity: GitIdentity
  skippedHooks: string[]
  signingSkipped: boolean
}

export type GitCommitResult = {
  oid: string
  branch: string | null
}

export type GitGutterView = {
  path: string
  documentVersion: number
  savedHash: string
  output: GitCommandOutput
  suppressed: boolean
  reason?: string | null
}

export type MediaOpenResult = {
  token: string
  mime: string
  width: number
  height: number
  frames: number
  size: number
}

export type AgentContextPreviewItem = {
  contextId: string
  status: string
  reason?: string | null
}

export type AgentContextPreviewLimits = {
  maxItems: number
  maxProviderBytes: number
  maxRetainedScalarsPerItem: number
  maxRetainedScalarsPerTurn: number
  maxLabelScalars: number
  maxDescriptorBytes: number
}

export type AgentContextPreview = {
  items: AgentContextPreviewItem[]
  accepted: number
  truncated: number
  dropped: number
  omitted: number
  limits: AgentContextPreviewLimits
}

export type AgentSendRequest = {
  sessionId: string
  prompt: string
  profileId?: string | null
  consentRemote?: boolean
  skillActivations?: string[]
  contextItems?: AgentContextItem[]
  images?: string[]
}

export type AgentApprovalDecision = 'approve' | 'deny'

export type AgentTestScopeDetails = TestScope

export type AgentTestCommandDetails = {
  program: string
  args: string[]
  cwd: string
  // Environment KEYS only. Values are never part of the payload.
  envKeys: string[]
}

export type AgentTestProviderDetails = TestProviderStatus

export type AgentTestRootDetails = {
  id: string
  providerId: string
  label: string
  cwd: string
}

export type AgentRunTestsDetails = {
  kind: 'runTests'
  previewId: string
  runId: string
  label: string
  providerId: string
  rootId: string
  profileId: string
  scope: AgentTestScopeDetails
  expiresAtMs: number
  commands: AgentTestCommandDetails[]
}

export type AgentDiscoverTestsDetails = {
  kind: 'discoverTests'
  projectRoot: string
  discoveryMayExecuteTooling: boolean
  providers: AgentTestProviderDetails[]
  roots: AgentTestRootDetails[]
  notice: string
}

export type AgentApprovalDetails =
  | {
      kind: 'writeFile'
      path: string
      create: boolean
      beforeHash: string | null
      afterHash: string
    }
  | {
      kind: 'runCommand'
      program: string
      args: string[]
      cwd: string
      resolvedProgram?: string
      skillRoot?: boolean
      skillRootPath?: string | null
      sessionRule?: AgentSessionRuleOffer
    }
  | {
      kind: 'webAction'
      action: 'click' | 'fill' | 'select' | 'check' | 'uncheck' | 'press'
      ref: string | null
      value: string | null
      key: string | null
      url: string | null
      title: string | null
    }
  | { kind: 'openUrl'; url: string }
  | { kind: 'openPath'; path: string }
  | { kind: 'launchApp'; program: string; resolvedProgram?: string; args: string[] }
  | {
      kind: 'mcpCall'
      serverId: string
      serverName: string
      tool: string
      description: string
      parameters: string
      arguments: unknown
      transport: string
    }
  | AgentRunTestsDetails
  | AgentDiscoverTestsDetails

export type AgentSandboxStatus = {
  backend: string
  available: boolean
  detail: string
}

export type AgentSessionRuleOffer = {
  eligible: boolean
  blockedReason: string | null
  sandbox: AgentSandboxStatus
}

export type SessionCommandRule = {
  id: string
  sessionId: string
  program: string
  args: string[]
  cwd: string
  createdAtMs: number
}

export type AgentStreamEvent =
  | { type: 'delta'; text: string }
  | { type: 'message'; message: AgentMessageView }
  | {
      type: 'approval_requested'
      callId: string
      tool: string
      summary: string
      details: AgentApprovalDetails
      diff: string | null
    }
  | { type: 'usage'; usage: AgentUsage }
  | { type: 'done'; sessionId: string }
  | { type: 'cancelled'; sessionId: string }
  | { type: 'error'; code: string; message: string }

export type McpTransport =
  | { type: 'stdio'; command: string; args: string[] }
  | { type: 'http'; url: string }

export type McpToolDefinition = {
  name: string
  description: string
  parameters: string
  digest: string
}

export type McpSkippedTool = {
  name: string
  reason: string
}

export type McpSecretStatus = {
  name: string
  present: boolean
}

export type McpServerView = {
  id: string
  name: string
  enabled: boolean
  transport: McpTransport
  secrets: McpSecretStatus[]
  approved: boolean
  needsReview: boolean
  tools: McpToolDefinition[]
}

export type McpToolChanges = {
  changed: string[]
  added: string[]
  removed: string[]
}

export type McpTestResult = {
  ok: boolean
  error: string | null
  tools: McpToolDefinition[]
  skipped: McpSkippedTool[]
  changes: McpToolChanges | null
}

export type McpSecretInput = {
  name: string
  value?: string | null
}

export type McpServerInput = {
  id?: string | null
  name: string
  transport: McpTransport
  secrets: McpSecretInput[]
}

export type WebSettings = {
  enabled: boolean
  searchEnabled: boolean
  obscuraPath: string | null
}

export type WebStatus = {
  enabled: boolean
  searchEnabled: boolean
  obscuraPath: string | null
  resolvedPath: string | null
  version: string | null
  available: boolean
  error: string | null
  searchProvider: string
}

export type VoiceLanguageMode = 'none' | 'language' | 'languages'

export type VoiceSettings = {
  sttEngine?: string
  sttBaseUrl: string
  sttModel: string
  sttLanguageMode: VoiceLanguageMode
  sttLanguage: string
  /** `fast`: the voice on this computer. Anything else: the endpoint. */
  ttsEngine?: string
  ttsBaseUrl: string
  ttsModel: string
  ttsVoice: string
  ttsFormat: string
  inputBackend: string
  inputDevice: string | null
  includeScreen?: boolean
  /** Empty listens always; otherwise Elucid waits for this word. */
  wakeWord?: string
  /** Minutes of talk after the wake word before it waits again. */
  wakeMinutes?: number
  /** Provider that coding tasks are delegated to; empty turns delegation off. */
  codingProviderId?: string
  /** Optional model override for delegated coding tasks. */
  codingModel?: string
}

export type VoiceInputBackend = {
  id: string
  label: string
}

export type VoiceStatus = {
  settings: VoiceSettings
  inputBackends: VoiceInputBackend[]
  sttConfigured: boolean
  sttLocal: boolean
  sttHasKey: boolean
  ttsConfigured: boolean
  ttsLocal: boolean
  ttsHasKey: boolean
  recording: boolean
  maxSeconds: number
}

export type VoiceRecordingLevel = {
  recording: boolean
  rms: number
  peak: number
  elapsedMs: number
  device: string | null
}

export type VoiceCaptureInfo = {
  device: string
  sampleRate: number
  channels: number
  maxSeconds: number
  endpointLocal: boolean
}

export type VoiceTranscript = {
  text: string
  durationMs: number
  device: string
  endpointLocal: boolean
  droppedFrames: number
}

export type VoiceInputDevice = {
  name: string
  default: boolean
  sampleRate: number
  channels: number
}

export type VoiceSpeakRequest = {
  text: string
  consentRemote: boolean
}

/** What the agent is doing, for the listener. */
export type VoicePhase = 'idle' | 'busy' | 'approval'

export type VoiceControl = 'stop' | 'sleep' | 'exit' | 'repeat'

/** What came of a command before any model was asked. */
export type VoiceOutcome = {
  /** What is left for the agent. Empty when everything is done. */
  rest: string
  done: string[]
  failed: string | null
  control: VoiceControl | null
}

export type VoiceLiveEvent =
  | {
      type: 'ready'
      device: string
      streaming: boolean
      wakeWord?: string
      wakeMinutes?: number
      voiceId?: boolean
    }
  | { type: 'wake'; dormant: boolean }
  | { type: 'rejected' }
  | { type: 'level'; level: number }
  | { type: 'hearing' }
  | { type: 'partial'; text: string }
  | { type: 'nothing' }
  | { type: 'early'; label: string }
  | ({
      type: 'heard'
      text: string
      language: string
      phase: VoicePhase
      pauseMs: number
      recognizedMs: number
    } & VoiceOutcome)
  | { type: 'speaking'; text: string }
  | { type: 'quiet'; interrupted: boolean }
  | { type: 'problem'; message: string }
  | { type: 'stopped'; error: string | null }

export type VoiceIdStatus = {
  model: 'missing' | 'downloading' | 'ready' | 'failed'
  bytesDownloaded: number
  totalBytes: number
  error: string | null
  modelId: string
  license: string
  pageUrl: string
  enrolled: boolean
  enabled: boolean
  /** Sentences recorded so far. */
  samples: number
  required: number
  threshold: number
}

export type VoiceIdEnrollment = {
  status: VoiceIdStatus
  tooShort: boolean
}

export type Schedule = {
  id: string
  phrase: string
  command: string
  language: string
  repeat: 'once' | 'daily' | 'weekdays' | 'weekly'
  weekday: number | null
  hour: number | null
  minute: number | null
  delayMinutes: number | null
  nextAtMs: number
  createdAtMs: number
}

export type ScheduleFired = {
  id: string
  phrase: string
  command: string
  repeat: string
  done: string[]
  failed: string | null
  message: string
}

export type BackgroundRead = {
  kind: 'page' | 'search'
  title: string
  url: string
  text: string
}

export type FastVoiceStatus = {
  state: 'unsupported' | 'missing' | 'downloading' | 'ready' | 'failed'
  bytesDownloaded: number
  totalBytes: number
  error: string | null
  name: string
  languages: string[]
  license: string
  pageUrl: string
  /** The voices come with the system. */
  builtIn: boolean
  active: boolean
}

export type VoiceAudio = {
  dataBase64: string
  mime: string
}

export type ApiHttpHeader = {
  name: string
  value: string
}

export type ApiVariable = {
  name: string
  value: string | null
  secret: boolean
}

export type ApiSavedRequest = {
  id: string
  name: string
  method: string
  url: string
  headers: ApiHttpHeader[]
  body: string | null
  sourceSpec: string | null
  /** Absent on requests saved before checks existed. */
  checks?: ApiCheck[]
}

export type ApiCheckTarget = 'status' | 'header' | 'body' | 'responseTime'

export type ApiCheckOperator =
  | 'equals'
  | 'notEquals'
  | 'contains'
  | 'notContains'
  | 'exists'
  | 'notExists'
  | 'lessThan'
  | 'greaterThan'

export type ApiCheck = {
  id: string
  target: ApiCheckTarget
  property: string
  operator: ApiCheckOperator
  expected: string
}

export type ApiCheckResult = {
  id: string
  label: string
  passed: boolean
  actual: string | null
  message: string | null
}

export type ApiRunInput = {
  preparedId: string
  checks: ApiCheck[]
  variables: ApiVariable[]
}

export type ApiRunResult = {
  response: ApiHttpResponse
  checks: ApiCheckResult[]
}

export type ApiRequestImportReport = {
  requestCount: number
  skipped: string[]
  warnings: string[]
  secrets: string[]
}

export type ApiRequestImport = {
  collectionName: string
  requests: ApiSavedRequest[]
  variables: ApiVariable[]
  report: ApiRequestImportReport
}

export type ApiCollection = {
  id: string
  name: string
  requests: ApiSavedRequest[]
}

export type ApiWorkspace = {
  version: number
  collections: ApiCollection[]
  variables: ApiVariable[]
}

export type ApiWorkspaceSaveInput = {
  workspace: ApiWorkspace
  expectedHash: string | null
}

export type ApiSecretStatus = {
  name: string
  present: boolean
  persisted: boolean
}

export type ApiWorkspaceView = {
  workspace: ApiWorkspace
  fileHash: string | null
  exists: boolean
  path: string
  secrets: ApiSecretStatus[]
}

export type ApiAddressClass = 'public' | 'private' | 'loopback' | 'shared'

export type ApiRequestInput = {
  method: string
  url: string
  headers: ApiHttpHeader[]
  body: string | null
}

export type ApiPrepareInput = {
  request: ApiRequestInput
  variables: ApiVariable[]
  title: string | null
}

export type ApiDestinationClass = {
  class: ApiAddressClass
  label: string
}

export type ApiPreparedView = {
  preparedId: string
  origin: string
  addressClasses: ApiDestinationClass[]
  requiresApproval: boolean
  warnings: string[]
}

export type ApiHttpResponse = {
  status: number
  statusText: string
  headers: ApiHttpHeader[]
  bodyText: string | null
  bodyBase64: string | null
  bodyBytes: number
  durationMs: number
  finalUrl: string
}

export type ApiHistoryEntry = {
  id: string
  title: string | null
  method: string
  url: string
  status: number | null
  statusText: string | null
  success: boolean
  durationMs: number
  responseBytes: number
  error: string | null
  timestampMs: number
}

export type ApiOriginGrant = {
  origin: string
  classes: ApiAddressClass[]
  approvedAtMs: number
}

export type ApiSpecView = {
  path: string
  title: string
  specVersion: string
  kind: 'openapi' | 'swagger' | string
  operationCount: number
  spec: unknown
}

export type ApiImportReport = {
  title: string
  operationCount: number
  requestCount: number
  skipped: string[]
  warnings: string[]
  missingVariables: string[]
}

export type ApiOpenApiImport = {
  collectionName: string
  requests: ApiSavedRequest[]
  suggestedVariables: ApiVariable[]
  report: ApiImportReport
}

export type TestItemKind = 'provider' | 'root' | 'file' | 'suite' | 'test'

export type TestProfileKind = 'run' | 'watch' | 'coverage' | 'debug'

export type TestStatus =
  | 'notRun'
  | 'queued'
  | 'running'
  | 'passed'
  | 'skipped'
  | 'failed'
  | 'cancelled'
  | 'errored'

export type TestLocation = {
  file: string
  line: number | null
  column: number | null
}

export type TestProfile = {
  id: string
  label: string
  kind: TestProfileKind
  supported: boolean
  reason: string | null
}

export type TestRoot = {
  id: string
  providerId: string
  label: string
  cwd: string
  profiles: TestProfile[]
}

export type TestItem = {
  id: string
  rootId: string
  parentId: string | null
  kind: TestItemKind
  label: string
  location: TestLocation | null
  runnable: boolean
}

export type TestCatalog = {
  roots: TestRoot[]
  items: TestItem[]
}

export type TestScope =
  | { type: 'all' }
  | { type: 'file'; rootId: string; file: string }
  | { type: 'items'; rootId: string; itemIds: string[] }
  | { type: 'failed'; rootId: string; itemIds: string[] }

export type TestRunRequest = {
  providerId: string
  rootId: string
  profileId: string
  scope: TestScope
}

export type TestResult = {
  itemId: string
  parentId: string | null
  suiteIds: string[]
  status: TestStatus
  durationMs: number | null
  failureMessage: string | null
  expected: string | null
  actual: string | null
  location: TestLocation | null
  output: string | null
}

export type TestRunSummary = {
  total: number
  passed: number
  failed: number
  skipped: number
  cancelled: number
  errored: number
  durationMs: number
}

export type TestCoverageSummary = {
  statementsBps: number | null
  linesBps: number | null
  branchesBps: number | null
  functionsBps: number | null
}

export type TestProviderStatus = {
  providerId: string
  label: string
  available: boolean
  reason: string | null
  rootCount: number
  discoveryRequiresTooling: boolean
  fileScopeFallback?: boolean
}

export type TestCatalogError = {
  providerId: string
  rootId: string | null
  message: string
}

export type TestCatalogReport = {
  catalog: TestCatalog
  providers: TestProviderStatus[]
  errors: TestCatalogError[]
}

export type TestRunStatus =
  | 'queued'
  | 'running'
  | 'cancelling'
  | 'passed'
  | 'failed'
  | 'noTests'
  | 'incomplete'
  | 'cancelled'
  | 'errored'

export type TestWatchState =
  | 'running'
  | 'watching'
  | 'stopping'
  | 'stopped'
  | 'error'

export type TestRunPhase =
  | 'starting'
  | 'running'
  | 'reporting'
  | 'finalizing'

export type TestOutputStream = 'stdout' | 'stderr'

export type TestWatchTrigger = 'initial' | 'projectChange'

export type TestRunInfo = {
  runId: string
  startSequence: number
  projectRoot: string
  request: TestRunRequest
  label: string
  watchId: string | null
  actionId: string
  state: TestRunStatus
  startedAtMs: number
  endedAtMs: number | null
  durationMs: number | null
  summary: TestRunSummary | null
  coverage: TestCoverageSummary | null
  coverageError: string | null
  resultError: string | null
  error: string | null
  outputTruncated: boolean
  resultsTruncated: boolean
}

export type TestRunOutput = {
  stdout: string
  stderr: string
  truncated: boolean
}

export type TestRunRecord = TestRunInfo & {
  results: TestResult[]
  resultItems: TestItem[]
  unresolvedItemIds: string[]
  output: TestRunOutput
  incompleteReason: string | null
  evidenceError: string | null
}

export type TestWatchInfo = {
  watchId: string
  projectRoot: string
  request: TestRunRequest
  label: string
  state: TestWatchState
  activeRunId: string | null
  lastRunStartSequence: number | null
  createdAtMs: number
  debounceMs: number
}

export type TestCancelResult = {
  runId: string
  accepted: boolean
  state: TestRunStatus
}

export type TestWatchStopResult = {
  watchId: string
  accepted: boolean
  state: TestWatchState
  cancelledRunId: string | null
}

export type TestServiceEvent = {
  sequence: number
  projectRoot: string
  runId: string | null
  watchId: string | null
  startSequence: number | null
} & (
  | { type: 'started'; run: TestRunInfo }
  | {
      type: 'progress'
      phase: TestRunPhase
      message: string
      completedCommands: number
      totalCommands: number
    }
  | { type: 'result'; result: TestResult; item: TestItem | null }
  | {
      type: 'output'
      commandIndex: number
      stream: TestOutputStream
      chunk: string
      offsetBytes: number
      truncated: boolean
    }
  | {
      type: 'finished'
      run: TestRunInfo
      incompleteReason: string | null
      evidenceError: string | null
      terminationErrors: string[]
    }
  | {
      type: 'watch'
      state: TestWatchState
      previous: TestWatchState | null
      trigger: TestWatchTrigger | null
      changedFiles: string[]
      error: string | null
    }
)

// Phase 3 skill management contract. The Rust-backed skills commands are still
// landing, so these DTOs are the typed integration boundary for Task 4. Values
// and enum members use the engine's snake_case representation; every digest,
// trust decision and validation result is supplied by the engine. The UI only
// displays those values and sends them back unchanged.
export type SkillScope =
  | 'project_native'
  | 'project_cross_client'
  | 'project_optional'
  | 'user_native'
  | 'user_cross_client'
  | 'user_optional'
  | 'bundled'

export type SkillRootScope = 'project' | 'user'

export type SkillCandidateStatus =
  | 'active'
  | 'shadowed'
  | 'disabled'
  | 'needs_review'
  | 'hard_failure'
  | 'unexposed'

export type SkillFindingKind =
  | 'spec'
  | 'extension'
  | 'secret'
  | 'delivery'
  | 'tree'
  | 'path'
  | 'symlink'
  | 'scanner'
  | 'import'
  | 'export'
  | 'other'

export type SkillFindingSeverity = 'info' | 'warning' | 'error'

export type SkillFinding = {
  kind: SkillFindingKind
  severity: SkillFindingSeverity
  code: string
  message: string
  path: string | null
  line: number | null
  column: number | null
}

export type SkillResourceNode = {
  path: string
  name: string
  kind: 'directory' | 'text' | 'binary' | 'too_large' | 'unreadable'
  size: number | null
  children: SkillResourceNode[]
}

export type SkillRiskSummary = {
  scripts: string[]
  externalUrls: string[]
  commands: string[]
  toolReferences: string[]
  unknownExtensions: string[]
  invocationRestrictions: string[]
  allowedTools: string[]
  secretFindingCount: number
  binaryAssets: number
}

export type SkillInvocationInfo = {
  modelInvocable: boolean
  userInvocable: boolean
  restrictions: string[]
}

export type SkillCandidate = {
  key: string
  name: string
  description: string
  scope: SkillScope
  source: string
  rootId: string | null
  relativePath: string
  baseDirectory: string
  status: SkillCandidateStatus
  winner: boolean
  enabled: boolean
  trusted: boolean
  pinned: boolean
  hardFailure: boolean
  secretFindings: boolean
  needsReview: boolean
  specValid: boolean
  loadable: boolean
  readOnly: boolean
  editable: boolean
  deletable: boolean
  modelExposed: boolean
  userSelectable: boolean
  deliveryLimitExceeded: boolean
  shadowed: boolean
  shadowedByKey: string | null
  manifestDigest: string | null
  bodyDigest: string | null
  license: string | null
  compatibility: string | null
  invocation: SkillInvocationInfo
  risks: SkillRiskSummary
  findings: SkillFinding[]
  resources: SkillResourceNode[]
  resourceCount: number
  binaryResourceCount: number
}

export type SkillRootRecord = {
  id: string
  scope: SkillRootScope
  projectRoot: string | null
  kind: string
  label: string
  path: string
  readOnly: boolean
  optional: boolean
  available: boolean
  skillCount: number
  trustedSkillCount: number
  error: string | null
}

export type SkillRootSuggestion = {
  id: string
  scope: SkillRootScope
  kind: string
  label: string
  path: string
  available: boolean
  added: boolean
}

export type SkillModelCatalogEntry = {
  key: string
  name: string
  description: string
  scope: SkillScope
  descriptionTruncated: boolean
}

export type SkillUserChoice = {
  key: string
  name: string
  scope: SkillScope
}

export type SkillOperationLogEntry = {
  atMs: number
  action: string
  outcome: 'ok' | 'refused' | 'error'
  summary: string
  key: string | null
}

export type SkillLimits = {
  maxCatalogSkills: number
  maxCatalogCharacters: number
  maxBodyCharacters: number
  maxEnvelopeCharacters: number
  maxResourceEntries: number
}

export type SkillsOverview = {
  master: boolean
  projectRoot: string | null
  roots: SkillRootRecord[]
  rootSuggestions: SkillRootSuggestion[]
  candidates: SkillCandidate[]
  modelCatalog: SkillModelCatalogEntry[]
  userChoices: SkillUserChoice[]
  warnings: string[]
  operationLog: SkillOperationLogEntry[]
  limits: SkillLimits
}

export type SkillManifestFile = {
  path: string
  size: number
  sha256: string
  kind: 'text' | 'binary'
}

export type SkillManifest = {
  digest: string
  files: SkillManifestFile[]
  totalBytes: number
}

export type SkillDetail = {
  candidate: SkillCandidate
  skillMd: string
  manifest: SkillManifest
  resources: SkillResourceNode[]
  findings: SkillFinding[]
  bodyCharacters: number
  envelopeCharacters: number | null
}

export type SkillPreview = {
  key: string
  name: string
  scope: SkillScope
  source: string
  baseDirectory: string
  manifestDigest: string
  bodyDigest: string
  manifest: SkillManifest
  findings: SkillFinding[]
  risks: SkillRiskSummary
  specValid: boolean
  loadable: boolean
  enableable: boolean
  deliveryLimitExceeded: boolean
  bodyCharacters: number
  envelopeCharacters: number | null
}

export type SkillSetEnabledRequest = {
  key: string
  enabled: boolean
  expectedManifestDigest: string | null
}

export type SkillImportDestination = 'user' | 'project'

export type SkillImportCandidate = {
  name: string
  relativePath: string
  manifestDigest: string
  specValid: boolean
  loadable: boolean
  findings: SkillFinding[]
  resourceCount: number
}

export type SkillImportConflict = {
  name: string
  path: string
  existingKey: string | null
  reason: string
}

export type SkillImportPreview = {
  reviewToken: string
  expiresAtMs: number
  sourceLabel: string
  sourceDigest: string
  manifestDigest: string
  destination: SkillImportDestination
  candidates: SkillImportCandidate[]
  findings: SkillFinding[]
  resources: SkillResourceNode[]
  resourceCount: number
  binaryCount: number
  conflicts: SkillImportConflict[]
  occupiedDestination: boolean
  canImport: boolean
  blockingReasons: string[]
  warnings: string[]
  nestedLayouts: string[]
}

export type SkillImportPreviewRequest = {
  sourceToken: string
  destination: SkillImportDestination
}

export type SkillImportRequest = {
  reviewToken: string
  expectedDigest: string
  destination: SkillImportDestination
}

export type SkillExportReviewRequest = {
  key: string
  acknowledge: false
  destinationToken: string
}

export type SkillExportConfirmRequest = {
  key: string
  acknowledge: true
  reviewToken: string
}

export type SkillExportRequest =
  | SkillExportReviewRequest
  | SkillExportConfirmRequest

export type SkillExportResult = {
  status: 'review' | 'exported'
  key: string
  destinationLabel: string
  findings: SkillFinding[]
  binaryAssets: string[]
  binaryCount: number
  requiresAcknowledgement: boolean
  reviewToken: string | null
  expiresAtMs: number | null
  exportedFiles: number
  exportedBytes: number
  message: string
}

export type SkillCreateRequest = {
  scope: 'user'
  content: string
  enable: boolean
}

export type SkillUpdateRequest = {
  key: string
  content: string
  expectedManifestDigest: string
  enable: boolean
}

export type SkillDeleteRequest = {
  key: string
  expectedManifestDigest: string | null
}

// The engine command accepts exactly one of the two add shapes: a native
// picker selection token, or a suggested-root id. Keeping them as a union
// stops the UI from sending both fields (and an ambiguous request) at once.
export type SkillRootsAddRequest =
  | {
      action: 'add'
      scope: SkillRootScope
      selectionToken: string
    }
  | {
      action: 'add'
      scope: SkillRootScope
      suggestionId: string
    }

export type SkillRootsRemoveRequest = {
  action: 'remove'
  rootId: string
}

export type SkillRootsUpdateRequest =
  | SkillRootsAddRequest
  | SkillRootsRemoveRequest

export type SkillTrustCurrentEntry = {
  key: string
  manifestDigest: string
}

export type PathSelectionPurpose =
  | 'skill_import'
  | 'skill_export'
  | 'skill_root'
  | 'memory_import'
  | 'memory_export'

export type PathSelectionToken = {
  token: string
  label: string
  purpose: PathSelectionPurpose
  expiresAtMs: number
}

// Phase 3 memory commands. These mirror the engine-store/engine serde camelCase
// DTOs from Task 5 (profile, entries, proposals, review, clear) and Task 6
// (export, import preview/apply, batches, undo). Task 7 History/settings/usage
// DTOs are intentionally absent until their backend contract is available.
export type MemoryScope = 'global' | 'project'

export type MemoryCategory = 'preference' | 'fact' | 'lesson' | 'decision'

export type MemoryOrigin = 'user' | 'agent' | 'import'

export type MemoryProposalAction = 'add' | 'update' | 'remove'

export type MemoryReviewAction = 'approve' | 'reject'

export type MemoryClear = 'profile' | 'global' | 'project'

export type MemoryImportProjectMapping = 'currentProject' | 'global'

export type MemoryImportBatchStatus = 'applied' | 'undone'

export type MemoryImportUndoConflictKind =
  | 'changed'
  | 'deleted'
  | 'pinChanged'
  | 'profile'

export type AgentProfileRecord = {
  content: string
  contentHash: string
  updatedAtMs: number
}

export type MemoryEntryRecord = {
  id: string
  scope: MemoryScope
  projectRoot: string | null
  category: MemoryCategory
  title: string
  content: string
  tags: string[]
  pinned: boolean
  origin: MemoryOrigin
  sourceSessionId: string | null
  sourceLabel: string | null
  contentHash: string
  importBatchId: string | null
  createdAtMs: number
  updatedAtMs: number
  lastUsedAtMs: number | null
}

export type MemoryEntryView = MemoryEntryRecord & {
  sourceSessionAvailable: boolean | null
  redacted: boolean
}

export type MemoryProposalRecord = {
  id: string
  action: MemoryProposalAction
  targetId: string | null
  baseHash: string | null
  scope: MemoryScope
  projectRoot: string | null
  category: MemoryCategory | null
  title: string | null
  content: string | null
  tags: string[]
  pinned: boolean | null
  origin: MemoryOrigin
  sourceSessionId: string | null
  sourceLabel: string | null
  createdAtMs: number
  expiresAtMs: number
}

export type MemoryScopeOverview = {
  entries: number
  entriesLimit: number
  textBytes: number
  textBytesLimit: number
  pinned: number
  pinnedChars: number
  pinnedCharsLimit: number
  pending: number
}

export type MemoryOverview = {
  profileChars: number
  profileLimitChars: number
  pending: number
  pendingLimit: number
  global: MemoryScopeOverview
  project: MemoryScopeOverview | null
}

export type MemoryReviewOutcome = {
  proposalId: string
  decision: MemoryReviewAction
  proposalAction: MemoryProposalAction
  entryId: string | null
}

export type MemoryDeleteReport = {
  id: string
  removed: boolean
  proposalsRemoved: number
}

export type MemoryClearReport = {
  scope: MemoryClear
  entries: number
  proposals: number
  importBatchItems: number
  importBatches: number
  profileCleared: boolean
}

export type MemoryInput = {
  scope: MemoryScope
  category: MemoryCategory
  title: string
  content: string
  tags?: string[]
  pinned?: boolean
}

export type MemoryPatch = {
  id: string
  expectedContentHash?: string | null
  category?: MemoryCategory | null
  title?: string | null
  content?: string | null
  tags?: string[] | null
  pinned?: boolean | null
}

export type MemoryReviewDecision = {
  proposalId: string
  action: MemoryReviewAction
  category?: MemoryCategory | null
  title?: string | null
  content?: string | null
  tags?: string[] | null
  pinned?: boolean | null
}

export type MemoryProjectRef = {
  label: string
  root: string
}

export type MemoryImportOptions = {
  projectMapping: MemoryImportProjectMapping
  replaceProfile: boolean
  preservePins: boolean
}

export type MemoryImportTargetMapping = {
  projectMapping: MemoryImportProjectMapping
  globalEntries: number
  projectEntries: number
  sourceProject: MemoryProjectRef | null
}

export type MemoryProfileDiffLineKind = 'same' | 'added' | 'removed'

export type MemoryProfileDiffLine = {
  kind: MemoryProfileDiffLineKind
  text: string
}

export type MemoryProfileDiff = {
  changed: boolean
  currentChars: number
  importedChars: number
  lines: MemoryProfileDiffLine[]
}

export type MemoryImportScopeEffect = {
  entriesBefore: number
  entriesAfter: number
  entriesLimit: number
  textBytesBefore: number
  textBytesAfter: number
  textBytesLimit: number
  pinnedCharsBefore: number
  pinnedCharsAfter: number
  pinnedCharsLimit: number
}

export type MemoryImportEffects = {
  sourceEntries: number
  importEntries: number
  duplicateEntries: number
  pinnedSource: number
  pinnedImport: number
  global: MemoryImportScopeEffect
  project: MemoryImportScopeEffect | null
  appEntriesBefore: number
  appEntriesAfter: number
  appEntriesLimit: number
  appTextBytesBefore: number
  appTextBytesAfter: number
  appTextBytesLimit: number
  liveBatches: number
  liveBatchLimit: number
  profileReplacement: boolean
  profileCharsBefore: number
  profileCharsAfter: number
}

export type MemoryImportEntryPreview = {
  index: number
  scope: MemoryScope
  target: MemoryScope
  category: MemoryCategory
  title: string
  tags: string[]
  sourcePinned: boolean
  pinnedApplied: boolean
  contentHash: string
  duplicate: boolean
  duplicateOf: number | null
}

export type MemoryImportPreview = {
  reviewToken: string
  expiresAtMs: number
  format: string
  version: number
  exportedAtMs: number
  sourceLabel: string
  sourceDigest: string
  sourceBytes: number
  sourceProject: MemoryProjectRef | null
  currentProject: MemoryProjectRef | null
  options: MemoryImportOptions
  entries: MemoryImportEntryPreview[]
  entryCount: number
  duplicateCount: number
  importCount: number
  pinnedSourceCount: number
  pinnedImportCount: number
  profilePresent: boolean
  profileReplacement: boolean
  profileDiff: MemoryProfileDiff | null
  effects: MemoryImportEffects
  canImport: boolean
  blockingReasons: string[]
  warnings: string[]
}

export type MemoryImportResult = {
  batchId: string
  sourceDigest: string
  sourceLabel: string
  importedEntries: number
  skippedDuplicates: number
  pinnedEntries: number
  profileReplaced: boolean
  profilePreviouslyPresent: boolean
  pinsApplied: boolean
  expiresAtMs: number
  targetMapping: MemoryImportTargetMapping
  entryIds: string[]
  warnings: string[]
}

export type MemoryImportBatchView = {
  id: string
  sourceFormat: string
  sourceVersion: number
  sourceDigest: string
  sourceLabel: string | null
  // The engine stores the target mapping as a JSON value. Read it defensively
  // instead of trusting a fixed object shape.
  targetMapping: unknown
  sourceProject: MemoryProjectRef | null
  importedAtMs: number
  expiresAtMs: number
  status: MemoryImportBatchStatus
  profileReplaced: boolean
  profileRestoreAvailable: boolean
  profilePreviousPresent: boolean
  pinsApplied: boolean
  entryCount: number
}

export type MemoryImportUndoConflict = {
  kind: MemoryImportUndoConflictKind
  entryId: string | null
  title: string | null
}

export type MemoryImportUndoOutcome = {
  batchId: string
  entriesRemoved: number
  entriesChanged: number
  entriesDeleted: number
  entriesPinChanged: number
  profileRestored: boolean
  profileCleared: boolean
  profileConflict: boolean
  profileSnapshotDropped: boolean
  itemsRemoved: number
  itemsRemaining: number
  batchDeleted: boolean
  conflicts: MemoryImportUndoConflict[]
}

export type MemoryExportResult = {
  format: string
  version: number
  destinationLabel: string
  exportedAtMs: number
  entries: number
  pinnedEntries: number
  profileIncluded: boolean
  bytes: number
  sha256: string
  warnings: string[]
}

// Phase 3 Task 7 user History and memory settings. History searches/reads
// retained user/assistant messages across projects and is never gated by the
// agent cross-project setting. projectRoot is a navigation locator returned
// only by the user History path; it is not an input that authorizes data.
export type SessionSearchHit = {
  messageId: string
  sessionId: string
  sessionTitle: string
  projectId: string
  projectLabel: string
  projectRoot?: string
  projectAvailable: boolean
  role: string
  snippet: string
  redactionCount: number
  createdAtMs: number
}

export type SessionSearchResponse = {
  hits: SessionSearchHit[]
  redactionCount: number
}

export type SessionReadMessage = {
  messageId: string
  role: string
  content: string
  truncated: boolean
  redactionCount: number
  createdAtMs: number
}

export type SessionRead = {
  sessionId: string
  sessionTitle: string
  projectId: string
  projectLabel: string
  projectRoot?: string
  projectAvailable: boolean
  sessionCreatedAtMs: number
  sessionUpdatedAtMs: number
  offset: number
  limit: number
  total: number
  hasMore: boolean
  redactionCount: number
  messages: SessionReadMessage[]
}

export type MemorySettings = {
  crossProjectRecallEnabled: boolean
  crossProjectRecallDefault: boolean
  crossProjectRecallSettingKey: string
  crossProjectRecallRequiresExplicitAllProjects: boolean
  crossProjectRecallWarning: string
  historySearchGated: boolean
}

export type MemorySettingsUpdate = {
  crossProjectRecallEnabled: boolean
}

export type SessionSearchRequest = {
  query: string
  projectId?: string | null
  currentOnly?: boolean | null
  limit?: number | null
}

export type SessionReadRequest = {
  sessionId: string
  offset?: number | null
  limit?: number | null
}

export type AgentDataUsage = {
  actions: number
  steps: number
  payloads: number
  runSessions: number
  answers: number
  agentSessions: number
  agentMessages: number
  agentFileChanges: number
  memoryProfiles: number
  memoryEntries: number
  memoryProposals: number
  importBatches: number
  importBatchItems: number
  memoryIndexRows: number
  sessionIndexRows: number
  skillPreferences: number
  skillPins: number
  skillRoots: number
  stagedPreviews: number
  stagedTokens: number
}

export type AgentDeleteCounts = Partial<{
  actions: number
  steps: number
  payloads: number
  runSessions: number
  answers: number
  agentSessions: number
  agentMessages: number
  agentFileChanges: number
  memoryProfiles: number
  memoryEntries: number
  memoryProposals: number
  importBatches: number
  importBatchItems: number
  memoryIndexRows: number
  sessionIndexRows: number
  skillPreferences: number
  skillPins: number
  stagedPreviews: number
  stagedTokens: number
}>

export type OmniModelState = 'missing' | 'downloading' | 'verifying' | 'ready' | 'failed'

export type OmniQuantView = {
  id: string
  label: string
  file: string
  bytes: number
  totalBytes: number
  note: string
}

export type OmniModelStatus = {
  state: OmniModelState
  bytesDownloaded: number
  totalBytes: number
  error: string | null
  directory: string | null
  modelId: string
  name: string
  license: string
  source: string
  version: string
  quant: string
  sharedBytes: number
  quants: OmniQuantView[]
}

export type SystemHardware = {
  cpu: string
  cores: number
  memoryBytes: number
  gpu: string | null
  gpuMemoryBytes: number
  unified: boolean
  usableMemoryBytes: number
  diskFreeBytes: number
  recommendedQuant: string
  recommendation: string
}

export type OmniRuntimeSettings = {
  binaryPath: string
  bridgePort: number
  omniPort: number
  threads: number
  contextSize: number
  gpuLayers: number
}

export type OmniRuntimeStatus = {
  state: 'stopped' | 'starting' | 'ready' | 'failed'
  ready: boolean
  endpoint: string
  error: string | null
  binaryPath: string
  bridgePort: number
  omniPort: number
  model: OmniModelStatus
}

export type ScreenCapture = {
  dataUrl: string
  width: number
  height: number
  source: string
}

export type TinyAsrState = 'missing' | 'downloading' | 'verifying' | 'ready' | 'failed'

export type TinyAsrPackStatus = {
  id: string
  languages: string[]
  bytes: number
  installed: boolean
  default: boolean
}

export type TinyAsrStatus = {
  state: TinyAsrState
  bytesDownloaded: number
  totalBytes: number
  error: string | null
  directory: string | null
  modelId: string
  name: string
  license: string
  source: string
  version: string
  pageUrl: string
  installedPacks: string[]
  packs: TinyAsrPackStatus[]
  active: boolean
}

export type ComputerCapabilities = {
  shell: boolean
  localFiles: boolean
  input: boolean
  inputBackend: string | null
  clipboard: boolean
  windowControl: boolean
  screenText: boolean
  camera: boolean
  cameraDevice: string | null
  desktopSummary: string
}

export type VoiceRoutine = {
  id: string
  trigger: string
  steps: string[]
  createdAtMs: number
}

export type CameraDevice = {
  id: string
  name: string
}

export type CameraCapture = {
  dataUrl: string
  device: string
  deviceName: string
  bytes: number
  capturedAtMs: number
}

export type CameraLiveEvent =
  | { type: 'ready'; device: string; deviceName: string }
  | {
      type: 'frame'
      dataUrl: string
      bytes: number
      capturedAtMs: number
      changeScore: number
    }
  | { type: 'stopped'; error: string | null }

export type FormPartView = {
  name: string
  verts: number
  faces: number
  tris: number
  watertight: boolean
  nonManifoldEdges: number
  volume: number
  size: [number, number, number]
  genus: number
}

export type FormPreview = {
  ok: boolean
  error: string | null
  renderPng: string | null
  blueprintSvg: string | null
  observation: string
  stats: unknown
  lint: string | null
  warnings: string[]
  view: string
  mode: string
  parts: FormPartView[]
}

export type FormExport = {
  format: string
  path: string
  bytes: number
}

export type VoiceCodeFile = {
  path: string
  bytes: number
  modifiedMs: number
  kind: string
}

export type VoiceCodePreview = {
  url: string
  revision: string
  files: VoiceCodeFile[]
  indexHtml: boolean
  formFile: string | null
  formScript: string | null
}

export type VoiceCodeFileContent = {
  path: string
  content: string
  bytes: number
  truncated: boolean
}

export type VoiceCodeSnapshot = {
  id: string
  label: string
  createdAtMs: number
  files: number
}
