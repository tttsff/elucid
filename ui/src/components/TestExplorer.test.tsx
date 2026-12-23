import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import axe from 'axe-core'
import { describe, expect, it, vi } from 'vitest'
import type {
  TestCatalog,
  TestCatalogError,
  TestItem,
  TestProfile,
  TestProviderStatus,
  TestRoot,
  TestStatus,
  TestWatchInfo,
} from '../types'
import { buildTestTree } from '../testing/testWorkspace'
import type {
  TestFilters,
  TestItemOwner,
  TestWatchView,
} from '../testing/types'
import {
  TestExplorer,
  type TestExplorerActions,
  type TestExplorerProps,
} from './TestExplorer'

const PROJECT = '/repo'

function profile(
  id: string,
  label: string,
  kind: TestProfile['kind'],
  supported = true,
  reason: string | null = null,
): TestProfile {
  return { id, label, kind, supported, reason }
}

function vitestRoot(): TestRoot {
  return {
    id: 'vitest:root',
    providerId: 'vitest',
    label: 'ui',
    cwd: PROJECT,
    profiles: [
      profile('vitest:run', 'Run', 'run'),
      profile('vitest:watch', 'Watch', 'watch'),
      profile(
        'vitest:coverage',
        'Coverage',
        'coverage',
        false,
        'coverage provider is missing',
      ),
      profile('vitest:debug', 'Debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function cargoRoot(): TestRoot {
  return {
    id: 'cargo:root',
    providerId: 'cargo',
    label: 'engine',
    cwd: PROJECT,
    profiles: [
      profile('cargo:run', 'Run', 'run'),
      profile('cargo:watch', 'Watch', 'watch'),
      profile(
        'cargo:coverage',
        'Coverage',
        'coverage',
        false,
        'cargo-llvm-cov is missing',
      ),
      profile('cargo:debug', 'Debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function ctrfRoot(): TestRoot {
  return {
    id: 'ctrf:root',
    providerId: 'ctrf',
    label: 'Browser tests',
    cwd: PROJECT,
    profiles: [
      profile('ctrf:run', 'Run', 'run'),
      profile('ctrf:watch', 'Watch', 'watch'),
      profile('ctrf:coverage', 'Coverage', 'coverage'),
      profile('ctrf:debug', 'Debug', 'debug', false, 'no debugger adapter'),
    ],
  }
}

function ctrfCommandRoot(id: string, label: string): TestRoot {
  return { ...ctrfRoot(), id, label }
}

function ctrfRootOnlyCatalog(): TestCatalog {
  const roots = [
    ctrfCommandRoot('ctrf:unit', 'CTRF unit tests'),
    ctrfCommandRoot('ctrf:smoke', 'CTRF smoke tests'),
    ctrfCommandRoot('ctrf:coverage', 'CTRF coverage run'),
  ]
  return { roots, items: roots.map(rootItem) }
}

function rootItem(root: TestRoot): TestItem {
  return {
    id: root.id,
    rootId: root.id,
    parentId: null,
    kind: 'root',
    label: root.label,
    location: null,
    runnable: true,
  }
}

function testCatalog(): TestCatalog {
  const vitest = vitestRoot()
  const cargo = cargoRoot()
  return {
    roots: [vitest, cargo],
    items: [
      rootItem(vitest),
      {
        id: 'vitest:file:src/args.test.ts',
        rootId: vitest.id,
        parentId: vitest.id,
        kind: 'file',
        label: 'src/args.test.ts',
        location: { file: 'src/args.test.ts', line: null, column: null },
        runnable: true,
      },
      {
        id: 'vitest:suite:args',
        rootId: vitest.id,
        parentId: 'vitest:file:src/args.test.ts',
        kind: 'suite',
        label: 'args',
        location: { file: 'src/args.test.ts', line: 1, column: null },
        runnable: true,
      },
      {
        id: 'vitest:test:adds',
        rootId: vitest.id,
        parentId: 'vitest:suite:args',
        kind: 'test',
        label: 'adds',
        location: { file: 'src/args.test.ts', line: 5, column: null },
        runnable: true,
      },
      {
        id: 'vitest:test:subtracts',
        rootId: vitest.id,
        parentId: 'vitest:suite:args',
        kind: 'test',
        label: 'subtracts',
        location: { file: 'src/args.test.ts', line: 10, column: null },
        runnable: true,
      },
      rootItem(cargo),
      {
        id: 'cargo:suite:math',
        rootId: cargo.id,
        parentId: cargo.id,
        kind: 'suite',
        label: 'math',
        location: { file: 'src/lib.rs', line: 10, column: null },
        runnable: true,
      },
      {
        id: 'cargo:test:adds',
        rootId: cargo.id,
        parentId: 'cargo:suite:math',
        kind: 'test',
        label: 'adds',
        location: { file: 'src/lib.rs', line: 12, column: null },
        runnable: true,
      },
      {
        id: 'cargo:test:ignores',
        rootId: cargo.id,
        parentId: 'cargo:suite:math',
        kind: 'test',
        label: 'ignores',
        location: { file: 'src/lib.rs', line: 20, column: null },
        runnable: true,
      },
      {
        id: 'cargo:test:fails',
        rootId: cargo.id,
        parentId: 'cargo:suite:math',
        kind: 'test',
        label: 'fails',
        location: { file: 'src/lib.rs', line: 30, column: null },
        runnable: true,
      },
    ],
  }
}

function singleRootCatalog(): TestCatalog {
  const vitest = vitestRoot()
  return {
    roots: [vitest],
    items: [
      rootItem(vitest),
      {
        id: 'vitest:file:src/args.test.ts',
        rootId: vitest.id,
        parentId: vitest.id,
        kind: 'file',
        label: 'src/args.test.ts',
        location: { file: 'src/args.test.ts', line: null, column: null },
        runnable: true,
      },
      {
        id: 'vitest:test:adds',
        rootId: vitest.id,
        parentId: 'vitest:file:src/args.test.ts',
        kind: 'test',
        label: 'adds',
        location: { file: 'src/args.test.ts', line: 5, column: null },
        runnable: true,
      },
    ],
  }
}

function nonRunnableCatalog(): TestCatalog {
  const ctrf = ctrfRoot()
  return {
    roots: [ctrf],
    items: [
      rootItem(ctrf),
      {
        id: 'ctrf:file:tests/checkout.spec.ts',
        rootId: ctrf.id,
        parentId: ctrf.id,
        kind: 'file',
        label: 'tests/checkout.spec.ts',
        location: { file: 'tests/checkout.spec.ts', line: null, column: null },
        runnable: false,
      },
      {
        id: 'ctrf:suite:checkout',
        rootId: ctrf.id,
        parentId: 'ctrf:file:tests/checkout.spec.ts',
        kind: 'suite',
        label: 'checkout',
        location: { file: 'tests/checkout.spec.ts', line: 3, column: null },
        runnable: false,
      },
      {
        id: 'ctrf:test:checkout',
        rootId: ctrf.id,
        parentId: 'ctrf:suite:checkout',
        kind: 'test',
        label: 'checks out',
        location: { file: 'tests/checkout.spec.ts', line: 8, column: null },
        runnable: false,
      },
    ],
  }
}

function providers(): TestProviderStatus[] {
  return [
    {
      providerId: 'vitest',
      label: 'Vitest',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: true,
      fileScopeFallback: false,
    },
    {
      providerId: 'cargo',
      label: 'Cargo',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: true,
      fileScopeFallback: true,
    },
    {
      providerId: 'ctrf',
      label: 'CTRF',
      available: false,
      reason: 'invalid .engine/tests.json: report path is outside the project',
      rootCount: 0,
      discoveryRequiresTooling: false,
      fileScopeFallback: false,
    },
  ]
}

function ctrfProviders(): TestProviderStatus[] {
  return [
    {
      providerId: 'ctrf',
      label: 'CTRF',
      available: true,
      reason: null,
      rootCount: 1,
      discoveryRequiresTooling: false,
      fileScopeFallback: false,
    },
  ]
}

function owner(
  runId: string,
  startSequence: number,
  status: TestStatus,
  durationMs: number | null = null,
): TestItemOwner {
  return {
    runId,
    startSequence,
    status,
    durationMs,
    location: null,
    failureMessage: null,
    source: 'result',
  }
}

function owners(): Record<string, TestItemOwner> {
  return {
    'vitest:test:adds': owner('run_1', 1, 'passed', 12),
    'vitest:test:subtracts': owner('run_1', 1, 'failed', 34),
    'cargo:test:adds': owner('run_1', 1, 'passed', 5),
    'cargo:test:ignores': owner('run_1', 1, 'skipped'),
    'cargo:test:fails': owner('run_1', 1, 'errored', 20),
  }
}

function profilesByRoot(): Record<string, TestProfile[]> {
  return {
    'vitest:root': vitestRoot().profiles,
    'cargo:root': cargoRoot().profiles,
    'ctrf:root': ctrfRoot().profiles,
  }
}

function noFilters(): TestFilters {
  return { providerId: 'all', query: '', status: 'all' }
}

function createActions(): TestExplorerActions {
  return {
    setFilters: vi.fn(),
    selectTest: vi.fn(),
    revealTest: vi.fn(),
    runAll: vi.fn(),
    runSelected: vi.fn(),
    rerunFailed: vi.fn(),
    stopAll: vi.fn(),
    refresh: vi.fn(),
    showResults: vi.fn(),
    profileAction: vi.fn(),
    stopWatch: vi.fn(),
    clearNotice: vi.fn(),
  }
}

type ExplorerFixture = {
  catalog: TestCatalog
  providers: TestProviderStatus[]
  owners: Record<string, TestItemOwner>
  profilesByRoot: Record<string, TestProfile[]>
}

const BASE_FIXTURE: ExplorerFixture = {
  catalog: testCatalog(),
  providers: providers(),
  owners: owners(),
  profilesByRoot: profilesByRoot(),
}

function renderExplorer(
  overrides: Partial<TestExplorerProps> = {},
  fixture: ExplorerFixture = BASE_FIXTURE,
) {
  const actions = overrides.actions ?? createActions()
  const filters = overrides.filters ?? noFilters()
  const catalog = overrides.catalog ?? fixture.catalog
  const providerStatuses = overrides.providers ?? fixture.providers
  const tree =
    overrides.tree ??
    buildTestTree(catalog, providerStatuses, fixture.owners, filters)
  const props: TestExplorerProps = {
    catalog,
    tree,
    providers: providerStatuses,
    catalogErrors: [],
    filters,
    selectedTestId: null,
    loading: false,
    loadedOnce: true,
    discoveryError: null,
    actionError: null,
    notice: null,
    profilesByRoot: fixture.profilesByRoot,
    watches: [],
    activeRuns: 0,
    canRunAll: true,
    canRunSelected: false,
    canRerunFailed: false,
    rerunFailedReason: null,
    canStop: false,
    actions,
    ...overrides,
  }
  const view = render(<TestExplorer {...props} />)
  return { actions, props, view }
}

function watchView(
  id: string,
  state: TestWatchView['state'],
  overrides: Partial<TestWatchView> = {},
): TestWatchView {
  const info: TestWatchInfo = {
    watchId: id,
    projectRoot: PROJECT,
    request: {
      providerId: 'vitest',
      rootId: 'vitest:root',
      profileId: 'vitest:watch',
      scope: { type: 'all' },
    },
    label: `Watch ${id}`,
    state,
    activeRunId: null,
    lastRunStartSequence: 4,
    createdAtMs: 1,
    debounceMs: 300,
  }
  return {
    info,
    state,
    activeRunId: null,
    trigger: null,
    changedFiles: [],
    error: null,
    ...overrides,
  }
}

describe('TestExplorer', () => {
  it('renders the provider/root tree with counts, statuses and durations', async () => {
    const user = userEvent.setup()
    renderExplorer()
    expect(
      screen.getByRole('heading', { name: /Tests/ }),
    ).toBeInTheDocument()
    const vitestProvider = screen.getByRole('treeitem', {
      name: 'Vitest, provider',
    })
    expect(vitestProvider).toHaveAttribute('aria-level', '1')
    expect(vitestProvider).toHaveAttribute('aria-posinset', '1')
    expect(vitestProvider).toHaveAttribute('aria-setsize', '2')
    expect(vitestProvider).not.toHaveAttribute('aria-selected')
    expect(
      screen.getByRole('treeitem', {
        name: /^ui, root, 2 tests, 1 failed, 1 passed, 46 ms$/,
      }),
    ).toBeInTheDocument()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file, 2 tests, 1 failed, 1 passed, 46 ms/,
    })
    expect(file).toHaveAttribute('aria-expanded', 'false')
    await user.dblClick(file)
    expect(file).toHaveAttribute('aria-expanded', 'true')
    const suite = screen.getByRole('treeitem', {
      name: /args, suite, 2 tests, 1 failed, 1 passed, 46 ms/,
    })
    await user.dblClick(suite)
    expect(
      screen.getByRole('treeitem', {
        name: 'adds, test, Passed, 12 ms',
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', {
        name: 'subtracts, test, Failed, 34 ms',
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', {
        name: /^engine, root, 3 tests, 1 error, 1 skipped, 1 passed, 25 ms$/,
      }),
    ).toBeInTheDocument()
  })

  it('shows a conservative locations-unavailable note for an unlocated non-empty root', () => {
    const cargo = cargoRoot()
    const catalog: TestCatalog = {
      roots: [cargo],
      items: [
        rootItem(cargo),
        {
          id: 'cargo:file:src/lib.rs',
          rootId: cargo.id,
          parentId: cargo.id,
          kind: 'file',
          label: 'src/lib.rs',
          location: null,
          runnable: false,
        },
        {
          id: 'cargo:suite:lib',
          rootId: cargo.id,
          parentId: 'cargo:file:src/lib.rs',
          kind: 'suite',
          label: 'lib',
          location: null,
          runnable: true,
        },
        {
          id: 'cargo:test:works',
          rootId: cargo.id,
          parentId: 'cargo:suite:lib',
          kind: 'test',
          label: 'works',
          location: null,
          runnable: true,
        },
      ],
    }
    renderExplorer(
      {},
      {
        catalog,
        providers: [
          {
            providerId: 'cargo',
            label: 'Cargo',
            available: true,
            reason: null,
            rootCount: 1,
            discoveryRequiresTooling: true,
            fileScopeFallback: true,
          },
        ],
        owners: {},
        profilesByRoot: { [cargo.id]: cargo.profiles },
      },
    )
    const note = screen.getByRole('note')
    expect(note).toHaveTextContent('Source locations unavailable')
    expect(note).toHaveTextContent('Cargo / engine')
    expect(note).toHaveTextContent('gutter markers and cursor navigation')
    expect(screen.queryByText('No tests detected')).toBeNull()
    expect(
      screen.getByRole('treeitem', { name: /src\/lib\.rs, file/ }),
    ).toBeInTheDocument()
  })

  it('does not show the locations-unavailable note when a test or suite has a location', () => {
    renderExplorer()
    expect(screen.queryByRole('note')).toBeNull()
    expect(
      screen.queryByText('Source locations unavailable'),
    ).toBeNull()
  })

  it('keeps treeitems free of nested interactive controls', async () => {
    const user = userEvent.setup()
    renderExplorer()
    const rootRow = screen.getByRole('treeitem', {
      name: /^ui, root/,
    })
    expect(within(rootRow).queryByRole('button')).toBeNull()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    await user.dblClick(file)
    const suite = screen.getByRole('treeitem', {
      name: /args, suite/,
    })
    expect(within(suite).queryByRole('button')).toBeNull()
  })

  it('moves tree focus with arrows without selecting; Space selects', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer()
    const provider = screen.getByRole('treeitem', {
      name: 'Vitest, provider',
    })
    provider.focus()
    await user.keyboard('{ArrowDown}')
    const root = screen.getByRole('treeitem', { name: /^ui, root/ })
    expect(root).toHaveFocus()
    expect(actions.selectTest).not.toHaveBeenCalled()
    await user.keyboard('{ArrowDown}')
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    expect(file).toHaveFocus()
    await user.keyboard('{ArrowRight}')
    expect(file).toHaveAttribute('aria-expanded', 'true')
    await user.keyboard('{ArrowDown}')
    const suite = screen.getByRole('treeitem', { name: /args, suite/ })
    expect(suite).toHaveFocus()
    await user.keyboard('{ArrowRight}')
    expect(suite).toHaveAttribute('aria-expanded', 'true')
    await user.keyboard('{ArrowRight}')
    const adds = screen.getByRole('treeitem', {
      name: 'adds, test, Passed, 12 ms',
    })
    expect(adds).toHaveFocus()
    await user.keyboard(' ')
    expect(actions.selectTest).toHaveBeenCalledWith('vitest:test:adds')
    await user.keyboard('{End}')
    expect(
      screen.getByRole('treeitem', {
        name: /math, suite, 3 tests, 1 error, 1 skipped, 1 passed, 25 ms/,
      }),
    ).toHaveFocus()
    await user.keyboard('{Home}')
    expect(provider).toHaveFocus()
  })

  it('toggles a container on Enter and reveals a leaf with a known location', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    file.focus()
    await user.keyboard('{Enter}')
    expect(file).toHaveAttribute('aria-expanded', 'true')
    await user.keyboard('{Enter}')
    expect(file).toHaveAttribute('aria-expanded', 'false')
    await user.keyboard('{Enter}')
    const suite = screen.getByRole('treeitem', { name: /args, suite/ })
    suite.focus()
    await user.keyboard('{Enter}')
    const adds = screen.getByRole('treeitem', {
      name: 'adds, test, Passed, 12 ms',
    })
    adds.focus()
    await user.keyboard('{Enter}')
    expect(actions.revealTest).toHaveBeenCalledWith('vitest:test:adds')
  })

  it('exposes Run/Watch/Coverage on Shift+F10 and omits Debug', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer()
    const root = screen.getByRole('treeitem', { name: /^ui, root/ })
    root.focus()
    await user.keyboard('{Shift>}{F10}{/Shift}')
    const menu = screen.getByRole('menu', {
      name: 'Test actions for ui',
    })
    expect(within(menu).getByRole('menuitem', { name: 'Run' })).toBeInTheDocument()
    const coverage = within(menu).getByRole('menuitem', {
      name: /Coverage/,
    })
    expect(coverage).toHaveAttribute('aria-disabled', 'true')
    expect(coverage).toHaveTextContent('coverage provider is missing')
    expect(
      within(menu).queryByRole('menuitem', { name: /Debug/ }),
    ).not.toBeInTheDocument()
    await user.click(within(menu).getByRole('menuitem', { name: 'Run' }))
    expect(actions.profileAction).toHaveBeenCalledWith(
      'vitest:root',
      { type: 'all' },
      'vitest:run',
    )
    expect(root).toHaveFocus()

    await user.keyboard('{Shift>}{F10}{/Shift}')
    expect(
      screen.getByRole('menu', { name: 'Test actions for ui' }),
    ).toBeInTheDocument()
    await user.keyboard('{Escape}')
    expect(
      screen.queryByRole('menu', { name: 'Test actions for ui' }),
    ).not.toBeInTheDocument()
    expect(root).toHaveFocus()
  })

  it('runs the selection and exposes selected profiles', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer({
      selectedTestId: 'vitest:test:subtracts',
      canRunSelected: true,
    })
    const strip = screen.getByRole('group', { name: 'Selected test' })
    expect(strip).toHaveTextContent('Selected: subtracts')
    await user.click(
      within(strip).getByRole('button', { name: 'Run Selected' }),
    )
    expect(actions.runSelected).toHaveBeenCalledTimes(1)
    await user.click(
      within(strip).getByRole('button', { name: 'Profiles' }),
    )
    const menu = screen.getByRole('menu', {
      name: 'Profiles for subtracts',
    })
    await user.click(within(menu).getByRole('menuitem', { name: 'Watch' }))
    expect(actions.profileAction).toHaveBeenCalledWith(
      'vitest:root',
      {
        type: 'items',
        rootId: 'vitest:root',
        itemIds: ['vitest:test:subtracts'],
      },
      'vitest:watch',
    )
  })

  it('explains non-runnable selections without offering run actions', () => {
    const fixture: ExplorerFixture = {
      catalog: nonRunnableCatalog(),
      providers: ctrfProviders(),
      owners: {},
      profilesByRoot: profilesByRoot(),
    }
    renderExplorer(
      { selectedTestId: 'ctrf:test:checkout' },
      fixture,
    )
    const strip = screen.getByRole('group', { name: 'Selected test' })
    expect(strip).toHaveTextContent(
      'Runs only as part of its configured command',
    )
    expect(
      within(strip).queryByRole('button', { name: 'Run Selected' }),
    ).not.toBeInTheDocument()
    expect(
      within(strip).queryByRole('button', { name: 'Profiles' }),
    ).not.toBeInTheDocument()
  })

  it('wires Run All, Rerun Failed, Stop and Refresh with disabled reasons', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer({
      canRerunFailed: false,
      rerunFailedReason:
        'A failed test can only run as part of its configured command.',
      canStop: true,
    })
    const rerun = screen.getByRole('button', { name: 'Rerun Failed' })
    expect(rerun).toBeDisabled()
    expect(rerun).toHaveAccessibleDescription(
      'A failed test can only run as part of its configured command.',
    )
    await user.click(screen.getByRole('button', { name: 'Run All' }))
    await user.click(screen.getByRole('button', { name: 'Stop' }))
    await user.click(screen.getByRole('button', { name: 'Refresh' }))
    expect(actions.runAll).toHaveBeenCalledTimes(1)
    expect(actions.stopAll).toHaveBeenCalledTimes(1)
    expect(actions.refresh).toHaveBeenCalledTimes(1)
    expect(actions.rerunFailed).not.toHaveBeenCalled()
  })

  it('enables and calls Rerun Failed when the workspace allows it', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer({
      canRerunFailed: true,
      canStop: true,
    })
    const rerun = screen.getByRole('button', { name: 'Rerun Failed' })
    expect(rerun).toBeEnabled()
    await user.click(rerun)
    expect(actions.rerunFailed).toHaveBeenCalledTimes(1)
  })

  it('offers an All tests profile menu for a single root', async () => {
    const user = userEvent.setup()
    const fixture: ExplorerFixture = {
      catalog: singleRootCatalog(),
      providers: providers().filter((provider) => provider.providerId === 'vitest'),
      owners: owners(),
      profilesByRoot: profilesByRoot(),
    }
    const { actions } = renderExplorer({}, fixture)
    await user.click(screen.getByRole('button', { name: 'All tests' }))
    const menu = screen.getByRole('menu', { name: 'All test profiles' })
    await user.click(within(menu).getByRole('menuitem', { name: 'Run' }))
    expect(actions.profileAction).toHaveBeenCalledWith(
      'vitest:root',
      { type: 'all' },
      'vitest:run',
    )
  })

  it('updates filters, reports the visible count and clears them', () => {
    const { actions } = renderExplorer()
    fireEvent.change(
      screen.getByRole('searchbox', { name: 'Filter tests by name' }),
      { target: { value: 'adds' } },
    )
    expect(actions.setFilters).toHaveBeenLastCalledWith({ query: 'adds' })
    fireEvent.change(screen.getByRole('combobox', { name: 'Provider' }), {
      target: { value: 'cargo' },
    })
    expect(actions.setFilters).toHaveBeenLastCalledWith({
      providerId: 'cargo',
    })
    fireEvent.change(screen.getByRole('combobox', { name: 'Status' }), {
      target: { value: 'failed' },
    })
    expect(actions.setFilters).toHaveBeenLastCalledWith({
      status: 'failed',
    })

    const second = renderExplorer({
      filters: { providerId: 'all', query: 'adds', status: 'all' },
    })
    expect(
      screen.getByText(/Showing 2 of 5 tests\. Filters don't change Run All or selected scope\./),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('button', { name: 'Clear filters' }),
    ).toBeInTheDocument()
    fireEvent.click(
      screen.getByRole('button', { name: 'Clear filters' }),
    )
    expect(second.actions.setFilters).toHaveBeenLastCalledWith({
      providerId: 'all',
      query: '',
      status: 'all',
    })
  })

  it('keeps a selected test when filters hide it and marks it hidden', () => {
    renderExplorer({
      filters: { providerId: 'all', query: 'adds', status: 'all' },
      selectedTestId: 'vitest:test:subtracts',
      canRunSelected: true,
    })
    const strip = screen.getByRole('group', { name: 'Selected test' })
    expect(strip).toHaveTextContent(
      'Selected: subtracts (hidden by current filters)',
    )
    expect(
      within(strip).getByRole('button', { name: 'Run Selected' }),
    ).toBeInTheDocument()
  })

  it('shows provider availability, per-root errors and watch strips', async () => {
    const user = userEvent.setup()
    const errors: TestCatalogError[] = [
      {
        providerId: 'vitest',
        rootId: 'vitest:root',
        message: 'failed to parse the test configuration',
      },
    ]
    const watches: TestWatchView[] = [
      watchView('watch_1', 'watching', {
        info: {
          ...watchView('watch_1', 'watching').info,
          label: 'Watch ui',
        },
        trigger: 'projectChange',
        changedFiles: ['src/args.ts', 'src/lib.ts'],
      }),
      watchView('watch_err', 'error', {
        error: 'the watcher stopped unexpectedly',
      }),
      watchView('watch_stopped', 'stopped'),
    ]
    const { actions } = renderExplorer({
      catalogErrors: errors,
      watches,
    })
    expect(
      screen.getByText(/failed to parse the test configuration/),
    ).toBeInTheDocument()
    expect(
      screen.getByText(/Some tests couldn't be discovered:/),
    ).toBeInTheDocument()
    const providerAlert = screen
      .getByText(/Some test providers are unavailable:/)
      .closest('[role="alert"]')
    expect(providerAlert).not.toBeNull()
    expect(providerAlert).toHaveTextContent(
      'invalid .engine/tests.json: report path is outside the project',
    )
    expect(screen.getAllByText('Vitest').length).toBeGreaterThan(0)
    expect(
      screen.getAllByText('Unavailable').length,
    ).toBeGreaterThan(0)
    expect(
      screen.getByText(
        'invalid .engine/tests.json: report path is outside the project',
      ),
    ).toBeInTheDocument()
    expect(screen.getByText('Watch ui')).toBeInTheDocument()
    expect(screen.getByText(/project change \(2 files\)/)).toBeInTheDocument()
    expect(
      screen.getByText('the watcher stopped unexpectedly'),
    ).toBeInTheDocument()
    expect(screen.queryByText('Watch watch_stopped')).not.toBeInTheDocument()
    await user.click(
      screen.getByRole('button', { name: 'Stop watch Watch ui' }),
    )
    expect(actions.stopWatch).toHaveBeenCalledWith('watch_1')
  })

  it('shows the initial discovery state', () => {
    renderExplorer({
      catalog: null,
      tree: [],
      providers: [],
      loadedOnce: false,
      loading: true,
      canRunAll: false,
    })
    expect(screen.getByText('Discovering tests…')).toBeInTheDocument()
    expect(
      screen.getByRole('region', { name: 'Test Explorer' }),
    ).toHaveAttribute('aria-busy', 'true')
  })

  it('shows a whole-request discovery error with Retry', () => {
    const { actions } = renderExplorer({
      catalog: null,
      tree: [],
      providers: [],
      loadedOnce: false,
      loading: false,
      discoveryError: 'the test service is unavailable',
      canRunAll: false,
    })
    expect(
      screen.getByRole('heading', {
        name: "Tests couldn't be discovered",
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByText('the test service is unavailable'),
    ).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Retry' }))
    expect(actions.refresh).toHaveBeenCalledTimes(1)
  })

  it('keeps the tree when a refresh fails', () => {
    renderExplorer({ discoveryError: 'the provider crashed' })
    expect(
      screen.getByText(/Refresh failed: the provider crashed/),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', { name: 'Vitest, provider' }),
    ).toBeInTheDocument()
  })

  it('renders root-only CTRF command roots and keeps their root actions runnable', async () => {
    const user = userEvent.setup()
    const catalog = ctrfRootOnlyCatalog()
    const fixture: ExplorerFixture = {
      catalog,
      providers: [{ ...ctrfProviders()[0], rootCount: 3 }],
      owners: {},
      profilesByRoot: Object.fromEntries(
        catalog.roots.map((root) => [root.id, root.profiles]),
      ),
    }
    const { actions } = renderExplorer({}, fixture)

    expect(
      screen.queryByRole('heading', { name: 'No tests detected' }),
    ).not.toBeInTheDocument()
    expect(
      screen.getAllByRole('treeitem', { name: /, root, Not run$/ }),
    ).toHaveLength(3)
    const unitRoot = screen.getByRole('treeitem', {
      name: 'CTRF unit tests, root, Not run',
    })
    await user.click(unitRoot)
    expect(actions.selectTest).toHaveBeenCalledWith('ctrf:unit')

    unitRoot.focus()
    await user.keyboard('{Shift>}{F10}{/Shift}')
    const menu = screen.getByRole('menu', {
      name: 'Test actions for CTRF unit tests',
    })
    await user.click(within(menu).getByRole('menuitem', { name: 'Run' }))
    expect(actions.profileAction).toHaveBeenCalledWith(
      'ctrf:unit',
      { type: 'all' },
      'ctrf:run',
    )

    const runAll = screen.getByRole('button', { name: 'Run All' })
    expect(runAll).toBeEnabled()
    await user.click(runAll)
    expect(actions.runAll).toHaveBeenCalledTimes(1)
  })

  it('keeps an empty command root visible next to populated roots and items', () => {
    const base = testCatalog()
    const ctrf = ctrfRoot()
    const catalog: TestCatalog = {
      roots: [...base.roots, ctrf],
      items: [...base.items, rootItem(ctrf)],
    }
    const fixture: ExplorerFixture = {
      catalog,
      providers: [
        ...providers().slice(0, 2),
        {
          ...providers()[2],
          available: true,
          reason: null,
          rootCount: 1,
        },
      ],
      owners: owners(),
      profilesByRoot: profilesByRoot(),
    }
    renderExplorer({}, fixture)

    expect(
      screen.getByRole('treeitem', { name: 'Browser tests, root, Not run' }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', { name: /Vitest, provider/ }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', {
        name: /src\/args\.test\.ts, file/,
      }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: 'No tests detected' }),
    ).not.toBeInTheDocument()
  })

  it('shows the empty-project state when all providers are available', () => {
    renderExplorer({
      catalog: { roots: [], items: [] },
      tree: [],
      providers: providers().map((provider) => ({
        ...provider,
        available: true,
        reason: null,
        rootCount: 0,
      })),
    })
    expect(
      screen.getByRole('heading', { name: 'No tests detected' }),
    ).toBeInTheDocument()
  })

  it('shows unavailable providers instead of an empty project', () => {
    renderExplorer({
      catalog: { roots: [], items: [] },
      tree: [],
      providers: providers(),
    })
    expect(
      screen.getByRole('heading', { name: 'Tests are unavailable' }),
    ).toBeInTheDocument()
    expect(
      screen.queryByRole('heading', { name: 'No tests detected' }),
    ).not.toBeInTheDocument()
  })

  it('shows the no-filter-match state while filters are active', () => {
    renderExplorer({
      filters: { providerId: 'all', query: 'zzz', status: 'all' },
    })
    expect(
      screen.getByRole('heading', { name: 'No tests match these filters' }),
    ).toBeInTheDocument()
  })

  it('surfaces action errors and dismissible notices', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer({
      actionError: 'The test run could not be started.',
      notice: 'Tests are not available yet. Refresh the test catalog.',
    })
    expect(
      screen.getByText('The test run could not be started.'),
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        'Tests are not available yet. Refresh the test catalog.',
      ),
    ).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(actions.clearNotice).toHaveBeenCalledTimes(1)
  })


  it('shows a Test Results control wired to the panel action', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer()
    await user.click(
      screen.getByRole('button', { name: 'Show Test Results' }),
    )
    expect(actions.showResults).toHaveBeenCalledTimes(1)
  })

  it('disables discovery-state actions and describes the Rerun reason', () => {
    renderExplorer({
      catalog: null,
      tree: [],
      providers: [],
      loadedOnce: false,
      loading: true,
      canRunAll: false,
      canStop: false,
      rerunFailedReason:
        'No finished test run is available to rerun.',
    })
    const runAll = screen.getByRole('button', { name: 'Run All' })
    expect(runAll).toBeDisabled()
    expect(runAll).toHaveAttribute(
      'title',
      'Tests are not available yet.',
    )
    const rerun = screen.getByRole('button', { name: 'Rerun Failed' })
    expect(rerun).toBeDisabled()
    expect(rerun).toHaveAccessibleDescription(
      'No finished test run is available to rerun.',
    )
    expect(
      screen.getByText('No finished test run is available to rerun.'),
    ).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Stop' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeDisabled()
  })

  it('disables Run All when no root has a supported Run profile', () => {
    renderExplorer({ canRunAll: false })
    const runAll = screen.getByRole('button', { name: 'Run All' })
    expect(runAll).toBeDisabled()
    expect(runAll).toHaveAttribute(
      'title',
      'No runnable test profile is available.',
    )
  })

  it('disables Run Selected for a selection that cannot run', () => {
    renderExplorer({
      selectedTestId: 'vitest:test:subtracts',
      canRunSelected: false,
    })
    const strip = screen.getByRole('group', { name: 'Selected test' })
    const runSelected = within(strip).getByRole('button', {
      name: 'Run Selected',
    })
    expect(runSelected).toBeDisabled()
    expect(runSelected).toHaveAttribute(
      'title',
      'The selected test cannot be run.',
    )
  })

  it('repairs focus to the nearest visible ancestor when a focused row is filtered out', async () => {
    const user = userEvent.setup()
    const { view, props } = renderExplorer()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    await user.dblClick(file)
    const suite = screen.getByRole('treeitem', { name: /args, suite/ })
    await user.dblClick(suite)
    const adds = await screen.findByRole('treeitem', {
      name: 'adds, test, Passed, 12 ms',
    })
    adds.focus()
    const filters: TestFilters = {
      providerId: 'all',
      query: '',
      status: 'failed',
    }
    view.rerender(
      <TestExplorer
        {...props}
        filters={filters}
        tree={buildTestTree(
          BASE_FIXTURE.catalog,
          BASE_FIXTURE.providers,
          BASE_FIXTURE.owners,
          filters,
        )}
      />,
    )
    const suiteAfter = await screen.findByRole('treeitem', {
      name: /args, suite/,
    })
    await waitFor(() => expect(suiteAfter).toHaveFocus())
  })

  it('moves focus from a hidden tree host to the Tests heading', async () => {
    const { view, props } = renderExplorer()
    const treeRoot = screen.getByRole('tree', {
      name: 'Tests in project',
    })
    treeRoot.setAttribute('tabindex', '-1')
    treeRoot.focus()
    const filters: TestFilters = {
      providerId: 'all',
      query: 'zzz',
      status: 'all',
    }
    view.rerender(
      <TestExplorer
        {...props}
        filters={filters}
        tree={buildTestTree(
          BASE_FIXTURE.catalog,
          BASE_FIXTURE.providers,
          BASE_FIXTURE.owners,
          filters,
        )}
      />,
    )
    const heading = screen.getByRole('heading', {
      level: 3,
      name: /Tests/,
    })
    await waitFor(() => expect(heading).toHaveFocus())
  })

  it('forces matching branches open for filters and restores user expansion', async () => {
    const { view, props } = renderExplorer()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    expect(file).toHaveAttribute('aria-expanded', 'false')
    const filters: TestFilters = {
      providerId: 'all',
      query: 'adds',
      status: 'all',
    }
    view.rerender(
      <TestExplorer
        {...props}
        filters={filters}
        tree={buildTestTree(
          BASE_FIXTURE.catalog,
          BASE_FIXTURE.providers,
          BASE_FIXTURE.owners,
          filters,
        )}
      />,
    )
    expect(
      await screen.findByRole('treeitem', {
        name: 'adds, test, Passed, 12 ms',
      }),
    ).toBeInTheDocument()
    expect(
      screen.getByRole('treeitem', {
        name: /src\/args\.test\.ts, file/,
      }),
    ).toHaveAttribute('aria-expanded', 'true')
    view.rerender(
      <TestExplorer {...props} filters={noFilters()} tree={props.tree} />,
    )
    expect(
      screen.getByRole('treeitem', {
        name: /src\/args\.test\.ts, file/,
      }),
    ).toHaveAttribute('aria-expanded', 'false')
    expect(
      screen.queryByRole('treeitem', {
        name: 'adds, test, Passed, 12 ms',
      }),
    ).not.toBeInTheDocument()
  })

  it('keeps the tree mounted and expansion through a zero-result filter', async () => {
    const user = userEvent.setup()
    const { view, props } = renderExplorer()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    await user.dblClick(file)
    const suite = screen.getByRole('treeitem', { name: /args, suite/ })
    await user.dblClick(suite)
    expect(
      await screen.findByRole('treeitem', {
        name: 'adds, test, Passed, 12 ms',
      }),
    ).toBeInTheDocument()
    const filters: TestFilters = {
      providerId: 'all',
      query: 'zzz',
      status: 'all',
    }
    view.rerender(
      <TestExplorer
        {...props}
        filters={filters}
        tree={buildTestTree(
          BASE_FIXTURE.catalog,
          BASE_FIXTURE.providers,
          BASE_FIXTURE.owners,
          filters,
        )}
      />,
    )
    expect(
      await screen.findByRole('heading', {
        name: 'No tests match these filters',
      }),
    ).toBeInTheDocument()
    const host = document.querySelector('.test-tree-host')
    expect(host).not.toBeNull()
    expect(host).toHaveAttribute('hidden')
    view.rerender(
      <TestExplorer {...props} filters={noFilters()} tree={props.tree} />,
    )
    expect(
      await screen.findByRole('treeitem', {
        name: /src\/args\.test\.ts, file/,
      }),
    ).toHaveAttribute('aria-expanded', 'true')
    expect(
      await screen.findByRole('treeitem', {
        name: 'adds, test, Passed, 12 ms',
      }),
    ).toBeInTheDocument()
  })

  it('navigates the context menu with the keyboard and reveals the focused test', async () => {
    const user = userEvent.setup()
    const { actions } = renderExplorer()
    const file = screen.getByRole('treeitem', {
      name: /src\/args\.test\.ts, file/,
    })
    await user.dblClick(file)
    const suite = screen.getByRole('treeitem', { name: /args, suite/ })
    await user.dblClick(suite)
    const adds = await screen.findByRole('treeitem', {
      name: 'adds, test, Passed, 12 ms',
    })
    adds.focus()
    await user.keyboard('{Shift>}{F10}{/Shift}')
    const menu = screen.getByRole('menu', {
      name: 'Test actions for adds',
    })
    const run = within(menu).getByRole('menuitem', { name: 'Run' })
    expect(run).toHaveFocus()
    await user.keyboard('{ArrowDown}')
    expect(
      within(menu).getByRole('menuitem', { name: 'Watch' }),
    ).toHaveFocus()
    await user.keyboard('{Home}')
    expect(run).toHaveFocus()
    await user.keyboard('{End}')
    const reveal = within(menu).getByRole('menuitem', {
      name: 'Reveal in editor',
    })
    expect(reveal).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(actions.revealTest).toHaveBeenCalledWith(
      'vitest:test:adds',
    )
  })

  it('offers no run actions for a non-runnable context menu', async () => {
    const user = userEvent.setup()
    const fixture: ExplorerFixture = {
      catalog: nonRunnableCatalog(),
      providers: ctrfProviders(),
      owners: {},
      profilesByRoot: profilesByRoot(),
    }
    renderExplorer({}, fixture)
    const file = await screen.findByRole('treeitem', {
      name: /tests\/checkout\.spec\.ts, file/,
    })
    await user.dblClick(file)
    const suite = await screen.findByRole('treeitem', {
      name: /checkout, suite/,
    })
    await user.dblClick(suite)
    const testRow = await screen.findByRole('treeitem', {
      name: /checks out, test/,
    })
    testRow.focus()
    await user.keyboard('{Shift>}{F10}{/Shift}')
    const menu = screen.getByRole('menu', {
      name: 'Test actions for checks out',
    })
    expect(
      within(menu).getByRole('menuitem', {
        name: /Not individually runnable/,
      }),
    ).toHaveAttribute('aria-disabled', 'true')
    expect(
      within(menu).queryByRole('menuitem', { name: 'Run' }),
    ).not.toBeInTheDocument()
    expect(
      within(menu).getByRole('menuitem', { name: 'Reveal in editor' }),
    ).toBeInTheDocument()
  })

  it('has no axe violations when showing the tree and selection', async () => {
    renderExplorer({
      selectedTestId: 'vitest:test:subtracts',
      canRunSelected: true,
    })
    await screen.findByRole('region', { name: 'Test Explorer' })
    const results = await axe.run(document.body, {
      rules: {
        'color-contrast': { enabled: false },
        region: { enabled: false },
      },
    })
    expect(results.violations).toEqual([])
  })
})
