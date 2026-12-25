import type { ReactNode } from 'react'
import type { AgentContextItem } from '../types'

export type ContextBudget = {
  usedScalars: number
  limitScalars: number
}

export type ContextExtensionProps = {
  items: AgentContextItem[]
  addItems: (items: AgentContextItem[]) => void
  removeItem: (contextId: string) => void
  disabled: boolean
  budget: ContextBudget
}

export type ContextExtensionModule = {
  id: string
  renderControls: (props: ContextExtensionProps) => ReactNode
  renderChip?: (props: ContextExtensionProps) => ReactNode
}

type ContextExtensionModuleRecord = Record<
  string,
  { default: ContextExtensionModule }
>

// Phase 5 registers its resolver here. Phase 3 deliberately ships no attachment
// UI, but keeps one host and one payload for both skill chips and extensions.
const modules = import.meta.glob('./contextExtensions/*.{ts,tsx}', {
  eager: true,
}) as ContextExtensionModuleRecord

export const contextExtensions: ContextExtensionModule[] = Object.values(
  modules,
).map((module) => module.default)

export function contextExtensionById(
  id: string,
): ContextExtensionModule | undefined {
  return contextExtensions.find((extension) => extension.id === id)
}
