const STORAGE_KEY = 'elucid.hidden-query-warnings.v1'
const MAX_PER_PROJECT = 200

/** Query hashes the user has hidden, by project folder. No SQL is stored. */
type HiddenByProject = Record<string, string[]>

function readAll(): HiddenByProject {
  try {
    const parsed = JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? '{}') as unknown
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {}
    return Object.fromEntries(
      Object.entries(parsed).filter(
        ([, ids]) => Array.isArray(ids) && ids.every((id) => typeof id === 'string'),
      ),
    )
  } catch {
    return {}
  }
}

export function readHiddenQueries(projectRoot: string | null): string[] {
  return readAll()[projectRoot ?? ''] ?? []
}

export function writeHiddenQueries(projectRoot: string | null, ids: string[]): void {
  try {
    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ ...readAll(), [projectRoot ?? '']: ids.slice(-MAX_PER_PROJECT) }),
    )
  } catch {
    // Storage can be full or disabled; the warning then stays hidden until restart.
  }
}
