export type NavigationLocation = {
  uri: string
  line: number
  character: number
}

export function normalizeNavigationLocations(response: unknown): NavigationLocation[] {
  const values = Array.isArray(response) ? response : response ? [response] : []
  return values.flatMap((value) => {
    if (!value || typeof value !== 'object') return []
    const record = value as Record<string, unknown>
    const uri = record.uri ?? record.targetUri
    const range = (record.range ?? record.targetSelectionRange ?? record.targetRange) as
      | { start?: { line?: unknown; character?: unknown } }
      | undefined
    const start = range?.start
    if (
      typeof uri !== 'string' ||
      typeof start?.line !== 'number' ||
      typeof start.character !== 'number'
    ) {
      return []
    }
    return [{ uri, line: start.line, character: start.character }]
  })
}
