import { useCallback, useEffect, useRef, useState } from 'react'
import { errorMessage } from '../apiFormat'
import type {
  TestCancelResult,
  TestCatalog,
  TestCatalogReport,
  TestItem,
  TestProfile,
  TestProviderStatus,
  TestRoot,
  TestRunInfo,
  TestRunRecord,
  TestRunRequest,
  TestScope,
  TestServiceEvent,
  TestStatus,
  TestWatchInfo,
  TestWatchStopResult,
} from '../types'
import type { TestClient } from './testClient'
import {
  TEST_OUTPUT_DISPLAY_LIMIT,
  TEST_OUTPUT_DISPLAY_MARKER,
  TEST_RECENT_RUN_LIMIT,
  createTestWorkspaceState,
  type TestFilters,
  type TestItemOwner,
  type TestLabel,
  type TestRunCause,
  type TestRunHydration,
  type TestRunTracking,
  type TestRunView,
  type TestTreeNode,
  type TestWorkspace,
  type TestWorkspaceState,
  type TestWatchView,
} from './types'

const STATUS_PRIORITY: TestStatus[] = [
  'failed',
  'errored',
  'running',
  'queued',
  'cancelled',
  'skipped',
  'passed',
  'notRun',
]

const ALL_STATUSES: TestStatus[] = [
  'notRun',
  'queued',
  'running',
  'passed',
  'skipped',
  'failed',
  'cancelled',
  'errored',
]

const UNKNOWN_WATCH_REQUEST: TestRunRequest = {
  providerId: '',
  rootId: '',
  profileId: '',
  scope: { type: 'all' },
}

function isActiveRunState(state: TestRunInfo['state']): boolean {
  return state === 'queued' || state === 'running' || state === 'cancelling'
}

function isTerminalRunState(state: TestRunInfo['state']): boolean {
  return !isActiveRunState(state)
}

function isActiveWatchState(state: TestWatchView['state']): boolean {
  return state === 'running' || state === 'watching' || state === 'stopping'
}

function errorText(error: unknown, fallback: string): string {
  return errorMessage(error, fallback)
}

// ---------------------------------------------------------------------------
// Tree model
// ---------------------------------------------------------------------------

export function emptyTestCounts(): TestTreeNode['counts'] {
  const counts = { total: 0 } as TestTreeNode['counts']
  for (const status of ALL_STATUSES) {
    counts[status] = 0
  }
  return counts
}

function addOwnerCount(
  counts: TestTreeNode['counts'],
  owner: TestItemOwner | undefined,
  fallbackStatus: TestStatus,
): void {
  counts.total += 1
  const status = owner?.status ?? fallbackStatus
  counts[status] += 1
}

function mergeCounts(
  target: TestTreeNode['counts'],
  source: TestTreeNode['counts'],
): void {
  target.total += source.total
  for (const status of ALL_STATUSES) {
    target[status] += source[status]
  }
}

function aggregateStatus(counts: TestTreeNode['counts']): TestStatus {
  for (const status of STATUS_PRIORITY) {
    if (status !== 'notRun' && counts[status] > 0) return status
  }
  return 'notRun'
}

function isOwnerActive(owner: TestItemOwner | undefined): boolean {
  return owner?.status === 'queued' || owner?.status === 'running'
}

function finalizeNode(
  node: TestTreeNode,
  owners: Record<string, TestItemOwner>,
): void {
  if (node.children.length > 0) {
    const counts = emptyTestCounts()
    let durationMs: number | null = null
    let active = false
    for (const child of node.children) {
      finalizeNode(child, owners)
      mergeCounts(counts, child.counts)
      if (child.durationMs !== null) {
        durationMs = (durationMs ?? 0) + child.durationMs
      }
      active = active || child.active
    }
    // A non-test container (for example a synthetic suite) can still carry
    // its own result when it has no test descendants.
    if (counts.total === 0 && node.item) {
      const owner = owners[node.item.id]
      if (owner) {
        addOwnerCount(counts, owner, 'notRun')
        if (owner.durationMs !== null) {
          durationMs = (durationMs ?? 0) + owner.durationMs
        }
        active = active || isOwnerActive(owner)
      }
    }
    node.counts = counts
    node.status = aggregateStatus(counts)
    node.durationMs = durationMs
    node.active = active
    return
  }

  const counts = emptyTestCounts()
  let durationMs: number | null = null
  let active = false
  if (node.kind === 'test' && node.item) {
    const owner = owners[node.item.id]
    addOwnerCount(counts, owner, 'notRun')
    durationMs = owner?.durationMs ?? null
    active = isOwnerActive(owner)
  } else if (node.item) {
    const owner = owners[node.item.id]
    if (owner) {
      addOwnerCount(counts, owner, 'notRun')
      durationMs = owner.durationMs
      active = isOwnerActive(owner)
    }
  }
  node.counts = counts
  node.status = aggregateStatus(counts)
  node.durationMs = durationMs
  node.active = active
}

function itemNode(item: TestItem, providerId: string): TestTreeNode {
  return {
    key: item.id,
    kind: item.kind,
    item,
    rootId: item.rootId,
    providerId,
    filePath: item.location?.file ?? null,
    label: item.label,
    children: [],
    counts: emptyTestCounts(),
    status: 'notRun',
    active: false,
    durationMs: null,
  }
}

function buildRootNode(
  catalog: TestCatalog,
  root: TestCatalog['roots'][number],
  owners: Record<string, TestItemOwner>,
): TestTreeNode {
  const items = catalog.items.filter((item) => item.rootId === root.id)
  const rootItem =
    items.find((item) => item.kind === 'root' && item.id === root.id) ?? null
  const rootNode: TestTreeNode = {
    key: root.id,
    kind: 'root',
    item: rootItem,
    rootId: root.id,
    providerId: root.providerId,
    filePath: null,
    label: rootItem?.label ?? root.label,
    children: [],
    counts: emptyTestCounts(),
    status: 'notRun',
    active: false,
    durationMs: null,
  }

  const nodes = new Map<string, TestTreeNode>()
  nodes.set(root.id, rootNode)
  for (const item of items) {
    if (item.kind === 'root' || item.kind === 'provider') continue
    nodes.set(item.id, itemNode(item, root.providerId))
  }
  const byId = new Map(items.map((item) => [item.id, item]))
  for (const item of items) {
    if (item.kind === 'root' || item.kind === 'provider') continue
    const node = nodes.get(item.id)
    if (!node) continue
    let parent = item.parentId ? nodes.get(item.parentId) : undefined
    if (!parent) parent = rootNode
    if (parent === node) parent = rootNode
    // A malformed cycle must not hide the item or loop the tree builder.
    if (isCycle(item, parent, byId)) parent = rootNode
    parent.children.push(node)
  }
  finalizeNode(rootNode, owners)
  return rootNode
}

function isCycle(
  item: TestItem,
  parent: TestTreeNode,
  byId: Map<string, TestItem>,
): boolean {
  let current: TestItem | undefined = byId.get(parent.key)
  const seen = new Set<string>()
  while (current && current.parentId) {
    if (seen.has(current.id)) return true
    seen.add(current.id)
    if (current.parentId === item.id) return true
    current = byId.get(current.parentId)
  }
  return false
}

function providerLabel(
  providerId: string,
  providers: TestCatalogReport['providers'],
): string {
  return (
    providers.find((provider) => provider.providerId === providerId)?.label ??
    providerId
  )
}

function nodeMatchesQuery(node: TestTreeNode, query: string): boolean {
  if (query === '') return true
  if (node.label.toLowerCase().includes(query)) return true
  return node.children.some((child) => nodeMatchesQuery(child, query))
}

function nodeMatchesStatus(
  node: TestTreeNode,
  status: TestStatus,
  owners: Record<string, TestItemOwner>,
): boolean {
  if (node.item) {
    const ownerStatus = owners[node.item.id]?.status ?? 'notRun'
    if (ownerStatus === status) return true
  }
  return node.children.some((child) => nodeMatchesStatus(child, status, owners))
}

function filterNode(
  node: TestTreeNode,
  filters: TestFilters,
  query: string,
  owners: Record<string, TestItemOwner>,
): TestTreeNode | null {
  if (filters.providerId !== 'all' && node.providerId !== filters.providerId) {
    return null
  }
  if (!nodeMatchesQuery(node, query)) return null
  if (
    filters.status !== 'all' &&
    !nodeMatchesStatus(node, filters.status, owners)
  ) {
    return null
  }
  const children = node.children
    .map((child) => filterNode(child, filters, query, owners))
    .filter((child): child is TestTreeNode => child !== null)
  return { ...node, children }
}

/**
 * Derive the §3.3 locations-unavailable state from the catalog: a root with
 * discovered test/suite items where none of those items carries a validated
 * project file. This never guesses locations and does not infer the provider
 * fallback; items without a file are simply unlocated.
 */
export function unlocatedTestRoots(catalog: TestCatalog | null): TestRoot[] {
  if (!catalog) return []
  const rootsWithTests = new Set<string>()
  const rootsWithLocations = new Set<string>()
  for (const item of catalog.items) {
    if (item.kind !== 'test' && item.kind !== 'suite') continue
    rootsWithTests.add(item.rootId)
    if (item.location?.file) rootsWithLocations.add(item.rootId)
  }
  return catalog.roots.filter(
    (root) => rootsWithTests.has(root.id) && !rootsWithLocations.has(root.id),
  )
}

function normalizeProjectPath(path: string): string {
  return path.replace(/\\/g, '/').replace(/\/+$/, '')
}

function isProjectFileUnderRoot(
  projectRoot: string,
  rootCwd: string,
  file: string,
): boolean {
  const project = normalizeProjectPath(projectRoot)
  const cwd = normalizeProjectPath(rootCwd)
  let prefix: string
  if (cwd === '' || cwd === '.' || cwd === project) {
    prefix = ''
  } else if (cwd.startsWith(`${project}/`)) {
    prefix = cwd.slice(project.length + 1)
  } else if (!cwd.startsWith('/') && !/^[A-Za-z]:\//.test(cwd)) {
    prefix = cwd.replace(/^\.\//, '')
  } else {
    return false
  }
  const relative = normalizeProjectPath(file).replace(/^\.\//, '')
  if (relative === '' || relative.startsWith('/')) return false
  return prefix === '' || relative.startsWith(`${prefix}/`)
}

/**
 * Roots whose provider documents a `File`-scope owning-target fallback and
 * whose project file is inside the root with a supported Run profile. The UI
 * uses this only to make the documented provider fallback reachable; it never
 * invents a target, broadens to the root, or applies to providers without the
 * capability. Fallback roots are returned only when no located runnable target
 * already matches the file: otherwise an overlapping workspace/package root
 * would re-plan the file as the fallback and report a spurious provider error.
 */
export function fileScopeFallbackRoots(
  catalog: TestCatalog | null,
  providers: TestProviderStatus[],
  projectRoot: string,
  file: string,
): TestRoot[] {
  if (!catalog || !file) return []
  const hasLocatedRunnableTarget = catalog.items.some(
    (item) =>
      item.runnable &&
      item.location?.file === file &&
      (item.kind === 'test' ||
        item.kind === 'suite' ||
        item.kind === 'file'),
  )
  if (hasLocatedRunnableTarget) return []
  return catalog.roots.filter((root) => {
    if (!isProjectFileUnderRoot(projectRoot, root.cwd, file)) return false
    const provider = providers.find(
      (candidate) => candidate.providerId === root.providerId,
    )
    if (!provider?.fileScopeFallback) return false
    return root.profiles.some(
      (profile) => profile.kind === 'run' && profile.supported,
    )
  })
}

/**
 * Pure tree builder: provider -> root -> file -> suite -> test, omitting
 * trivial provider/root levels and never inventing missing levels. Filters
 * only hide rows; counts, status and runnable scope stay over the real
 * catalog subtree.
 */
export function buildTestTree(
  catalog: TestCatalog | null,
  providers: TestCatalogReport['providers'],
  owners: Record<string, TestItemOwner>,
  filters: TestFilters,
): TestTreeNode[] {
  if (!catalog) return []
  const providerIds: string[] = []
  for (const root of catalog.roots) {
    if (!providerIds.includes(root.providerId)) {
      providerIds.push(root.providerId)
    }
  }
  const providerLevel = providerIds.length > 1
  const rootLevel = catalog.roots.length > 1
  const rootNodes = catalog.roots.map((root) =>
    buildRootNode(catalog, root, owners),
  )

  let forest: TestTreeNode[]
  if (providerLevel) {
    forest = providerIds.map((providerId) => {
      const node: TestTreeNode = {
        key: `provider:${providerId}`,
        kind: 'provider',
        item: null,
        rootId: '',
        providerId,
        filePath: null,
        label: providerLabel(providerId, providers),
        children: rootNodes.filter((root) => root.providerId === providerId),
        counts: emptyTestCounts(),
        status: 'notRun',
        active: false,
        durationMs: null,
      }
      finalizeNode(node, owners)
      return node
    })
  } else if (rootLevel) {
    forest = rootNodes
  } else {
    // A single root normally omits the trivial root level, but a root-only
    // (for example a command-only CTRF) catalog has no child items to show;
    // keep its root row so the configured command remains visible/runnable.
    const onlyRoot = rootNodes[0]
    forest = onlyRoot && onlyRoot.children.length === 0
      ? [onlyRoot]
      : (onlyRoot?.children ?? [])
  }

  const query = filters.query.trim().toLowerCase()
  return forest
    .map((node) => filterNode(node, filters, query, owners))
    .filter((node): node is TestTreeNode => node !== null)
}

// ---------------------------------------------------------------------------
// Scope and ownership helpers
// ---------------------------------------------------------------------------

function childrenByParent(catalog: TestCatalog): Map<string, TestItem[]> {
  const map = new Map<string, TestItem[]>()
  for (const item of catalog.items) {
    if (!item.parentId) continue
    const list = map.get(item.parentId) ?? []
    list.push(item)
    map.set(item.parentId, list)
  }
  return map
}

function descendantTestItems(
  catalog: TestCatalog,
  itemId: string,
  index = childrenByParent(catalog),
): TestItem[] {
  const result: TestItem[] = []
  const stack = [...(index.get(itemId) ?? [])]
  const seen = new Set<string>()
  while (stack.length > 0) {
    const item = stack.pop()
    if (!item || seen.has(item.id)) continue
    seen.add(item.id)
    if (item.kind === 'test') result.push(item)
    stack.push(...(index.get(item.id) ?? []))
  }
  return result
}

function scopeTestItems(
  catalog: TestCatalog,
  request: TestRunRequest,
): TestItem[] {
  const rootItems = catalog.items.filter(
    (item) => item.rootId === request.rootId,
  )
  const scope = request.scope
  if (scope.type === 'all') {
    return rootItems.filter((item) => item.kind === 'test')
  }
  if (scope.type === 'file') {
    const index = childrenByParent(catalog)
    const targets = new Map<string, TestItem>()
    for (const item of rootItems) {
      if (item.kind === 'test' && item.location?.file === scope.file) {
        targets.set(item.id, item)
      }
    }
    for (const item of rootItems) {
      if (item.kind !== 'file' || item.location?.file !== scope.file) continue
      for (const test of descendantTestItems(catalog, item.id, index)) {
        targets.set(test.id, test)
      }
    }
    return [...targets.values()]
  }
  const targets = new Map<string, TestItem>()
  const index =
    scope.type === 'items' ? childrenByParent(catalog) : undefined
  for (const itemId of scope.itemIds) {
    const item = rootItems.find((candidate) => candidate.id === itemId)
    if (!item) continue
    if (scope.type === 'failed') {
      if (item.kind === 'test') targets.set(item.id, item)
      continue
    }
    if (item.kind === 'test') {
      targets.set(item.id, item)
    } else if (index) {
      for (const test of descendantTestItems(catalog, item.id, index)) {
        targets.set(test.id, test)
      }
    }
  }
  return [...targets.values()]
}

function claimRunScope(
  owners: Record<string, TestItemOwner>,
  catalog: TestCatalog | null,
  info: TestRunInfo,
): { owners: Record<string, TestItemOwner>; claimed: boolean } {
  if (!catalog) return { owners, claimed: false }
  let next = owners
  for (const item of scopeTestItems(catalog, info.request)) {
    const existing = next[item.id]
    if (existing?.runId === info.runId) continue
    if (!existing || info.startSequence > existing.startSequence) {
      if (next === owners) next = { ...owners }
      next[item.id] = {
        runId: info.runId,
        startSequence: info.startSequence,
        status: 'queued',
        durationMs: null,
        location: item.location ?? existing?.location ?? null,
        failureMessage: null,
        source: 'queued',
      }
    }
  }
  return { owners: next, claimed: true }
}

function releaseRunQueuedOwners(
  owners: Record<string, TestItemOwner>,
  runId: string,
): Record<string, TestItemOwner> {
  let next = owners
  for (const [itemId, owner] of Object.entries(owners)) {
    if (owner.runId !== runId || owner.source !== 'queued') continue
    if (next === owners) next = { ...owners }
    next[itemId] = {
      ...owner,
      status: 'notRun',
      durationMs: null,
      failureMessage: null,
      source: 'notRun',
    }
  }
  return next
}

/**
 * Scope for a runnable node (Task 7 tree actions and the editor gutter). A
 * File item uses its own location, or a single common descendant location,
 * and never its label.
 */
export function testItemScope(
  item: TestItem,
  catalog: TestCatalog | null,
): TestScope | null {
  if (!item.runnable) return null
  if (item.kind === 'root') return { type: 'all' }
  if (item.kind === 'file') {
    if (item.location?.file) {
      return { type: 'file', rootId: item.rootId, file: item.location.file }
    }
    if (catalog) {
      const files = new Set(
        descendantTestItems(catalog, item.id)
          .filter((test) => test.location?.file)
          .map((test) => test.location?.file as string),
      )
      if (files.size === 1) {
        const [file] = files
        return { type: 'file', rootId: item.rootId, file }
      }
    }
    return { type: 'items', rootId: item.rootId, itemIds: [item.id] }
  }
  return { type: 'items', rootId: item.rootId, itemIds: [item.id] }
}

function selectedItemScope(item: TestItem): TestScope {
  if (item.kind === 'root') return { type: 'all' }
  if (item.kind === 'file' && item.location?.file) {
    return { type: 'file', rootId: item.rootId, file: item.location.file }
  }
  return { type: 'items', rootId: item.rootId, itemIds: [item.id] }
}

function narrowScopeError(
  catalog: TestCatalog,
  rootId: string,
  scope: TestScope,
  allowFileFallback = false,
): string | null {
  if (scope.type === 'all') return null
  const rootItems = catalog.items.filter((item) => item.rootId === rootId)
  if (scope.type === 'file') {
    const runnable = rootItems.some(
      (item) =>
        item.runnable &&
        item.location?.file === scope.file &&
        (item.kind === 'test' ||
          item.kind === 'suite' ||
          item.kind === 'file'),
    )
    if (runnable) return null
    return allowFileFallback
      ? null
      : 'No runnable test is located in that file.'
  }
  if (scope.itemIds.length === 0) return 'No tests are selected.'
  for (const itemId of scope.itemIds) {
    const item = rootItems.find((candidate) => candidate.id === itemId)
    if (!item) return 'A selected test is no longer in the catalog.'
    if (!item.runnable) {
      return 'This test can only run as part of its configured command.'
    }
  }
  return null
}

// ---------------------------------------------------------------------------
// Run, label and output helpers
// ---------------------------------------------------------------------------

function profileKindFor(
  catalog: TestCatalog | null,
  request: TestRunRequest,
): TestRunView['profileKind'] {
  const root = catalog?.roots.find((candidate) => candidate.id === request.rootId)
  return (
    root?.profiles.find((profile) => profile.id === request.profileId)?.kind ??
    null
  )
}

function newTracking(
  lastSequence: number,
  provisional: boolean,
  scopeClaimed = false,
): TestRunTracking {
  return {
    lastSequence,
    scopeClaimed,
    provisional,
    offsets: { stdout: 0, stderr: 0 },
    gaps: { stdout: false, stderr: false },
  }
}

function makeRunView(
  catalog: TestCatalog | null,
  info: TestRunInfo,
  live: boolean,
  hydrate: TestRunHydration,
): TestRunView {
  return {
    info,
    profileKind: profileKindFor(catalog, info.request),
    results: [],
    output: { stdout: '', stderr: '', truncated: false },
    displayTruncated: { stdout: false, stderr: false },
    outputGaps: { stdout: false, stderr: false },
    progress: null,
    incompleteReason: null,
    evidenceError: null,
    terminationErrors: [],
    unresolvedItemIds: [],
    hydrate,
    live,
  }
}

function preferTerminalInfo(
  existing: TestRunInfo,
  incoming: TestRunInfo,
): TestRunInfo {
  if (
    isTerminalRunState(existing.state) &&
    !isTerminalRunState(incoming.state)
  ) {
    return {
      ...incoming,
      state: existing.state,
      endedAtMs: existing.endedAtMs,
      durationMs: existing.durationMs,
      summary: existing.summary ?? incoming.summary,
      coverage: existing.coverage ?? incoming.coverage,
      coverageError: existing.coverageError ?? incoming.coverageError,
      resultError: existing.resultError ?? incoming.resultError,
      error: existing.error ?? incoming.error,
      outputTruncated: existing.outputTruncated || incoming.outputTruncated,
      resultsTruncated: existing.resultsTruncated || incoming.resultsTruncated,
    }
  }
  return incoming
}

function runInfoFromRecord(record: TestRunRecord): TestRunInfo {
  return {
    runId: record.runId,
    startSequence: record.startSequence,
    projectRoot: record.projectRoot,
    request: record.request,
    label: record.label,
    watchId: record.watchId,
    actionId: record.actionId,
    state: record.state,
    startedAtMs: record.startedAtMs,
    endedAtMs: record.endedAtMs,
    durationMs: record.durationMs,
    summary: record.summary,
    coverage: record.coverage,
    coverageError: record.coverageError,
    resultError: record.resultError,
    error: record.error,
    outputTruncated: record.outputTruncated,
    resultsTruncated: record.resultsTruncated,
  }
}

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length
}

function tailByScalars(text: string, limit: number): string {
  if (text.length <= limit) return text
  let start = text.length - limit
  const code = text.charCodeAt(start)
  const before = text.charCodeAt(start - 1)
  if (
    code >= 0xdc00 &&
    code <= 0xdfff &&
    before >= 0xd800 &&
    before <= 0xdbff
  ) {
    start += 1
  }
  return text.slice(start)
}

function appendDisplayOutput(
  current: string,
  chunk: string,
): { text: string; truncated: boolean } {
  const combined = current + chunk
  const hadMarker = current.startsWith(TEST_OUTPUT_DISPLAY_MARKER)
  if (combined.length <= TEST_OUTPUT_DISPLAY_LIMIT) {
    return { text: combined, truncated: hadMarker }
  }
  const body = hadMarker
    ? combined.slice(TEST_OUTPUT_DISPLAY_MARKER.length)
    : combined
  return {
    text:
      TEST_OUTPUT_DISPLAY_MARKER +
      tailByScalars(body, TEST_OUTPUT_DISPLAY_LIMIT),
    truncated: true,
  }
}

function labelsWithItems(
  labels: Record<string, TestLabel>,
  items: TestItem[],
): Record<string, TestLabel> {
  let next = labels
  for (const item of items) {
    const existing = next[item.id]
    const location = item.location ?? existing?.location ?? null
    if (
      existing &&
      existing.label === item.label &&
      existing.location === location
    ) {
      continue
    }
    if (next === labels) next = { ...labels }
    next[item.id] = { label: item.label, location }
  }
  return next
}

/**
 * Merge collector/result items into the live catalog. Result and record
 * payloads may refresh labels and locations but can never promote an item to
 * runnable: a known item keeps the discovery catalog's runnable value, and an
 * unknown (report-only/dynamic) item is shown non-runnable so it cannot invent
 * an individual run action.
 */
function mergeCatalogItems(
  catalog: TestCatalog | null,
  items: TestItem[],
): TestCatalog | null {
  if (!catalog || items.length === 0) return catalog
  const index = new Map(
    catalog.items.map((item, position) => [item.id, position]),
  )
  const nextItems = [...catalog.items]
  let changed = false
  for (const item of items) {
    const position = index.get(item.id)
    if (position !== undefined) {
      const discovered = nextItems[position]
      nextItems[position] = { ...item, runnable: discovered.runnable }
      changed = true
      continue
    }
    index.set(item.id, nextItems.length)
    nextItems.push({ ...item, runnable: false })
    changed = true
  }
  return changed ? { ...catalog, items: nextItems } : catalog
}

function withMergedItems(
  state: TestWorkspaceState,
  items: TestItem[],
): { catalog: TestCatalog | null; labels: Record<string, TestLabel> } {
  if (items.length === 0) {
    return { catalog: state.catalog, labels: state.labels }
  }
  return {
    catalog: mergeCatalogItems(state.catalog, items),
    labels: labelsWithItems(state.labels, items),
  }
}

function activeWatchRunId(
  runs: TestRunView[],
  watchId: string,
  initialRunId: string | null,
): string | null {
  const active = runs.find(
    (run) =>
      run.info.watchId === watchId && isActiveRunState(run.info.state),
  )
  if (active) return active.info.runId
  if (initialRunId) {
    const initial = runs.find((run) => run.info.runId === initialRunId)
    if (initial && isTerminalRunState(initial.info.state)) return null
  }
  return initialRunId
}

function normalizeRuns(
  runs: TestRunView[],
  selectedRunId: string | null,
  selectNewestIfNone: boolean,
): { runs: TestRunView[]; selectedRunId: string | null } {
  const active = runs.filter((run) => isActiveRunState(run.info.state))
  const finished = runs
    .filter((run) => isTerminalRunState(run.info.state))
    .sort((left, right) => right.info.startSequence - left.info.startSequence)
    .slice(0, TEST_RECENT_RUN_LIMIT)
  const kept = [...active, ...finished].sort(
    (left, right) => right.info.startSequence - left.info.startSequence,
  )
  const keptIds = new Set(kept.map((run) => run.info.runId))
  let nextSelected = selectedRunId
  if (nextSelected !== null && !keptIds.has(nextSelected)) {
    nextSelected = kept[0]?.info.runId ?? null
  }
  if (nextSelected === null && selectNewestIfNone) {
    nextSelected = kept[0]?.info.runId ?? null
  }
  return { runs: kept, selectedRunId: nextSelected }
}

function normalizeState(
  state: TestWorkspaceState,
  selectNewestIfNone = false,
): TestWorkspaceState {
  const { runs, selectedRunId } = normalizeRuns(
    state.runs,
    state.selectedRunId,
    selectNewestIfNone,
  )
  const keptIds = new Set(runs.map((run) => run.info.runId))
  const runTracking: Record<string, TestRunTracking> = {}
  for (const [runId, tracking] of Object.entries(state.runTracking)) {
    if (keptIds.has(runId)) runTracking[runId] = tracking
  }
  return { ...state, runs, selectedRunId, runTracking }
}

function updateRun(
  state: TestWorkspaceState,
  runId: string,
  update: (run: TestRunView) => TestRunView,
): TestWorkspaceState {
  let changed = false
  const runs = state.runs.map((run) => {
    if (run.info.runId !== runId) return run
    const next = update(run)
    if (next !== run) changed = true
    return next
  })
  return changed ? { ...state, runs } : state
}

// ---------------------------------------------------------------------------
// Pure reducer
// ---------------------------------------------------------------------------

export type TestWorkspaceAction =
  | { type: 'discoveryStarted' }
  | { type: 'discoverySucceeded'; report: TestCatalogReport }
  | { type: 'discoveryFailed'; error: string }
  | { type: 'recentLoaded'; infos: TestRunInfo[] }
  | { type: 'recentFailed'; error: string }
  | { type: 'actionFailed'; error: string }
  | { type: 'notice'; message: string }
  | { type: 'clearNotice' }
  | {
      type: 'runObserved'
      info: TestRunInfo
      cause: TestRunCause
      live: boolean
      fromEvent: boolean
    }
  | { type: 'serviceEvent'; event: TestServiceEvent; cause: TestRunCause }
  | { type: 'runHydrated'; runId: string; record: TestRunRecord }
  | { type: 'runHydrationFailed'; runId: string; error: string }
  | { type: 'cancelResult'; result: TestCancelResult }
  | { type: 'watchObserved'; info: TestWatchInfo }
  | { type: 'watchStopResult'; result: TestWatchStopResult }
  | { type: 'selectTest'; itemId: string | null }
  | { type: 'selectRun'; runId: string | null }
  | { type: 'setFilters'; patch: Partial<TestFilters> }
  | { type: 'reset'; projectRoot: string }

function applyDiscoverySuccess(
  state: TestWorkspaceState,
  report: TestCatalogReport,
): TestWorkspaceState {
  const catalog = report.catalog
  const selectedStillExists =
    state.selectedTestId === null ||
    catalog.items.some((item) => item.id === state.selectedTestId) ||
    catalog.roots.some((root) => root.id === state.selectedTestId)

  let owners = state.owners
  const runTracking = { ...state.runTracking }
  const runs = state.runs.map((run) =>
    run.live && isActiveRunState(run.info.state)
      ? run
      : {
          ...run,
          profileKind: profileKindFor(catalog, run.info.request),
        },
  )

  // A live active run must keep owning new catalog items after a refresh
  // removes/renames unrelated leaves.
  for (const run of runs) {
    if (!run.live || isTerminalRunState(run.info.state)) continue
    const claimed = claimRunScope(owners, catalog, run.info)
    owners = claimed.owners
    const tracking =
      runTracking[run.info.runId] ??
      newTracking(0, false)
    runTracking[run.info.runId] = {
      ...tracking,
      scopeClaimed: tracking.scopeClaimed || claimed.claimed,
    }
  }

  return {
    ...state,
    catalog,
    providers: report.providers,
    catalogErrors: report.errors,
    labels: labelsWithItems(state.labels, catalog.items),
    owners,
    runs,
    runTracking,
    selectedTestId: selectedStillExists ? state.selectedTestId : null,
    loading: false,
    loadedOnce: true,
    discoveryError: null,
  }
}

function handleWatchEvent(
  state: TestWorkspaceState,
  event: TestServiceEvent,
): TestWorkspaceState {
  if (event.type !== 'watch') return state
  const watchId = event.watchId
  if (!watchId) return state
  const existing = state.watches.find(
    (watch) => watch.info.watchId === watchId,
  )
  if (!existing) {
    const placeholder: TestWatchView = {
      info: {
        watchId,
        projectRoot: state.projectRoot,
        request: UNKNOWN_WATCH_REQUEST,
        label: '',
        state: event.state,
        activeRunId: null,
        lastRunStartSequence: null,
        createdAtMs: 0,
        debounceMs: 0,
      },
      state: event.state,
      activeRunId: null,
      trigger: event.trigger,
      changedFiles: event.changedFiles,
      error: event.error,
    }
    return { ...state, watches: [...state.watches, placeholder] }
  }
  const activeRunId =
    event.state === 'stopped' ||
    event.state === 'watching' ||
    event.state === 'error'
      ? null
      : existing.activeRunId
  const next: TestWatchView = {
    ...existing,
    info: {
      ...existing.info,
      state: event.state,
      activeRunId,
    },
    state: event.state,
    activeRunId,
    trigger: event.trigger ?? existing.trigger,
    changedFiles:
      event.changedFiles.length > 0
        ? event.changedFiles
        : existing.changedFiles,
    error: event.error,
  }
  return {
    ...state,
    watches: state.watches.map((watch) =>
      watch.info.watchId === watchId ? next : watch,
    ),
  }
}

function applyResultEvent(
  state: TestWorkspaceState,
  runId: string,
  run: TestRunView,
  result: TestRunView['results'][number],
  item: TestItem | null,
): TestWorkspaceState {
  const merged = withMergedItems(state, item ? [item] : [])
  const results = run.results.some(
    (candidate) => candidate.itemId === result.itemId,
  )
    ? run.results.map((candidate) =>
        candidate.itemId === result.itemId ? result : candidate,
      )
    : [...run.results, result]

  let owners = state.owners
  const owner = owners[result.itemId]
  if (
    !owner ||
    owner.runId === runId ||
    run.info.startSequence > owner.startSequence
  ) {
    owners = {
      ...owners,
      [result.itemId]: {
        runId,
        startSequence: run.info.startSequence,
        status: result.status,
        durationMs: result.durationMs,
        location:
          item?.location ?? result.location ?? owner?.location ?? null,
        failureMessage: result.failureMessage,
        source: 'result',
      },
    }
  }

  const runs = state.runs.map((candidate) =>
    candidate.info.runId === runId ? { ...candidate, results } : candidate,
  )
  return {
    ...state,
    catalog: merged.catalog,
    labels: merged.labels,
    owners,
    runs,
  }
}

function handleRunServiceEvent(
  state: TestWorkspaceState,
  event: TestServiceEvent,
  cause: TestRunCause,
): TestWorkspaceState {
  if (event.type === 'watch') return state
  const eventRunId =
    event.type === 'started' || event.type === 'finished'
      ? event.run.runId
      : event.runId
  if (!eventRunId) return state

  const existing = state.runs.find(
    (run) => run.info.runId === eventRunId,
  )
  const existingTracking = state.runTracking[eventRunId]
  if (
    existing &&
    existingTracking &&
    event.sequence <= existingTracking.lastSequence
  ) {
    return state
  }
  if (existing && isTerminalRunState(existing.info.state)) {
    return state
  }

  const tracking = existingTracking
    ? { ...existingTracking }
    : newTracking(0, false)
  tracking.lastSequence = event.sequence
  tracking.provisional = false

  if (event.type === 'started') {
    let run = existing
    let isNew = false
    if (!run) {
      isNew = true
      run = makeRunView(state.catalog, event.run, true, 'live')
    } else {
      run = {
        ...run,
        info: preferTerminalInfo(run.info, event.run),
        live: true,
        hydrate: run.hydrate === 'record' ? 'record' : 'live',
      }
    }
    let owners = state.owners
    if (!tracking.scopeClaimed || isNew) {
      const claimed = claimRunScope(owners, state.catalog, run.info)
      owners = claimed.owners
      tracking.scopeClaimed = claimed.claimed || tracking.scopeClaimed
    }
    const selectedRunId =
      cause === 'user'
        ? eventRunId
        : isNew && state.selectedRunId === null
          ? eventRunId
          : state.selectedRunId
    const runs = isNew
      ? [...state.runs, run]
      : state.runs.map((candidate) =>
          candidate.info.runId === eventRunId ? run : candidate,
        )
    const watches = event.watchId
      ? state.watches.map((watch) =>
          watch.info.watchId === event.watchId
            ? {
                ...watch,
                activeRunId: eventRunId,
                info: { ...watch.info, activeRunId: eventRunId },
              }
            : watch,
        )
      : state.watches
    return normalizeState(
      {
        ...state,
        runs,
        owners,
        watches,
        runTracking: { ...state.runTracking, [eventRunId]: tracking },
        selectedRunId,
      },
      false,
    )
  }

  if (!existing) {
    // Progress/result/output must follow Started; Finished can be the first
    // observed event and still establishes latest-started ownership.
    if (event.type !== 'finished') return state
    const run = makeRunView(state.catalog, event.run, true, 'live')
    const claimed = claimRunScope(state.owners, state.catalog, run.info)
    tracking.scopeClaimed = claimed.claimed || tracking.scopeClaimed
    const owners = releaseRunQueuedOwners(claimed.owners, eventRunId)
    const finishedRun: TestRunView = {
      ...run,
      info: event.run,
      incompleteReason: event.incompleteReason,
      evidenceError: event.evidenceError,
      terminationErrors: event.terminationErrors,
    }
    const watches = event.run.watchId
      ? state.watches.map((watch) =>
          watch.info.watchId === event.run.watchId
            ? {
                ...watch,
                activeRunId: null,
                info: { ...watch.info, activeRunId: null },
              }
            : watch,
        )
      : state.watches
    return normalizeState(
      {
        ...state,
        runs: [...state.runs, finishedRun],
        owners,
        watches,
        runTracking: { ...state.runTracking, [eventRunId]: tracking },
      },
      false,
    )
  }

  let owners = state.owners
  if (!tracking.scopeClaimed && existing.live) {
    const claimed = claimRunScope(owners, state.catalog, existing.info)
    owners = claimed.owners
    tracking.scopeClaimed = claimed.claimed || tracking.scopeClaimed
  }

  let next: TestWorkspaceState = {
    ...state,
    owners,
    runTracking: { ...state.runTracking, [eventRunId]: tracking },
  }

  if (event.type === 'progress') {
    return updateRun(next, eventRunId, (run) => ({
      ...run,
      progress: {
        phase: event.phase,
        message: event.message,
        completedCommands: event.completedCommands,
        totalCommands: event.totalCommands,
      },
    }))
  }

  if (event.type === 'result') {
    return applyResultEvent(
      next,
      eventRunId,
      existing,
      event.result,
      event.item,
    )
  }

  if (event.type === 'output') {
    const run = next.runs.find(
      (candidate) => candidate.info.runId === eventRunId,
    )
    if (!run) return next
    const current = tracking.offsets[event.stream]
    if (event.offsetBytes > current) {
      tracking.gaps = { ...tracking.gaps, [event.stream]: true }
    }
    tracking.offsets = {
      ...tracking.offsets,
      [event.stream]: Math.max(
        current,
        event.offsetBytes + utf8Length(event.chunk),
      ),
    }
    const appended = appendDisplayOutput(
      run.output[event.stream],
      event.chunk,
    )
    next = updateRun(next, eventRunId, (candidate) => ({
      ...candidate,
      output: {
        ...candidate.output,
        [event.stream]: appended.text,
        truncated: candidate.output.truncated || event.truncated,
      },
      displayTruncated: {
        ...candidate.displayTruncated,
        [event.stream]:
          candidate.displayTruncated[event.stream] || appended.truncated,
      },
      outputGaps: tracking.gaps,
    }))
    return {
      ...next,
      runTracking: { ...next.runTracking, [eventRunId]: tracking },
    }
  }

  // Finished
  let run = next.runs.find(
    (candidate) => candidate.info.runId === eventRunId,
  )
  if (!run) return next
  run = {
    ...run,
    info: preferTerminalInfo(run.info, event.run),
    incompleteReason: event.incompleteReason,
    evidenceError: event.evidenceError,
    terminationErrors: event.terminationErrors,
    hydrate: run.hydrate === 'record' ? 'record' : 'live',
    live: true,
  }
  owners = releaseRunQueuedOwners(owners, eventRunId)
  const watches = event.run.watchId
    ? state.watches.map((watch) =>
        watch.info.watchId === event.run.watchId
          ? {
              ...watch,
              activeRunId: null,
              info: { ...watch.info, activeRunId: null },
            }
          : watch,
      )
    : state.watches
  next = normalizeState(
    {
      ...next,
      owners,
      watches,
      runs: next.runs.map((candidate) =>
        candidate.info.runId === eventRunId ? run : candidate,
      ),
      runTracking: { ...next.runTracking, [eventRunId]: tracking },
    },
    false,
  )
  return next
}

export function testWorkspaceReducer(
  state: TestWorkspaceState,
  action: TestWorkspaceAction,
): TestWorkspaceState {
  switch (action.type) {
    case 'reset':
      return createTestWorkspaceState(action.projectRoot)
    case 'discoveryStarted':
      return {
        ...state,
        loading: true,
        discoveryError: null,
        actionError: null,
      }
    case 'discoverySucceeded':
      return applyDiscoverySuccess(state, action.report)
    case 'discoveryFailed':
      return {
        ...state,
        loading: false,
        loadedOnce: true,
        discoveryError: action.error,
      }
    case 'recentLoaded': {
      const known = new Set(state.runs.map((run) => run.info.runId))
      let next = state
      for (const info of action.infos) {
        if (known.has(info.runId)) continue
        known.add(info.runId)
        next = {
          ...next,
          runs: [
            ...next.runs,
            makeRunView(next.catalog, info, false, 'info'),
          ],
        }
      }
      return normalizeState(
        { ...next, resultsError: null },
        true,
      )
    }
    case 'recentFailed':
      return { ...state, resultsError: action.error }
    case 'actionFailed':
      return { ...state, actionError: action.error }
    case 'notice':
      return { ...state, notice: action.message }
    case 'clearNotice':
      return { ...state, notice: null, actionError: null }
    case 'runObserved': {
      const existing = state.runs.find(
        (run) => run.info.runId === action.info.runId,
      )
      const existingTracking = state.runTracking[action.info.runId]
      const tracking = existingTracking
        ? { ...existingTracking }
        : newTracking(0, !action.fromEvent)
      const info = existing
        ? action.fromEvent ||
          !existingTracking ||
          existingTracking.lastSequence === 0
          ? preferTerminalInfo(existing.info, action.info)
          : existing.info
        : action.info
      const run: TestRunView = existing
        ? {
            ...existing,
            info,
            live: existing.live || action.live,
            hydrate:
              existing.hydrate === 'record'
                ? 'record'
                : action.live
                  ? 'live'
                  : existing.hydrate,
            profileKind: existing.profileKind ??
              profileKindFor(state.catalog, info.request),
          }
        : makeRunView(
            state.catalog,
            info,
            action.live,
            action.live ? 'live' : 'info',
          )
      let owners = state.owners
      if (action.live && (!tracking.scopeClaimed || !existing)) {
        const claimed = claimRunScope(owners, state.catalog, run.info)
        owners = claimed.owners
        tracking.scopeClaimed = claimed.claimed || tracking.scopeClaimed
      }
      const isNew = !existing
      const shouldSelect = action.cause === 'user' ||
        (isNew && state.selectedRunId === null)
      const runs = isNew
        ? [...state.runs, run]
        : state.runs.map((candidate) =>
            candidate.info.runId === action.info.runId ? run : candidate,
          )
      return normalizeState(
        {
          ...state,
          runs,
          owners,
          runTracking: { ...state.runTracking, [action.info.runId]: tracking },
          selectedRunId: shouldSelect
            ? action.info.runId
            : state.selectedRunId,
        },
        false,
      )
    }
    case 'serviceEvent': {
      if (action.event.projectRoot !== state.projectRoot) return state
      if (action.event.type === 'watch') {
        return handleWatchEvent(state, action.event)
      }
      return handleRunServiceEvent(state, action.event, action.cause)
    }
    case 'runHydrated': {
      const run = state.runs.find(
        (candidate) => candidate.info.runId === action.runId,
      )
      if (!run) return { ...state, resultsError: null }
      const record = action.record
      const merged = withMergedItems(state, record.resultItems)
      const info = preferTerminalInfo(run.info, runInfoFromRecord(record))
      const stdout = appendDisplayOutput('', record.output.stdout)
      const stderr = appendDisplayOutput('', record.output.stderr)
      const tracking = state.runTracking[action.runId]
        ? {
            ...state.runTracking[action.runId],
            provisional: false,
            offsets: { stdout: 0, stderr: 0 },
            gaps: { stdout: false, stderr: false },
          }
        : newTracking(0, false, true)
      const nextRun: TestRunView = {
        ...run,
        info,
        profileKind: profileKindFor(merged.catalog, record.request),
        results: record.results,
        output: {
          stdout: stdout.text,
          stderr: stderr.text,
          truncated: record.output.truncated,
        },
        displayTruncated: {
          stdout: stdout.truncated,
          stderr: stderr.truncated,
        },
        outputGaps: { stdout: false, stderr: false },
        incompleteReason: record.incompleteReason,
        evidenceError: record.evidenceError,
        unresolvedItemIds: record.unresolvedItemIds,
        hydrate: 'record',
      }
      return normalizeState(
        {
          ...state,
          catalog: merged.catalog,
          labels: merged.labels,
          runs: state.runs.map((candidate) =>
            candidate.info.runId === action.runId ? nextRun : candidate,
          ),
          runTracking: { ...state.runTracking, [action.runId]: tracking },
          resultsError: null,
        },
        false,
      )
    }
    case 'runHydrationFailed':
      return {
        ...updateRun(state, action.runId, (run) => ({
          ...run,
          hydrate: 'error',
        })),
        resultsError: action.error,
      }
    case 'cancelResult': {
      if (!action.result.accepted) return state
      if (action.result.state !== 'cancelling') return state
      return updateRun(state, action.result.runId, (run) =>
        isTerminalRunState(run.info.state)
          ? run
          : { ...run, info: { ...run.info, state: 'cancelling' } },
      )
    }
    case 'watchObserved': {
      const info = action.info
      const existing = state.watches.find(
        (watch) => watch.info.watchId === info.watchId,
      )
      const activeRunId = activeWatchRunId(
        state.runs,
        info.watchId,
        existing?.activeRunId ?? info.activeRunId,
      )
      if (!existing) {
        return {
          ...state,
          watches: [
            ...state.watches,
            {
              info: { ...info, activeRunId },
              state: info.state,
              activeRunId,
              trigger: null,
              changedFiles: [],
              error: null,
            },
          ],
        }
      }
      const next: TestWatchView = {
        ...existing,
        info: {
          ...info,
          state: existing.state,
          activeRunId,
        },
        activeRunId,
      }
      return {
        ...state,
        watches: state.watches.map((watch) =>
          watch.info.watchId === info.watchId ? next : watch,
        ),
      }
    }
    case 'watchStopResult': {
      if (!action.result.accepted) return state
      return {
        ...state,
        watches: state.watches.map((watch) => {
          if (watch.info.watchId !== action.result.watchId) return watch
          const activeRunId =
            action.result.state === 'stopped'
              ? null
              : watch.activeRunId ?? action.result.cancelledRunId
          return {
            ...watch,
            state: action.result.state,
            activeRunId,
            info: {
              ...watch.info,
              state: action.result.state,
              activeRunId,
            },
          }
        }),
      }
    }
    case 'selectTest':
      return { ...state, selectedTestId: action.itemId }
    case 'selectRun': {
      if (action.runId === null) {
        return { ...state, selectedRunId: null }
      }
      if (
        !state.runs.some((run) => run.info.runId === action.runId)
      ) {
        return state
      }
      return { ...state, selectedRunId: action.runId }
    }
    case 'setFilters':
      return {
        ...state,
        filters: { ...state.filters, ...action.patch },
      }
    default:
      return state
  }
}

// ---------------------------------------------------------------------------
// Hook
// ---------------------------------------------------------------------------

export type TestRunStartedCause = TestRunCause

export type UseTestWorkspaceOptions = {
  client: TestClient
  projectRoot: string
  onActivityChange?: (summary: {
    activeRuns: number
    activeWatches: number
  }) => void
  onRunStarted?: (info: TestRunInfo, cause: TestRunCause) => void
  onDebug?: (request: TestRunRequest) => void
}

type RerunTarget = {
  run: TestRunView | null
  root: TestCatalog['roots'][number] | null
  profile: TestProfile | null
  ids: string[]
  reason: string | null
}

function rerunFailedTarget(state: TestWorkspaceState): RerunTarget {
  const finished = state.runs
    .filter((run) => isTerminalRunState(run.info.state))
    .sort((left, right) => right.info.startSequence - left.info.startSequence)
  const run = finished[0] ?? null
  if (!run) {
    return {
      run: null,
      root: null,
      profile: null,
      ids: [],
      reason: 'No finished test run is available to rerun.',
    }
  }
  const ids = [
    ...new Set(
      run.results
        .filter(
          (result) =>
            result.status === 'failed' || result.status === 'errored',
        )
        .map((result) => result.itemId),
    ),
  ]
  if (ids.length === 0) {
    return {
      run,
      root: null,
      profile: null,
      ids,
      reason:
        run.info.state === 'errored'
          ? 'The latest run failed without individual failed test results.'
          : 'The latest finished run has no failed tests.',
    }
  }
  const catalog = state.catalog
  if (!catalog) {
    return {
      run,
      root: null,
      profile: null,
      ids,
      reason: 'The test catalog is not available.',
    }
  }
  const root =
    catalog.roots.find((candidate) => candidate.id === run.info.request.rootId) ??
    null
  if (!root) {
    return {
      run,
      root: null,
      profile: null,
      ids,
      reason: "The latest run's test root is no longer in the catalog.",
    }
  }
  for (const id of ids) {
    const item = catalog.items.find(
      (candidate) =>
        candidate.id === id && candidate.rootId === root.id,
    )
    if (!item) {
      return {
        run,
        root,
        profile: null,
        ids,
        reason: 'A failed test is no longer in the test catalog.',
      }
    }
    if (!item.runnable) {
      return {
        run,
        root,
        profile: null,
        ids,
        reason: 'A failed test can only run as part of its configured command.',
      }
    }
  }
  const profile =
    root.profiles.find(
      (candidate) => candidate.kind === 'run' && candidate.supported,
    ) ?? null
  if (!profile) {
    return {
      run,
      root,
      profile: null,
      ids,
      reason: 'No runnable test profile is available for this root.',
    }
  }
  return { run, root, profile, ids, reason: null }
}

export function useTestWorkspace({
  client,
  projectRoot,
  onActivityChange,
  onRunStarted,
  onDebug,
}: UseTestWorkspaceOptions): TestWorkspace {
  const [state, setState] = useState<TestWorkspaceState>(() =>
    createTestWorkspaceState(projectRoot),
  )
  const stateRef = useRef(state)
  const mountedRef = useRef(false)
  const generationRef = useRef(0)
  const clientRef = useRef(client)
  const onActivityRef = useRef(onActivityChange)
  const onRunStartedRef = useRef(onRunStarted)
  const onDebugRef = useRef(onDebug)
  useEffect(() => {
    clientRef.current = client
    onActivityRef.current = onActivityChange
    onRunStartedRef.current = onRunStarted
    onDebugRef.current = onDebug
  }, [client, onActivityChange, onRunStarted, onDebug])

  const dispatch = useCallback((action: TestWorkspaceAction) => {
    if (!mountedRef.current) return
    const next = testWorkspaceReducer(stateRef.current, action)
    if (next === stateRef.current) return
    stateRef.current = next
    setState(next)
  }, [])

  const discoveryPromiseRef = useRef<Promise<void> | null>(null)
  const announcedRunsRef = useRef(new Set<string>())
  const hydratingRef = useRef(new Set<string>())
  const hydratedRef = useRef(new Set<string>())
  const watchTriggerRef = useRef(
    new Map<string, 'initial' | 'projectChange'>(),
  )

  const announceRun = useCallback((info: TestRunInfo, cause: TestRunCause) => {
    if (announcedRunsRef.current.has(info.runId)) return
    announcedRunsRef.current.add(info.runId)
    onRunStartedRef.current?.(info, cause)
  }, [])

  const hydrateRun = useCallback(
    async (runId: string): Promise<void> => {
      if (
        hydratingRef.current.has(runId) ||
        hydratedRef.current.has(runId)
      ) {
        return
      }
      if (
        !mountedRef.current ||
        !stateRef.current.runs.some((run) => run.info.runId === runId)
      ) {
        return
      }
      hydratingRef.current.add(runId)
      const generation = generationRef.current
      try {
        const record = await clientRef.current.results(runId)
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        if (!record) {
          dispatch({
            type: 'runHydrationFailed',
            runId,
            error: 'The test run is no longer available.',
          })
          return
        }
        if (
          stateRef.current.runs.some((run) => run.info.runId === runId)
        ) {
          hydratedRef.current.add(runId)
          dispatch({ type: 'runHydrated', runId, record })
        }
      } catch (error) {
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        dispatch({
          type: 'runHydrationFailed',
          runId,
          error: errorText(
            error,
            'The test run results could not be loaded.',
          ),
        })
      } finally {
        if (generation === generationRef.current) {
          hydratingRef.current.delete(runId)
        }
      }
    },
    [dispatch],
  )

  const reloadRecent = useCallback(async (): Promise<void> => {
    if (!mountedRef.current) return
    const generation = generationRef.current
    try {
      const infos = await clientRef.current.recentRuns()
      if (!mountedRef.current || generation !== generationRef.current) {
        return
      }
      const known = new Set(
        stateRef.current.runs.map((run) => run.info.runId),
      )
      const added = new Set<string>()
      const fresh: TestRunInfo[] = []
      for (const info of infos) {
        if (known.has(info.runId) || added.has(info.runId)) continue
        added.add(info.runId)
        fresh.push(info)
      }
      dispatch({ type: 'recentLoaded', infos })
      for (const info of fresh) {
        announceRun(info, 'hydrated')
      }
    } catch (error) {
      if (!mountedRef.current || generation !== generationRef.current) {
        return
      }
      dispatch({
        type: 'recentFailed',
        error: errorText(
          error,
          'Recent test runs could not be loaded.',
        ),
      })
    }
  }, [announceRun, dispatch])

  useEffect(() => {
    generationRef.current += 1
    mountedRef.current = true
    discoveryPromiseRef.current = null
    announcedRunsRef.current = new Set()
    hydratingRef.current = new Set()
    hydratedRef.current = new Set()
    watchTriggerRef.current = new Map()
    dispatch({ type: 'reset', projectRoot })
    if (projectRoot) {
      void reloadRecent()
    }
    return () => {
      generationRef.current += 1
      mountedRef.current = false
      discoveryPromiseRef.current = null
      const current = stateRef.current
      for (const watch of current.watches) {
        if (isActiveWatchState(watch.state)) {
          void clientRef.current
            .stopWatch(watch.info.watchId)
            .catch(() => undefined)
        }
      }
      for (const run of current.runs) {
        if (run.live && isActiveRunState(run.info.state)) {
          void clientRef.current
            .cancelRun(run.info.runId)
            .catch(() => undefined)
        }
      }
    }
  }, [dispatch, projectRoot, reloadRecent])

  const announceAndDispatchRun = useCallback(
    (info: TestRunInfo, cause: TestRunCause) => {
      announceRun(info, cause)
      dispatch({
        type: 'runObserved',
        info,
        cause,
        live: true,
        fromEvent: false,
      })
    },
    [announceRun, dispatch],
  )

  const handleServiceEvent = useCallback(
    (event: TestServiceEvent, cause: TestRunCause): void => {
      if (!mountedRef.current) return
      if (event.projectRoot !== stateRef.current.projectRoot) return
      if (event.type === 'watch') {
        if (event.watchId && event.trigger) {
          watchTriggerRef.current.set(event.watchId, event.trigger)
        }
      }
      let eventCause = cause
      if (event.type === 'started' && event.watchId) {
        const trigger = watchTriggerRef.current.get(event.watchId)
        eventCause = trigger === 'projectChange' ? 'watch' : 'user'
      }
      const runId =
        event.type === 'started' || event.type === 'finished'
          ? event.run.runId
          : event.runId
      const tracking =
        runId === null ? undefined : stateRef.current.runTracking[runId]
      const stale = tracking ? event.sequence <= tracking.lastSequence : false
      if (event.type === 'started' && !stale) {
        const known = stateRef.current.runs.some(
          (run) => run.info.runId === event.run.runId,
        )
        if (!known) announceRun(event.run, eventCause)
      }
      const before =
        runId === null
          ? null
          : stateRef.current.runs.find((run) => run.info.runId === runId) ??
            null
      const alreadyTerminal =
        before !== null && isTerminalRunState(before.info.state)
      dispatch({ type: 'serviceEvent', event, cause: eventCause })
      if (
        event.type === 'finished' &&
        runId !== null &&
        !alreadyTerminal &&
        !stale
      ) {
        hydratedRef.current.delete(runId)
        void hydrateRun(runId)
      }
    },
    [announceRun, dispatch, hydrateRun],
  )

  const startRunInternal = useCallback(
    async (
      request: TestRunRequest,
      cause: TestRunCause,
    ): Promise<void> => {
      if (!mountedRef.current) return
      const generation = generationRef.current
      try {
        const info = await clientRef.current.startRun(request, (event) => {
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          handleServiceEvent(event, cause)
        })
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        announceAndDispatchRun(info, cause)
      } catch (error) {
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        dispatch({
          type: 'actionFailed',
          error: errorText(error, 'The test run could not be started.'),
        })
      }
    },
    [announceAndDispatchRun, dispatch, handleServiceEvent],
  )

  const startWatchInternal = useCallback(
    async (
      root: TestCatalog['roots'][number],
      scope: TestScope,
      profile: TestProfile,
    ): Promise<void> => {
      if (!mountedRef.current) return
      const generation = generationRef.current
      const request: TestRunRequest = {
        providerId: root.providerId,
        rootId: root.id,
        profileId: profile.id,
        scope,
      }
      try {
        const info = await clientRef.current.startWatch(request, (event) => {
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          handleServiceEvent(event, 'user')
        })
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        if (!watchTriggerRef.current.has(info.watchId)) {
          watchTriggerRef.current.set(info.watchId, 'initial')
        }
        dispatch({ type: 'watchObserved', info })
      } catch (error) {
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        dispatch({
          type: 'actionFailed',
          error: errorText(
            error,
            'The test watch could not be started.',
          ),
        })
      }
    },
    [dispatch, handleServiceEvent],
  )

  const requestDiscovery = useCallback(
    (refresh: boolean): Promise<void> => {
      if (discoveryPromiseRef.current) {
        return discoveryPromiseRef.current
      }
      if (!mountedRef.current) return Promise.resolve()
      const current = stateRef.current
      if (!refresh && (current.catalog !== null || current.loadedOnce)) {
        return Promise.resolve()
      }
      const generation = generationRef.current
      dispatch({ type: 'discoveryStarted' })
      const promise = (async () => {
        try {
          const report = await clientRef.current.discover(refresh)
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          dispatch({ type: 'discoverySucceeded', report })
        } catch (error) {
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          dispatch({
            type: 'discoveryFailed',
            error: errorText(
              error,
              'The test catalog could not be discovered.',
            ),
          })
        } finally {
          if (generation === generationRef.current) {
            discoveryPromiseRef.current = null
          }
        }
      })()
      discoveryPromiseRef.current = promise
      return promise
    },
    [dispatch],
  )

  const discover = useCallback(
    () => requestDiscovery(false),
    [requestDiscovery],
  )
  const refresh = useCallback(
    () => requestDiscovery(true),
    [requestDiscovery],
  )

  const ensureCatalog = useCallback(async (): Promise<TestCatalog | null> => {
    if (stateRef.current.catalog) return stateRef.current.catalog
    if (discoveryPromiseRef.current) {
      await discoveryPromiseRef.current
    } else if (!stateRef.current.loadedOnce) {
      await requestDiscovery(false)
    }
    return stateRef.current.catalog
  }, [requestDiscovery])

  const requestForRoot = useCallback(
    (
      rootId: string,
      profileId: string | undefined,
    ): {
      root: TestCatalog['roots'][number]
      profile: TestProfile
    } | { notice: string } => {
      const catalog = stateRef.current.catalog
      const root = catalog?.roots.find((candidate) => candidate.id === rootId)
      if (!root) {
        return {
          notice: 'The test root is no longer in the catalog. Refresh tests.',
        }
      }
      const profile = profileId
        ? root.profiles.find((candidate) => candidate.id === profileId) ?? null
        : root.profiles.find(
            (candidate) => candidate.kind === 'run' && candidate.supported,
          ) ?? null
      if (!profile) {
        return {
          notice: profileId
            ? 'The selected test profile is no longer available.'
            : 'No runnable test profile is available for this root.',
        }
      }
      return { root, profile }
    },
    [],
  )

  const runScope = useCallback(
    async (
      rootId: string,
      scope: TestScope,
      profileId?: string,
    ): Promise<void> => {
      const catalog = await ensureCatalog()
      if (!catalog) {
        dispatch({
          type: 'notice',
          message: 'Tests are not available yet. Refresh the test catalog.',
        })
        return
      }
      const found = requestForRoot(rootId, profileId)
      if ('notice' in found) {
        dispatch({ type: 'notice', message: found.notice })
        return
      }
      const { root, profile } = found
      if (!profile.supported) {
        dispatch({
          type: 'notice',
          message: profile.reason ?? 'This test profile is not supported.',
        })
        return
      }
      if (profile.kind === 'debug') {
        if (!onDebugRef.current) {
          dispatch({
            type: 'notice',
            message: 'Debug is not available in this version.',
          })
          return
        }
        onDebugRef.current({
          providerId: root.providerId,
          rootId: root.id,
          profileId: profile.id,
          scope,
        })
        return
      }
      const scopeError = narrowScopeError(
        catalog,
        root.id,
        scope,
        profile.kind === 'run' &&
          scope.type === 'file' &&
          fileScopeFallbackRoots(
            catalog,
            stateRef.current.providers,
            stateRef.current.projectRoot,
            scope.file,
          ).some((candidate) => candidate.id === root.id),
      )
      if (scopeError) {
        dispatch({ type: 'notice', message: scopeError })
        return
      }
      if (profile.kind === 'watch') {
        await startWatchInternal(root, scope, profile)
        return
      }
      await startRunInternal(
        {
          providerId: root.providerId,
          rootId: root.id,
          profileId: profile.id,
          scope,
        },
        'user',
      )
    },
    [
      dispatch,
      ensureCatalog,
      requestForRoot,
      startRunInternal,
      startWatchInternal,
    ],
  )

  const runAll = useCallback(async (): Promise<void> => {
    const catalog = await ensureCatalog()
    if (!catalog) {
      dispatch({
        type: 'notice',
        message: 'Tests are not available yet. Refresh the test catalog.',
      })
      return
    }
    const targets = catalog.roots
      .map((root) => ({
        root,
        profile:
          root.profiles.find(
            (profile) => profile.kind === 'run' && profile.supported,
          ) ?? null,
      }))
      .filter(
        (
          target,
        ): target is {
          root: TestCatalog['roots'][number]
          profile: TestProfile
        } => target.profile !== null,
      )
    if (targets.length === 0) {
      dispatch({
        type: 'notice',
        message:
          catalog.roots.length === 0
            ? 'No tests were found in this project.'
            : 'No runnable test profile is available.',
      })
      return
    }
    await Promise.all(
      targets.map(({ root, profile }) =>
        startRunInternal(
          {
            providerId: root.providerId,
            rootId: root.id,
            profileId: profile.id,
            scope: { type: 'all' },
          },
          'user',
        ),
      ),
    )
  }, [dispatch, ensureCatalog, startRunInternal])

  const runSelected = useCallback(async (): Promise<void> => {
    const catalog = await ensureCatalog()
    if (!catalog) {
      dispatch({
        type: 'notice',
        message: 'Tests are not available yet. Refresh the test catalog.',
      })
      return
    }
    const itemId = stateRef.current.selectedTestId
    if (!itemId) {
      dispatch({
        type: 'notice',
        message: 'Select a runnable test to run.',
      })
      return
    }
    const item = catalog.items.find((candidate) => candidate.id === itemId)
    if (!item) {
      const root = catalog.roots.find((candidate) => candidate.id === itemId)
      if (root) {
        await runScope(root.id, { type: 'all' })
        return
      }
      dispatch({
        type: 'notice',
        message: 'The selected test is no longer in the catalog.',
      })
      return
    }
    if (!item.runnable) {
      dispatch({
        type: 'notice',
        message: 'This test can only run as part of its configured command.',
      })
      return
    }
    await runScope(item.rootId, selectedItemScope(item))
  }, [dispatch, ensureCatalog, runScope])

  const runFile = useCallback(
    async (file: string, profileId?: string): Promise<void> => {
      const catalog = await ensureCatalog()
      if (!catalog) {
        dispatch({
          type: 'notice',
          message: 'Tests are not available yet. Refresh the test catalog.',
        })
        return
      }
      const fallbackRoots = fileScopeFallbackRoots(
        catalog,
        stateRef.current.providers,
        stateRef.current.projectRoot,
        file,
      )
      const matchingRoots = catalog.roots.filter(
        (root) =>
          fallbackRoots.some((candidate) => candidate.id === root.id) ||
          catalog.items.some(
            (item) =>
              item.rootId === root.id &&
              item.runnable &&
              item.location?.file === file &&
              (item.kind === 'test' ||
                item.kind === 'suite' ||
                item.kind === 'file'),
          ),
      )
      if (matchingRoots.length === 0) {
        dispatch({
          type: 'notice',
          message: 'No runnable test is located in that file.',
        })
        return
      }
      await Promise.all(
        matchingRoots.map((root) =>
          runScope(
            root.id,
            { type: 'file', rootId: root.id, file },
            profileId,
          ),
        ),
      )
    },
    [dispatch, ensureCatalog, runScope],
  )

  const runItem = useCallback(
    async (itemId: string, profileId?: string): Promise<void> => {
      const catalog = await ensureCatalog()
      if (!catalog) {
        dispatch({
          type: 'notice',
          message: 'Tests are not available yet. Refresh the test catalog.',
        })
        return
      }
      const item = catalog.items.find(
        (candidate) => candidate.id === itemId,
      )
      if (!item) {
        dispatch({
          type: 'notice',
          message: 'The selected test is no longer in the catalog.',
        })
        return
      }
      if (!item.runnable) {
        dispatch({
          type: 'notice',
          message: 'This test can only run as part of its configured command.',
        })
        return
      }
      await runScope(
        item.rootId,
        testItemScope(item, catalog) ?? selectedItemScope(item),
        profileId,
      )
    },
    [dispatch, ensureCatalog, runScope],
  )

  const startWatch = useCallback(
    async (
      rootId: string,
      scope: TestScope,
      profileId?: string,
    ): Promise<void> => {
      const catalog = await ensureCatalog()
      if (!catalog) {
        dispatch({
          type: 'notice',
          message: 'Tests are not available yet. Refresh the test catalog.',
        })
        return
      }
      const root = catalog.roots.find(
        (candidate) => candidate.id === rootId,
      )
      if (!root) {
        dispatch({
          type: 'notice',
          message: 'The test root is no longer in the catalog. Refresh tests.',
        })
        return
      }
      const profile = profileId
        ? root.profiles.find((candidate) => candidate.id === profileId) ?? null
        : root.profiles.find(
            (candidate) => candidate.kind === 'watch' && candidate.supported,
          ) ?? null
      if (!profile || profile.kind !== 'watch') {
        dispatch({
          type: 'notice',
          message: 'No supported watch profile is available for this root.',
        })
        return
      }
      if (!profile.supported) {
        dispatch({
          type: 'notice',
          message: profile.reason ?? 'This watch profile is not supported.',
        })
        return
      }
      const scopeError = narrowScopeError(catalog, root.id, scope)
      if (scopeError) {
        dispatch({ type: 'notice', message: scopeError })
        return
      }
      await startWatchInternal(root, scope, profile)
    },
    [dispatch, ensureCatalog, startWatchInternal],
  )

  const rerunFailed = useCallback(async (): Promise<void> => {
    const catalog = await ensureCatalog()
    if (!catalog) {
      dispatch({
        type: 'notice',
        message: 'Tests are not available yet. Refresh the test catalog.',
      })
      return
    }
    const target = rerunFailedTarget(stateRef.current)
    if (target.reason || !target.root || !target.profile) {
      dispatch({
        type: 'notice',
        message: target.reason ?? 'No failed tests are available to rerun.',
      })
      return
    }
    await startRunInternal(
      {
        providerId: target.root.providerId,
        rootId: target.root.id,
        profileId: target.profile.id,
        scope: {
          type: 'failed',
          rootId: target.root.id,
          itemIds: target.ids,
        },
      },
      'user',
    )
  }, [dispatch, ensureCatalog, startRunInternal])

  const cancelRun = useCallback(
    async (runId: string): Promise<void> => {
      if (!mountedRef.current) return
      const generation = generationRef.current
      try {
        const result = await clientRef.current.cancelRun(runId)
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        if (!result.accepted) {
          dispatch({
            type: 'notice',
            message: 'The test run could not be cancelled.',
          })
          return
        }
        dispatch({ type: 'cancelResult', result })
      } catch (error) {
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        dispatch({
          type: 'actionFailed',
          error: errorText(error, 'The test run could not be cancelled.'),
        })
      }
    },
    [dispatch],
  )

  const stopWatch = useCallback(
    async (watchId: string): Promise<void> => {
      if (!mountedRef.current) return
      const generation = generationRef.current
      try {
        const result = await clientRef.current.stopWatch(watchId)
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        if (!result.accepted) {
          dispatch({
            type: 'notice',
            message: 'The test watch could not be stopped.',
          })
          return
        }
        dispatch({ type: 'watchStopResult', result })
      } catch (error) {
        if (
          !mountedRef.current ||
          generation !== generationRef.current
        ) {
          return
        }
        dispatch({
          type: 'actionFailed',
          error: errorText(error, 'The test watch could not be stopped.'),
        })
      }
    },
    [dispatch],
  )

  const stopAll = useCallback(async (): Promise<void> => {
    if (!mountedRef.current) return
    const generation = generationRef.current
    const errors: string[] = []
    const stoppedWatches = new Set<string>()
    const watches = stateRef.current.watches.filter((watch) =>
      isActiveWatchState(watch.state),
    )
    await Promise.all(
      watches.map(async (watch) => {
        try {
          const result = await clientRef.current.stopWatch(
            watch.info.watchId,
          )
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          if (!result.accepted) {
            errors.push('A test watch could not be stopped.')
            return
          }
          stoppedWatches.add(watch.info.watchId)
          dispatch({ type: 'watchStopResult', result })
        } catch (error) {
          errors.push(
            errorText(error, 'A test watch could not be stopped.'),
          )
        }
      }),
    )
    if (
      !mountedRef.current ||
      generation !== generationRef.current
    ) {
      return
    }
    const runs = stateRef.current.runs.filter(
      (run) =>
        run.live &&
        isActiveRunState(run.info.state) &&
        !(run.info.watchId && stoppedWatches.has(run.info.watchId)),
    )
    await Promise.all(
      runs.map(async (run) => {
        try {
          const result = await clientRef.current.cancelRun(run.info.runId)
          if (
            !mountedRef.current ||
            generation !== generationRef.current
          ) {
            return
          }
          if (!result.accepted) {
            errors.push('A test run could not be cancelled.')
            return
          }
          dispatch({ type: 'cancelResult', result })
        } catch (error) {
          errors.push(
            errorText(error, 'A test run could not be cancelled.'),
          )
        }
      }),
    )
    if (
      !mountedRef.current ||
      generation !== generationRef.current
    ) {
      return
    }
    if (errors.length > 0) {
      dispatch({
        type: 'actionFailed',
        error: [...new Set(errors)].join(' '),
      })
    }
  }, [dispatch])

  const selectTest = useCallback(
    (itemId: string | null) => {
      dispatch({ type: 'selectTest', itemId })
    },
    [dispatch],
  )

  const selectRun = useCallback(
    (runId: string | null) => {
      if (runId === null) {
        dispatch({ type: 'selectRun', runId: null })
        return
      }
      const run = stateRef.current.runs.find(
        (candidate) => candidate.info.runId === runId,
      )
      if (!run) return
      dispatch({ type: 'selectRun', runId })
      const shouldHydrate =
        run.hydrate === 'info' ||
        run.hydrate === 'error' ||
        (run.hydrate === 'live' && isTerminalRunState(run.info.state))
      if (shouldHydrate) {
        hydratedRef.current.delete(runId)
        void hydrateRun(runId)
      }
    },
    [dispatch, hydrateRun],
  )

  const setFilters = useCallback(
    (patch: Partial<TestFilters>) => {
      dispatch({ type: 'setFilters', patch })
    },
    [dispatch],
  )

  const clearNotice = useCallback(() => {
    dispatch({ type: 'clearNotice' })
  }, [dispatch])

  const selectedRun =
    state.runs.find((run) => run.info.runId === state.selectedRunId) ?? null
  const selectedHydrate = selectedRun?.hydrate ?? null
  const selectedRunId = selectedRun?.info.runId ?? null

  useEffect(() => {
    if (selectedHydrate !== 'info' || selectedRunId === null) return
    void hydrateRun(selectedRunId)
  }, [hydrateRun, selectedHydrate, selectedRunId])

  const activeRuns = state.runs.filter(
    (run) => run.live && isActiveRunState(run.info.state),
  ).length
  const activeWatches = state.watches.filter((watch) =>
    isActiveWatchState(watch.state),
  ).length

  useEffect(() => {
    onActivityRef.current?.({ activeRuns, activeWatches })
  }, [activeRuns, activeWatches])

  const profilesByRoot: Record<string, TestProfile[]> = {}
  for (const root of state.catalog?.roots ?? []) {
    profilesByRoot[root.id] = root.profiles
  }
  const rerun = rerunFailedTarget(state)
  const canRerunFailed = rerun.reason === null
  const labelFor = useCallback(
    (itemId: string) => state.labels[itemId]?.label ?? itemId,
    [state.labels],
  )
  const statusFor = useCallback(
    (itemId: string) => state.owners[itemId]?.status ?? 'notRun',
    [state.owners],
  )

  return {
    projectRoot,
    catalog: state.catalog,
    providers: state.providers,
    catalogErrors: state.catalogErrors,
    tree: buildTestTree(
      state.catalog,
      state.providers,
      state.owners,
      state.filters,
    ),
    filters: state.filters,
    selectedTestId: state.selectedTestId,
    selectedRunId: state.selectedRunId,
    selectedRun,
    runs: state.runs,
    watches: state.watches,
    owners: state.owners,
    labels: state.labels,
    profilesByRoot,
    activeRuns,
    activeWatches,
    canRerunFailed,
    rerunFailedReason: canRerunFailed ? null : rerun.reason,
    loading: state.loading,
    loadedOnce: state.loadedOnce,
    discoveryError: state.discoveryError,
    actionError: state.actionError,
    resultsError: state.resultsError,
    notice: state.notice,
    discover,
    refresh,
    reloadRecent,
    runAll,
    runSelected,
    runFile,
    runItem,
    runScope,
    rerunFailed,
    cancelRun,
    stopAll,
    startWatch,
    stopWatch,
    selectTest,
    selectRun,
    setFilters,
    clearNotice,
    labelFor,
    statusFor,
  }
}

export { createTestWorkspaceState } from './types'
export {
  TEST_OUTPUT_DISPLAY_LIMIT,
  TEST_OUTPUT_DISPLAY_MARKER,
  TEST_RECENT_RUN_LIMIT,
} from './types'
