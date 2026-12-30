import { EditorState } from '@codemirror/state'
import { gutterLineClass } from '@codemirror/view'
import { describe, expect, it } from 'vitest'
import { createGitGutterExtension } from './gitGutter'
import { parseGitGutterDiff } from './gitGutterDiff'

describe('parseGitGutterDiff', () => {
  it('maps added, modified and deleted hunks to new-file line marks', () => {
    const stdout = [
      'diff --git a/src/a.ts b/src/a.ts',
      '--- a/src/a.ts',
      '+++ b/src/a.ts',
      '@@ -2,0 +3,2 @@',
      '@@ -6,2 +7,2 @@',
      '@@ -10,2 +10,0 @@',
      '',
    ].join('\n')
    expect(parseGitGutterDiff(stdout)).toEqual([
      { line: 3, kind: 'added' },
      { line: 4, kind: 'added' },
      { line: 7, kind: 'modified' },
      { line: 8, kind: 'modified' },
      { line: 10, kind: 'deleted' },
    ])
  })

  it('clamps a deletion at the top of the file to line 1 and ignores non-diff text', () => {
    expect(
      parseGitGutterDiff('noise\n@@ -1,2 +0,0 @@\n'),
    ).toEqual([{ line: 1, kind: 'deleted' }])
  })
})

describe('createGitGutterExtension', () => {
  it('adds gutter markers on the marked lines only', () => {
    const state = EditorState.create({
      doc: 'one\ntwo\nthree\nfour\n',
      extensions: [
        createGitGutterExtension([
          { line: 2, kind: 'modified' },
          { line: 4, kind: 'added' },
          { line: 9, kind: 'added' },
        ]),
      ],
    })
    const classes: string[] = []
    for (const set of state.facet(gutterLineClass)) {
      let cursor = set.iter()
      while (cursor.value) {
        classes.push(cursor.value.elementClass)
        cursor.next()
      }
    }
    expect(classes).toEqual(['cm-git-gutter-modified', 'cm-git-gutter-added'])
  })

  it('produces no extension for empty marks', () => {
    expect(createGitGutterExtension([])).toEqual([])
  })
})
