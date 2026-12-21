import { formatArgs, parseArgs } from './args'
import type { RunNode, RunPlan, RunPlanView } from './types'

export type LaunchMode = 'plan' | 'manual'
export type LaunchSource = 'saved' | 'detected' | 'manual'

export type LaunchChoice = {
  mode: LaunchMode
  source: LaunchSource | null
  plan: RunPlan | null
  title: string | null
  command: string | null
  port: number | null
  changed: boolean
  hasSaved: boolean
  hasDetected: boolean
  startEnabled: boolean
}

export type LaunchChoiceInput = {
  view: RunPlanView | null
  mode: LaunchMode
  preferDetected: boolean
  program: string
  args: string
  port: string
}

const MIN_PORT = 1
const MAX_PORT = 65_535

function previewNode(plan: RunPlan): RunNode | null {
  const nodeId = plan.preview?.nodeId ?? null
  if (nodeId === null) return null
  return plan.nodes.find((node) => node.id === nodeId) ?? null
}

/** The command line of the preview node, or the first node when no preview is set. */
export function primaryCommand(plan: RunPlan): string | null {
  const node = previewNode(plan) ?? plan.nodes[0] ?? null
  if (node === null) return null
  return formatArgs([node.command.program, ...node.command.args])
}

/** The preferred port of the preview node's preview port, or the first node's first port. */
export function primaryPort(plan: RunPlan): number | null {
  const node = previewNode(plan) ?? plan.nodes[0] ?? null
  if (node === null) return null
  const portName = plan.preview?.port ?? null
  const port =
    node.ports.find((candidate) => candidate.name === portName) ?? node.ports[0] ?? null
  return port?.preferred ?? null
}

function manualPort(value: string): number | null {
  const trimmed = value.trim()
  if (!/^\d+$/.test(trimmed)) return null
  const port = Number(trimmed)
  if (port < MIN_PORT || port > MAX_PORT) return null
  return port
}

/**
 * Choose what Start will launch: the saved plan, the first detected
 * candidate or the manually edited command. A null source means there is
 * nothing to launch and the UI should show the no-launch state.
 */
export function selectLaunch(input: LaunchChoiceInput): LaunchChoice {
  const { view, mode, preferDetected, program, args, port } = input
  const saved = view?.saved ?? null
  const candidate = view?.detected?.candidates[0] ?? null
  const hasSaved = saved !== null
  const hasDetected = candidate !== null

  if (mode === 'manual') {
    const trimmedProgram = program.trim()
    const manualPortValue = manualPort(port)
    return {
      mode,
      source: 'manual',
      plan: null,
      title: null,
      command: formatArgs([trimmedProgram, ...parseArgs(args)]),
      port: manualPortValue,
      changed: false,
      hasSaved,
      hasDetected,
      startEnabled: trimmedProgram.length > 0 && manualPortValue !== null,
    }
  }

  const useDetected = preferDetected && hasDetected
  const plan = useDetected ? candidate : (saved ?? candidate)
  if (plan === null) {
    return {
      mode,
      source: null,
      plan: null,
      title: null,
      command: null,
      port: null,
      changed: false,
      hasSaved,
      hasDetected,
      startEnabled: false,
    }
  }

  const source: LaunchSource = hasSaved && !useDetected ? 'saved' : 'detected'
  return {
    mode,
    source,
    plan,
    title: plan.title,
    command: primaryCommand(plan),
    port: primaryPort(plan),
    changed: view?.changed ?? false,
    hasSaved,
    hasDetected,
    startEnabled: true,
  }
}
