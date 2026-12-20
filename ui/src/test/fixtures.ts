import type {
  Capabilities,
  IndexReport,
  ProjectFileInfo,
  RunPlan,
  RunPlanView,
  SessionInfo,
  SessionNodeInfo,
} from '../types'

export function capabilitiesFixture(): Capabilities {
  return {
    reading: { state: 'ready', reason: null, files: 12, ucmNodes: 34, ucmEdges: 8 },
    search: {
      state: 'lexical_only',
      reason: 'semantic model is missing; BM25 remains available',
      chunks: 20,
      embeddedChunks: 0,
      modelState: 'missing',
      modelLoaded: false,
    },
    languageServers: {
      state: 'syntax_only',
      reason: 'no language servers enabled; grammar/text facts only',
      enabled: 0,
      ready: 0,
      total: 5,
    },
    launch: { state: 'detected', reason: 'detected commands await review and confirmation' },
    preview: { state: 'available', reason: 'loopback preview proxy' },
    recorder: { state: 'pending', reason: 'waiting for the preview page' },
    externalFallback: true,
    otlp: { state: 'available', reason: 'loopback OTLP JSON/protobuf and gRPC endpoints' },
    runtimeAdapters: [
      { adapterId: 'none', version: null, state: 'unavailable', reason: 'no runtime adapter is registered' },
    ],
    browserAdapters: [],
    agents: [],
    correlation: { state: 'available', reason: 'OTLP/HTTP and browser evidence' },
    ai: { state: 'not_configured', reason: 'AI provider is not configured in M2' },
  }
}

export function planFixture(overrides: Partial<RunPlan> = {}): RunPlan {
  return {
    schemaVersion: 1,
    title: 'fixture plan',
    source: 'generic_launcher',
    preview: { nodeId: 'app', port: 'http', path: '/' },
    prep: [],
    nodes: [
      {
        id: 'app',
        label: 'App',
        kind: 'app',
        command: { program: 'npm', args: ['run', 'start'] },
        cwd: '.',
        env: { PORT: '8787' },
        ports: [{ name: 'http', preferred: 8787, env: 'PORT' }],
        readiness: [
          { kind: 'http', port: 'http', path: '/', wantStatus: 200, timeoutMs: 10_000 },
        ],
        dependsOn: [],
        ownership: 'engine_owned',
        evidence: [{ path: 'package.json', line: 4, summary: 'script start' }],
      },
    ],
    detectedFingerprint: 'detected',
    confirmedFingerprint: null,
    createdAtMs: 1,
    updatedAtMs: 2,
    ...overrides,
  }
}

export function runPlanViewFixture(overrides: Partial<RunPlanView> = {}): RunPlanView {
  const candidate = planFixture()
  return {
    saved: null,
    detected: { fingerprint: 'detected', candidates: [candidate], warnings: [] },
    changed: false,
    confirmationRequired: true,
    diff: [],
    ...overrides,
  }
}

export function sessionNodeFixture(overrides: Partial<SessionNodeInfo> = {}): SessionNodeInfo {
  return {
    id: 'app',
    label: 'App',
    kind: 'app',
    state: 'ready',
    ports: { http: 8787 },
    readiness: [
      { kind: 'http', port: 'http', path: '/', wantStatus: 200, timeoutMs: 10_000 },
    ],
    pid: 4242,
    error: null,
    exitCode: null,
    restartable: true,
    ...overrides,
  }
}

export function sessionFixture(overrides: Partial<SessionInfo> = {}): SessionInfo {
  const capabilities = capabilitiesFixture()
  return {
    sessionId: 'session-1',
    previewUrl: 'http://127.0.0.1:43123/',
    previewPath: '/',
    ingestUrl: 'http://127.0.0.1:43124',
    state: 'running',
    planFingerprint: 'fingerprint-1',
    nodes: [sessionNodeFixture()],
    prepLogs: [],
    capabilities: { ...capabilities, recorder: { state: 'injected', reason: 'recorder injected' } },
    recorderInjection: 'injected',
    valuesMode: false,
    ...overrides,
  }
}

export function projectFileFixture(
  overrides: Partial<ProjectFileInfo> & Pick<ProjectFileInfo, 'relativePath'>,
): ProjectFileInfo {
  return {
    language: 'typescript',
    state: 'parsed',
    reason: null,
    size: 24,
    fileHash: `hash-${overrides.relativePath}`,
    encoding: 'utf-8',
    ...overrides,
  }
}

export function indexReportFixture(
  overrides: Partial<IndexReport> = {},
): IndexReport {
  return {
    root: '/repo',
    indexedAtMs: 1_700_000_000_000,
    includeExcluded: false,
    files: [
      projectFileFixture({
        relativePath: 'README.md',
        language: 'markdown',
        state: 'indexed_text',
        size: 6,
        fileHash: 'hash-readme',
      }),
      projectFileFixture({ relativePath: 'src/app.ts', fileHash: 'hash-app' }),
      projectFileFixture({
        relativePath: 'src/lib/util.ts',
        fileHash: 'hash-util',
      }),
      projectFileFixture({
        relativePath: 'node_modules/pkg/index.js',
        language: 'javascript',
        state: 'excluded',
        reason: { code: 'vendor', detail: 'inside a vendor directory' },
        fileHash: 'hash-vendor',
      }),
    ],
    directories: [],
    errors: [],
    providers: [],
    ucmNodes: 0,
    ucmEdges: 0,
    ...overrides,
  }
}
