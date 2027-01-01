import { tauriDebugClient, type DebugClient } from './client'
import {
  fileIsDebuggable,
  loadBreakpoints,
  saveBreakpoints,
  toggleBreakpoint,
} from './breakpoints'
import type {
  DebugAdapterInfo,
  DebugBreakpoint,
  DebugFrame,
  DebugLaunch,
  DebugScope,
  DebugServiceEvent,
  DebugSnapshot,
  DebugStep,
  DebugVariable,
} from './types'

export type DebugViewState = {
  projectRoot: string
  adapter: DebugAdapterInfo | null
  snapshot: DebugSnapshot | null
  breakpoints: DebugBreakpoint[]
  output: string
  frames: DebugFrame[]
  scopes: DebugScope[]
  variables: Record<string, DebugVariable[]>
  selectedFrame: string | null
  error: string | null
  busy: boolean
}

type Listener = () => void

const OUTPUT_LIMIT = 80_000

let client: DebugClient = tauriDebugClient
let state: DebugViewState = emptyState('')
const listeners = new Set<Listener>()
let subscribed = false

function emptyState(projectRoot: string): DebugViewState {
  return {
    projectRoot,
    adapter: null,
    snapshot: null,
    breakpoints: loadBreakpoints(projectRoot),
    output: '',
    frames: [],
    scopes: [],
    variables: {},
    selectedFrame: null,
    error: null,
    busy: false,
  }
}

function emit() {
  for (const listener of listeners) listener()
}

function setState(patch: Partial<DebugViewState>) {
  state = { ...state, ...patch }
  emit()
}

export function getDebugState(): DebugViewState {
  return state
}

export function subscribeDebug(listener: Listener): () => void {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export function setDebugClient(next: DebugClient) {
  client = next
  subscribed = false
}

export async function bindDebugProject(projectRoot: string): Promise<void> {
  if (state.snapshot && state.snapshot.status !== 'ended') {
    await client.stop().catch(() => undefined)
  }
  state = emptyState(projectRoot)
  emit()
  await refreshAdapter()
  await ensureSubscribed()
  const snapshot = await client.snapshot().catch(() => null)
  if (snapshot) setState({ snapshot })
}

async function ensureSubscribed() {
  if (subscribed) return
  subscribed = true
  try {
    await client.subscribe(onEvent)
  } catch (error) {
    subscribed = false
    setState({ error: messageOf(error) })
  }
}

function onEvent(event: DebugServiceEvent) {
  if (event.kind === 'output') {
    const next = `${state.output}${event.text}`
    setState({
      output: next.length > OUTPUT_LIMIT ? next.slice(next.length - OUTPUT_LIMIT) : next,
    })
    return
  }
  const snapshot = event.snapshot
  setState({ snapshot })
  if (snapshot?.status === 'stopped' && snapshot.stop) {
    void loadStop(snapshot.stop.threadId)
  } else if (snapshot?.status !== 'stopped') {
    setState({ frames: [], scopes: [], variables: {}, selectedFrame: null })
  }
}

async function loadStop(threadId: string) {
  try {
    const frames = await client.stack(threadId)
    const frame = frames[0] ?? null
    setState({ frames, selectedFrame: frame?.id ?? null, scopes: [], variables: {} })
    if (frame) await selectFrame(frame.id)
  } catch (error) {
    setState({ error: messageOf(error) })
  }
}

export async function selectFrame(frameId: string): Promise<void> {
  setState({ selectedFrame: frameId, scopes: [], variables: {} })
  try {
    const scopes = await client.scopes(frameId)
    const variables: Record<string, DebugVariable[]> = {}
    for (const scope of scopes) {
      if (scope.expensive) continue
      variables[scope.reference] = await client.variables(scope.reference)
    }
    setState({ scopes, variables })
  } catch (error) {
    setState({ error: messageOf(error) })
  }
}

export async function expandVariable(reference: string): Promise<void> {
  if (state.variables[reference]) return
  try {
    const values = await client.variables(reference)
    setState({ variables: { ...state.variables, [reference]: values } })
  } catch (error) {
    setState({ error: messageOf(error) })
  }
}

export async function refreshAdapter(): Promise<void> {
  try {
    setState({ adapter: await client.adapter() })
  } catch (error) {
    setState({ error: messageOf(error) })
  }
}

export async function installAdapter(): Promise<void> {
  setState({ busy: true, error: null })
  try {
    setState({ adapter: await client.install(), busy: false })
  } catch (error) {
    setState({ busy: false, error: messageOf(error) })
  }
}

export function toggleDebugBreakpoint(path: string, line: number): void {
  const breakpoints = toggleBreakpoint(state.breakpoints, path, line)
  saveBreakpoints(state.projectRoot, breakpoints)
  setState({ breakpoints })
  if (state.snapshot && state.snapshot.status !== 'ended') {
    void client.setBreakpoints(breakpoints).catch((error) => {
      setState({ error: messageOf(error) })
    })
  }
}

export async function startDebug(launch: DebugLaunch): Promise<void> {
  setState({ busy: true, error: null, output: '', frames: [], scopes: [], variables: {} })
  try {
    await ensureSubscribed()
    const snapshot = await client.start(launch, state.breakpoints)
    setState({ snapshot, busy: false })
  } catch (error) {
    setState({ busy: false, error: messageOf(error) })
    await refreshAdapter()
  }
}

export async function debugControl(
  action: 'continue' | 'pause' | 'stop' | DebugStep,
): Promise<void> {
  setState({ error: null })
  try {
    if (action === 'continue') await client.continue()
    else if (action === 'pause') await client.pause()
    else if (action === 'stop') await client.stop()
    else await client.step(action)
  } catch (error) {
    setState({ error: messageOf(error) })
  }
}

export function debugSessionActive(): boolean {
  const status = state.snapshot?.status
  return status === 'starting' || status === 'running' || status === 'stopped'
}

export function currentFileLaunch(path: string | null): DebugLaunch | null {
  if (!path || !fileIsDebuggable(path)) return null
  return { kind: 'file', path }
}

function messageOf(error: unknown): string {
  if (typeof error === 'string') return error
  if (error instanceof Error) return error.message
  return 'The debugger failed.'
}
