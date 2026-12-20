import { describe, expect, it } from 'vitest'
import {
  buildFileTree,
  editableProjectFiles,
  parentDirectories,
} from './fileTree'
import { indexReportFixture } from './test/fixtures'

describe('file tree', () => {
  it('keeps editable files and hides excluded vendor files', () => {
    const files = editableProjectFiles(indexReportFixture().files)
    expect(files.map((file) => file.relativePath)).toEqual([
      'README.md',
      'src/app.ts',
      'src/lib/util.ts',
    ])
  })

  it('sorts directories before files and nests children', () => {
    const tree = buildFileTree(editableProjectFiles(indexReportFixture().files))
    expect(tree.map((entry) => `${entry.kind}:${entry.path}`)).toEqual([
      'dir:src',
      'file:README.md',
    ])
    const src = tree[0]
    expect(src?.children.map((entry) => entry.path)).toEqual([
      'src/lib',
      'src/app.ts',
    ])
    expect(src?.children[0]?.children[0]?.path).toBe('src/lib/util.ts')
  })

  it('keeps empty directories supplied by the index report', () => {
    const tree = buildFileTree(
      editableProjectFiles(indexReportFixture().files),
      ['empty/nested', 'src/empty'],
    )
    expect(tree.map((entry) => `${entry.kind}:${entry.path}`)).toEqual([
      'dir:empty',
      'dir:src',
      'file:README.md',
    ])
    expect(tree[0]?.children.map((entry) => entry.path)).toEqual([
      'empty/nested',
    ])
    expect(tree[1]?.children.map((entry) => entry.path)).toEqual([
      'src/empty',
      'src/lib',
      'src/app.ts',
    ])
  })

  it('lists the ancestor directories of a nested file', () => {
    expect(parentDirectories('src/lib/deep/util.ts')).toEqual([
      'src',
      'src/lib',
      'src/lib/deep',
    ])
    expect(parentDirectories('README.md')).toEqual([])
  })
})
