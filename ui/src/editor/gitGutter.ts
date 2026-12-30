import {
  RangeSet,
  StateField,
  type EditorState,
  type Extension,
} from '@codemirror/state'
import { GutterMarker, gutterLineClass } from '@codemirror/view'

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

class GitGutterMarker extends GutterMarker {
  elementClass: string

  constructor(kind: GitGutterKind) {
    super()
    this.elementClass = `cm-git-gutter-${kind}`
  }

  eq(other: GutterMarker): boolean {
    return (
      other instanceof GitGutterMarker && other.elementClass === this.elementClass
    )
  }
}

function buildMarkerSet(
  state: EditorState,
  marks: readonly GitGutterMark[],
): RangeSet<GutterMarker> {
  const ranges = []
  for (const mark of marks) {
    if (mark.line < 1 || mark.line > state.doc.lines) continue
    const line = state.doc.line(mark.line)
    ranges.push(new GitGutterMarker(mark.kind).range(line.from))
  }
  return ranges.length > 0 ? RangeSet.of(ranges, true) : RangeSet.empty
}

/** A CodeMirror extension that colours line-number gutters from Git diff marks. */
export function createGitGutterExtension(
  marks: readonly GitGutterMark[],
): Extension {
  if (marks.length === 0) return []
  const field = StateField.define<RangeSet<GutterMarker>>({
    create(state) {
      return buildMarkerSet(state, marks)
    },
    update(value, transaction) {
      return transaction.docChanged ? buildMarkerSet(transaction.state, marks) : value
    },
    provide: (source) => gutterLineClass.from(source),
  })
  return field
}
