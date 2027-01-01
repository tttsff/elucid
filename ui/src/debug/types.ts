import type { TestRunRequest } from '../types'

export type DebugStatus = 'starting' | 'running' | 'stopped' | 'ended'

export type DebugBreakpoint = {
  path: string
  line: number
}

export type DebugBreakpointState = DebugBreakpoint & {
  verified: boolean
  message: string | null
}

export type DebugStop = {
  threadId: string
  reason: string
  description: string | null
}

export type DebugSnapshot = {
  status: DebugStatus
  label: string
  threads: Array<{ id: string; name: string }>
  stop: DebugStop | null
  breakpoints: DebugBreakpointState[]
  exitCode: number | null
  message: string | null
}

export type DebugFrame = {
  id: string
  name: string
  path: string | null
  line: number
  column: number
}

export type DebugScope = {
  name: string
  reference: string
  expensive: boolean
}

export type DebugVariable = {
  name: string
  value: string
  kind: string | null
  reference: string | null
}

export type DebugAdapterInfo = {
  id: string
  name: string
  version: string
  bytes: number
  source: string
  installed: boolean
  path: string | null
  node: string | null
  nodeVersion: string | null
  problem: string | null
}

export type DebugLaunch =
  | { kind: 'file'; path: string }
  | { kind: 'script'; script: string }
  | { kind: 'test'; request: TestRunRequest }

export type DebugServiceEvent =
  | { kind: 'state'; snapshot: DebugSnapshot | null }
  | { kind: 'output'; category: string; text: string }

export type DebugStep = 'over' | 'into' | 'out'
