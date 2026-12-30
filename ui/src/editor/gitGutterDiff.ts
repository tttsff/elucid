export type GitGutterKind = 'added' | 'modified' | 'deleted'

export type GitGutterMark = {
  line: number
  kind: GitGutterKind
}

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/

/**
 * Parse `git diff --unified=0 HEAD -- <path>` into gutter marks on new-file
 * line numbers: added and modified lines colour their own line; a pure
 * deletion marks the line before the removed block (or line 1 at the top).
 */
export function parseGitGutterDiff(stdout: string): GitGutterMark[] {
  const marks = new Map<number, GitGutterKind>()
  for (const raw of stdout.split('\n')) {
    const match = HUNK_HEADER.exec(raw.trim())
    if (!match) continue
    const oldCount = match[2] === undefined ? 1 : Number(match[2])
    const newStart = Number(match[3])
    const newCount = match[4] === undefined ? 1 : Number(match[4])
    if (newCount === 0) {
      marks.set(Math.max(1, newStart), 'deleted')
      continue
    }
    const kind: GitGutterKind = oldCount === 0 ? 'added' : 'modified'
    for (let line = newStart; line < newStart + newCount; line += 1) {
      marks.set(line, kind)
    }
  }
  return [...marks.entries()]
    .sort((left, right) => left[0] - right[0])
    .map(([line, kind]) => ({ line, kind }))
}
