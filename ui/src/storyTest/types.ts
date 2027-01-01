export type StoryTestKind = 'browser' | 'api'

export type StoryTestRunner = 'playwright' | 'vitest' | 'jest' | 'node_test' | 'pytest'

export type StoryTestPlaceholder = {
  id: string
  label: string
  confidential: boolean
  envVar: string | null
}

export type StoryTestPreview = {
  path: string
  suggestedPath: string
  content: string
  diff: string
  language: string
  notes: string[]
  placeholders: StoryTestPlaceholder[]
  runners: { id: StoryTestRunner; label: string }[]
  requests: { stepId: string; label: string }[]
  earlierCount: number
  kind: StoryTestKind
  runner: StoryTestRunner | null
  pathTaken: boolean
}

export type StoryTestPreviewRequest = {
  actionId: string
  kind: StoryTestKind
  runner?: StoryTestRunner | null
  includeEarlier: boolean
  values: Record<string, string>
  requestStepId?: string | null
}
