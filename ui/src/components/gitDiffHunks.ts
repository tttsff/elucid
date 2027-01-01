export type GitDiffHunk = {
  /** The hunk exactly as Git printed it, including the `@@` line. */
  text: string
  header: string
  lines: string[]
}

export type ParsedGitDiff = {
  hunks: GitDiffHunk[]
  binary: boolean
  /** Why single hunks cannot be staged, or `null` when they can. */
  wholeFileOnly: string | null
}

/** Split a one-file `git diff` into hunks that can be staged on their own. */
export function parseGitDiffHunks(diff: string): ParsedGitDiff {
  const hunks: GitDiffHunk[] = []
  let binary = false
  let wholeFileOnly: string | null = null
  for (const line of diff.split(/(?<=\n)/)) {
    const bare = line.replace(/\n$/, '')
    if (bare.startsWith('@@ ')) {
      hunks.push({ text: line, header: bare, lines: [] })
    } else if (hunks.length > 0) {
      const hunk = hunks[hunks.length - 1]!
      hunk.text += line
      hunk.lines.push(bare)
    } else if (bare.startsWith('Binary files ') || bare === 'GIT binary patch') {
      binary = true
      wholeFileOnly = 'Binary file. Stage or unstage the whole file.'
    } else if (
      bare.startsWith('new file mode') ||
      bare.startsWith('deleted file mode') ||
      bare.startsWith('rename from') ||
      bare.startsWith('copy from')
    ) {
      wholeFileOnly = 'New, deleted and renamed files are staged as a whole.'
    }
  }
  return { hunks, binary, wholeFileOnly }
}
