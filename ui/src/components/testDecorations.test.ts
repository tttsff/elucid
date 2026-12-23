import { describe, expect, it } from 'vitest'
import { Text } from '@codemirror/state'
import type { TestCatalog, TestItem, TestProfile } from '../types'
import type { TestItemOwner } from '../testing/types'
import {
  aggregateTestStatus,
  buildTestDecorations,
  computeRevealSelection,
  groupTestDecorationsByLine,
  runnableTestFileTargets,
  runnableTestItemsAtLine,
  testFileTargets,
  testItemsAtLine,
  testStatusLabel,
} from './testDecorations'

function profile(
  id: string,
  label: string,
  kind: TestProfile['kind'],
  supported = true,
  reason: string | null = null,
): TestProfile {
  return { id, label, kind, supported, reason }
}

function item(
  id: string,
  kind: TestItem['kind'],
  label: string,
  file: string | null,
  line: number | null,
  options: { column?: number | null; runnable?: boolean; parentId?: string | null } = {},
): TestItem {
  return {
    id,
    rootId: 'vitest:root',
    parentId: options.parentId ?? null,
    kind,
    label,
    location: file === null
      ? null
      : {
          file,
          line,
          column: options.column ?? null,
        },
    runnable: options.runnable ?? true,
  }
}

function catalog(): TestCatalog {
  return {
    roots: [
      {
        id: 'vitest:root',
        providerId: 'vitest',
        label: 'ui',
        cwd: '/repo',
        profiles: [
          profile('run', 'Run', 'run'),
          profile('watch', 'Watch', 'watch'),
          profile('coverage', 'Coverage', 'coverage', false, 'no coverage tool'),
          profile('debug', 'Debug', 'debug', false, 'no debugger'),
        ],
      },
    ],
    items: [
      item('root', 'root', 'ui', null, null),
      item('file', 'file', 'src/app.ts', 'src/app.ts', null, {
        parentId: 'root',
      }),
      item('suite:app', 'suite', 'app', 'src/app.ts', 3, {
        parentId: 'file',
      }),
      item('suite:shared', 'suite', 'shared', 'src/app.ts', 5, {
        parentId: 'file',
      }),
      item('render', 'test', 'renders', 'src/app.ts', 5, {
        parentId: 'suite:shared',
        column: 2,
      }),
      item('report', 'test', 'report-only', 'src/app.ts', 5, {
        parentId: 'suite:shared',
        runnable: false,
      }),
      item('unlocated', 'test', 'unlocated', null, null),
      item('other', 'test', 'other-file', 'src/other.ts', 7),
      item('bad-line', 'test', 'bad-line', 'src/app.ts', 0),
      item('bad-column', 'test', 'bad-column', 'src/app.ts', 9, {
        column: 0,
      }),
    ],
  }
}

function owners(): Record<string, TestItemOwner> {
  return {
    render: {
      runId: 'run_1',
      startSequence: 1,
      status: 'failed',
      durationMs: 12,
      location: { file: 'src/app.ts', line: 5, column: 2 },
      failureMessage: 'boom',
      source: 'result',
    },
    report: {
      runId: 'run_1',
      startSequence: 1,
      status: 'passed',
      durationMs: null,
      location: { file: 'src/app.ts', line: 5, column: null },
      failureMessage: null,
      source: 'result',
    },
  }
}

describe('test decorations', () => {
  it('builds markers only for located test/suite items in the active file', () => {
    const decorations = buildTestDecorations({
      catalog: catalog(),
      owners: owners(),
      file: 'src/app.ts',
      profilesByRoot: {
        'vitest:root': catalog().roots[0].profiles,
      },
    })
    expect(decorations.map((d) => d.id)).toEqual([
      'suite:app',
      'suite:shared',
      'render',
      'report',
      'bad-column',
    ])
    const render = decorations.find((d) => d.id === 'render')
    expect(render).toMatchObject({
      label: 'renders',
      line: 5,
      column: 2,
      status: 'failed',
      runnable: true,
    })
    expect(render?.profiles.map((p) => p.kind)).toEqual([
      'run',
      'watch',
      'coverage',
      'debug',
    ])
    const report = decorations.find((d) => d.id === 'report')
    expect(report).toMatchObject({
      status: 'passed',
      runnable: false,
      line: 5,
    })
    expect(report?.column).toBeUndefined()
    const badColumn = decorations.find((d) => d.id === 'bad-column')
    expect(badColumn?.column).toBeUndefined()
    expect(decorations.map((d) => d.id)).not.toContain('file')
    expect(decorations.map((d) => d.id)).not.toContain('unlocated')
    expect(decorations.map((d) => d.id)).not.toContain('other')
    expect(decorations.map((d) => d.id)).not.toContain('bad-line')
  })

  it('returns no markers without a catalog, file or known line', () => {
    expect(
      buildTestDecorations({
        catalog: null,
        owners: {},
        file: 'src/app.ts',
        profilesByRoot: {},
      }),
    ).toEqual([])
    expect(
      buildTestDecorations({
        catalog: catalog(),
        owners: {},
        file: null,
        profilesByRoot: {},
      }),
    ).toEqual([])
    const decorations = buildTestDecorations({
      catalog: catalog(),
      owners: {},
      file: 'src/other.ts',
      profilesByRoot: {},
    })
    expect(decorations.map((d) => d.id)).toEqual(['other'])
  })

  it('groups multiple tests on one line and aggregates their status', () => {
    const decorations = buildTestDecorations({
      catalog: catalog(),
      owners: owners(),
      file: 'src/app.ts',
      profilesByRoot: {
        'vitest:root': catalog().roots[0].profiles,
      },
    })
    const groups = groupTestDecorationsByLine(decorations)
    const line5 = groups.find((group) => group.line === 5)
    expect(line5?.items.map((d) => d.id)).toEqual([
      'suite:shared',
      'render',
      'report',
    ])
    expect(line5?.status).toBe('failed')
    expect(aggregateTestStatus(['passed', 'errored'])).toBe('errored')
    expect(aggregateTestStatus(['skipped', 'passed'])).toBe('skipped')
    expect(aggregateTestStatus(['notRun'])).toBe('notRun')
  })

  it('resolves exact-line candidates with test-kind items superseding suites', () => {
    const items = testItemsAtLine(catalog(), 'src/app.ts', 5)
    expect(items.map((i) => i.id)).toEqual(['render', 'report'])
    expect(runnableTestItemsAtLine(catalog(), 'src/app.ts', 5).map((i) => i.id)).toEqual([
      'render',
    ])
    expect(testItemsAtLine(catalog(), 'src/app.ts', 3).map((i) => i.id)).toEqual([
      'suite:app',
    ])
    expect(testItemsAtLine(catalog(), 'src/app.ts', 4)).toEqual([])
    expect(testItemsAtLine(catalog(), 'src/app.ts', 0)).toEqual([])
    expect(testItemsAtLine(catalog(), 'src/other.ts', 5)).toEqual([])
  })

  it('keeps located File items as run-file targets but never as cursor candidates', () => {
    expect(testFileTargets(catalog(), 'src/app.ts').map((i) => i.id)).toEqual([
      'file',
      'suite:app',
      'suite:shared',
      'render',
      'report',
      'bad-line',
      'bad-column',
    ])
    expect(runnableTestFileTargets(catalog(), 'src/app.ts').map((i) => i.id)).toEqual([
      'file',
      'suite:app',
      'suite:shared',
      'render',
      'bad-line',
      'bad-column',
    ])
    expect(testFileTargets(catalog(), null)).toEqual([])
  })

  it('maps known lines and columns to a clamped selection', () => {
    const doc = Text.of(['one', 'two three', 'four'])
    expect(computeRevealSelection(doc, 2, 5)).toEqual({ from: 8, to: 13 })
    expect(computeRevealSelection(doc, 2)).toEqual({ from: 4, to: 13 })
    expect(computeRevealSelection(doc, 3)).toEqual({ from: 14, to: 18 })
    expect(computeRevealSelection(doc, 99, 99)).toEqual({ from: 18, to: 18 })
    expect(computeRevealSelection(doc, 0)).toBeNull()
    expect(computeRevealSelection(doc, Number.NaN)).toBeNull()
    expect(testStatusLabel('failed')).toBe('Failed')
    expect(testStatusLabel('errored')).toBe('Error')
  })
})
