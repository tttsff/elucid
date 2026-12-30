import {
  TERMINAL_HISTORY_MAX_AGE_MS,
  TERMINAL_HISTORY_MAX_PER_PROJECT,
  TERMINAL_HISTORY_MAX_PER_TAB,
  type DormantTerminalHistory,
} from './history'

export type DormantTerminalRecord = {
  id: string
  title: string
  cwd: string
  history: DormantTerminalHistory
}

export const TERMINAL_HISTORY_STORAGE_KEY = 'elucid.terminal.history.v1'
const MAX_TABS_PER_PROJECT = 8

type StoredProjects = Record<string, DormantTerminalRecord[]>

function readStorage(): StoredProjects {
  try {
    const raw = window.localStorage.getItem(TERMINAL_HISTORY_STORAGE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as unknown
    if (!parsed || typeof parsed !== 'object') return {}
    return parsed as StoredProjects
  } catch {
    return {}
  }
}

function writeStorage(projects: StoredProjects): void {
  try {
    window.localStorage.setItem(
      TERMINAL_HISTORY_STORAGE_KEY,
      JSON.stringify(projects),
    )
  } catch {
    // Storage may be unavailable or full; history simply stays in memory.
  }
}

/** Bound one project's records by age, per-tab size, total size and count. */
export function capDormantRecords(
  records: DormantTerminalRecord[],
  now = Date.now(),
): DormantTerminalRecord[] {
  const fresh = records
    .filter(
      (record) =>
        record.history.data.length > 0 &&
        record.history.savedAtMs >= now - TERMINAL_HISTORY_MAX_AGE_MS,
    )
    .sort((left, right) => right.history.savedAtMs - left.history.savedAtMs)
  const capped: DormantTerminalRecord[] = []
  let total = 0
  for (const record of fresh) {
    if (capped.length >= MAX_TABS_PER_PROJECT) break
    const data = record.history.data.slice(0, TERMINAL_HISTORY_MAX_PER_TAB)
    const size = data.length
    if (capped.length > 0 && total + size > TERMINAL_HISTORY_MAX_PER_PROJECT) {
      continue
    }
    total += size
    capped.push({
      ...record,
      history: { ...record.history, data },
    })
  }
  return capped
}

export function loadDormantTerminals(
  projectRoot: string,
  now = Date.now(),
): DormantTerminalRecord[] {
  if (!projectRoot) return []
  const projects = readStorage()
  const records = projects[projectRoot] ?? []
  const capped = capDormantRecords(records, now)
  if (capped.length !== records.length) {
    projects[projectRoot] = capped
    writeStorage(projects)
  }
  return capped
}

export function saveDormantTerminals(
  projectRoot: string,
  records: DormantTerminalRecord[],
  now = Date.now(),
): DormantTerminalRecord[] {
  if (!projectRoot) return []
  const projects = readStorage()
  const capped = capDormantRecords(records, now)
  if (capped.length === 0) delete projects[projectRoot]
  else projects[projectRoot] = capped
  writeStorage(projects)
  return capped
}

export function clearDormantTerminals(projectRoot?: string): void {
  if (!projectRoot) {
    try {
      window.localStorage.removeItem(TERMINAL_HISTORY_STORAGE_KEY)
    } catch {
      // Ignore unavailable storage.
    }
    return
  }
  const projects = readStorage()
  if (projectRoot in projects) {
    delete projects[projectRoot]
    writeStorage(projects)
  }
}

export function upsertDormantTerminal(
  records: DormantTerminalRecord[],
  record: DormantTerminalRecord,
  now = Date.now(),
): DormantTerminalRecord[] {
  const next = records.filter((item) => item.id !== record.id)
  next.unshift(record)
  return capDormantRecords(next, now)
}
