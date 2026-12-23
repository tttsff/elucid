import { useEffect, useId, useMemo, useRef } from 'react'
import {
  CircleAlert,
  LoaderCircle,
  PanelBottom,
  Play,
  RefreshCw,
  RotateCcw,
  Square,
} from 'lucide-react'
import type {
  TestCatalog,
  TestCatalogError,
  TestProfile,
  TestProviderStatus,
  TestRoot,
  TestScope,
  TestStatus,
} from '../types'
import type {
  TestFilters,
  TestTreeNode,
  TestWatchView,
} from '../testing/types'
import {
  testItemScope,
  unlocatedTestRoots,
} from '../testing/testWorkspace'
import {
  ProfileActionsMenu,
  TEST_FILTER_STATUS_ORDER,
  TEST_STATUS_LABELS,
  TestTree,
} from './TestTree'
import { Button } from './ui/button'

export type TestExplorerActions = {
  setFilters: (patch: Partial<TestFilters>) => void
  selectTest: (itemId: string | null) => void
  revealTest: (itemId: string) => void
  runAll: () => void
  runSelected: () => void
  rerunFailed: () => void
  stopAll: () => void
  refresh: () => void
  showResults: () => void
  profileAction: (
    rootId: string,
    scope: TestScope,
    profileId: string,
  ) => void
  stopWatch: (watchId: string) => void
  clearNotice?: () => void
}

export type TestExplorerProps = {
  catalog: TestCatalog | null
  tree: TestTreeNode[]
  providers: TestProviderStatus[]
  catalogErrors: TestCatalogError[]
  filters: TestFilters
  selectedTestId: string | null
  loading: boolean
  loadedOnce: boolean
  discoveryError: string | null
  actionError: string | null
  notice: string | null
  profilesByRoot: Record<string, TestProfile[]>
  watches: TestWatchView[]
  activeRuns: number
  canRunAll: boolean
  canRunSelected: boolean
  canRerunFailed: boolean
  rerunFailedReason: string | null
  canStop: boolean
  actions: TestExplorerActions
}

const EMPTY_ROOTS: TestRoot[] = []

function flattenTree(nodes: TestTreeNode[]): TestTreeNode[] {
  const out: TestTreeNode[] = []
  const walk = (list: TestTreeNode[]) => {
    for (const node of list) {
      out.push(node)
      walk(node.children)
    }
  }
  walk(nodes)
  return out
}

function countTestNodes(nodes: TestTreeNode[]): number {
  let count = 0
  const walk = (list: TestTreeNode[]) => {
    for (const node of list) {
      if (node.kind === 'test') count += 1
      walk(node.children)
    }
  }
  walk(nodes)
  return count
}

function watchStateLabel(state: TestWatchView['state']): string {
  switch (state) {
    case 'running':
      return 'Running'
    case 'watching':
      return 'Watching'
    case 'stopping':
      return 'Stopping'
    case 'stopped':
      return 'Stopped'
    case 'error':
      return 'Error'
  }
}

function providerLabel(
  providers: TestProviderStatus[],
  providerId: string,
): string {
  return (
    providers.find((provider) => provider.providerId === providerId)?.label ??
    providerId
  )
}

function selectedNodeScope(
  node: TestTreeNode,
  catalog: TestCatalog | null,
): TestScope | null {
  if (node.kind === 'provider') return null
  if (node.kind === 'root') return { type: 'all' }
  if (!node.item || !node.item.runnable) return null
  return testItemScope(node.item, catalog)
}

export function TestExplorer({
  catalog,
  tree,
  providers,
  catalogErrors,
  filters,
  selectedTestId,
  loading,
  loadedOnce,
  discoveryError,
  actionError,
  notice,
  profilesByRoot,
  watches,
  activeRuns,
  canRunAll,
  canRunSelected,
  canRerunFailed,
  rerunFailedReason,
  canStop,
  actions,
}: TestExplorerProps) {
  const searchId = useId()
  const providerId = useId()
  const statusId = useId()
  const rerunReasonId = useId()
  const flatNodes = useMemo(() => flattenTree(tree), [tree])
  const totalTestCount = useMemo(
    () =>
      catalog
        ? catalog.items.filter((item) => item.kind === 'test').length
        : countTestNodes(tree),
    [catalog, tree],
  )
  const visibleTestCount = useMemo(() => countTestNodes(tree), [tree])
  const unlocatedRoots = useMemo(() => unlocatedTestRoots(catalog), [catalog])
  const filtersActive =
    filters.providerId !== 'all' ||
    filters.query.trim() !== '' ||
    filters.status !== 'all'
  const unavailableProviders = providers.filter(
    (provider) => !provider.available,
  )
  const roots = catalog?.roots ?? EMPTY_ROOTS
  const providerOptions = useMemo(() => {
    const options = new Map<string, string>()
    for (const root of roots) {
      if (!options.has(root.providerId)) {
        options.set(root.providerId, providerLabel(providers, root.providerId))
      }
    }
    for (const provider of providers) {
      if (provider.rootCount > 0 && !options.has(provider.providerId)) {
        options.set(provider.providerId, provider.label)
      }
    }
    if (filters.providerId !== 'all' && !options.has(filters.providerId)) {
      options.set(
        filters.providerId,
        providerLabel(providers, filters.providerId),
      )
    }
    return [...options.entries()]
  }, [filters.providerId, providers, roots])

  const selectedNode =
    selectedTestId === null
      ? null
      : (flatNodes.find((node) => node.key === selectedTestId) ?? null)
  const selectedItem =
    selectedTestId === null
      ? null
      : (catalog?.items.find((item) => item.id === selectedTestId) ?? null)
  const selectedRoot =
    selectedTestId === null
      ? null
      : (catalog?.roots.find((root) => root.id === selectedTestId) ?? null)
  const selectedLabel =
    selectedItem?.label ?? selectedRoot?.label ?? selectedTestId ?? ''
  const selectedRootId =
    selectedItem?.rootId ?? selectedRoot?.id ?? selectedNode?.rootId ?? null
  const selectedProfiles = selectedRootId
    ? (profilesByRoot[selectedRootId] ??
      selectedRoot?.profiles ??
      [])
    : []
  const selectedBaseRunnable = selectedItem
    ? selectedItem.runnable && selectedItem.kind !== 'provider'
    : selectedRoot !== null
  const selectedScope =
    selectedNode !== null
      ? selectedNodeScope(selectedNode, catalog)
      : selectedItem !== null
        ? testItemScope(selectedItem, catalog)
        : selectedRoot !== null
          ? { type: 'all' as const }
          : null
  const selectedRunnable =
    selectedBaseRunnable && selectedScope !== null && selectedRootId !== null
  const selectedHiddenByFilters =
    selectedTestId !== null &&
    filtersActive &&
    !flatNodes.some((node) => node.key === selectedTestId)
  const hasSelection = selectedItem !== null || selectedRoot !== null
  const hasNonRunnable = Boolean(
    catalog?.items.some(
      (item) => item.kind !== 'provider' && !item.runnable,
    ),
  )

  const visibleWatches = watches.filter((watch) => watch.state !== 'stopped')
  const anyProviderUnavailable = unavailableProviders.length > 0
  const noRoots = roots.length === 0
  const showInitialLoading =
    catalog === null && discoveryError === null && !loadedOnce
  const showWholeError =
    !loading && discoveryError !== null && catalog === null
  const showRefreshError = discoveryError !== null && catalog !== null
  const showEmptyProject =
    !loading &&
    loadedOnce &&
    catalog !== null &&
    noRoots &&
    catalogErrors.length === 0 &&
    !anyProviderUnavailable
  const showUnavailableEmpty =
    !loading &&
    loadedOnce &&
    catalog !== null &&
    noRoots &&
    catalogErrors.length === 0 &&
    anyProviderUnavailable
  const showNoFilterMatch =
    !loading &&
    loadedOnce &&
    catalog !== null &&
    (totalTestCount > 0 || !noRoots) &&
    flatNodes.length === 0 &&
    filtersActive
  const showNoTests =
    !loading &&
    loadedOnce &&
    catalog !== null &&
    noRoots &&
    totalTestCount === 0 &&
    !showEmptyProject &&
    !showUnavailableEmpty &&
    !showNoFilterMatch &&
    catalogErrors.length === 0 &&
    !anyProviderUnavailable
  const showTree = flatNodes.length > 0
  const showDiscovering = loading && !showTree
  const singleRoot = roots.length === 1 ? roots[0] : null
  const singleRootProfiles = singleRoot
    ? (profilesByRoot[singleRoot.id] ?? singleRoot.profiles)
    : []
  const testsHeadingRef = useRef<HTMLHeadingElement | null>(null)
  const treeHostRef = useRef<HTMLDivElement | null>(null)
  const previousShowTreeRef = useRef(showTree)
  useEffect(() => {
    if (previousShowTreeRef.current && !showTree) {
      const focusWasInTree =
        document.activeElement === document.body ||
        (treeHostRef.current?.contains(document.activeElement) ?? false)
      if (focusWasInTree) testsHeadingRef.current?.focus()
    }
    previousShowTreeRef.current = showTree
  }, [showTree])
  const runAllReason =
    !loadedOnce || catalog === null
      ? 'Tests are not available yet.'
      : noRoots
        ? 'No tests were found in this project.'
        : !canRunAll
          ? 'No runnable test profile is available.'
          : null

  return (
    <section
      className="test-explorer"
      aria-label="Test Explorer"
      aria-busy={loading}
    >
      <header className="test-explorer-head">
        <div className="test-explorer-title">
          <h3 ref={testsHeadingRef} tabIndex={-1}>
            Tests
            <span
              className="test-explorer-count"
              aria-label={`${totalTestCount} tests discovered`}
            >
              {totalTestCount}
            </span>
          </h3>
          {activeRuns > 0 ? (
            <span className="test-explorer-active">
              {activeRuns} active run{activeRuns === 1 ? '' : 's'}
            </span>
          ) : null}
        </div>
        <div
          className="test-explorer-toolbar"
          role="toolbar"
          aria-label="Test actions"
          aria-orientation="horizontal"
        >
          <Button
            type="button"
            size="sm"
            className="test-run-all"
            disabled={!canRunAll}
            title={runAllReason ?? 'Run all tests'}
            onClick={actions.runAll}
          >
            <Play size={13} aria-hidden="true" />
            Run All
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Rerun Failed"
            aria-describedby={rerunFailedReason ? rerunReasonId : undefined}
            title={rerunFailedReason ?? 'Rerun failed tests'}
            disabled={!canRerunFailed}
            onClick={actions.rerunFailed}
          >
            <RotateCcw size={14} aria-hidden="true" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Stop"
            title="Stop test runs and watches"
            disabled={!canStop}
            onClick={actions.stopAll}
          >
            <Square size={13} aria-hidden="true" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon-sm"
            aria-label="Refresh"
            title="Refresh tests"
            aria-busy={loading}
            disabled={loading}
            onClick={actions.refresh}
          >
            {loading ? (
              <LoaderCircle className="spin" size={14} aria-hidden="true" />
            ) : (
              <RefreshCw size={14} aria-hidden="true" />
            )}
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="sm"
            aria-label="Show Test Results"
            title="Show Test Results"
            onClick={actions.showResults}
          >
            <PanelBottom size={13} aria-hidden="true" />
            Test Results
          </Button>
          {singleRoot ? (
            <ProfileActionsMenu
              profiles={singleRootProfiles}
              ariaLabel="All test profiles"
              triggerLabel="All tests"
              onSelect={(profile) =>
                actions.profileAction(
                  singleRoot.id,
                  { type: 'all' },
                  profile.id,
                )
              }
            />
          ) : null}
        </div>
        {rerunFailedReason ? (
          <p id={rerunReasonId} className="test-explorer-reason">
            {rerunFailedReason}
          </p>
        ) : null}
      </header>

      <div className="test-explorer-filters">
        <div className="test-filter-row">
          <label className="test-filter test-filter--search" htmlFor={searchId}>
            <span className="visually-hidden">Filter tests by name</span>
            <input
              id={searchId}
              type="search"
              className="test-filter-input"
              value={filters.query}
              placeholder="Filter tests by name"
              spellCheck={false}
              onChange={(event) =>
                actions.setFilters({ query: event.target.value })
              }
            />
          </label>
          <label
            className="test-filter test-filter--select"
            htmlFor={providerId}
          >
            <span className="visually-hidden">Provider</span>
            <select
              id={providerId}
              className="test-filter-select"
              value={filters.providerId}
              onChange={(event) =>
                actions.setFilters({ providerId: event.target.value })
              }
            >
              <option value="all">All providers</option>
              {providerOptions.map(([id, label]) => (
                <option key={id} value={id}>
                  {label}
                </option>
              ))}
            </select>
          </label>
          <label
            className="test-filter test-filter--select"
            htmlFor={statusId}
          >
            <span className="visually-hidden">Status</span>
            <select
              id={statusId}
              className="test-filter-select"
              value={filters.status}
              onChange={(event) =>
                actions.setFilters({
                  status: event.target.value as TestStatus | 'all',
                })
              }
            >
              <option value="all">Any status</option>
              {TEST_FILTER_STATUS_ORDER.map((status) => (
                <option key={status} value={status}>
                  {TEST_STATUS_LABELS[status]}
                </option>
              ))}
            </select>
          </label>
        </div>
        {filtersActive ? (
          <div className="test-filter-summary">
            <span>
              Showing {visibleTestCount} of {totalTestCount} tests. Filters
              don&apos;t change Run All or selected scope.
            </span>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              onClick={() =>
                actions.setFilters({
                  providerId: 'all',
                  query: '',
                  status: 'all',
                })
              }
            >
              Clear filters
            </Button>
          </div>
        ) : null}
      </div>

      {hasSelection ? (
        <div
          className="test-selection-strip"
          role="group"
          aria-label="Selected test"
        >
          <span className="test-selection-label">
            Selected: {selectedLabel}
            {selectedHiddenByFilters
              ? ' (hidden by current filters)'
              : ''}
          </span>
          {selectedRunnable && selectedScope && selectedRootId ? (
            <span className="test-selection-actions">
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={!canRunSelected}
                title={
                  canRunSelected
                    ? 'Run the selected test'
                    : 'The selected test cannot be run.'
                }
                onClick={actions.runSelected}
              >
                Run Selected
              </Button>
              <ProfileActionsMenu
                profiles={selectedProfiles}
                ariaLabel={`Profiles for ${selectedLabel}`}
                triggerLabel="Profiles"
                onSelect={(profile) =>
                  actions.profileAction(
                    selectedRootId,
                    selectedScope,
                    profile.id,
                  )
                }
              />
            </span>
          ) : (
            <span className="test-selection-hint">
              Runs only as part of its configured command
            </span>
          )}
        </div>
      ) : null}

      <div className="test-explorer-body">
        {actionError ? (
          <div className="test-explorer-alert" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>{actionError}</span>
          </div>
        ) : null}
        {notice ? (
          <div className="test-explorer-notice" role="status">
            <span>{notice}</span>
            {actions.clearNotice ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={actions.clearNotice}
              >
                Dismiss
              </Button>
            ) : null}
          </div>
        ) : null}

        {showRefreshError ? (
          <div className="test-explorer-warning" role="alert">
            <CircleAlert size={14} aria-hidden="true" />
            <span>
              Refresh failed: {discoveryError}. Showing the previous test
              catalog.
            </span>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={actions.refresh}
            >
              Retry
            </Button>
          </div>
        ) : null}
        {showWholeError ? (
          <div className="test-explorer-state test-explorer-error" role="alert">
            <CircleAlert size={16} aria-hidden="true" />
            <h4>Tests couldn&apos;t be discovered</h4>
            <p>{discoveryError}</p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={actions.refresh}
            >
              Retry
            </Button>
          </div>
        ) : null}

        {loading && loadedOnce ? (
          <p className="test-explorer-refreshing" role="status">
            <LoaderCircle className="spin" size={12} aria-hidden="true" />
            Refreshing tests…
          </p>
        ) : null}

        {visibleWatches.length > 0 ? (
          <section className="test-watch-strip" aria-label="Test watches">
            <ul>
              {visibleWatches.map((watch) => (
                <li key={watch.info.watchId} className="test-watch">
                  <div className="test-watch-line">
                    <span className="test-watch-label">
                      {watch.info.label || 'Test watch'}
                    </span>
                    <span className="test-watch-state">
                      {watchStateLabel(watch.state)}
                    </span>
                  </div>
                  <div className="test-watch-meta">
                    {watch.trigger ? (
                      <span>
                        Last trigger:{' '}
                        {watch.trigger === 'initial'
                          ? 'initial run'
                          : `project change (${watch.changedFiles.length} file${
                              watch.changedFiles.length === 1 ? '' : 's'
                            })`}
                      </span>
                    ) : null}
                    {watch.activeRunId ? (
                      <span>Run in progress</span>
                    ) : watch.info.lastRunStartSequence !== null ? (
                      <span>Last run #{watch.info.lastRunStartSequence}</span>
                    ) : null}
                  </div>
                  {watch.error ? (
                    <p className="test-watch-error" role="alert">
                      {watch.error}
                    </p>
                  ) : null}
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    aria-label={`Stop watch ${
                      watch.info.label || 'Test watch'
                    }`}
                    disabled={watch.state === 'stopping'}
                    onClick={() => actions.stopWatch(watch.info.watchId)}
                  >
                    Stop watch
                  </Button>
                </li>
              ))}
            </ul>
          </section>
        ) : null}

        {catalogErrors.length > 0 ? (
          <div className="test-catalog-errors" role="alert">
            <p className="test-catalog-errors-title">
              Some tests couldn&apos;t be discovered:
            </p>
            <ul>
              {catalogErrors.map((error) => {
                const root = error.rootId
                  ? roots.find(
                      (candidate) => candidate.id === error.rootId,
                    )
                  : null
                return (
                  <li
                    key={`${error.providerId}:${error.rootId ?? ''}:${
                      error.message
                    }`}
                  >
                    <strong>
                      {providerLabel(providers, error.providerId)}
                      {root ? ` / ${root.label}` : ''}
                    </strong>
                    : {error.message}
                  </li>
                )
              })}
            </ul>
          </div>
        ) : null}

        {showInitialLoading || showDiscovering ? (
          <div className="test-explorer-state" role="status">
            <LoaderCircle className="spin" size={16} aria-hidden="true" />
            <p>Discovering tests…</p>
          </div>
        ) : showEmptyProject || showNoTests ? (
          <div className="test-explorer-state" role="status">
            <h4>No tests detected</h4>
            <p>
              Configure Vitest or Cargo in this project, or add an
              .engine/tests.json file for report-only test results.
            </p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={actions.refresh}
            >
              Refresh tests
            </Button>
          </div>
        ) : showUnavailableEmpty ? (
          <div className="test-explorer-state" role="status">
            <h4>Tests are unavailable</h4>
            <p>
              No test provider is available yet. Check the provider reasons
              below and install the missing tooling.
            </p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={actions.refresh}
            >
              Refresh tests
            </Button>
          </div>
        ) : showNoFilterMatch ? (
          <div className="test-explorer-state" role="status">
            <h4>No tests match these filters</h4>
            <p>Clear the filters to see the full test tree.</p>
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() =>
                actions.setFilters({
                  providerId: 'all',
                  query: '',
                  status: 'all',
                })
              }
            >
              Clear filters
            </Button>
          </div>
        ) : null}

        {catalog !== null && roots.length > 0 ? (
          <div
            ref={treeHostRef}
            className="test-tree-host"
            hidden={!showTree}
          >
            <TestTree
              nodes={tree}
              catalog={catalog}
              selectedTestId={selectedTestId}
              profilesByRoot={profilesByRoot}
              onSelectTest={actions.selectTest}
              onRevealTest={actions.revealTest}
              onProfileAction={actions.profileAction}
              expandAll={filtersActive}
            />
          </div>
        ) : null}

        {unlocatedRoots.length > 0 ? (
          <div className="test-explorer-locations" role="note">
            <p className="test-explorer-locations-title">
              Source locations unavailable
            </p>
            <p>
              No source locations were reported for{' '}
              {unlocatedRoots
                .map(
                  (root) =>
                    `${providerLabel(providers, root.providerId)} / ${root.label}`,
                )
                .join(', ')}
              . Tests are still listed, but gutter markers and cursor navigation
              cannot jump to them.
            </p>
          </div>
        ) : null}

        {hasNonRunnable && showTree ? (
          <p className="test-explorer-helper">
            Some tests run only as part of their configured command.
          </p>
        ) : null}

        {anyProviderUnavailable ? (
          <div className="test-provider-warnings" role="alert">
            <p className="test-provider-warnings-title">
              Some test providers are unavailable:
            </p>
            <ul>
              {unavailableProviders.map((provider) => (
                <li key={provider.providerId}>
                  <strong>{provider.label}</strong>: unavailable
                  {provider.reason ? ` — ${provider.reason}` : ''}
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        <details className="test-provider-disclosure">
          <summary>Providers and setup</summary>
          <ul>
            {providers.map((provider) => (
              <li key={provider.providerId}>
                <span className="test-provider-name">{provider.label}</span>
                <span className="test-provider-state">
                  {provider.available ? 'Available' : 'Unavailable'}
                </span>
                <span className="test-provider-meta">
                  {provider.available
                    ? `${provider.rootCount} root${
                        provider.rootCount === 1 ? '' : 's'
                      }`
                    : (provider.reason ?? 'No reason was reported')}
                </span>
              </li>
            ))}
          </ul>
          {providers.length === 0 ? (
            <p>No test providers were reported.</p>
          ) : null}
        </details>
      </div>
    </section>
  )
}
