import type { GitCommandOutput } from '../types'

export function GitDiffView({ diff }: { diff: GitCommandOutput }) {
  return <pre className="git-diff-view" aria-label="Git diff">{diff.stdout}</pre>
}
