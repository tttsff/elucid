export type GitChangeKind =
  | 'modified'
  | 'added'
  | 'deleted'
  | 'renamed'
  | 'copied'
  | 'typechange'
  | 'unmerged'
  | 'untracked'
  | 'other'

export type GitChange = {
  path: string
  originalPath?: string
  index: string
  worktree: string
  kind: GitChangeKind
}

export type GitStatusSummary = {
  branch: string | null
  changes: GitChange[]
}

function kindFromXY(code: string, xy: string): GitChangeKind {
  if (code === '?') return 'untracked'
  if (code === 'u') return 'unmerged'
  const [x = '.', y = '.'] = xy
  if (x === 'R' || y === 'R') return 'renamed'
  if (x === 'C' || y === 'C') return 'copied'
  if (x === 'A' || y === 'A') return 'added'
  if (x === 'D' || y === 'D') return 'deleted'
  if (x === 'T' || y === 'T') return 'typechange'
  if (x === 'M' || y === 'M') return 'modified'
  return 'other'
}

const KIND_LABELS: Record<GitChangeKind, string> = {
  modified: 'M',
  added: 'A',
  deleted: 'D',
  renamed: 'R',
  copied: 'C',
  typechange: 'T',
  unmerged: '!',
  untracked: '?',
  other: '·',
}

export function gitChangeLabel(change: GitChange): string {
  return KIND_LABELS[change.kind]
}

/** Parse `git status --porcelain=v2 --branch -z` output (read-only status). */
export function parseGitStatus(stdout: string): GitStatusSummary {
  const tokens = stdout.split('\0').filter((token) => token.length > 0)
  let branch: string | null = null
  const changes: GitChange[] = []
  for (let index = 0; index < tokens.length; index += 1) {
    const entry = tokens[index] ?? ''
    if (entry.startsWith('# branch.head ')) {
      const name = entry.slice('# branch.head '.length).trim()
      branch = name.length > 0 && name !== '(detached)' ? name : null
      continue
    }
    if (entry.startsWith('# ')) continue
    const code = entry.startsWith('? ') ? '?' : entry.charAt(0)
    if (code === '?') {
      changes.push({
        path: entry.slice(2),
        index: '?',
        worktree: '?',
        kind: 'untracked',
      })
      continue
    }
    const parts = entry.split(' ')
    if (code === '1') {
      const xy = parts[1] ?? '..'
      changes.push({
        path: parts.slice(8).join(' '),
        index: xy.charAt(0),
        worktree: xy.charAt(1) || '.',
        kind: kindFromXY(code, xy),
      })
    } else if (code === '2') {
      const xy = parts[1] ?? '..'
      const originalPath = tokens[index + 1]
      index += 1
      changes.push({
        path: parts.slice(9).join(' '),
        originalPath,
        index: xy.charAt(0),
        worktree: xy.charAt(1) || '.',
        kind: kindFromXY(code, xy),
      })
    } else if (code === 'u') {
      const xy = parts[1] ?? '..'
      changes.push({
        path: parts.slice(10).join(' '),
        index: xy.charAt(0),
        worktree: xy.charAt(1) || '.',
        kind: 'unmerged',
      })
    }
  }
  return { branch, changes }
}
