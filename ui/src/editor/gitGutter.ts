import {
  RangeSet,
  StateField,
  type EditorState,
  type Extension,
} from '@codemirror/state'
import { GutterMarker, gutterLineClass } from '@codemirror/view'

import type { GitGutterKind, GitGutterMark } from './gitGutterDiff'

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
