import { Channel, invoke } from '@tauri-apps/api/core'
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

export type DebugClient = {
  adapter(): Promise<DebugAdapterInfo>
  install(): Promise<DebugAdapterInfo>
  snapshot(): Promise<DebugSnapshot | null>
  output(): Promise<string[]>
  start(launch: DebugLaunch, breakpoints: DebugBreakpoint[]): Promise<DebugSnapshot>
  setBreakpoints(breakpoints: DebugBreakpoint[]): Promise<void>
  continue(): Promise<void>
  pause(): Promise<void>
  step(step: DebugStep): Promise<void>
  stack(threadId: string): Promise<DebugFrame[]>
  scopes(frameId: string): Promise<DebugScope[]>
  variables(reference: string): Promise<DebugVariable[]>
  stop(): Promise<void>
  subscribe(onEvent: (event: DebugServiceEvent) => void): Promise<void>
}

export const tauriDebugClient: DebugClient = {
  adapter: () => invoke('debug_adapter'),
  install: () => invoke('debug_install_adapter'),
  snapshot: () => invoke('debug_snapshot'),
  output: () => invoke('debug_output'),
  start: (launch, breakpoints) => invoke('debug_start', { launch, breakpoints }),
  setBreakpoints: (breakpoints) => invoke('debug_set_breakpoints', { breakpoints }),
  continue: () => invoke('debug_continue'),
  pause: () => invoke('debug_pause'),
  step: (step) => invoke('debug_step', { step }),
  stack: (threadId) => invoke('debug_stack', { threadId }),
  scopes: (frameId) => invoke('debug_scopes', { frameId }),
  variables: (reference) => invoke('debug_variables', { reference }),
  stop: () => invoke('debug_stop'),
  subscribe: async (onEvent) => {
    const channel = new Channel<DebugServiceEvent>()
    channel.onmessage = onEvent
    await invoke('debug_subscribe', { channel })
  },
}
